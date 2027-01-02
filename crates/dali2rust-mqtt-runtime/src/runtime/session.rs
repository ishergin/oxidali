use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_views::ha::HaTopics;
use dali2rust_views::owed_states::{OwedStates, LONGEST_PAUSE};
use dali2rust_domain::registry::HomeAssistantSettingsView;
use dali2rust_platform::mqtt::{
    MqttClient, MqttError, MqttLastWill, MqttQos, MqttSessionConfig, MqttSubAck,
};

use dali2rust_contracts::msg::HaHome;
use dali2rust_domain::registry::HaInputReading;
use dali2rust_domain::rooms::RoomsTable;
use dali2rust_platform::liveness::elapsed_ms;

use crate::runtime::discovery::{Entity, EntityKey};
use crate::runtime::face::{FaceMemory, FaceSync, Retirement, Role};
use crate::runtime::room_sensors::SensorTopics;
use crate::runtime::rule_topics::{BridgeFilters, RuleFollow};
use crate::runtime::subscriptions::Subscriptions;
use crate::runtime::worker::MqttWorkerPorts;

pub const PAYLOAD_ONLINE: &str = "online";
pub const PAYLOAD_OFFLINE: &str = "offline";

pub const KEEP_ALIVE: Duration = Duration::from_secs(30);

pub fn topics_of(settings: &HomeAssistantSettingsView) -> HaTopics {
    HaTopics::new(
        &settings.discovery_prefix,
        &settings.state_topic_prefix,
        &settings.controller_id,
    )
}

pub fn qos_of(settings: &HomeAssistantSettingsView) -> MqttQos {
    if settings.publish_qos == 0 {
        MqttQos::AtMostOnce
    } else {
        MqttQos::AtLeastOnce
    }
}

pub fn session_config(
    settings: &HomeAssistantSettingsView,
    password: String,
    will_topic: String,
) -> MqttSessionConfig {
    MqttSessionConfig {
        broker_host: settings.broker_host.clone(),
        broker_port: settings.broker_port,
        client_id: settings.controller_id.clone(),
        username: settings.broker_username.clone(),
        password,
        keep_alive: KEEP_ALIVE,
        last_will: Some(MqttLastWill {
            topic: will_topic,
            payload: PAYLOAD_OFFLINE.as_bytes().to_vec(),
            qos: MqttQos::AtLeastOnce,
            retain: true,
        }),
    }
}

pub fn announce_and_subscribe(
    client: &mut dyn MqttClient,
    topics: &HaTopics,
) -> Result<Vec<(String, u32)>, MqttError> {
    client.publish(
        &topics.availability_topic(),
        PAYLOAD_ONLINE.as_bytes(),
        MqttQos::AtLeastOnce,
        true,
    )?;
    topics
        .command_subscriptions()
        .into_iter()
        .map(|filter| {
            let message_id = client.subscribe(&filter, MqttQos::AtLeastOnce)?;
            Ok((filter, message_id))
        })
        .collect()
}

pub fn announce_online(client: &mut dyn MqttClient, topic: &str) -> Result<(), MqttError> {
    client.publish(topic, PAYLOAD_ONLINE.as_bytes(), MqttQos::AtLeastOnce, true)
}

pub fn announce_offline(client: &mut dyn MqttClient, topics: &HaTopics) {
    let _ = client.publish(
        &topics.availability_topic(),
        PAYLOAD_OFFLINE.as_bytes(),
        MqttQos::AtLeastOnce,
        true,
    );
}

#[derive(Default)]
pub(super) struct Session {
    pub(super) generation: u32,
    pub(super) subscriptions: Subscriptions,
    pub(super) filters: BridgeFilters,
    pub(super) rule_topics: RuleFollow,
    pub(super) sensor_topics: SensorTopics,
    pub(super) announced: HashMap<EntityKey, u64>,
    pub(super) retracted: HashSet<EntityKey>,
    pub(super) homes: HashMap<EntityKey, HaHome>,
    pub(super) lamp_availability: HashMap<(u8, u8), bool>,
    pub(super) stated: HashMap<EntityKey, u64>,
    pub(super) owed: OwedStates,
    pub(super) groups_dirty: HashSet<u8>,
    pub(super) replan: bool,
    pub(super) switches: OwedSwitches,
    pub(super) said_retain: Option<bool>,
    pub(super) restate: bool,
    pub(super) heard: HeardReadings,
    pub(super) role: Role,
    pub(super) face: Option<Box<FaceSync>>,
    pub(super) face_memory: Option<FaceMemory>,
    pub(super) retiring: Option<Box<Retirement>>,
    pub(super) proof: Option<Proof>,
}

const HEARD_LIFETIME_MS: u32 = 60_000;

#[derive(Clone, Copy)]
pub(super) struct Heard {
    pub(super) value: u16,
    pub(super) at_mono_ms: u32,
}

#[derive(Default)]
pub(super) struct HeardReadings {
    readings: HashMap<EntityKey, Heard>,
}

impl HeardReadings {
    pub(super) fn note(&mut self, key: EntityKey, heard: Heard) {
        self.readings.insert(key, heard);
    }

    pub(super) fn forget_device(&mut self, adapter_id: u8, short_address: u8) {
        self.readings.retain(|(adapter, entity), _| {
            *adapter != adapter_id || !matches!(entity, Entity::Input(short, _) if *short == short_address)
        });
    }

    pub(super) fn forget_older_than_a_lag(&mut self, now_ms: u32) {
        self.readings.retain(|_, heard| now_ms.wrapping_sub(heard.at_mono_ms) <= HEARD_LIFETIME_MS);
    }

    pub(super) fn newer_than(&self, key: EntityKey, stored: Option<HaInputReading>) -> Option<u16> {
        let heard = self.readings.get(&key)?;
        let newer = stored.is_none_or(|reading| elapsed_ms(heard.at_mono_ms, reading.at_mono_ms) > 0);
        newer.then_some(heard.value)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct OwedAt(Option<Instant>);

impl OwedAt {
    pub(super) fn within(&mut self, pause: Duration) {
        let at = Instant::now() + pause;
        self.0 = Some(self.0.map_or(at, |owed| owed.min(at)));
    }

    pub(super) fn is_due(&mut self) -> bool {
        self.0.take_if(|at| *at <= Instant::now()).is_some()
    }
}

#[derive(Default)]
pub(super) struct OwedSwitches {
    pub(super) house: OwedHouse,
    pub(super) keys: OwedKeys,
}

impl OwedSwitches {
    pub(super) fn owe(&mut self, key: EntityKey) {
        match key.1 {
            Entity::Night | Entity::MasterSwitch(_) => self.house.later(),
            Entity::KeySwitch(..) => self.keys.later(key),
            Entity::Lamp(_) | Entity::Group(_) | Entity::SceneSelect | Entity::Input(..) => {}
        }
    }
}

#[derive(Default)]
pub(super) struct OwedHouse {
    pub(super) entities: OwedAt,
    pub(super) lights: OwedAt,
    table_told: Option<Arc<RoomsTable>>,
}

impl OwedHouse {
    pub(super) fn later(&mut self) {
        self.entities.within(LONGEST_PAUSE);
    }

    pub(super) fn follow(&mut self, table: Arc<RoomsTable>) {
        let is_another = self.table_told.as_ref().is_some_and(|told| !Arc::ptr_eq(told, &table));
        self.table_told = Some(table);
        if is_another {
            self.entities.within(Duration::ZERO);
        }
    }
}

const KEYS_BETWEEN_EVENTS: usize = 8;

#[derive(Default)]
pub(super) struct OwedKeys {
    at: OwedAt,
    keys: Vec<EntityKey>,
}

impl OwedKeys {
    fn later(&mut self, key: EntityKey) {
        if !self.keys.contains(&key) {
            self.keys.push(key);
        }
        self.at.within(LONGEST_PAUSE);
    }

    pub(super) fn due(&mut self) -> Vec<EntityKey> {
        if !self.at.is_due() {
            return Vec::new();
        }
        let most = self.keys.len().min(KEYS_BETWEEN_EVENTS);
        self.keys.drain(..most).collect()
    }

    pub(super) fn go_on(&mut self) {
        if !self.keys.is_empty() && self.at.0.is_none() {
            self.at.within(Duration::ZERO);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Proof {
    pub(super) message_id: u32,
    pub(super) answered: bool,
}

impl Session {
    pub(super) fn begin(&mut self, generation: u32, topics: &HaTopics) {
        let Self {
            generation: gen_slot,
            subscriptions,
            filters,
            rule_topics,
            sensor_topics,
            announced,
            retracted,
            homes,
            lamp_availability,
            stated,
            owed,
            switches,
            groups_dirty,
            replan,
            said_retain,
            restate,
            heard,
            role,
            face,
            face_memory,
            retiring: _,
            proof,
        } = self;
        *gen_slot = generation;
        *subscriptions = Subscriptions::default();
        *filters = BridgeFilters::of(topics);
        *rule_topics = RuleFollow::default();
        *sensor_topics = SensorTopics::default();
        *heard = HeardReadings::default();
        announced.clear();
        retracted.clear();
        homes.clear();
        lamp_availability.clear();
        stated.clear();
        *owed = OwedStates::default();
        groups_dirty.clear();
        *switches = OwedSwitches::default();
        (*replan, *restate, *said_retain) = (false, false, None);
        (*role, *face, *face_memory, *proof) = (Role::Own, None, None, None);
    }

    pub(super) fn answer_proof(&mut self, ack: MqttSubAck) -> bool {
        let Some(proof) = self.proof.as_mut().filter(|proof| proof.message_id == ack.message_id) else {
            return false;
        };
        proof.answered = true;
        true
    }

    pub(super) fn proof_answered(&self, message_id: u32) -> bool {
        self.proof == Some(Proof { message_id, answered: true })
    }

    pub(super) fn is_announced(&self, key: EntityKey) -> bool {
        self.announced.contains_key(&key)
    }

    pub(super) fn forget(&mut self, key: EntityKey) -> bool {
        self.announced.remove(&key).is_some()
    }

    pub(super) fn note_stated(&mut self, key: EntityKey, digest: u64) {
        self.stated.insert(key, digest);
        self.retracted.remove(&key);
    }

    pub(super) fn note_announced(&mut self, key: EntityKey, hash: u64) {
        self.announced.insert(key, hash);
        self.retracted.remove(&key);
    }
}

pub(super) struct SettingsCache {
    revision: u32,
    pub(super) settings: HomeAssistantSettingsView,
    pub(super) password: String,
}

impl Default for SettingsCache {
    fn default() -> Self {
        Self {
            revision: u32::MAX,
            settings: HomeAssistantSettingsView::default(),
            password: String::new(),
        }
    }
}

impl SettingsCache {
    pub(super) fn refresh(&mut self, ports: &MqttWorkerPorts) {
        let revision = ports.settings_watch.home_assistant_settings_applied_load();
        if revision == self.revision {
            return;
        }
        self.settings = ports.settings.home_assistant_settings_view();
        self.password = ports.secret.home_assistant_broker_password();
        self.revision = revision;
    }
}

pub(super) fn session_settings_fingerprint(settings: &HomeAssistantSettingsView, password: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    settings.broker_host.hash(&mut hasher);
    settings.broker_port.hash(&mut hasher);
    settings.broker_username.hash(&mut hasher);
    settings.controller_id.hash(&mut hasher);
    settings.discovery_prefix.hash(&mut hasher);
    settings.state_topic_prefix.hash(&mut hasher);
    password.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{MockMqttClient, MockMqttHandle};
    use dali2rust_views::ha::COMMAND_SUBSCRIPTIONS;
    use dali2rust_platform::liveness::HALF_CLOCK_MS;
    use std::sync::Arc;

    const HEARD_AT_MS: u32 = 1_000;

    #[test]
    fn what_is_owed_soon_is_not_put_off_by_what_is_owed_later() {
        let mut owed = OwedAt::default();
        assert!(!owed.is_due(), "nothing is owed");
        owed.within(Duration::ZERO);
        owed.within(LONGEST_PAUSE);
        assert!(owed.is_due());
        assert!(!owed.is_due(), "it is told once");
        owed.within(LONGEST_PAUSE);
        assert!(!owed.is_due());
        owed.within(Duration::ZERO);
        assert!(owed.is_due());
    }

    #[test]
    fn refused_keys_are_due_after_a_pause_a_few_at_a_time() {
        let key = |number| (0, Entity::KeySwitch(5, number));
        let mut owed = OwedKeys::default();
        (0..10).chain(0..10).for_each(|number| owed.later(key(number)));
        assert!(owed.due().is_empty(), "the client has just refused them");
        owed.at = OwedAt(Some(Instant::now()));
        assert!(owed.due() == (0..8).map(key).collect::<Vec<_>>());
        owed.go_on();
        assert!(owed.due() == [key(8), key(9)], "the rest waits for no pause");
        owed.later(key(8));
        owed.go_on();
        assert!(owed.due().is_empty(), "a refusal starts the pause anew");
    }

    fn heard_at(at_mono_ms: u32) -> HeardReadings {
        let mut heard = HeardReadings::default();
        heard.note((0, Entity::Input(5, 0)), Heard { value: 7, at_mono_ms });
        heard
    }

    fn applied_at(at_ms: u32) -> Option<HaInputReading> {
        Some(HaInputReading { value: 3, at_mono_ms: at_ms })
    }

    #[test]
    fn a_heard_reading_outranks_only_an_older_applied_one() {
        let heard = heard_at(HEARD_AT_MS);
        let key = (0, Entity::Input(5, 0));
        assert_eq!(heard.newer_than(key, applied_at(HEARD_AT_MS - 1)), Some(7));
        assert_eq!(heard.newer_than(key, applied_at(HEARD_AT_MS)), None, "the registry applied it");
        assert_eq!(heard.newer_than(key, applied_at(HEARD_AT_MS + 1)), None, "the registry is later");
        assert_eq!(heard.newer_than(key, None), Some(7), "the registry holds no reading");
        assert_eq!(heard.newer_than((0, Entity::Input(5, 1)), None), None, "another instance");
    }

    #[test]
    fn a_heard_reading_is_forgotten_once_older_than_the_registry_may_lag() {
        let key = (0, Entity::Input(5, 0));
        let mut heard = heard_at(HEARD_AT_MS);
        heard.forget_older_than_a_lag(HEARD_AT_MS + HEARD_LIFETIME_MS);
        assert_eq!(heard.newer_than(key, None), Some(7), "still within the lag");
        heard.forget_older_than_a_lag(HEARD_AT_MS + HEARD_LIFETIME_MS + 1);
        assert_eq!(heard.newer_than(key, None), None, "past the lag");
        let mut heard = heard_at(HEARD_AT_MS);
        heard.forget_older_than_a_lag(HEARD_AT_MS.wrapping_add(HALF_CLOCK_MS).wrapping_add(1));
        assert_eq!(heard.newer_than(key, None), None, "past half the clock");
    }

    fn settings() -> HomeAssistantSettingsView {
        HomeAssistantSettingsView {
            enabled: true,
            broker_host: "broker".to_string(),
            broker_port: 1883,
            controller_id: "ctl1".to_string(),
            discovery_prefix: "homeassistant".to_string(),
            state_topic_prefix: "dali".to_string(),
            publish_qos: 1,
            ..Default::default()
        }
    }

    #[test]
    fn the_will_is_part_of_the_session_and_is_always_retained() {
        let s = settings();
        let topics = topics_of(&s);
        let cfg = session_config(&s, "secret".to_string(), topics.availability_topic());
        let will = cfg.last_will.expect("a session without a will lies on reset");
        assert_eq!(will.topic, "dali/ctl1/availability");
        assert_eq!(will.payload, PAYLOAD_OFFLINE.as_bytes());
        assert!(will.retain);
        assert_eq!(cfg.keep_alive, KEEP_ALIVE);
        assert_eq!(cfg.client_id, "ctl1");
        assert_eq!(cfg.password, "secret");
    }

    #[test]
    fn the_birth_message_is_published_before_any_subscription() {
        let (mock, _rx) = MockMqttClient::new();
        let mut client = MockMqttHandle::new(Arc::clone(&mock));
        let s = settings();
        let topics = topics_of(&s);
        client.connect(&session_config(&s, String::new(), topics.availability_topic())).unwrap();
        announce_and_subscribe(&mut client, &topics).unwrap();

        let birth = mock.published_on("dali/ctl1/availability");
        assert_eq!(birth.len(), 1);
        assert_eq!(birth[0].payload, PAYLOAD_ONLINE.as_bytes());
        assert!(birth[0].retain, "a non-retained birth is invisible to a later client");
        assert_eq!(mock.subscriptions().len(), COMMAND_SUBSCRIPTIONS, "wildcards, not one per entity");
    }

    #[test]
    fn a_deliberate_disable_says_offline_rather_than_relying_on_the_will() {
        let (mock, _rx) = MockMqttClient::new();
        let mut client = MockMqttHandle::new(Arc::clone(&mock));
        let s = settings();
        let topics = topics_of(&s);
        client.connect(&session_config(&s, String::new(), topics.availability_topic())).unwrap();
        announce_offline(&mut client, &topics);
        let last = mock
            .published_on("dali/ctl1/availability")
            .pop()
            .expect("an availability publish");
        assert_eq!(last.payload, PAYLOAD_OFFLINE.as_bytes());
    }

    #[test]
    fn publish_qos_zero_is_honoured_rather_than_silently_upgraded() {
        let mut s = settings();
        s.publish_qos = 0;
        assert_eq!(qos_of(&s), MqttQos::AtMostOnce);
        s.publish_qos = 1;
        assert_eq!(qos_of(&s), MqttQos::AtLeastOnce);
    }
}
