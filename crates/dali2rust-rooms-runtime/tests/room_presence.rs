use dali2rust_contracts::msg::{PowerState, RoomLightCommand, RoomVerb, RuntimeSource};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::rooms::presence::Attendance;
use dali2rust_domain::rooms::sensors::{BySensor, UsualBySensor};
use dali2rust_domain::rooms::{Room, RoomsReadPort};

use bench::sensing::{
    hall, later, lit_and_left, lit_by_the_sensor, moves, sees, sensed, sensor, shows, tells, told_last, BATH_SENSOR, DARK, DOES,
    EMPTY_FOR, HALL_SENSOR, MINUTE, SECOND,
};
use bench::{lamp, room_of, Bench, A_TURN, BATH, BRIGHTER, DIMMER, HALL, ONLY_ON, PAUSE, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

#[test]
fn a_sensor_lights_the_room_at_once_and_puts_it_out_at_once() {
    let bench = lit_and_left(2 * SECOND);
    later(&bench, 2 * SECOND + EMPTY_FOR - 1);
    bench.sent_no_more();
    later(&bench, 2 * SECOND + EMPTY_FOR + SECOND);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_room_that_is_lit_and_a_room_already_lit_by_the_sensor_are_told_nothing() {
    let bench = hall();
    shows(&bench, (&[2], DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent_no_more();
    let bench = lit_by_the_sensor();
    later(&bench, 2 * MINUTE);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
}

#[test]
fn a_press_right_after_the_sensor_leaves_the_light_and_a_later_one_puts_it_out() {
    let bench = lit_by_the_sensor();
    bench.press(TOGGLE);
    bench.sent_no_more();
    let bench = lit_by_the_sensor();
    later(&bench, 5 * SECOND);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
}

#[test]
fn a_room_of_nightlights_that_burn_is_not_taken_for_one_the_sensor_lit() {
    let mut room = sensed("Hall", &[1], &[HALL_SENSOR]);
    room.rows[0].is_nightlight = true;
    let bench = Bench::with(&[(HALL, room)]);
    shows(&bench, (&[1], DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
}

#[test]
fn a_still_occupied_report_lights_nothing() {
    let bench = hall();
    tells(&bench, HALL_SENSOR, (true, true));
    told_last(&bench, HALL, Attendance::Somebody);
    bench.sent_no_more();
}

#[test]
fn a_controller_that_does_not_hold_the_wire_only_listens_and_counts_anew_when_it_takes_it() {
    let bench = hall();
    bench.holds_the_wire(false);
    shows(&bench, (&[1, 2], DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, SECOND + 2 * EMPTY_FOR);
    bench.sent_no_more();
    bench.holds_the_wire(true);
    later(&bench, MINUTE + 2 * EMPTY_FOR);
    bench.sent_no_more();
    later(&bench, 2 * MINUTE + 3 * EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn people_who_sat_in_the_dark_before_the_wire_was_taken_are_left_in_the_dark() {
    let bench = hall();
    bench.holds_the_wire(false);
    shows(&bench, (DARK, DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.holds_the_wire(true);
    bench.looks_at(2 * MINUTE);
    later(&bench, 3 * MINUTE);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
}

#[test]
fn lamps_nobody_has_read_are_put_out_once() {
    let bench = hall();
    shows(&bench, (DARK, &[1, 2]), SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, MINUTE + EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
    later(&bench, 5 * MINUTE + EMPTY_FOR);
    bench.sent_no_more();
}

#[test]
fn lamps_nobody_has_read_are_put_out_by_the_controller_that_takes_the_wire() {
    let bench = hall();
    bench.holds_the_wire(false);
    shows(&bench, (DARK, &[1, 2]), SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, MINUTE + EMPTY_FOR);
    bench.holds_the_wire(true);
    later(&bench, 2 * MINUTE + EMPTY_FOR);
    bench.sent_no_more();
    later(&bench, 3 * MINUTE + 2 * EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn a_lamp_that_did_not_go_out_is_told_again_in_a_minute() {
    let bench = lit_and_left(2 * SECOND);
    let out = 3 * SECOND + EMPTY_FOR;
    later(&bench, out);
    bench.sent(&["2 off", "1 off"]);
    shows(&bench, (&[1], DARK), out + 30 * SECOND);
    bench.sent_no_more();
    later(&bench, out + 62 * SECOND);
    bench.sent(&["1 off"]);
}

fn half_way() -> Bench {
    let bench = lit_and_left(2 * SECOND);
    later(&bench, EMPTY_FOR - MINUTE);
    bench
}

fn burns_on(bench: &Bench) {
    later(bench, EMPTY_FOR + MINUTE);
    bench.sent_no_more();
}

fn goes_out_in_time(bench: &Bench) {
    later(bench, EMPTY_FOR + MINUTE);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn a_light_somebody_changed_is_counted_anew() {
    for source in [RuntimeSource::Api, RuntimeSource::Mqtt, RuntimeSource::Sniffer, RuntimeSource::Rules, RuntimeSource::Cluster] {
        let bench = half_way();
        moves(&bench, 1, PowerState::On, source);
        burns_on(&bench);
    }
}

#[test]
fn a_schedule_and_a_read_count_nothing_anew_and_one_lamp_put_out_neither() {
    for source in [RuntimeSource::Hcl, RuntimeSource::ClusterHcl, RuntimeSource::Poller, RuntimeSource::Readback] {
        let bench = half_way();
        moves(&bench, 1, PowerState::On, source);
        goes_out_in_time(&bench);
    }
    let bench = half_way();
    moves(&bench, 1, PowerState::Off, RuntimeSource::Api);
    goes_out_in_time(&bench);
}

#[test]
fn a_lamp_of_another_room_does_not_count() {
    let bench = half_way();
    moves(&bench, 9, PowerState::On, RuntimeSource::Api);
    goes_out_in_time(&bench);
}

#[test]
fn a_held_key_and_a_key_that_only_lights_count_as_a_hand() {
    let bench = half_way();
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 up", "2 up"]);
    bench.hold(ButtonEvent::LongPressStop);
    burns_on(&bench);
    let bench = half_way();
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200", "2 on 200"]);
    burns_on(&bench);
}

#[test]
fn a_dimmer_held_in_the_dark_does_not_end_the_quiet() {
    let bench = lit_by_the_sensor();
    later(&bench, MINUTE);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    later(&bench, MINUTE + u64::from(PAUSE));
    bench.sent(&["1 off"]);
    shows(&bench, (DARK, DARK), 2 * MINUTE);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.heard(DIMMER, ButtonEvent::LongPressStop, false);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
}

fn quiet_with_a_nightlight() -> Bench {
    let mut room = sensed("Hall", &[1, 2], &[HALL_SENSOR]);
    room.rows[1].is_nightlight = true;
    let bench = Bench::with(&[(HALL, room)]);
    shows(&bench, (&[1, 2], DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, true);
    shows(&bench, (&[2], DARK), MINUTE);
    bench
}

#[test]
fn a_nightlight_moved_in_a_quiet_room_does_not_end_the_quiet() {
    let bench = quiet_with_a_nightlight();
    moves(&bench, 2, PowerState::On, RuntimeSource::Mqtt);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["2 up"]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStop, false);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
    moves(&bench, 1, PowerState::On, RuntimeSource::Mqtt);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["2 on 200", "1 on 200"]);
}

#[test]
fn a_nightlight_the_sensor_lit_and_somebody_changed_is_counted_anew() {
    let mut room = sensed("Hall", &[1, 2], &[HALL_SENSOR]);
    room.rows[1].is_nightlight = true;
    let bench = Bench::with(&[(HALL, room)]);
    shows(&bench, (DARK, DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200", "2 on 200"]);
    shows(&bench, (&[1, 2], DARK), MINUTE);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, 6 * MINUTE);
    moves(&bench, 2, PowerState::On, RuntimeSource::Mqtt);
    later(&bench, MINUTE + EMPTY_FOR);
    bench.sent_no_more();
    later(&bench, 6 * MINUTE + EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn a_rule_that_puts_the_room_out_quiets_it_and_one_that_lights_it_is_a_hand() {
    let bench = lit_by_the_sensor();
    later(&bench, 2 * MINUTE);
    bench.send(RoomLightCommand { room_id: HALL, verb: RoomVerb::Off });
    bench.sent(&["2 off", "1 off"]);
    shows(&bench, (DARK, DARK), 3 * MINUTE);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
    let bench = half_way();
    bench.send(RoomLightCommand { room_id: HALL, verb: RoomVerb::On });
    bench.sent(&["1 on 200", "2 on 200"]);
    burns_on(&bench);
}

#[test]
fn a_sensor_of_two_rooms_lights_both() {
    let rooms = [(HALL, sensed("Hall", &[1], &[HALL_SENSOR])), (BATH, sensed("Bath", &[3], &[BATH_SENSOR, HALL_SENSOR]))];
    let bench = Bench::with(&rooms);
    sees(&bench, BATH, HALL_SENSOR, true);
    bench.sent(&["1 on 200", "3 on 200"]);
    tells(&bench, BATH_SENSOR, (true, false));
    bench.sent_no_more();
}

#[test]
fn a_saved_room_counts_from_the_save_and_another_room_does_not_disturb_it() {
    let mut bench = lit_and_left(2 * SECOND);
    later(&bench, EMPTY_FOR - MINUTE);
    bench.save(BATH, &room_of("Bath", 0, &[lamp(3)]));
    later(&bench, EMPTY_FOR + 3 * SECOND);
    bench.sent(&["2 off", "1 off"]);
    let mut bench = lit_and_left(2 * SECOND);
    later(&bench, EMPTY_FOR - MINUTE);
    let renamed = Room { name: "Corridor".to_owned(), ..bench.store.rooms_table().rooms.room(HALL).expect("the hall").clone() };
    bench.save(HALL, &renamed);
    later(&bench, EMPTY_FOR + MINUTE);
    bench.sent_no_more();
    later(&bench, 2 * EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn a_room_without_sensors_any_more_burns_on() {
    let mut bench = lit_and_left(2 * SECOND);
    bench.save(HALL, &room_of("Hall", PAUSE, &[lamp(1), lamp(2)]));
    assert_eq!(bench.store.told_last(HALL), []);
    later(&bench, 2 * EMPTY_FOR);
    bench.sent_no_more();
}

#[test]
fn a_column_is_lit_by_what_it_waits_for() {
    let comes = |usual: UsualBySensor, is_down: Option<bool>| {
        let mut bench = hall();
        bench.save(HALL, &sensed("Hall", &[1], &[]).sensed_by(vec![sensor(HALL_SENSOR)], Some(BySensor { usual, ..DOES })));
        *bench.sun.is_down.lock().expect("sun lock") = is_down;
        sees(&bench, HALL, HALL_SENSOR, true);
        bench
    };
    comes(UsualBySensor::AfterSunset, Some(true)).sent(&["1 on 200"]);
    comes(UsualBySensor::AfterSunset, None).sent(&["1 on 200"]);
    comes(UsualBySensor::Always, Some(false)).sent(&["1 on 200"]);
    comes(UsualBySensor::AfterSunset, Some(false)).sent_no_more();
    comes(UsualBySensor::LeaveToKey, Some(true)).sent_no_more();
}

#[test]
fn a_key_that_only_lights_lets_the_light_of_the_sensor_go_on() {
    let bench = Bench::with(&[(HALL, sensed("Hall", &(1..=12).collect::<Vec<_>>(), &[HALL_SENSOR]))]);
    sees(&bench, HALL, HALL_SENSOR, true);
    (1..=8).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
    bench.press(ONLY_ON);
    later(&bench, A_TURN);
    (9..=12).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
    bench.sent_no_more();
}
