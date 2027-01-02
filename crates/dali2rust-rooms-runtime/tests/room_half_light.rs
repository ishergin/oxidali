use dali2rust_contracts::msg::{NightAdoptCommand, NightMarks, PowerState, RoomKeyChoiceCommand, RuntimeSource};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_domain::rooms::sensors::BySensor;
use dali2rust_domain::rooms::{Room, RoomsReadPort};
use dali2rust_test_support::try_wait_until;

use bench::sensing::{
    hall, later, lit_by_the_sensor, moves, sees, sensed, sensor, shows, tells, DARK, DOES, EMPTY_FOR, HALL_SENSOR, MINUTE, SECOND,
};
use bench::{lamp, room_of, Bench, BRIGHTER, DEADLINE, HALL, ONLY_OFF, ONLY_ON, PAUSE, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const HALF_S: u8 = 10;
const HALF: u64 = 10 * SECOND;
const HALVED: u64 = 2 * SECOND + EMPTY_FOR + SECOND;
const LEAVES: u8 = 9;
const OTHER_KEY: u8 = 10;

fn with_a_half_light(name: &str, lamps: &[u8]) -> Room {
    sensed(name, lamps, &[HALL_SENSOR]).sensed_by(vec![sensor(HALL_SENSOR)], Some(BySensor { half_light_s: HALF_S, ..DOES }))
}

fn halved() -> Bench {
    let bench = Bench::with(&[(HALL, with_a_half_light("Hall", &[1, 2]))]);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.burn_at(&[(1, 200), (2, 120)]);
    shows(&bench, (&[1, 2], DARK), SECOND);
    later(&bench, 2 * SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, HALVED);
    bench.sent(&["1 on 175", "2 on 95"]);
    bench.burn_at(&[(1, 175), (2, 95)]);
    bench
}

fn put_out() -> Bench {
    let bench = halved();
    later(&bench, HALVED + HALF + SECOND);
    bench.sent(&["2 off", "1 off"]);
    shows(&bench, (DARK, DARK), HALVED + HALF + 7 * SECOND);
    bench
}

#[test]
fn a_room_is_dimmed_first_and_goes_out_so_long_after() {
    let bench = halved();
    later(&bench, HALVED + HALF - 1);
    bench.sent_no_more();
    later(&bench, HALVED + HALF + SECOND);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn the_half_light_counts_from_the_end_of_the_slowest_fade() {
    let bench = Bench::with(&[(HALL, with_a_half_light("Hall", &[1]))]);
    *bench.seen.fade_ms.lock().expect("fade lock") = 8_000;
    shows(&bench, (&[1], DARK), SECOND);
    bench.burn_at(&[(1, 200)]);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, SECOND + EMPTY_FOR);
    bench.sent(&["1 on 175"]);
    later(&bench, SECOND + EMPTY_FOR + HALF + 7 * SECOND);
    bench.sent_no_more();
    later(&bench, SECOND + EMPTY_FOR + HALF + 9 * SECOND);
    bench.sent(&["1 off"]);
}

#[test]
fn whoever_moves_in_the_half_light_has_the_light_as_it_was() {
    let bench = halved();
    later(&bench, HALVED + 3 * SECOND);
    tells(&bench, HALL_SENSOR, (true, true));
    bench.sent(&["1 on 200", "2 on 120"]);
    bench.burn_at(&[(1, 200), (2, 120)]);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, HALVED + EMPTY_FOR);
    bench.sent_no_more();
    later(&bench, HALVED + 5 * SECOND + EMPTY_FOR);
    bench.sent(&["1 on 175", "2 on 95"]);
}

#[test]
fn a_press_in_the_half_light_brings_the_light_back_and_the_next_one_puts_it_out() {
    let bench = halved();
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "2 on 120"]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
}

#[test]
fn a_key_of_one_direction_does_what_it_says_in_the_half_light() {
    let bench = halved();
    bench.press(ONLY_OFF);
    bench.sent(&["2 off"]);
    let bench = halved();
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200", "2 on 200"]);
    let bench = halved();
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up", "2 up"]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStop, false);
    later(&bench, HALVED + HALF + 5 * SECOND);
    bench.sent_no_more();
}

#[test]
fn a_key_that_lights_while_the_room_is_being_dimmed_lights_all_of_it() {
    let lamps: Vec<u8> = (1..=10).collect();
    let told = |lamps: &[u8], level: u8| lamps.iter().map(|id| format!("{id} on {level}")).collect::<Vec<_>>();
    let sent = |bench: &Bench, expected: Vec<String>| bench.sent(&expected.iter().map(String::as_str).collect::<Vec<_>>());
    let bench = Bench::with(&[(HALL, with_a_half_light("Hall", &lamps))]);
    bench.burn_at(&lamps.iter().map(|id| (*id, 200)).collect::<Vec<_>>());
    shows(&bench, (&lamps, DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, 2 * SECOND + EMPTY_FOR);
    let (first, last) = lamps.split_at(8);
    sent(&bench, told(first, 175));
    bench.press(ONLY_ON);
    bench.has_heard_everything();
    bench.at(2 * SECOND + EMPTY_FOR + 200);
    sent(&bench, told(first, 200));
    bench.at(2 * SECOND + EMPTY_FOR + 400);
    sent(&bench, told(last, 200));
}

#[test]
fn a_room_that_cannot_be_dimmed_goes_out_without_a_half_light() {
    let bench = Bench::with(&[(HALL, with_a_half_light("Hall", &[1, 2]))]);
    shows(&bench, (&[1, 2], DARK), SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    bench.burn_at(&[(1, 1)]);
    later(&bench, 2 * SECOND + EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn whoever_moves_before_the_lamps_have_told_of_the_dark_gets_the_light_back() {
    let bench = halved();
    later(&bench, HALVED + HALF + SECOND);
    bench.sent(&["2 off", "1 off"]);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 200", "2 on 120"]);
}

#[test]
fn a_lamp_moved_by_another_hand_keeps_its_level_and_the_rest_come_back() {
    let bench = halved();
    later(&bench, HALVED + 3 * SECOND);
    moves(&bench, 2, PowerState::On, RuntimeSource::Mqtt);
    bench.sent_no_more();
    later(&bench, HALVED + 5 * SECOND);
    bench.sent(&["1 on 200"]);
    later(&bench, HALVED + 2 * HALF);
    bench.sent_no_more();
}

#[test]
fn a_room_changed_in_the_half_light_gets_its_light_back() {
    for changed in [with_a_half_light("Corridor", &[1, 2]), room_of("Hall", PAUSE, &[lamp(1), lamp(2)])] {
        let mut bench = halved();
        bench.save(HALL, &changed);
        bench.sent(&["1 on 200", "2 on 120"]);
        later(&bench, HALVED + 2 * HALF);
        bench.sent_no_more();
    }
}

#[test]
fn a_room_changed_on_the_controller_that_only_listens_is_left_as_it_is() {
    let mut bench = halved();
    bench.holds_the_wire(false);
    bench.save(HALL, &with_a_half_light("Corridor", &[1, 2]));
    bench.sent_no_more();
    bench.holds_the_wire(true);
    later(&bench, HALVED + SECOND);
    bench.sent_no_more();
}

#[test]
fn a_press_in_the_half_light_of_lamps_that_went_dark_lights_the_room() {
    let bench = halved();
    later(&bench, HALVED + 3 * SECOND);
    bench.sees(DARK, DARK);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    later(&bench, HALVED + 5 * SECOND);
    bench.sent(&["2 on 200"]);
}

#[test]
fn whoever_comes_back_has_the_level_of_the_table_where_the_old_one_was_not_known() {
    let bench = lit_by_the_sensor();
    bench.burn_at(&[(2, 120)]);
    later(&bench, 2 * SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, 3 * SECOND + EMPTY_FOR);
    bench.sent(&["2 off", "1 off"]);
    shows(&bench, (DARK, DARK), 10 * SECOND + EMPTY_FOR);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 200", "2 on 120"]);
}

#[test]
fn a_controller_that_lost_the_wire_in_the_half_light_leaves_it() {
    let bench = halved();
    bench.holds_the_wire(false);
    later(&bench, HALVED + 2 * HALF);
    bench.sent_no_more();
    bench.holds_the_wire(true);
    later(&bench, HALVED + 3 * HALF);
    bench.sent_no_more();
    later(&bench, HALVED + 4 * HALF + EMPTY_FOR);
    bench.sent(&["1 on 150", "2 on 70"]);
}

#[test]
fn whoever_comes_back_within_a_minute_has_the_light_that_burnt() {
    let bench = put_out();
    later(&bench, HALVED + HALF + 50 * SECOND);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 200", "2 on 120"]);
    let bench = put_out();
    later(&bench, HALVED + HALF + 2 * MINUTE);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 200", "2 on 200"]);
}

#[test]
fn a_press_right_after_the_light_came_back_leaves_it_as_it_was() {
    let bench = put_out();
    later(&bench, HALVED + HALF + 50 * SECOND);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 200", "2 on 120"]);
    shows(&bench, (&[1, 2], DARK), HALVED + HALF + 51 * SECOND);
    bench.press(TOGGLE);
    bench.sent_no_more();
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
}

fn left_the_house() -> Bench {
    let bench = lit_by_the_sensor();
    bench.leaves_by(LEAVES);
    later(&bench, MINUTE);
    sees(&bench, HALL, HALL_SENSOR, false);
    bench.press(LEAVES);
    is_left(&bench, true);
    bench.sees(DARK, DARK);
    bench
}

fn is_left(bench: &Bench, expected: bool) {
    assert!(try_wait_until(|| bench.store.night().told.is_left == expected, DEADLINE), "{:?}", bench.store.night().told);
}

fn is_lit_for_somebody(bench: &Bench) {
    tells(bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 200", "2 on 200"]);
}

#[test]
fn a_sensor_lights_nothing_in_a_house_everybody_left_until_a_key_is_pressed() {
    let bench = left_the_house();
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
    sees(&bench, HALL, HALL_SENSOR, false);
    bench.press(OTHER_KEY);
    is_left(&bench, false);
    is_lit_for_somebody(&bench);
}

#[test]
fn the_end_of_the_press_that_left_the_house_is_not_a_new_press() {
    let bench = left_the_house();
    bench.heard(LEAVES, ButtonEvent::Release, false);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
    is_left(&bench, true);
    bench.heard(OTHER_KEY, ButtonEvent::Press, true);
    is_left(&bench, false);
}

#[test]
fn a_controller_that_only_listens_hears_the_house_being_left() {
    let bench = lit_by_the_sensor();
    bench.leaves_by(LEAVES);
    bench.holds_the_wire(false);
    bench.heard(LEAVES, ButtonEvent::ShortPress, true);
    is_left(&bench, true);
    bench.heard(LEAVES, ButtonEvent::Release, true);
    bench.sees(DARK, DARK);
    bench.holds_the_wire(true);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
}

#[test]
fn a_leaving_key_that_is_being_chosen_leaves_nothing() {
    let bench = hall();
    bench.leaves_by(LEAVES);
    bench.send(RoomKeyChoiceCommand { seconds: 60 });
    assert!(try_wait_until(|| bench.store.is_choosing_a_key(), DEADLINE), "the page waits for a key");
    bench.press(LEAVES);
    is_lit_for_somebody(&bench);
}

#[test]
fn a_room_being_lit_when_everybody_leaves_is_lit_no_further() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.leaves_by(LEAVES);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.press(LEAVES);
    is_left(&bench, true);
    later(&bench, u64::from(PAUSE));
    bench.sent_no_more();
}

#[test]
fn a_key_held_when_everybody_leaves_moves_nothing_more() {
    let bench = Bench::hall(PAUSE, &[lamp(1)]);
    bench.leaves_by(LEAVES);
    bench.sees(&[1], DARK);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up"]);
    bench.press(LEAVES);
    is_left(&bench, true);
    bench.at(SECOND);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.sent_no_more();
}

#[test]
fn a_house_left_by_the_other_controller_is_left_here_too() {
    let bench = lit_by_the_sensor();
    sees(&bench, HALL, HALL_SENSOR, false);
    shows(&bench, (DARK, DARK), MINUTE);
    let nowhere = NightMarks::default();
    let told = |is_left| NightAdoptCommand { begun: nowhere, usual_till_evening: 0, waits_for_dark: nowhere, is_over: nowhere, is_left };
    bench.send(told(true));
    bench.holds_the_wire(false);
    bench.send(told(true));
    is_left(&bench, true);
    bench.holds_the_wire(true);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
}
