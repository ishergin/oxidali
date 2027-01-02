mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{BusEventPayload, EventEnvelope, RoomSensorHeardEvent, RoomSensorsLostEvent, SensorHeard};
use dali2rust_domain::rooms::sensors::{MqttSensor, RoomSensor};
use dali2rust_mqtt_runtime::is_a_topic_of_the_bridge;
use dali2rust_platform::mqtt::{INCOMING_PACKET_BYTES, INCOMING_QUEUE_DEPTH};
use dali2rust_test_support::{recv_event_matching, remains_false_for, try_recv_event_matching_envelope, wait_until};
use support::{enabled_settings, spawn_bridge, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(8);
const NOTHING_FOLLOWS: Duration = Duration::from_millis(300);
const SAYS_AGAIN: Duration = Duration::from_secs(1);
const BETWEEN_REPEATS: Duration = Duration::from_millis(50);
const HALL: &str = "hall/motion";
const BATH: &str = "bath/motion";

fn on_topic(topic: &str) -> MqttSensor {
    MqttSensor { topic: topic.to_owned(), key: None, somebody: "ON".to_owned(), nobody: Some("OFF".to_owned()) }
}

fn with_key(key: &str) -> MqttSensor {
    MqttSensor { key: Some(key.to_owned()), somebody: "true".to_owned(), nobody: Some("false".to_owned()), ..on_topic(HALL) }
}

fn listens(h: &Harness, sensors: &[MqttSensor]) {
    h.night.room_listens_to(sensors.iter().cloned().map(RoomSensor::Mqtt).collect());
}

fn connected_bridge() -> Harness {
    let h = spawn_bridge(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(1));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT);
    h
}

fn asked(h: &Harness, topic: &str) -> usize {
    h.mock.subscriptions().iter().filter(|asked| *asked == topic).count()
}

fn is_asked(h: &Harness, topic: &str, times: usize) {
    wait_until(|| asked(h, topic) == times, WAIT);
}

fn listening(sensors: &[MqttSensor]) -> Harness {
    let h = connected_bridge();
    listens(&h, sensors);
    for sensor in sensors {
        is_asked(&h, &sensor.topic, 1);
    }
    h
}

fn next(h: &Harness) -> BusEventPayload {
    let is_of_a_sensor =
        |payload: &BusEventPayload| matches!(payload, BusEventPayload::RoomSensorHeardEvent(_) | BusEventPayload::RoomSensorsLostEvent(_));
    recv_event_matching(&h.ev_obs_rx, WAIT, is_of_a_sensor).payload.clone()
}

fn told(h: &Harness) -> RoomSensorHeardEvent {
    match next(h) {
        BusEventPayload::RoomSensorHeardEvent(told) => told,
        other => panic!("not a word of a sensor: {other:?}"),
    }
}

fn is_told(h: &Harness, sensor: &MqttSensor, (heard, retained): (SensorHeard, bool), said: &str) {
    let told = told(h);
    assert_eq!((told.sensor, told.heard, told.retained, told.said.as_str()), (sensor.tag(), heard, retained, said));
}

fn is_told_no_more(h: &Harness) {
    let is_of_a_sensor = |event: &EventEnvelope| matches!(event.payload, BusEventPayload::RoomSensorHeardEvent(_));
    let more = try_recv_event_matching_envelope(&h.ev_obs_rx, NOTHING_FOLLOWS, is_of_a_sensor);
    assert!(more.is_none(), "{more:?}");
}

fn session_ends(h: &Harness) {
    h.mock.stall_next_connects(1);
    h.mock.set_connected(false);
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.connect_calls() >= 2, WAIT);
}

#[test]
fn a_message_of_a_sensor_is_told_and_is_no_command() {
    let hall = on_topic(HALL);
    let h = listening(std::slice::from_ref(&hall));
    h.mock.deliver(HALL, b"ON");
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
    h.mock.deliver(HALL, b"OFF");
    is_told(&h, &hall, (SensorHeard::Nobody, false), "OFF");
    h.mock.deliver(HALL, b"tamper");
    is_told(&h, &hall, (SensorHeard::NeitherWord, false), "tamper");
    assert_eq!(h.counters.commands_received_total.load(Ordering::Relaxed), 0);
    assert_eq!(h.counters.commands_unroutable_total.load(Ordering::Relaxed), 0);
}

#[test]
fn a_kept_message_is_told_as_one_and_the_same_word_live_is_told_right_after_it() {
    let hall = on_topic(HALL);
    let h = connected_bridge();
    h.mock.broker_keeps(HALL, b"ON");
    listens(&h, std::slice::from_ref(&hall));
    is_told(&h, &hall, (SensorHeard::Somebody, true), "ON");
    h.mock.deliver(HALL, b"ON");
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
}

#[test]
fn a_word_that_repeats_within_a_second_is_told_once_and_a_change_at_once() {
    let (hall, started) = (on_topic(HALL), Instant::now());
    let h = listening(std::slice::from_ref(&hall));
    for word in [b"ON".as_slice(), b"ON", b"ON", b"OFF"] {
        h.mock.deliver(HALL, word);
    }
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
    is_told(&h, &hall, (SensorHeard::Nobody, false), "OFF");
    let is_told_again = || {
        h.mock.deliver(HALL, b"OFF");
        let is_a_word = |event: &EventEnvelope| matches!(event.payload, BusEventPayload::RoomSensorHeardEvent(_));
        try_recv_event_matching_envelope(&h.ev_obs_rx, BETWEEN_REPEATS, is_a_word).is_some()
    };
    wait_until(is_told_again, WAIT);
    assert!(started.elapsed() >= SAYS_AGAIN, "told again after {:?}", started.elapsed());
}

#[test]
fn two_sensors_of_one_topic_are_told_each_by_its_key() {
    let (left, right) = (with_key("left"), with_key("right"));
    let h = listening(std::slice::from_ref(&left));
    listens(&h, &[left.clone(), right.clone()]);
    is_asked(&h, HALL, 2);
    h.mock.deliver(HALL, br#"{"left":true,"right":false}"#);
    is_told(&h, &left, (SensorHeard::Somebody, false), "true");
    is_told(&h, &right, (SensorHeard::Nobody, false), "false");
}

#[test]
fn two_devices_of_one_topic_that_speak_in_turn_are_both_heard() {
    let (left, right) = (with_key("left"), with_key("right"));
    let h = listening(std::slice::from_ref(&left));
    listens(&h, &[left.clone(), right.clone()]);
    is_asked(&h, HALL, 2);
    h.mock.deliver(HALL, br#"{"left":true}"#);
    is_told(&h, &left, (SensorHeard::Somebody, false), "true");
    is_told(&h, &right, (SensorHeard::NoSuchKey, false), r#"{"left":true}"#);
    h.mock.deliver(HALL, br#"{"right":true}"#);
    h.mock.deliver(HALL, br#"{"left":false}"#);
    let mut words = [told(&h), told(&h)].map(|word| (word.sensor == left.tag(), word.heard));
    words.sort_by_key(|(is_left, _)| *is_left);
    assert_eq!(words, [(false, SensorHeard::Somebody), (true, SensorHeard::Nobody)]);
    is_told_no_more(&h);
}

#[test]
fn a_word_that_waits_its_turn_outlives_the_messages_without_one() {
    let hall = on_topic(HALL);
    let h = listening(std::slice::from_ref(&hall));
    for word in [b"ON".as_slice(), b"OFF", b"tamper"] {
        h.mock.deliver(HALL, word);
    }
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
    is_told(&h, &hall, (SensorHeard::Nobody, false), "OFF");
    is_told_no_more(&h);
}

#[test]
fn a_word_taken_back_before_its_turn_is_told_and_the_later_word_after_it() {
    let hall = on_topic(HALL);
    let h = listening(std::slice::from_ref(&hall));
    for word in [b"OFF".as_slice(), b"ON", b"OFF"] {
        h.mock.deliver(HALL, word);
    }
    is_told(&h, &hall, (SensorHeard::Nobody, false), "OFF");
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
    is_told(&h, &hall, (SensorHeard::Nobody, false), "OFF");
    is_told_no_more(&h);
}

#[test]
fn a_message_without_the_key_is_told_until_the_first_word_of_the_session() {
    let left = with_key("left");
    let h = listening(std::slice::from_ref(&left));
    h.mock.deliver(HALL, br#"{"battery":97}"#);
    is_told(&h, &left, (SensorHeard::NoSuchKey, false), r#"{"battery":97}"#);
    h.mock.deliver(HALL, br#"{"left":true}"#);
    is_told(&h, &left, (SensorHeard::Somebody, false), "true");
    h.mock.deliver(HALL, br#"{"battery":96}"#);
    is_told_no_more(&h);
    session_ends(&h);
    assert_eq!(next(&h), BusEventPayload::RoomSensorsLostEvent(RoomSensorsLostEvent {}));
    h.mock.set_connected(true);
    is_asked(&h, HALL, 2);
    h.mock.deliver(HALL, br#"{"battery":95}"#);
    is_told(&h, &left, (SensorHeard::NoSuchKey, false), r#"{"battery":95}"#);
}

#[test]
fn a_message_that_did_not_come_whole_is_told_as_too_long() {
    let hall = on_topic(HALL);
    let h = listening(std::slice::from_ref(&hall));
    h.mock.deliver(HALL, &vec![b' '; INCOMING_PACKET_BYTES]);
    is_told(&h, &hall, (SensorHeard::TooLong, false), "");
    h.mock.deliver(HALL, b"ON");
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
}

#[test]
fn the_topics_are_asked_one_after_another_and_do_not_hold_the_bridge() {
    let h = connected_bridge();
    h.mock.hold_subacks();
    listens(&h, &[on_topic(HALL), on_topic(BATH)]);
    is_asked(&h, HALL, 1);
    assert!(remains_false_for(|| asked(&h, BATH) > 0, NOTHING_FOLLOWS));
    assert!(h.counters.is_connected(), "a sensor that waits is no reason to call the bridge off");
    h.mock.release_subacks();
    is_asked(&h, BATH, 1);
}

#[test]
fn a_refused_topic_is_counted_and_holds_neither_the_next_nor_the_bridge() {
    let h = connected_bridge();
    h.mock.refuse_next_subacks(1);
    listens(&h, &[on_topic(HALL), on_topic(BATH)]);
    is_asked(&h, BATH, 1);
    assert_eq!(asked(&h, HALL), 1);
    assert_eq!(h.counters.subscriptions_refused_total.load(Ordering::Relaxed), 1);
    assert!(h.counters.is_connected());
}

#[test]
fn a_topic_no_room_listens_to_any_more_is_given_up() {
    let h = listening(&[on_topic(HALL), on_topic(BATH)]);
    listens(&h, &[on_topic(BATH)]);
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.unsubscriptions() == [HALL], WAIT);
    assert_eq!(asked(&h, BATH), 1, "the other one is not asked again");
}

#[test]
fn a_topic_of_a_rule_and_a_sensor_serves_both_and_outlives_either() {
    let hall = on_topic(HALL);
    let h = connected_bridge();
    h.rule_topics.set(&[HALL]);
    is_asked(&h, HALL, 1);
    listens(&h, std::slice::from_ref(&hall));
    is_asked(&h, HALL, 2);
    h.mock.broker_publish(HALL, b"ON");
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
    wait_until(|| h.counters.rule_messages_total.load(Ordering::Relaxed) == 1, WAIT);
    h.rule_topics.set(&[]);
    is_asked(&h, HALL, 3);
    assert_eq!(h.mock.active_subscriptions().iter().filter(|topic| *topic == HALL).count(), 1);
    h.rule_topics.set(&[HALL]);
    is_asked(&h, HALL, 4);
    listens(&h, &[on_topic(BATH)]);
    is_asked(&h, BATH, 1);
    assert_eq!(h.mock.active_subscriptions().iter().filter(|topic| *topic == HALL).count(), 1, "the rule still listens");
}

#[test]
fn a_lost_broker_is_told_once_and_its_kept_message_again_after_it() {
    let hall = on_topic(HALL);
    let h = connected_bridge();
    h.mock.broker_keeps(HALL, b"OFF");
    listens(&h, std::slice::from_ref(&hall));
    is_told(&h, &hall, (SensorHeard::Nobody, true), "OFF");
    session_ends(&h);
    assert!(matches!(next(&h), BusEventPayload::RoomSensorsLostEvent(_)));
    h.mock.set_connected(true);
    is_told(&h, &hall, (SensorHeard::Nobody, true), "OFF");
}

#[test]
fn a_broker_lost_before_any_word_is_not_told() {
    let hall = on_topic(HALL);
    let h = listening(std::slice::from_ref(&hall));
    session_ends(&h);
    h.mock.set_connected(true);
    is_asked(&h, HALL, 2);
    h.mock.deliver(HALL, b"ON");
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
}

#[test]
fn a_topic_of_the_bridge_itself_is_never_asked() {
    let h = connected_bridge();
    listens(&h, &[on_topic("dali/ctl1/a0/vl/1/state"), on_topic("dali/ctl1/a0/vl/1/set"), on_topic(HALL)]);
    is_asked(&h, HALL, 1);
    assert_eq!((asked(&h, "dali/ctl1/a0/vl/1/state"), asked(&h, "dali/ctl1/a0/vl/1/set")), (0, 0));
}

#[test]
fn the_topics_of_the_cluster_are_of_the_bridge_too_and_those_of_others_are_not() {
    let is_ours = |topic: &str| is_a_topic_of_the_bridge(&enabled_settings(), topic);
    assert!(is_ours("dali/dali-cluster-1a2b3c4d/ch/3/state"));
    assert!(is_ours("dali/ctl1/a0/vl/1/state"));
    for topic in ["other/dali-cluster-1a2b3c4d/ch/3/state", "dali/dali-cluster-hall/ch/3/state", "dali/hall/motion", HALL] {
        assert!(!is_ours(topic), "{topic}");
    }
}

#[test]
fn messages_that_did_not_fit_the_queue_make_the_bridge_ask_again() {
    let hall = on_topic(HALL);
    let h = listening(std::slice::from_ref(&hall));
    h.mock.broker_keeps(HALL, b"OFF");
    let parked = h.settings.park_worker();
    for _ in 0..=INCOMING_QUEUE_DEPTH + 1 {
        h.mock.deliver(HALL, b"ON");
    }
    drop(parked);
    is_told(&h, &hall, (SensorHeard::Somebody, false), "ON");
    is_told(&h, &hall, (SensorHeard::Nobody, true), "OFF");
}
