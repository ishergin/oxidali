use dali2rust_contracts::msg::{NightScope, NightTurnCommand, PowerState, RoomVerb, RuntimeSource};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::rooms::masters::{Master, MasterOff, MasterOn, MasterRow};
use dali2rust_domain::rooms::night::{NightReadPort, RoomSet};
use dali2rust_domain::rooms::sensors::BySensor;
use dali2rust_domain::rooms::{Room, RoomRow};
use dali2rust_test_support::try_wait_until;

use bench::by_hcl::{led_by_hcl, says, EVENING};
use bench::masters::{
    as_it_was, floor, goes_dark_by, house_with, light, lights_in_turn, lit_house, room, shows_the_way, with_a_night, AT_REST,
    FLOOR, KITCHEN, NIGHT_LIGHT_S, ONLY_LIGHTS, ONLY_PUTS_OUT, TURNS,
};
use bench::sensing::{later, moves, sees, sensed, sensor, shows, DARK, DOES, EMPTY_FOR, HALL_SENSOR, SECOND};
use bench::{lamp, room_of, row, Bench, BATH, BRIGHTER, DEADLINE, HALL, ONLY_OFF};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const NIGHTLIGHT: u8 = 5;
const IN_THE_GARDEN: u8 = 40;
const NIGHT_LIGHT: u64 = NIGHT_LIGHT_S as u64 * SECOND;

fn two_as_they_were() -> Vec<MasterRow> {
    vec![as_it_was(room(HALL)), as_it_was(room(BATH))]
}

fn turn_the_night(bench: &mut Bench, begins: bool, rooms: &[u8]) {
    let of_the_rooms = NightScope::Rooms(rooms.iter().copied().collect::<RoomSet>().mask());
    bench.send(NightTurnCommand { begins, scope: if rooms.is_empty() { NightScope::House } else { of_the_rooms } });
    bench.done();
}

fn is_night_in(bench: &Bench, rooms: &[u8]) {
    let at_night = || bench.store.night().rooms.iter().collect::<Vec<_>>();
    assert!(try_wait_until(|| at_night() == rooms, DEADLINE), "{rooms:?}: {:?}", at_night());
    bench.has_heard_everything();
}

#[test]
fn a_press_on_the_way_brings_a_room_at_its_night_light_back_as_it_burnt() {
    let bench = lit_house(vec![shows_the_way(room(HALL)), room(BATH)]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.burn_at(&[(1, 20), (2, 77)]);
    moves(&bench, 1, PowerState::On, RuntimeSource::Poller);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (&[1], DARK), 3 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    later(&bench, 4 * SECOND);
    bench.sent(&["1 on 120"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_press_on_the_way_puts_out_what_was_lit_only_to_show_it() {
    let bench = lit_house(vec![shows_the_way(room(HALL)), room(BATH)]);
    shows(&bench, (&[2], DARK), 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 3 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (&[1], DARK), 4 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    later(&bench, 5 * SECOND);
    bench.sent(&["1 off"]);
}

#[test]
fn a_room_comes_back_as_it_burnt_before_its_night_light() {
    let bench = lit_house(vec![as_it_was(shows_the_way(room(HALL)))]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.burn_at(&[(1, 20)]);
    moves(&bench, 1, PowerState::On, RuntimeSource::Poller);
    shows(&bench, (&[1], DARK), 10 * SECOND);
    later(&bench, SECOND + NIGHT_LIGHT);
    bench.sent(&["1 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    lights_in_turn(&bench, &["1 on 120"]);
}

fn with_a_nightlight(lit: &[u8]) -> Bench {
    let mut bench = lit_house(vec![as_it_was(shows_the_way(room(HALL)))]);
    let own = with_a_night("Hall", 1).rows;
    let small = RoomRow { usual: None, night: Some(5), is_nightlight: true, ..row(lamp(NIGHTLIGHT)) };
    bench.save(HALL, &Room { rows: own.into_iter().chain([small]).collect(), ..room_of("Hall", 0, &[]) });
    shows(&bench, (lit, DARK), 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "5 on 5"]);
    shows(&bench, (&[1, NIGHTLIGHT], DARK), 10 * SECOND);
    bench
}

#[test]
fn a_nightlight_lit_to_show_the_way_goes_out_with_it_and_one_that_burnt_stays() {
    let bench = with_a_nightlight(&[1]);
    later(&bench, 2 * SECOND + NIGHT_LIGHT);
    bench.sent(&["5 off", "1 off"]);
    let bench = with_a_nightlight(&[1, NIGHTLIGHT]);
    later(&bench, 2 * SECOND + NIGHT_LIGHT);
    bench.sent(&["1 off"]);
    bench.sent_no_more();
    let bench = with_a_nightlight(&[1]);
    bench.press(TURNS);
    bench.sent(&["5 off", "1 on 120"]);
}

#[test]
fn a_room_put_out_from_its_half_light_comes_back_as_it_burnt_before_it() {
    let hall = sensed("Hall", &[1, 2], &[HALL_SENSOR]).sensed_by(vec![sensor(HALL_SENSOR)], Some(BySensor { half_light_s: 60, ..DOES }));
    let mut bench = Bench::with(&[(HALL, hall)]);
    bench.save_master(FLOOR, &floor(vec![as_it_was(room(HALL))]));
    bench.bind(TURNS, FLOOR, RoomVerb::Toggle);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.burn_at(&[(1, 200), (2, 120)]);
    shows(&bench, (&[1, 2], DARK), SECOND);
    later(&bench, 2 * SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, 3 * SECOND + EMPTY_FOR);
    bench.sent(&["1 on 175", "2 on 95"]);
    bench.burn_at(&[(1, 175), (2, 95)]);
    shows(&bench, (&[1, 2], DARK), 10 * SECOND + EMPTY_FOR);
    bench.press(TURNS);
    bench.sent(&["2 off", "1 off"]);
    shows(&bench, (DARK, DARK), AT_REST + EMPTY_FOR);
    bench.press(TURNS);
    bench.sent(&["1 on 200", "2 on 120"]);
}

#[test]
fn a_light_a_schedule_led_comes_back_from_the_half_light_as_it_burnt() {
    let sensed_by = BySensor { half_light_s: 60, ..DOES };
    let hall = led_by_hcl("Hall", &[lamp(1)]).sensed_by(vec![sensor(HALL_SENSOR)], Some(sensed_by));
    let mut bench = Bench::with(&[(HALL, hall)]).at_midday();
    bench.schedules_said(&[&[says(EVENING, &[1], Some(150))]]);
    bench.save_master(FLOOR, &floor(vec![as_it_was(room(HALL))]));
    bench.bind(TURNS, FLOOR, RoomVerb::Toggle);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 150"]);
    bench.burns(&[1], 150, RuntimeSource::Rooms);
    shows(&bench, (&[1], DARK), SECOND);
    later(&bench, 2 * SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, 3 * SECOND + EMPTY_FOR);
    bench.sent(&["1 on 125"]);
    bench.burns(&[1], 125, RuntimeSource::Rooms);
    shows(&bench, (&[1], DARK), 10 * SECOND + EMPTY_FOR);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    bench.schedules_said(&[&[says(EVENING, &[1], Some(170))]]);
    shows(&bench, (DARK, DARK), AT_REST + EMPTY_FOR);
    bench.press(TURNS);
    bench.sent(&["1 on 150"]);
}

#[test]
fn a_row_that_was_dark_stays_dark_and_takes_its_pause_along() {
    let rows = || vec![MasterRow { pause_ms: Some(4_000), ..as_it_was(room(HALL)) }, as_it_was(room(BATH)), as_it_was(room(KITCHEN))];
    for key in [TURNS, ONLY_PUTS_OUT] {
        let bench = lit_house(rows());
        shows(&bench, (&[1, 3], DARK), 2 * SECOND);
        goes_dark_by(&bench, key);
        bench.press(TURNS);
        bench.sent(&["3 on 200"]);
        later(&bench, AT_REST + 4 * SECOND);
        bench.sent(&["1 on 120"]);
        later(&bench, 2 * AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_dark_row_its_master_leaves_alone_is_not_remembered_as_put_out() {
    let left = MasterRow { off: MasterOff::LeaveAlone, ..as_it_was(room(HALL)) };
    let bench = lit_house(vec![left, as_it_was(room(BATH))]);
    shows(&bench, (&[2], DARK), 2 * SECOND);
    goes_dark_by(&bench, TURNS);
    lights_in_turn(&bench, &["2 on 77", "1 on 200"]);
}

#[test]
fn a_dark_house_put_out_again_keeps_what_was_remembered() {
    let bench = lit_house(two_as_they_were());
    goes_dark_by(&bench, TURNS);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 off", "2 off"]);
    lights_in_turn(&bench, &["2 on 77", "1 on 120"]);
}

#[test]
fn lights_nobody_knows_of_leave_nothing_to_remember() {
    let bench = lit_house(two_as_they_were());
    shows(&bench, (DARK, &[2]), 2 * SECOND);
    goes_dark_by(&bench, ONLY_PUTS_OUT);
    lights_in_turn(&bench, &["2 on 200", "1 on 200"]);
}

#[test]
fn a_master_whose_memory_lights_nothing_goes_by_the_table() {
    let left_dark = MasterRow { on: MasterOn::LeaveAlone, ..room(KITCHEN) };
    let bench = lit_house(vec![left_dark, as_it_was(room(HALL))]);
    shows(&bench, (&[3], DARK), 2 * SECOND);
    goes_dark_by(&bench, ONLY_PUTS_OUT);
    lights_in_turn(&bench, &["1 on 200"]);
    let mut bench = lit_house(two_as_they_were());
    let mut for_the_night = with_a_night("Hall", 1);
    for_the_night.rows[0].usual = None;
    bench.save(HALL, &for_the_night);
    shows(&bench, (&[1], DARK), 2 * SECOND);
    goes_dark_by(&bench, ONLY_PUTS_OUT);
    lights_in_turn(&bench, &["2 on 200"]);
}

#[test]
fn a_light_read_as_lit_is_remembered_no_more_unless_it_is_only_going_out() {
    let bench = lit_house(two_as_they_were());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    moves(&bench, 1, PowerState::On, RuntimeSource::Poller);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    lights_in_turn(&bench, &["2 on 77", "1 on 120"]);
    let bench = lit_house(two_as_they_were());
    goes_dark_by(&bench, TURNS);
    moves(&bench, 1, PowerState::On, RuntimeSource::Poller);
    moves(&bench, 1, PowerState::Off, RuntimeSource::Poller);
    lights_in_turn(&bench, &["2 on 77", "1 on 200"]);
}

#[test]
fn a_light_dimmed_up_from_the_dark_is_remembered_no_more() {
    let bench = lit_house(two_as_they_were());
    goes_dark_by(&bench, TURNS);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    assert!(bench.next().is_some_and(|told| told.starts_with("1 ")));
    bench.heard(BRIGHTER, ButtonEvent::LongPressStop, false);
    bench.press(ONLY_OFF);
    while bench.next_soon().is_some() {}
    shows(&bench, (DARK, DARK), 2 * AT_REST);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    later(&bench, 2 * AT_REST + SECOND);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_hand_that_puts_a_dark_light_out_again_changes_nothing() {
    let bench = lit_house(two_as_they_were());
    goes_dark_by(&bench, TURNS);
    moves(&bench, 1, PowerState::Off, RuntimeSource::Sniffer);
    lights_in_turn(&bench, &["2 on 77", "1 on 120"]);
}

#[test]
fn a_night_that_came_or_went_forgets_what_its_rooms_were_like() {
    for (rooms, expected) in [(&[][..], ["2 on 200", "1 on 200"]), (&[HALL][..], ["2 on 77", "1 on 200"])] {
        let mut bench = lit_house(two_as_they_were());
        goes_dark_by(&bench, TURNS);
        turn_the_night(&mut bench, true, rooms);
        is_night_in(&bench, if rooms.is_empty() { &[HALL, BATH, KITCHEN] } else { rooms });
        turn_the_night(&mut bench, false, rooms);
        is_night_in(&bench, &[]);
        lights_in_turn(&bench, &expected);
    }
}

#[test]
fn at_night_a_room_comes_back_by_the_night_column_and_a_light_outside_the_rooms_as_it_was() {
    let garden = Master { pause_ms: 1_000, rows: vec![as_it_was(light(lamp(IN_THE_GARDEN))), as_it_was(room(HALL))], ..Master::named("Floor") };
    let mut bench = house_with(&garden);
    turn_the_night(&mut bench, true, &[]);
    is_night_in(&bench, &[HALL, BATH, KITCHEN]);
    bench.burn_at(&[(1, 120), (IN_THE_GARDEN, 90)]);
    shows(&bench, (&[1, IN_THE_GARDEN], DARK), SECOND);
    goes_dark_by(&bench, TURNS);
    turn_the_night(&mut bench, false, &[BATH]);
    is_night_in(&bench, &[HALL, KITCHEN]);
    lights_in_turn(&bench, &["1 on 20", "40 on 90"]);
}

#[test]
fn a_press_after_the_last_row_is_a_new_one() {
    let bench = lit_house(vec![room(HALL)]);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    bench.press(TURNS);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_key_that_only_lights_brings_back_what_went_out_so_far() {
    let bench = lit_house(two_as_they_were());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(&bench, SECOND + SECOND / 2);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["1 on 120"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}
