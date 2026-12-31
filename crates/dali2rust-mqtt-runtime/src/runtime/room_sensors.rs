use std::sync::Arc;

use dali2rust_bus::worker_counters::bump;
use dali2rust_contracts::msg::{fixed_text_32, RoomSensorHeardEvent, RoomSensorsLostEvent, SensorHeard};
use dali2rust_contracts::CORRELATION_NONE;
use dali2rust_domain::rooms::sensors::{MqttSensor, RoomSensor};
use dali2rust_domain::rooms::{RoomsReadPort, RoomsTable};
use dali2rust_platform::mqtt::{MqttClient, MqttIncoming, MqttQos, MqttSubAck};
use dali2rust_views::room_sensor_message::heard_by;

use crate::runtime::bus_out::publish_event;
use crate::runtime::rule_topics::{BridgeFilters, RuleFollow};
use crate::runtime::session::Session;
use crate::runtime::worker::MqttWorkerPorts;

const BETWEEN_NEWS_MS: u32 = 100;
const SAYS_AGAIN_MS: u32 = 1_000;

struct News {
    heard: SensorHeard,
    retained: bool,
    said: String,
}

struct HeldSensor {
    sensor: MqttSensor,
    owed: Option<News>,
    told: Option<(SensorHeard, bool)>,
    tried_at_ms: Option<u32>,
    has_said_a_word: bool,
    is_followed: bool,
}

const fn is_a_word(heard: SensorHeard) -> bool {
    matches!(heard, SensorHeard::Somebody | SensorHeard::Nobody)
}

impl HeldSensor {
    const fn new(sensor: MqttSensor) -> Self {
        Self { sensor, owed: None, told: None, tried_at_ms: None, has_said_a_word: false, is_followed: false }
    }

    fn is_followed_from_now(&mut self) -> Option<String> {
        (!std::mem::replace(&mut self.is_followed, true)).then(|| self.sensor.topic.clone())
    }

    fn forgets(&mut self) -> bool {
        (self.owed, self.tried_at_ms, self.has_said_a_word) = (None, None, false);
        self.told.take().is_some()
    }

    fn hears(&mut self, news: News) {
        let is_of_another_key = news.heard == SensorHeard::NoSuchKey && self.has_said_a_word;
        let owes_a_word = self.owed.as_ref().is_some_and(|owed| is_a_word(owed.heard));
        if is_of_another_key || owes_a_word && !is_a_word(news.heard) {
            return;
        }
        let is_owed_live = self.owed.as_ref().is_some_and(|owed| owed.heard == news.heard && !owed.retained);
        self.has_said_a_word |= is_a_word(news.heard);
        self.owed = Some(News { retained: news.retained && !is_owed_live, ..news });
    }

    fn quiet_ms(&self, now_ms: u32) -> u32 {
        self.tried_at_ms.map_or(u32::MAX, |at_ms| now_ms.wrapping_sub(at_ms))
    }

    fn wait_ms(&self, now_ms: u32) -> Option<u32> {
        self.owed.as_ref().map(|_| BETWEEN_NEWS_MS.saturating_sub(self.quiet_ms(now_ms)))
    }

    fn tells(&mut self, ports: &MqttWorkerPorts, now_ms: u32) {
        let quiet_ms = self.quiet_ms(now_ms);
        let Some(news) = self.owed.take_if(|_| quiet_ms >= BETWEEN_NEWS_MS) else { return };
        let told = (news.heard, news.retained);
        if self.told == Some(told) && quiet_ms < SAYS_AGAIN_MS {
            return;
        }
        let event = RoomSensorHeardEvent { sensor: self.sensor.tag(), heard: news.heard, retained: news.retained, said: fixed_text_32(&news.said) };
        self.tried_at_ms = Some(now_ms);
        if publish_event(ports, CORRELATION_NONE, event) {
            self.told = Some(told);
        } else {
            self.owed = Some(news);
        }
    }
}

#[derive(Default)]
pub(crate) struct RoomSensorsHeard {
    table: Option<Arc<RoomsTable>>,
    sensors: Vec<HeldSensor>,
    topics: Vec<String>,
    session: Option<u32>,
    owes_the_loss: bool,
}

impl RoomSensorsHeard {
    fn refresh(&mut self, rooms: &dyn RoomsReadPort) -> Vec<String> {
        let table = rooms.rooms_table();
        if self.table.as_ref().is_some_and(|held| Arc::ptr_eq(held, &table)) {
            return Vec::new();
        }
        let mut held = std::mem::take(&mut self.sensors);
        for sensor in table.rooms.iter().flat_map(|one| one.room.sensors()).filter_map(RoomSensor::mqtt) {
            if !self.sensors.iter().any(|one| one.sensor == *sensor) {
                let at = held.iter().position(|one| one.sensor == *sensor);
                self.sensors.push(at.map_or_else(|| HeldSensor::new(sensor.clone()), |at| held.swap_remove(at)));
            }
        }
        self.topics = self.sensors.iter().map(|one| one.sensor.topic.clone()).collect();
        self.table = Some(table);
        self.sensors.iter_mut().filter_map(HeldSensor::is_followed_from_now).collect()
    }

    pub(super) fn is_settled_in(&mut self, ports: &MqttWorkerPorts, session: Option<u32>) -> bool {
        if self.session != session {
            self.session = session;
            for held in &mut self.sensors {
                self.owes_the_loss |= held.forgets();
            }
        }
        if self.owes_the_loss {
            self.owes_the_loss = !publish_event(ports, CORRELATION_NONE, RoomSensorsLostEvent {});
        }
        !self.owes_the_loss
    }

    pub(super) fn hear(&mut self, ports: &MqttWorkerPorts, message: &MqttIncoming, now_ms: u32) {
        for held in self.sensors.iter_mut().filter(|one| one.sensor.topic == message.topic) {
            let (heard, said) = heard_by(&held.sensor, (&message.payload, message.is_cut));
            held.hears(News { heard, retained: message.retained, said });
        }
        self.tell_what_is_owed(ports, now_ms);
    }

    pub(super) fn tell_what_is_owed(&mut self, ports: &MqttWorkerPorts, now_ms: u32) {
        if !self.owes_the_loss {
            self.sensors.iter_mut().for_each(|held| held.tells(ports, now_ms));
        }
    }

    pub(super) fn wait_ms(&self, now_ms: u32, cap_ms: u32) -> u32 {
        self.sensors.iter().filter_map(|held| held.wait_ms(now_ms)).fold(cap_ms, u32::min)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Owed,
    Sent(u32),
    Answered,
}

#[derive(Debug)]
struct AskedTopic {
    topic: String,
    ask: Ask,
    is_a_rules: bool,
}

#[derive(Debug, Default)]
pub(crate) struct SensorTopics {
    asked: Vec<AskedTopic>,
    dropped: u32,
}

impl SensorTopics {
    pub(crate) fn follows(&self, topic: &str) -> bool {
        self.asked.iter().any(|asked| asked.topic == topic)
    }

    fn owe_where(&mut self, is_owed: impl Fn(&AskedTopic) -> bool) {
        self.asked.iter_mut().filter(|asked| is_owed(asked)).for_each(|asked| asked.ask = Ask::Owed);
    }

    pub(crate) fn settle(&mut self, ack: MqttSubAck, ports: &MqttWorkerPorts) -> bool {
        let Some(asked) = self.asked.iter_mut().find(|asked| asked.ask == Ask::Sent(ack.message_id)) else {
            return false;
        };
        asked.ask = Ask::Answered;
        if !ack.granted {
            log::warn!("mqtt: the broker refused the subscription to {}", asked.topic);
            bump(&ports.counters.subscriptions_refused_total);
        }
        true
    }

    fn follow(&mut self, client: &mut dyn MqttClient, wanted: &[String], (rules, filters): (&RuleFollow, &BridgeFilters)) {
        let is_wanted = |topic: &String| wanted.contains(topic) && !filters.touches(topic);
        self.asked.retain(|asked| {
            is_wanted(&asked.topic) || !(rules.follows(&asked.topic) || filters.touches(&asked.topic) || client.unsubscribe(&asked.topic).is_ok())
        });
        for topic in wanted.iter().filter(|topic| is_wanted(topic)) {
            if !self.follows(topic) {
                self.asked.push(AskedTopic { topic: topic.clone(), ask: Ask::Owed, is_a_rules: false });
            }
        }
        for asked in &mut self.asked {
            let is_a_rules = rules.follows(&asked.topic);
            if std::mem::replace(&mut asked.is_a_rules, is_a_rules) && !is_a_rules {
                asked.ask = Ask::Owed;
            }
        }
    }

    fn ask_the_next(&mut self, client: &mut dyn MqttClient) {
        if self.asked.iter().any(|asked| matches!(asked.ask, Ask::Sent(_))) {
            return;
        }
        if let Some(asked) = self.asked.iter_mut().find(|asked| asked.ask == Ask::Owed) {
            if let Ok(message_id) = client.subscribe(&asked.topic, MqttQos::AtMostOnce) {
                asked.ask = Ask::Sent(message_id);
            }
        }
    }
}

#[inline(never)]
pub(super) fn follow_room_sensors(client: &mut dyn MqttClient, session: &mut Session, sensors: &mut RoomSensorsHeard, ports: &MqttWorkerPorts) {
    if !sensors.is_settled_in(ports, Some(session.generation)) {
        return;
    }
    let fresh = sensors.refresh(ports.rooms.as_ref());
    let topics = &mut session.sensor_topics;
    topics.follow(client, &sensors.topics, (&session.rule_topics, &session.filters));
    topics.owe_where(|asked| fresh.contains(&asked.topic));
    let dropped = client.link().dropped_incoming();
    if std::mem::replace(&mut topics.dropped, dropped) != dropped {
        topics.owe_where(|_| true);
    }
    topics.ask_the_next(client);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told_at(now_ms: u32) -> HeldSensor {
        let sensor = MqttSensor { topic: "home/hall".into(), key: None, somebody: "ON".into(), nobody: Some("OFF".into()) };
        HeldSensor { tried_at_ms: Some(now_ms), ..HeldSensor::new(sensor) }
    }

    fn nobody(retained: bool) -> News {
        News { heard: SensorHeard::Nobody, retained, said: "OFF".into() }
    }

    #[test]
    fn a_word_that_waits_wakes_the_bridge_when_it_falls_due() {
        let mut held = told_at(1_000);
        assert_eq!(held.wait_ms(1_030), None, "nothing waits");
        held.hears(nobody(false));
        assert_eq!(held.wait_ms(1_030), Some(70));
        assert_eq!(held.wait_ms(1_500), Some(0));
    }

    #[test]
    fn a_kept_repeat_does_not_make_the_waiting_word_an_old_one() {
        let mut held = told_at(1_000);
        held.hears(nobody(false));
        held.hears(nobody(true));
        assert!(!held.owed.as_ref().expect("the word waits").retained);
        let mut kept = told_at(1_000);
        kept.hears(nobody(true));
        assert!(kept.owed.expect("the word waits").retained);
    }
}
