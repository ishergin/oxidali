use dali2rust_contracts::msg::{fixed_text_32, RoomSensorHeardEvent, RoomSensorsLostEvent, SensorHeard};
use dali2rust_domain::rooms::presence::{Attendance, ToldLast};
use dali2rust_domain::rooms::sensors::{MqttSensor, RoomSensor};
use dali2rust_domain::rooms::Room;
use dali2rust_test_support::try_wait_until;

use bench::sensing::{hall, sees, sensed, sensor, told_last, DOES, HALL_SENSOR};
use bench::{Bench, BATH, DEADLINE, HALL};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const HAS_SAID_NOTHING: ToldLast = ToldLast { attendance: Attendance::Unknown, said: None };

fn porch() -> MqttSensor {
    MqttSensor { topic: "porch".into(), key: None, somebody: "ON".into(), nobody: Some("OFF".into()) }
}

fn with_the_porch() -> Room {
    sensed("Hall", &[1, 2], &[]).sensed_by(vec![RoomSensor::Mqtt(porch()), sensor(HALL_SENSOR)], Some(DOES))
}

fn says(bench: &Bench, heard: SensorHeard, retained: bool, said: &str) {
    bench.event(RoomSensorHeardEvent { sensor: porch().tag(), heard, retained, said: fixed_text_32(said) });
}

fn is_shown(bench: &Bench, expected: &ToldLast) {
    let first = || bench.store.told_last(HALL).into_iter().next();
    assert!(try_wait_until(|| first().as_ref() == Some(expected), DEADLINE), "{:?}", first());
}

fn told(attendance: Attendance, heard: SensorHeard, said: &str) -> ToldLast {
    ToldLast { attendance, said: Some((heard, said.to_owned())) }
}

#[test]
fn a_kept_message_lights_only_a_room_known_to_be_empty() {
    let bench = Bench::with(&[(HALL, with_the_porch())]);
    says(&bench, SensorHeard::Somebody, true, "ON");
    bench.sent_no_more();
    let bench = Bench::with(&[(HALL, with_the_porch())]);
    says(&bench, SensorHeard::Nobody, true, "OFF");
    says(&bench, SensorHeard::Somebody, true, "ON");
    bench.sent(&["1 on 200", "2 on 200"]);
}

#[test]
fn a_message_that_is_no_word_is_shown_and_leaves_who_is_there() {
    let bench = Bench::with(&[(HALL, with_the_porch())]);
    let words = [(SensorHeard::Nobody, Attendance::Nobody), (SensorHeard::Somebody, Attendance::Somebody)];
    for heard in [SensorHeard::NeitherWord, SensorHeard::NoSuchKey, SensorHeard::TooLong] {
        for (word, attendance) in words {
            says(&bench, word, false, "a word");
            is_shown(&bench, &told(attendance, word, "a word"));
            says(&bench, heard, false, "tamper");
            is_shown(&bench, &told(attendance, heard, "tamper"));
        }
    }
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.sent_no_more();
}

#[test]
fn a_lost_broker_takes_the_words_of_its_topics_and_not_those_of_the_line() {
    let bench = Bench::with(&[(HALL, with_the_porch())]);
    sees(&bench, HALL, HALL_SENSOR, true);
    says(&bench, SensorHeard::Nobody, false, "OFF");
    is_shown(&bench, &told(Attendance::Nobody, SensorHeard::Nobody, "OFF"));
    bench.event(RoomSensorsLostEvent {});
    is_shown(&bench, &HAS_SAID_NOTHING);
    told_last(&bench, HALL, Attendance::Somebody);
}

#[test]
fn a_topic_taken_out_of_the_room_and_put_back_has_said_nothing() {
    let mut bench = Bench::with(&[(HALL, with_the_porch())]);
    says(&bench, SensorHeard::Nobody, false, "OFF");
    is_shown(&bench, &told(Attendance::Nobody, SensorHeard::Nobody, "OFF"));
    bench.save(HALL, &sensed("Hall", &[1, 2], &[HALL_SENSOR]));
    bench.save(HALL, &with_the_porch());
    is_shown(&bench, &HAS_SAID_NOTHING);
}

#[test]
fn a_sensor_known_in_one_room_is_known_in_the_next_one_that_takes_it() {
    let mut bench = hall();
    sees(&bench, HALL, HALL_SENSOR, false);
    bench.save(BATH, &sensed("Bath", &[3], &[HALL_SENSOR]));
    told_last(&bench, BATH, Attendance::Nobody);
}
