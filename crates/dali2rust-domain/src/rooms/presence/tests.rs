use super::super::night::NightBegins;
use super::super::sensors::{DaliSensor, MqttSensor};
use super::*;

const NOW: u64 = 1_000_000;
const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
const USUAL_HOLD: u64 = 30 * MINUTE;
const NIGHT_HOLD: u64 = 2 * MINUTE;
const FADE: u32 = 700;

mod half_light;

const fn pir(instance: u8) -> RoomSensor {
    RoomSensor::Dali(DaliSensor { adapter_id: 0, short_address: 5, instance })
}

fn only_motion() -> RoomSensor {
    RoomSensor::Mqtt(MqttSensor { topic: "porch".into(), key: None, somebody: "ON".into(), nobody: None })
}

fn sensing(sensors: &[RoomSensor]) -> RoomSensors {
    RoomSensors { sensors: sensors.to_vec(), does: BySensor::at_first(&NightBegins::default()) }
}

struct Hall(Presence);

fn told(hall: &Hall) -> Vec<Attendance> {
    hall.0.sensors().iter().map(|(_, attendance)| *attendance).collect()
}

impl Hall {
    fn with(sensors: &[RoomSensor]) -> Self {
        let mut hall = Self(Presence::new(&sensing(sensors), NOW));
        hall.glows(Glow::Dark, NOW);
        hall
    }

    fn glows(&mut self, glow: Glow, now_ms: u64) {
        self.0.sees((glow, self.0.column), now_ms);
    }

    fn turns_to(&mut self, column: Column, now_ms: u64) {
        self.0.sees((self.0.glow, column), now_ms);
    }

    fn hears(&mut self, sensor: &RoomSensor, heard: Heard, now_ms: u64) -> bool {
        self.0.hears(sensor, heard, now_ms) && self.0.may_light(now_ms)
    }

    fn lit_by_a_sensor(sensors: &[RoomSensor]) -> Self {
        let mut hall = Self::with(sensors);
        assert!(hall.hears(&sensors[0], Heard::Somebody, NOW), "somebody came into the dark");
        hall.0.lights(FADE, false, NOW);
        hall.glows(Glow::Lit, NOW + 100);
        hall
    }

    fn goes_out_at(&self) -> Option<u64> {
        self.0.goes_out_at_ms()
    }
}

#[test]
fn a_lit_room_goes_out_so_long_after_the_last_sensor_says_nobody() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0), pir(1)]);
    assert_eq!(hall.goes_out_at(), None, "somebody is there");
    hall.hears(&pir(0), Heard::Nobody, NOW + MINUTE);
    assert_eq!(hall.goes_out_at(), None, "the other sensor has not told yet");
    hall.hears(&pir(1), Heard::Somebody, NOW + 2 * MINUTE);
    hall.hears(&pir(1), Heard::Nobody, NOW + 3 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 3 * MINUTE + USUAL_HOLD));
    hall.hears(&pir(0), Heard::Nobody, NOW + 4 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 3 * MINUTE + USUAL_HOLD), "a repeated word starts nothing anew");
    hall.0.loses(|sensor| *sensor == pir(1), NOW + 5 * MINUTE);
    assert_eq!(hall.goes_out_at(), None, "a lost sensor puts nothing out");
}

#[test]
fn the_hold_is_of_the_column_in_force_when_the_room_emptied() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.turns_to(Column::Night, NOW + SECOND);
    hall.hears(&pir(0), Heard::Nobody, NOW + MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + MINUTE + NIGHT_HOLD), "the night came while somebody was there");
    hall.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE);
    hall.turns_to(Column::Usual, NOW + 2 * MINUTE);
    hall.hears(&pir(0), Heard::Nobody, NOW + 3 * MINUTE);
    hall.turns_to(Column::Night, NOW + 3 * MINUTE);
    hall.hears(&pir(0), Heard::Nobody, NOW + 4 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 3 * MINUTE + USUAL_HOLD), "the night came into an empty room");
}

#[test]
fn a_light_made_by_hand_holds_the_usual_time_at_night_until_it_is_dark() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.turns_to(Column::Night, NOW);
    hall.hears(&pir(0), Heard::Nobody, NOW);
    hall.0.is_touched(NOW + MINUTE);
    hall.glows(Glow::Lit, NOW + MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + MINUTE + USUAL_HOLD), "counted from the light, which is later than nobody");
    hall.0.is_touched(NOW + 3 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 3 * MINUTE + USUAL_HOLD), "and from the last touch");
    hall.0.is_put_out(NOW + 4 * MINUTE);
    hall.glows(Glow::Dark, NOW + 4 * MINUTE);
    assert_eq!(hall.goes_out_at(), None);
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW + 10 * MINUTE));
    hall.0.lights(FADE, false, NOW + 10 * MINUTE);
    hall.glows(Glow::Lit, NOW + 10 * MINUTE);
    hall.hears(&pir(0), Heard::Nobody, NOW + 11 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 11 * MINUTE + NIGHT_HOLD), "the next light is the sensor's");
}

#[test]
fn a_light_nobody_told_of_is_made_by_hand() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.turns_to(Column::Night, NOW);
    hall.glows(Glow::Lit, NOW + MINUTE);
    hall.hears(&pir(0), Heard::Nobody, NOW + 2 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 2 * MINUTE + USUAL_HOLD));
}

#[test]
fn a_room_put_out_by_hand_stays_dark_until_it_has_been_empty() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.0.is_put_out(NOW + 2 * MINUTE);
    hall.glows(Glow::Dark, NOW + 2 * MINUTE + SECOND);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + 60 * MINUTE), "somebody has been there all along");
    hall.hears(&pir(0), Heard::Nobody, NOW + 61 * MINUTE);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + 66 * MINUTE - 1), "not five minutes empty");
    hall.hears(&pir(0), Heard::Nobody, NOW + 67 * MINUTE);
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW + 72 * MINUTE));
}

#[test]
fn the_quiet_of_an_empty_room_is_counted_from_the_hand_and_is_no_longer_than_the_hold() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.hears(&pir(0), Heard::Nobody, NOW + MINUTE);
    hall.0.is_put_out(NOW + 20 * MINUTE);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + 24 * MINUTE), "it had said nobody long before the hand");
    let mut at_night = Hall::lit_by_a_sensor(&[pir(0)]);
    at_night.turns_to(Column::Night, NOW + SECOND);
    at_night.0.is_put_out(NOW + MINUTE);
    at_night.hears(&pir(0), Heard::Nobody, NOW + 2 * MINUTE);
    assert!(at_night.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE + NIGHT_HOLD));
}

#[test]
fn a_lost_sensor_does_not_keep_the_quiet_but_one_must_say_nobody() {
    let quiet = |lost: &[RoomSensor]| {
        let mut hall = Hall::lit_by_a_sensor(&[pir(0), pir(1)]);
        hall.hears(&pir(1), Heard::Nobody, NOW + MINUTE);
        hall.0.is_put_out(NOW + 2 * MINUTE);
        hall.0.loses(|sensor| lost.contains(sensor), NOW + 3 * MINUTE);
        !hall.hears(&pir(0), Heard::Somebody, NOW + 8 * MINUTE)
    };
    assert!(!quiet(&[pir(0)]));
    assert!(quiet(&[pir(0), pir(1)]), "nobody told that the room is empty");
}

#[test]
fn light_by_hand_ends_the_quiet() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.0.is_put_out(NOW + 2 * MINUTE);
    hall.0.is_touched(NOW + 3 * MINUTE);
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW + 4 * MINUTE));
}

#[test]
fn a_room_that_went_dark_by_itself_is_quiet_and_one_the_sensor_put_out_is_not() {
    let dark = |by_the_sensor: bool| {
        let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
        hall.hears(&pir(0), Heard::Nobody, NOW + MINUTE);
        if by_the_sensor {
            hall.0.goes_out(Levels::default(), NOW + USUAL_HOLD + MINUTE);
        }
        hall.glows(Glow::Dark, NOW + USUAL_HOLD + MINUTE + SECOND);
        hall.hears(&pir(0), Heard::Somebody, NOW + USUAL_HOLD + 2 * MINUTE)
    };
    assert!(dark(true));
    assert!(!dark(false));
}

#[test]
fn a_word_of_the_sensor_explains_one_change_and_not_for_long() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.glows(Glow::Dark, NOW + SECOND);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE), "somebody put out what the sensor had lit");
    let mut late = Hall::lit_by_a_sensor(&[pir(0)]);
    late.0.goes_out(Levels::default(), NOW + MINUTE);
    late.glows(Glow::Dark, NOW + MINUTE + OURS_FOR_MS);
    assert!(!late.hears(&pir(0), Heard::Somebody, NOW + 3 * MINUTE));
}

#[test]
fn the_whole_house_put_out_quiets_only_the_rooms_with_people() {
    let quiet = |last: Heard| {
        let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
        hall.hears(&pir(0), last, NOW + MINUTE);
        hall.0.is_put_out_with_the_house(NOW + 2 * MINUTE);
        hall.glows(Glow::Dark, NOW + 2 * MINUTE + SECOND);
        !hall.hears(&pir(0), Heard::Somebody, NOW + 3 * MINUTE)
    };
    assert!(quiet(Heard::StillSomebody));
    assert!(!quiet(Heard::Nobody));
}

#[test]
fn an_empty_room_put_out_with_the_house_is_lit_at_once_for_who_comes_in() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.hears(&pir(0), Heard::Nobody, NOW + 20 * SECOND);
    hall.0.is_put_out_with_the_house(NOW + 30 * SECOND);
    hall.glows(Glow::Dark, NOW + 31 * SECOND);
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW + 45 * SECOND), "the light of a minute ago is gone");
}

#[test]
fn a_motion_a_minute_old_is_somebody_there_when_the_sensor_never_says_nobody() {
    let is_lit_by_the_next = |after_ms: u64, ends: fn(&mut Hall, u64)| {
        let mut hall = Hall::lit_by_a_sensor(&[only_motion()]);
        hall.hears(&only_motion(), Heard::Somebody, NOW + MINUTE);
        ends(&mut hall, NOW + MINUTE + after_ms);
        hall.glows(Glow::Dark, NOW + MINUTE + after_ms);
        hall.hears(&only_motion(), Heard::Somebody, NOW + 3 * MINUTE)
    };
    let good_night: fn(&mut Hall, u64) = |hall, now_ms| hall.0.is_put_out_with_the_house(now_ms);
    assert!(!is_lit_by_the_next(MINUTE - 1, good_night), "whoever pressed the key turns over in bed");
    assert!(is_lit_by_the_next(MINUTE, good_night), "nobody has moved there for a minute");
    let the_night_comes: fn(&mut Hall, u64) = |hall, now_ms| {
        hall.0.goes_out(Levels::default(), now_ms);
        hall.glows(Glow::Dark, now_ms);
        hall.turns_to(Column::Night, now_ms);
    };
    assert!(!is_lit_by_the_next(MINUTE - 1, the_night_comes));
    assert!(is_lit_by_the_next(MINUTE, the_night_comes));
}

#[test]
fn a_kept_motion_is_nobody_there_now() {
    let mut hall = Hall::with(&[only_motion()]);
    hall.0.was_told_before(&only_motion(), Heard::Somebody, NOW);
    assert_eq!(told(&hall), [Attendance::Somebody], "it is what the sensor said last");
    assert!(hall.hears(&only_motion(), Heard::Somebody, NOW + SECOND));
}

#[test]
fn a_light_put_out_from_elsewhere_beside_an_unread_lamp_is_put_out_by_hand() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.glows(Glow::Lit, NOW + SECOND);
    hall.hears(&pir(0), Heard::Somebody, NOW + SECOND);
    hall.glows(Glow::Unknown, NOW + MINUTE);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE));
    let mut ours = Hall::lit_by_a_sensor(&[pir(0)]);
    ours.0.goes_out(Levels::default(), NOW + MINUTE);
    ours.glows(Glow::Unknown, NOW + MINUTE + SECOND);
    assert!(ours.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE), "the sensor put it out");
}

#[test]
fn a_light_that_never_came_explains_the_dark_no_longer_than_half_a_minute() {
    let is_quiet = |after_ms: u64| {
        let mut hall = Hall(Presence::new(&sensing(&[pir(0)]), NOW));
        hall.hears(&pir(0), Heard::Somebody, NOW);
        hall.0.lights(FADE, false, NOW);
        hall.glows(Glow::Dark, NOW + after_ms);
        !hall.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE)
    };
    assert!(!is_quiet(OURS_FOR_MS - 1), "the lamps are on their way");
    assert!(is_quiet(OURS_FOR_MS));
}

#[test]
fn a_room_is_lit_once_a_minute_at_most_and_a_repeat_lights_nothing() {
    let mut hall = Hall::with(&[pir(0)]);
    assert!(!hall.hears(&pir(0), Heard::StillSomebody, NOW));
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW));
    hall.0.lights(FADE, false, NOW);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + MINUTE - 1), "the light may still be on its way");
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW + MINUTE));
    assert!(!hall.hears(&pir(1), Heard::Somebody, NOW + MINUTE), "no sensor of this room");
    hall.0.goes_out(Levels::default(), NOW + MINUTE + SECOND);
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW + MINUTE + 2 * SECOND), "they came back at once");
}

#[test]
fn what_was_told_before_lights_nothing_and_quiets_a_dark_room() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.0.was_told_before(&pir(0), Heard::Somebody, NOW);
    assert_eq!(told(&hall), [Attendance::Somebody]);
    assert!(!hall.hears(&pir(0), Heard::Somebody, NOW + MINUTE), "they were there in the dark");
    let mut empty = Hall::with(&[pir(0)]);
    empty.0.was_told_before(&pir(0), Heard::Nobody, NOW);
    assert!(empty.hears(&pir(0), Heard::Somebody, NOW + 1));
    let mut lit = Hall::lit_by_a_sensor(&[pir(0)]);
    lit.0.loses(|_| true, NOW + MINUTE);
    lit.0.was_told_before(&pir(0), Heard::Somebody, NOW + 2 * MINUTE);
    lit.0.goes_out(Levels::default(), NOW + 3 * MINUTE);
    lit.glows(Glow::Dark, NOW + 3 * MINUTE);
    assert!(lit.hears(&pir(0), Heard::Somebody, NOW + 4 * MINUTE), "a lit room is not quiet");
}

#[test]
fn told_again_of_the_people_known_a_room_is_not_quiet() {
    let mut hall = Hall::with(&[pir(0)]);
    assert!(hall.hears(&pir(0), Heard::Somebody, NOW));
    hall.0.was_told_before(&pir(0), Heard::Somebody, NOW + SECOND);
    assert!(hall.0.may_light(NOW + SECOND));
}

#[test]
fn a_room_of_unknown_light_goes_out_once_by_the_usual_hold() {
    let mut hall = Hall(Presence::new(&sensing(&[pir(0)]), NOW));
    hall.turns_to(Column::Night, NOW);
    hall.0.was_told_before(&pir(0), Heard::Nobody, NOW + SECOND);
    assert_eq!(hall.goes_out_at(), Some(NOW + SECOND + USUAL_HOLD));
    hall.0.goes_out(Levels::default(), NOW + SECOND + USUAL_HOLD);
    assert_eq!(hall.goes_out_at(), None, "it was told once and nothing is seen");
    hall.glows(Glow::Lit, NOW + 2 * SECOND + USUAL_HOLD);
    assert_eq!(hall.goes_out_at(), Some(NOW + SECOND + USUAL_HOLD + MINUTE), "it burns still: once more in a minute");
}

#[test]
fn a_controller_that_takes_over_counts_from_then() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.turns_to(Column::Night, NOW);
    hall.hears(&pir(0), Heard::Nobody, NOW + MINUTE);
    hall.0.is_put_out(NOW + 2 * MINUTE);
    hall.0.takes_over(NOW + 50 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 50 * MINUTE + USUAL_HOLD));
    assert!(hall.0.may_light(NOW + 50 * MINUTE), "who put it out before is not known");
    let mut dark = Hall::with(&[pir(0)]);
    dark.hears(&pir(0), Heard::Somebody, NOW);
    dark.0.takes_over(NOW + MINUTE);
    assert!(!dark.hears(&pir(0), Heard::Somebody, NOW + 2 * MINUTE), "they sit in the dark");
}

#[test]
fn a_dark_room_learnt_with_people_in_it_is_quiet() {
    let quiet = |heard: Heard, is_lit_since: bool| {
        let mut hall = Hall(Presence::new(&sensing(&[pir(0)]), NOW));
        hall.hears(&pir(0), heard, NOW);
        if is_lit_since {
            hall.0.lights(FADE, false, NOW);
        }
        hall.glows(Glow::Dark, NOW + SECOND);
        !hall.0.may_light(NOW + MINUTE)
    };
    assert!(quiet(Heard::Somebody, false));
    assert!(!quiet(Heard::Nobody, false));
    assert!(!quiet(Heard::Somebody, true), "the light is on its way");
}

#[test]
fn a_column_that_changes_over_people_in_the_dark_lights_nothing() {
    let quiet = |glow: Glow, heard: Heard| {
        let mut hall = Hall::with(&[pir(0)]);
        hall.hears(&pir(0), heard, NOW);
        hall.0.is_touched(NOW);
        hall.glows(glow, NOW);
        hall.turns_to(Column::Night, NOW + SECOND);
        !hall.0.may_light(NOW + SECOND)
    };
    assert!(quiet(Glow::Dark, Heard::Somebody));
    assert!(!quiet(Glow::Lit, Heard::Somebody));
    assert!(!quiet(Glow::Dark, Heard::Nobody));
}

#[test]
fn the_nightlights_are_minded_while_the_light_is_the_sensors() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.0.lights(FADE, true, NOW);
    hall.glows(Glow::Lit, NOW + 100);
    assert!(hall.0.minds_nightlights());
    let mut by_hand = Hall(hall.0.clone());
    by_hand.0.is_put_out(NOW + SECOND);
    assert!(!by_hand.0.minds_nightlights());
    hall.0.goes_out(Levels::default(), NOW + MINUTE);
    assert!(hall.0.minds_nightlights(), "they are to go out too");
    hall.glows(Glow::Dark, NOW + MINUTE);
    assert!(!hall.0.minds_nightlights());
}

#[test]
fn the_light_of_a_sensor_is_guarded_for_three_seconds_after_its_fade() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    let ends = NOW + u64::from(FADE) + 3 * SECOND;
    assert!(hall.0.guards_the_light(ends - 1));
    assert!(!hall.0.guards_the_light(ends));
    hall.0.is_touched(NOW + SECOND);
    assert!(!hall.0.guards_the_light(NOW + SECOND), "the second press puts it out");
    assert!(!Hall::with(&[pir(0)]).0.guards_the_light(NOW));
}

#[test]
fn a_sensor_that_never_says_nobody_holds_the_light_by_its_last_word() {
    let mut hall = Hall::lit_by_a_sensor(&[only_motion()]);
    assert_eq!(hall.goes_out_at(), Some(NOW + USUAL_HOLD));
    hall.hears(&only_motion(), Heard::Somebody, NOW + 10 * MINUTE);
    assert_eq!(hall.goes_out_at(), Some(NOW + 10 * MINUTE + USUAL_HOLD));
    hall.0.is_put_out(NOW + 11 * MINUTE);
    assert!(!hall.hears(&only_motion(), Heard::Somebody, NOW + 12 * MINUTE));
    assert!(!hall.hears(&only_motion(), Heard::Somebody, NOW + 17 * MINUTE - 1), "five minutes without a word");
    assert!(hall.hears(&only_motion(), Heard::Somebody, NOW + 22 * MINUTE));
}

#[test]
fn a_saved_room_keeps_what_its_sensors_told_and_counts_from_the_save() {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.hears(&pir(0), Heard::Nobody, NOW + MINUTE);
    let mut same = hall.0.clone();
    same.is_put_out(NOW + 2 * MINUTE);
    let same = same.following(&sensing(&[pir(0)]), NOW + 10 * MINUTE);
    assert!(!same.may_light(NOW + 10 * MINUTE), "the hand still holds");
    let mut hall = Hall(hall.0.following(&sensing(&[pir(0)]), NOW + 10 * MINUTE));
    assert_eq!(hall.goes_out_at(), Some(NOW + 10 * MINUTE + USUAL_HOLD));
    hall.0.is_put_out(NOW + 11 * MINUTE);
    let hall = Hall(hall.0.following(&sensing(&[pir(1), pir(0)]), NOW + 12 * MINUTE));
    assert_eq!(told(&hall), [Attendance::Unknown, Attendance::Nobody]);
    assert!(hall.0.may_light(NOW + 12 * MINUTE), "other sensors begin anew");
}
