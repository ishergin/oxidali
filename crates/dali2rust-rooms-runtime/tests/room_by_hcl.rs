use dali2rust_contracts::msg::{NightScope, NightTurnCommand, RoomVerb, RuntimeSource};
use dali2rust_domain::rooms::sensors::BySensor;
use dali2rust_domain::rooms::{LampSet, RoomTarget, ScheduleSays};

use bench::by_hcl::{led_by_hcl, says, EVENING, MINUTE};
use bench::sensing::{later, sees, sensor, shows, tells, DARK, DOES, EMPTY_FOR, HALL_SENSOR, SECOND};
use bench::{lamp, lamps, room_of, Bench, BATH, GROUP, HALL, LEVEL, ONLY_ON, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const OF_THE_GROUP: [u8; 4] = [20, 21, 22, 23];
const THE_GROUP: RoomTarget = RoomTarget::Group { adapter_id: 0, id: GROUP };

fn evening(level: u8) -> Vec<ScheduleSays> {
    vec![says(EVENING, &[1, 2], Some(level))]
}

fn hall(targets: &[RoomTarget]) -> Bench {
    Bench::with(&[(HALL, led_by_hcl("Hall", targets))]).at_midday()
}

fn lit_at(level: u8) -> Bench {
    let bench = hall(&[lamp(1), lamp(2)]);
    bench.schedules_said(&[&evening(level)]);
    bench.press(ONLY_ON);
    bench.sent(&[&format!("1 on {level}"), &format!("2 on {level}")]);
    bench.burns(&[1, 2], level, RuntimeSource::Rooms);
    bench.has_heard_everything();
    bench
}

#[test]
fn a_light_by_hcl_comes_on_at_the_number_of_the_schedule_and_at_its_own_when_it_is_silent() {
    let bench = hall(&[lamp(1), lamp(2)]);
    bench.schedules_said(&[&[says(EVENING, &[1], Some(150)), says("morning", &[2], None)]]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 150", &format!("2 on {LEVEL}")]);
    bench.sent_no_more();
}

#[test]
fn a_group_of_one_number_is_told_once_and_a_group_of_several_lamp_by_lamp() {
    let bench = hall(&[THE_GROUP]);
    bench.schedules_said(&[&[says(EVENING, &OF_THE_GROUP, Some(150))]]);
    bench.press(ONLY_ON);
    bench.sent(&["group 3 on 150"]);
    bench.schedules_said(&[&[says(EVENING, &OF_THE_GROUP, Some(150)), says("shelf", &[22], Some(90))]]);
    bench.press(ONLY_ON);
    bench.sent(&["20 on 150", "21 on 150", "22 on 90", "23 on 150"]);
    bench.sent_no_more();
}

#[test]
fn a_level_reads_the_groups_only_where_a_light_goes_by_hcl() {
    for (room, is_read) in [(room_of("Hall", 0, &[lamp(1)]), false), (led_by_hcl("Hall", &[lamp(1)]), true)] {
        let bench = Bench::with(&[(HALL, room)]).at_midday();
        let before = bench.reads_of_the_groups();
        bench.commits(&[1], 150, RuntimeSource::Api);
        assert_eq!(bench.reads_of_the_groups() > before, is_read);
    }
}

#[test]
fn a_burning_light_takes_each_new_number_once_and_a_dark_one_none() {
    let bench = lit_at(150);
    bench.in_a_minute(1, &evening(150));
    bench.sent_no_more();
    bench.sees(&[2], &[]);
    bench.in_a_minute(2, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "2 on 160");
    bench.commits(&[2], 160, RuntimeSource::Hcl);
    bench.in_a_minute(3, &evening(160));
    bench.sent_no_more();
}

#[test]
fn a_hand_that_gives_another_brightness_ends_it_and_the_curve_passing_there_later_changes_nothing() {
    let bench = lit_at(150);
    bench.commits(&[1], 140, RuntimeSource::Api);
    bench.in_a_minute(1, &evening(140));
    assert_eq!(bench.moved_by_hcl(), "2 on 140");
    bench.commits(&[2], 140, RuntimeSource::Hcl);
    bench.in_a_minute(2, &evening(130));
    assert_eq!(bench.moved_by_hcl(), "2 on 130");
    bench.sent_no_more();
}

#[test]
fn a_light_set_to_a_number_of_the_last_two_minutes_follows_and_to_an_older_one_does_not() {
    let bench = hall(&[lamp(1), lamp(2)]);
    bench.schedules_said(&[&evening(170), &evening(160), &evening(150), &evening(140)]);
    bench.burns(&[1], 140, RuntimeSource::Api);
    bench.burns(&[2], 150, RuntimeSource::Api);
    bench.sees(&[1, 2], &[]);
    bench.in_a_minute(1, &evening(180));
    assert_eq!(bench.moved_by_hcl(), "2 on 180");
    bench.sent_no_more();
}

#[test]
fn a_light_put_out_and_one_read_from_the_gear_follow_nothing() {
    let bench = lit_at(150);
    bench.commits(&[1], 0, RuntimeSource::Sniffer);
    bench.commits(&[2], 90, RuntimeSource::Poller);
    bench.in_a_minute(1, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "2 on 160");
    bench.sent_no_more();
    let read = hall(&[lamp(1)]);
    read.schedules_said(&[&evening(150)]);
    read.burns(&[1], 150, RuntimeSource::Poller);
    read.in_a_minute(1, &evening(160));
    read.sent_no_more();
}

#[test]
fn a_light_that_stands_at_its_minimum_rises_with_the_schedule() {
    let bench = hall(&[lamp(1)]);
    bench.schedules_said(&[&evening(10)]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 10"]);
    bench.burns(&[1], 10, RuntimeSource::Rooms);
    for (minute, level) in [(1, 60), (2, 120)] {
        bench.commits(&[1], 85, RuntimeSource::Poller);
        bench.in_a_minute(minute, &evening(level));
        assert_eq!(bench.moved_by_hcl_over(), (format!("1 on {level}"), Some(85)), "it is told only while it stands there");
        bench.commits(&[1], level, RuntimeSource::Hcl);
    }
    bench.sent_no_more();
}

#[test]
fn a_number_goes_over_the_one_the_light_was_told_last() {
    let bench = lit_at(150);
    for (minute, level, over) in [(1, 160, 150), (2, 170, 160)] {
        bench.in_a_minute(minute, &evening(level));
        assert_eq!(bench.moved_by_hcl_over(), (format!("1 on {level}"), Some(over)));
        bench.commits(&[1], level, RuntimeSource::Hcl);
        bench.commits(&[2], 90, RuntimeSource::Api);
    }
    bench.sent_no_more();
}

#[test]
fn a_schedule_changed_while_its_number_was_on_the_way_keeps_the_light() {
    let bench = lit_at(150);
    bench.commits(&[2], 90, RuntimeSource::Api);
    bench.in_a_minute(1, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "1 on 160");
    bench.schedules_said(&[&evening(100)]);
    bench.commits(&[1], 160, RuntimeSource::Hcl);
    bench.in_a_minute(2, &evening(100));
    assert_eq!(bench.moved_by_hcl(), "1 on 100");
    bench.sent_no_more();
}

#[test]
fn a_silent_schedule_and_one_held_by_a_rule_leave_the_light_and_it_goes_on_with_them() {
    let bench = lit_at(150);
    bench.in_a_minute(1, &[says(EVENING, &[1, 2], None)]);
    bench.sent_no_more();
    bench.in_a_minute(2, &[ScheduleSays { held: lamps(&[1]), ..says(EVENING, &[1, 2], Some(160)) }]);
    assert_eq!(bench.moved_by_hcl(), "2 on 160");
    bench.commits(&[2], 160, RuntimeSource::Hcl);
    bench.sent_no_more();
    bench.in_a_minute(3, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "1 on 160");
    bench.sent_no_more();
}

#[test]
fn a_light_outside_the_rooms_or_in_a_row_of_a_number_follows_nothing() {
    let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)]))]).at_midday();
    bench.schedules_said(&[&evening(LEVEL)]);
    bench.burns(&[1, 2], LEVEL, RuntimeSource::Rooms);
    bench.in_a_minute(1, &evening(160));
    bench.sent_no_more();
}

#[test]
fn a_row_that_got_a_number_ends_it() {
    let mut bench = lit_at(150);
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1), lamp(2)]));
    bench.in_a_minute(1, &evening(160));
    bench.sent_no_more();
}

#[test]
fn the_night_of_its_room_ends_it_and_lights_by_the_number_of_the_night() {
    let mut bench = lit_at(150);
    bench.send(NightTurnCommand { begins: true, scope: NightScope::House });
    bench.done();
    bench.in_a_minute(1, &evening(160));
    bench.sent_no_more();
    bench.press(ONLY_ON);
    bench.sent(&["1 on 3", "2 on 3"]);
    bench.burns(&[1, 2], 3, RuntimeSource::Rooms);
    bench.in_a_minute(2, &evening(3));
    bench.in_a_minute(3, &evening(5));
    bench.sent_no_more();
}

#[test]
fn a_light_that_sat_through_the_night_is_not_led_by_the_morning() {
    let mut bench = lit_at(150);
    for (begins, minute) in [(true, 1), (false, 2)] {
        bench.send(NightTurnCommand { begins, scope: NightScope::House });
        bench.done();
        bench.in_a_minute(minute, &evening(160));
        bench.sent_no_more();
    }
    bench.press(ONLY_ON);
    bench.sent(&["1 on 160", "2 on 160"]);
}

#[test]
fn a_number_still_to_come_is_not_sent_into_the_night() {
    let mut bench = lit_at(150);
    bench.in_a_minute(1, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "1 on 160");
    bench.send(NightTurnCommand { begins: true, scope: NightScope::House });
    bench.done();
    bench.at(MINUTE + SECOND);
    bench.has_heard_everything();
    bench.sent_no_more();
}

const HALVED: u64 = 2 * SECOND + EMPTY_FOR + SECOND;

#[test]
fn a_half_light_that_meets_the_schedule_follows_nothing_and_comes_back_at_the_number_of_now() {
    let room = led_by_hcl("Hall", &[lamp(1)]).sensed_by(vec![sensor(HALL_SENSOR)], Some(BySensor { half_light_s: 60, ..DOES }));
    let bench = Bench::with(&[(HALL, room)]).at_midday();
    bench.schedules_said(&[&evening(150)]);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 150"]);
    bench.burns(&[1], 150, RuntimeSource::Rooms);
    shows(&bench, (&[1], DARK), SECOND);
    later(&bench, 2 * SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, HALVED);
    bench.sent(&["1 on 125"]);
    bench.schedules_said(&[&evening(125)]);
    bench.burns(&[1], 125, RuntimeSource::Rooms);
    bench.in_a_minute(11, &evening(160));
    bench.sent_no_more();
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent(&["1 on 160"]);
}

fn two_groups_lit_in_part() -> Bench {
    let far = RoomTarget::Group { adapter_id: 1, id: GROUP };
    let bench = hall(&[THE_GROUP, far]);
    let shelf = LampSet::of_adapter(0, 1 << 20).or(&LampSet::of_adapter(1, 1 << 20));
    bench.schedules_said(&[&[ScheduleSays { lamps: shelf, ..says("shelf", &[], Some(90)) }]]);
    bench.press(ONLY_ON);
    let own = |lamp: &str| format!("{lamp} on {LEVEL}");
    bench.sent(&["20 on 90", &own("21"), &own("22"), &own("23"), "20 of adapter 1 on 90", &own("21 of adapter 1")]);
    bench
}

#[test]
fn lamps_of_a_group_told_apart_go_on_with_the_next_turn() {
    let bench = two_groups_lit_in_part();
    bench.at(SECOND);
    bench.sent(&[&format!("22 of adapter 1 on {LEVEL}"), &format!("23 of adapter 1 on {LEVEL}")]);
    bench.sent_no_more();
}

#[test]
fn a_group_told_apart_stops_when_the_line_is_lost_and_when_the_house_is_left() {
    const LEAVES: u8 = 9;
    let bench = two_groups_lit_in_part();
    bench.holds_the_wire(false);
    bench.at(SECOND);
    bench.has_heard_everything();
    bench.sent_no_more();
    let bench = two_groups_lit_in_part();
    bench.leaves_by(LEAVES);
    bench.press(LEAVES);
    later(&bench, SECOND);
    bench.has_heard_everything();
    bench.sent_no_more();
}

fn a_group_told_apart_at_the_end_of_a_turn() -> Bench {
    let bench = hall(&(1..=7).map(lamp).chain([THE_GROUP]).collect::<Vec<_>>());
    bench.schedules_said(&[&[says(EVENING, &OF_THE_GROUP[..2], Some(150)), says("shelf", &OF_THE_GROUP[2..], Some(90))]]);
    bench.press(TOGGLE);
    (1..=7).for_each(|id| bench.sent(&[&format!("{id} on {LEVEL}")]));
    bench.has_heard_everything();
    bench
}

#[test]
fn a_press_that_puts_the_room_out_takes_back_the_lamps_of_a_group_told_apart() {
    let bench = a_group_told_apart_at_the_end_of_a_turn();
    bench.press(TOGGLE);
    later(&bench, SECOND);
    (1..=7).rev().for_each(|id| bench.sent(&[&format!("{id} off")]));
    bench.sent_no_more();
}

#[test]
fn a_room_edited_or_put_to_the_night_lights_no_more_lamps_of_a_group_told_apart() {
    let mut bench = a_group_told_apart_at_the_end_of_a_turn();
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1)]));
    bench.at(SECOND);
    bench.sent_no_more();
    let bench = a_group_told_apart_at_the_end_of_a_turn();
    bench.bind(9, HALL, RoomVerb::GoodNight);
    bench.press(9);
    later(&bench, SECOND);
    let told: Vec<String> = std::iter::from_fn(|| bench.next_soon()).collect();
    assert!(!told.is_empty() && told.iter().all(|told| told.ends_with("off")), "{told:?}");
}

#[test]
fn the_usual_light_asked_for_at_night_follows_the_schedule() {
    const USUAL: u8 = 9;
    let mut bench = hall(&[lamp(1)]);
    bench.bind(USUAL, HALL, RoomVerb::UsualOn);
    bench.schedules_said(&[&evening(150)]);
    bench.send(NightTurnCommand { begins: true, scope: NightScope::House });
    bench.done();
    bench.press(USUAL);
    bench.sent(&["1 on 150"]);
}

#[test]
fn a_controller_that_lost_the_line_forgets_the_lights_it_led() {
    let bench = lit_at(150);
    bench.holds_the_wire(false);
    bench.in_a_minute(1, &evening(160));
    bench.sent_no_more();
    bench.holds_the_wire(true);
    bench.in_a_minute(2, &evening(170));
    bench.sent_no_more();
}

#[test]
fn new_numbers_go_one_by_one_and_a_hand_between_them_is_first() {
    const APART: u64 = 100;
    let bench = Bench::with(&[(HALL, led_by_hcl("Hall", &[lamp(1), lamp(2)])), (BATH, room_of("Bath", 0, &[lamp(5)]))]).at_midday();
    bench.bind(9, BATH, RoomVerb::On);
    bench.schedules_said(&[&evening(150)]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 150", "2 on 150"]);
    bench.burns(&[1, 2], 150, RuntimeSource::Rooms);
    bench.in_a_minute(1, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "1 on 160");
    bench.press(9);
    bench.sent(&[&format!("5 on {LEVEL}")]);
    bench.has_heard_everything();
    bench.at(MINUTE + APART - 1);
    bench.sent_no_more();
    bench.at(MINUTE + APART);
    assert_eq!(bench.moved_by_hcl(), "2 on 160");
    bench.sent_no_more();
}

#[test]
fn a_press_that_puts_the_room_out_takes_back_the_numbers_still_to_come() {
    let bench = lit_at(150);
    bench.in_a_minute(1, &evening(160));
    assert_eq!(bench.moved_by_hcl(), "1 on 160");
    bench.press(TOGGLE);
    bench.sent(&["2 off", "1 off"]);
    bench.at(2 * MINUTE);
    bench.sent_no_more();
}
