use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{NightScope, NightTurnCommand, PowerState, RoomLightCommand, RoomVerb, RuntimeSource};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::rooms::masters::{Master, MasterNight, MasterOff, MasterOn, MasterRow};
use dali2rust_domain::rooms::night::{NightBegins, NightReadPort, OwnNight, RoomSet};
use dali2rust_domain::rooms::{Room, RoomTarget, RoomsReadPort, WHOLE_HOUSE};
use dali2rust_test_support::{remains_false_for, try_wait_until};

use bench::masters::{
    as_it_was, everything_goes_dark, floor, goes_dark, house_with, light, lit_house, room, shows_the_way, three_rooms, with_a_night, AT_REST, ELEVEN, EVERY, FLOOR, HOUSE, KITCHEN, LEAVES, LONG_PAUSE, NIGHT,
    NIGHT_LIGHT_S, NOON, ONLY_LIGHTS, ONLY_PUTS_OUT, TURNS, TURNS_THE_HOUSE,
};
use bench::sensing::{later, moves, sees, sensed, shows, tells, DARK, HALL_SENSOR, MINUTE, SECOND};
use bench::{lamp, room_of, Bench, BATH, CHANNEL, DEADLINE, DIMMER, GROUP, HALL, ONLY_ON, QUIET, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const SHORT_PAUSES: u8 = 8;
const SHORT_PAUSE_MS: u16 = 100;
const HALF_AS_LONG_AS_BY_THE_SECOND: Duration = Duration::from_secs(4);
const TEN_TO_THE_LATEST: u64 = 2 * SECOND + 110 * MINUTE;

#[test]
fn a_press_puts_the_rooms_out_from_the_top_and_the_next_one_lights_them_from_the_bottom() {
    let bench = lit_house(three_rooms());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(&bench, SECOND + LONG_PAUSE - 1);
    bench.sent_no_more();
    later(&bench, SECOND + LONG_PAUSE);
    bench.sent(&["2 off"]);
    later(&bench, 2 * SECOND + LONG_PAUSE);
    bench.sent(&["3 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    later(&bench, AT_REST + SECOND);
    bench.sent(&["2 on 200"]);
    bench.sent_no_more();
    later(&bench, AT_REST + SECOND + LONG_PAUSE);
    bench.sent(&["1 on 200"]);
    bench.sent_no_more();
}

#[test]
fn a_second_press_on_the_way_brings_back_what_the_first_put_out_as_it_was() {
    let bench = lit_house(three_rooms());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(&bench, SECOND + LONG_PAUSE);
    bench.sent(&["2 off"]);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    later(&bench, SECOND + 2 * LONG_PAUSE - 1);
    bench.sent_no_more();
    later(&bench, SECOND + 2 * LONG_PAUSE);
    bench.sent(&["1 on 120"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_second_press_on_the_way_to_the_light_puts_out_what_burns() {
    let bench = house_with(&floor(three_rooms()));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    bench.press(TURNS);
    bench.sent(&["3 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_key_with_one_way_does_not_turn_back_and_does_not_start_anew() {
    let bench = lit_house(three_rooms());
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 off"]);
    later(&bench, 3 * SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent_no_more();
    shows(&bench, (&[2, 3], DARK), SECOND + LONG_PAUSE);
    bench.sent(&["2 off"]);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["2 on 200"]);
    later(&bench, SECOND + 2 * LONG_PAUSE);
    bench.sent(&["1 on 200"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_key_that_only_puts_out_tells_the_dark_ones_too() {
    let bench = house_with(&floor(three_rooms()));
    shows(&bench, (&[2], DARK), SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["2 off", "1 off", "3 off"]);
    bench.sent_no_more();
    let bench = house_with(&floor(three_rooms()));
    shows(&bench, (&[2], DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["2 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_hand_takes_its_room_out_of_the_pass_and_the_rest_goes_on() {
    let bench = lit_house(three_rooms());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    moves(&bench, 2, PowerState::On, RuntimeSource::Sniffer);
    later(&bench, SECOND + LONG_PAUSE);
    bench.sent_no_more();
    later(&bench, 2 * SECOND + LONG_PAUSE);
    bench.sent(&["3 off"]);
    let bench = lit_house(vec![room(KITCHEN), room(HALL)]);
    bench.press(TURNS);
    bench.sent(&["3 off"]);
    bench.press(ONLY_ON);
    later(&bench, 3 * SECOND);
    let told: Vec<String> = std::iter::from_fn(|| bench.commands.try_recv().ok()).map(|frame| format!("{frame:?}")).collect();
    assert!(told.iter().all(|command| !command.contains("Off")), "{told:?}");
}

#[test]
fn the_poller_the_schedule_and_our_own_commands_are_no_hand() {
    for source in [RuntimeSource::Poller, RuntimeSource::Hcl, RuntimeSource::Rooms] {
        let bench = lit_house(three_rooms());
        bench.press(TURNS);
        bench.sent(&["1 off"]);
        moves(&bench, 2, PowerState::On, source);
        later(&bench, SECOND + LONG_PAUSE);
        bench.sent(&["2 off"]);
    }
}

#[test]
fn a_second_master_takes_over_the_rows_they_share() {
    let mut bench = lit_house(three_rooms());
    bench.save_master(HOUSE, &Master { pause_ms: 1_000, rows: vec![room(BATH), room(KITCHEN)], ..Master::named("House") });
    bench.bind(TURNS_THE_HOUSE, HOUSE, RoomVerb::Toggle);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(&bench, 2 * SECOND);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["2 off"]);
    later(&bench, 3 * SECOND);
    bench.sent(&["3 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_night_light_shows_the_way_and_goes_out_in_its_time() {
    let first = MasterRow { off: MasterOff::NightLightFirst { seconds: NIGHT_LIGHT_S }, ..room(HALL) };
    let bench = lit_house(vec![first, room(BATH)]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (&[1], DARK), SECOND + u64::from(NIGHT_LIGHT_S) * SECOND - 1);
    bench.sent_no_more();
    later(&bench, SECOND + u64::from(NIGHT_LIGHT_S) * SECOND);
    bench.sent(&["1 off"]);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
}

#[test]
fn a_row_that_comes_back_as_it_was_does_so_until_somebody_lights_it() {
    let as_it_was = |id| MasterRow { on: MasterOn::AsItWas, ..room(id) };
    let house = || {
        let bench = lit_house(vec![MasterRow { pause_ms: Some(4_000), ..as_it_was(HALL) }, as_it_was(BATH), room(KITCHEN)]);
        goes_dark(&bench);
        bench
    };
    let lights_all = |bench: &Bench, expected: [&str; 3]| {
        bench.press(TURNS);
        bench.sent(&expected[..1]);
        later(bench, AT_REST + 2 * SECOND + SECOND);
        bench.sent(&expected[1..2]);
        later(bench, AT_REST + 3 * SECOND + LONG_PAUSE);
        bench.sent(&expected[2..]);
    };
    lights_all(&house(), ["3 on 200", "2 on 77", "1 on 120"]);
    let bench = house();
    moves(&bench, 2, PowerState::On, RuntimeSource::Sniffer);
    moves(&bench, 2, PowerState::Off, RuntimeSource::Sniffer);
    lights_all(&bench, ["3 on 200", "2 on 200", "1 on 120"]);
}

#[test]
fn a_master_that_put_out_nothing_lit_lights_by_the_table() {
    let as_it_was = |id| MasterRow { on: MasterOn::AsItWas, ..room(id) };
    let bench = house_with(&floor(vec![as_it_was(HALL), as_it_was(BATH)]));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 off", "2 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    later(&bench, AT_REST + SECOND);
    bench.sent(&["1 on 200"]);
    let bench = lit_house(vec![as_it_was(HALL), as_it_was(BATH)]);
    shows(&bench, (&[1], DARK), 2 * SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 off", "2 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS);
    later(&bench, AT_REST + SECOND);
    bench.sent(&["1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn lights_outside_the_rooms_go_by_their_own_rows() {
    let at_a_level = MasterRow { on: MasterOn::AtLevel(90), ..light(lamp(40)) };
    let rows = vec![light(RoomTarget::Group { adapter_id: 0, id: GROUP }), at_a_level, light(RoomTarget::Channel(CHANNEL)), light(lamp(41))];
    let bench = house_with(&Master { rows, ..Master::named("Garden") });
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["41 on", &format!("channel {CHANNEL} on"), "40 on 90", &format!("group {GROUP} on")]);
    shows(&bench, (&[20, 21, 22, 23, 40], &[41]), AT_REST);
    bench.press(TURNS);
    bench.sent(&[&format!("group {GROUP} off"), "40 off", "41 off"]);
    bench.sent_no_more();
}

#[test]
fn rows_without_a_pause_are_told_in_the_order_of_the_list() {
    let rows = vec![light(lamp(40)), room(HALL), light(lamp(41)), room(BATH)];
    let bench = house_with(&Master { rows, ..Master::named("Garden") });
    shows(&bench, (&[1, 2, 40, 41], DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["40 off", "1 off", "41 off", "2 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS);
    bench.sent(&["2 on 200", "41 on", "1 on 200", "40 on"]);
}

#[test]
fn a_light_outside_the_rooms_comes_back_lamp_by_lamp_as_it_was() {
    let group = light(RoomTarget::Group { adapter_id: 0, id: GROUP });
    let as_it_was = MasterRow { on: MasterOn::AsItWas, ..group };
    for (levels, expected) in [([90, 90, 90, 90], &["group 3 on 90"][..]), ([90, 80, 90, 90], &["20 on 90", "21 on 80", "22 on 90", "23 on 90"])] {
        for (rows, then) in [(vec![group, light(lamp(40))], None), (vec![as_it_was, light(lamp(40))], Some(AT_REST))] {
            let bench = house_with(&Master { rows, pause_ms: 1_000, ..Master::named("Garden") });
            bench.burn_at(&[(20, levels[0]), (21, levels[1]), (22, levels[2]), (23, levels[3])]);
            shows(&bench, (&[20, 21, 22, 23, 40], DARK), SECOND);
            bench.press(TURNS);
            bench.sent(&["group 3 off"]);
            if let Some(at_rest) = then {
                shows(&bench, (&[40], DARK), at_rest);
                bench.sent(&["40 off"]);
                shows(&bench, (&[40], DARK), 2 * at_rest);
            }
            bench.press(if then.is_some() { ONLY_LIGHTS } else { TURNS });
            bench.sent(expected);
        }
    }
}

#[test]
fn a_lamp_a_room_took_later_is_remembered_as_its_first_row_found_it() {
    let as_it_was = |row: MasterRow| MasterRow { on: MasterOn::AsItWas, ..row };
    let mut bench = house_with(&Master { rows: vec![as_it_was(light(lamp(3))), as_it_was(room(HALL))], pause_ms: 1_000, ..Master::named("Floor") });
    bench.save(KITCHEN, &room_of("Kitchen", 0, &[lamp(40)]));
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1), lamp(3)]));
    bench.burn_at(&[(1, 120), (3, 90)]);
    shows(&bench, (&[1, 3], DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["3 off"]);
    shows(&bench, (&[1], DARK), AT_REST);
    bench.sent(&["1 off"]);
    shows(&bench, (DARK, DARK), 2 * AT_REST);
    bench.press(TURNS);
    bench.sent(&["1 on 120", "3 on 90"]);
    shows(&bench, (&[1, 3], DARK), 3 * AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_sensor_that_moves_a_room_leaves_the_master_its_row() {
    let mut bench = Bench::with(&[(HALL, sensed("Hall", &[1], &[HALL_SENSOR])), (BATH, room_of("Bath", 0, &[lamp(2)]))]);
    bench.save_master(FLOOR, &floor(vec![room(HALL), room(BATH)]));
    bench.bind(TURNS, FLOOR, RoomVerb::Toggle);
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["1 on 200"]);
}

fn is_night(bench: &Bench) -> bool {
    bench.store.night().view.is_everywhere
}

#[test]
fn a_master_that_goes_dark_begins_the_night_in_the_evening_and_turning_back_ends_it() {
    let master = Master { night: MasterNight::WholeHouse, ..floor(three_rooms()) };
    for (hour, begins) in [(ELEVEN, true), (NOON, false)] {
        let bench = house_with(&master);
        bench.wall.set_manual_ms(hour).expect("the wall clock is set");
        shows(&bench, (EVERY, DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&["1 off"]);
        if begins {
            assert!(try_wait_until(|| is_night(&bench), DEADLINE), "{:?}", bench.store.night());
            bench.press(TURNS);
            assert!(try_wait_until(|| !is_night(&bench), DEADLINE), "{:?}", bench.store.night());
        } else {
            assert!(remains_false_for(|| is_night(&bench), QUIET), "{:?}", bench.store.night());
        }
    }
}

#[test]
fn a_master_of_a_floor_begins_the_night_of_its_rooms_alone() {
    let master = Master { night: MasterNight::ItsRooms, ..floor(vec![room(HALL), room(BATH)]) };
    let bench = house_with(&master);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    shows(&bench, (EVERY, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    let nights = || bench.store.night().rooms.iter().collect::<Vec<_>>();
    assert!(try_wait_until(|| nights() == [HALL, BATH], DEADLINE), "{:?}", bench.store.night());
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (DARK, DARK), 10 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 20"]);
    assert_eq!(nights(), [HALL, BATH], "coming back at night is not a morning");
}

#[test]
fn a_good_night_and_a_house_everybody_left_stop_the_master_that_lights() {
    let bench = house_with(&floor(three_rooms()));
    bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    bench.press(NIGHT);
    let told: Vec<Option<String>> = EVERY.iter().map(|_| bench.next()).collect();
    assert!(told.iter().flatten().all(|told| told.ends_with("off")), "{told:?}");
    later(&bench, AT_REST);
    bench.sent_no_more();
    let bench = house_with(&floor(three_rooms()));
    bench.leaves_by(LEAVES);
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    bench.heard(LEAVES, ButtonEvent::ShortPress, false);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_good_night_and_a_house_everybody_left_leave_the_master_its_lights_outside_the_rooms() {
    for key in [NIGHT, LEAVES] {
        let bench = house_with(&floor(vec![light(lamp(40)), room(HALL), light(lamp(41))]));
        bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
        bench.leaves_by(LEAVES);
        shows(&bench, (&[1, 40, 41], DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&["40 off"]);
        bench.press(key);
        if key == NIGHT {
            bench.sent(&["1 off", "2 off", "3 off"]);
        }
        later(&bench, 2 * SECOND);
        bench.sent_no_more();
        later(&bench, 3 * SECOND);
        bench.sent(&["41 off"]);
    }
}

#[test]
fn a_good_night_and_a_key_of_one_room_take_every_row_with_its_lamps_out_of_the_pass() {
    for (verb, told) in [(RoomVerb::GoodNight, "1 off"), (RoomVerb::On, "1 on 200")] {
        let bench = house_with(&floor(vec![light(lamp(1)), room(KITCHEN), light(lamp(40))]));
        bench.bind(NIGHT, HALL, verb);
        shows(&bench, (DARK, DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&["40 on"]);
        bench.press(NIGHT);
        bench.sent(&[told]);
        later(&bench, 2 * SECOND);
        bench.sent(&["3 on 200"]);
        later(&bench, AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_second_master_takes_only_the_rows_it_moves_and_every_row_with_their_lamps() {
    let left = MasterRow { off: MasterOff::LeaveAlone, ..room(BATH) };
    let cases = [(vec![left, room(KITCHEN)], "3 off", &["2 off"][..]), (vec![light(lamp(2))], "2 off", &[][..])];
    for (rows, at_once, by_the_first) in cases {
        let mut bench = lit_house(vec![room(HALL), room(BATH)]);
        bench.save_master(HOUSE, &Master { rows, ..Master::named("House") });
        bench.bind(TURNS_THE_HOUSE, HOUSE, RoomVerb::Toggle);
        bench.press(TURNS);
        bench.sent(&["1 off"]);
        bench.press(TURNS_THE_HOUSE);
        bench.sent(&[at_once]);
        later(&bench, 2 * SECOND);
        bench.sent(by_the_first);
        later(&bench, AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_room_that_was_given_other_lamps_on_the_way_is_still_the_room_of_its_row() {
    for (key, told) in [(ONLY_ON, "4 on 200"), (TURNS_THE_HOUSE, "4 off")] {
        let mut bench = lit_house(vec![room(KITCHEN), room(HALL)]);
        bench.save_master(HOUSE, &Master { rows: vec![room(HALL)], ..Master::named("House") });
        bench.bind(TURNS_THE_HOUSE, HOUSE, RoomVerb::Toggle);
        bench.press(TURNS);
        bench.sent(&["3 off"]);
        bench.save(HALL, &room_of("Hall", 0, &[lamp(4)]));
        bench.sees(&[4], DARK);
        bench.press(key);
        bench.sent(&[told]);
        later(&bench, AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn rows_go_in_the_order_of_the_list_by_a_clock_that_runs_on() {
    let bench = house_with(&Master { rows: vec![light(lamp(40)), room(HALL), light(lamp(41)), room(BATH)], ..Master::named("Garden") });
    shows(&bench, (&[1, 2, 40, 41], DARK), SECOND);
    bench.runs_on(1);
    bench.press(TURNS);
    bench.sent(&["40 off", "1 off", "41 off", "2 off"]);
}

#[test]
fn a_pause_ends_in_its_time_though_nothing_happens() {
    let lights: Vec<MasterRow> = (40..40 + SHORT_PAUSES).map(|id| light(lamp(id))).collect();
    let bench = house_with(&Master { pause_ms: SHORT_PAUSE_MS, rows: lights, ..Master::named("Garden") });
    shows(&bench, (DARK, DARK), SECOND);
    let started = Instant::now();
    bench.press(TURNS);
    for step in 1..=u64::from(SHORT_PAUSES) {
        assert!(bench.next().is_some_and(|told| told.ends_with(" on")));
        bench.goes_on_unheard(SECOND + step * u64::from(SHORT_PAUSE_MS));
    }
    assert!(started.elapsed() < HALF_AS_LONG_AS_BY_THE_SECOND, "{:?}", started.elapsed());
}

#[test]
fn a_master_leaves_a_room_no_pauses_of_its_own() {
    let mut bench = house_with(&floor(vec![room(HALL)]));
    bench.save(HALL, &room_of("Hall", 5_000, &[lamp(1), lamp(4)]));
    shows(&bench, (&[1, 4], DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["4 off", "1 off"]);
}

#[test]
fn a_master_ends_the_dimming_of_a_held_key() {
    let bench = lit_house(vec![shows_the_way(room(HALL))]);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    assert!(bench.next().is_some_and(|told| told == "1 down"));
    bench.press(TURNS);
    while bench.next_soon().is_some_and(|told| told != "1 on 20") {}
    later(&bench, 2 * SECOND);
    bench.heard(DIMMER, ButtonEvent::LongPressRepeat, false);
    later(&bench, 3 * SECOND);
    bench.sent_no_more();
}

#[test]
fn a_hand_takes_back_the_steps_that_wait_for_their_turn() {
    let lamps = (40..47).map(|id| light(lamp(id)));
    let group = as_it_was(light(RoomTarget::Group { adapter_id: 0, id: GROUP }));
    let bench = house_with(&Master { rows: std::iter::once(group).chain(lamps).collect(), ..Master::named("Garden") });
    bench.burn_at(&[(20, 90), (21, 91), (22, 92), (23, 93)]);
    shows(&bench, (&[20, 21, 22, 23], DARK), SECOND);
    bench.press(ONLY_PUTS_OUT);
    everything_goes_dark(&bench);
    bench.press(TURNS);
    for id in (40..47).rev() {
        bench.sent(&[&format!("{id} on")]);
    }
    bench.sent(&["20 on 90"]);
    moves(&bench, 22, PowerState::On, RuntimeSource::Sniffer);
    later(&bench, AT_REST + SECOND);
    bench.sent(&["21 on 91", "23 on 93"]);
    bench.sent_no_more();
}

#[test]
fn a_room_whose_column_went_empty_on_the_way_is_left_as_it_is() {
    let mut bench = house_with(&floor(vec![room(HALL), room(BATH)]));
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1)]));
    shows(&bench, (DARK, &[1]), SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    bench.send(NightTurnCommand { begins: true, scope: NightScope::Rooms(RoomSet::one(HALL).mask()) });
    bench.done();
    later(&bench, 2 * SECOND);
    bench.sent_no_more();
}

#[test]
fn a_master_quiets_the_sensors_of_the_room_it_puts_out() {
    let mut bench = Bench::with(&[(HALL, sensed("Hall", &[1], &[HALL_SENSOR]))]);
    bench.save_master(FLOOR, &floor(vec![room(HALL)]));
    bench.bind(TURNS, FLOOR, RoomVerb::Toggle);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200"]);
    shows(&bench, (&[1], DARK), 10 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    sees(&bench, HALL, HALL_SENSOR, false);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent_no_more();
    shows(&bench, (DARK, DARK), AT_REST);
    tells(&bench, HALL_SENSOR, (true, false));
    bench.sent_no_more();
}

#[test]
fn a_master_that_puts_a_room_back_into_the_dark_quiets_its_sensors_too() {
    let mut hall = sensed("Hall", &[1], &[HALL_SENSOR]);
    hall.rows[0].night = Some(20);
    let mut bench = Bench::with(&[(HALL, hall)]);
    bench.save_master(FLOOR, &floor(vec![shows_the_way(room(HALL))]));
    bench.bind(TURNS, FLOOR, RoomVerb::Toggle);
    bench.bind(ONLY_PUTS_OUT, FLOOR, RoomVerb::Off);
    sees(&bench, HALL, HALL_SENSOR, false);
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 on 20"]);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent_no_more();
}

#[test]
fn a_key_of_a_master_is_a_key_of_its_rooms_to_the_latest_hour_of_a_bedroom() {
    for (key, comes) in [(ONLY_LIGHTS, false), (TURNS_THE_HOUSE, true)] {
        let mut bench = lit_house(vec![room(BATH)]);
        let bath = Room { night: NightBegins::ByItself(OwnNight::default()), ..with_a_night("Bath", 2) };
        bench.save(BATH, &bath);
        bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
        shows(&bench, (EVERY, DARK), 2 * SECOND);
        later(&bench, TEN_TO_THE_LATEST);
        bench.press(key);
        later(&bench, TEN_TO_THE_LATEST + 11 * MINUTE);
        let is_at_night = || bench.store.night().rooms.contains(BATH);
        if comes {
            assert!(try_wait_until(is_at_night, DEADLINE), "{:?}", bench.store.night());
        } else {
            assert!(remains_false_for(is_at_night, QUIET), "{:?}", bench.store.night());
        }
    }
}

#[test]
fn a_master_is_turned_by_a_command_and_refused_by_name_where_there_is_none_or_the_wire_is_not_ours() {
    let mut bench = lit_house(vec![room(HALL)]);
    let turn = |bench: &Bench, room_id| bench.send(RoomLightCommand { room_id, verb: RoomVerb::Toggle });
    turn(&bench, FLOOR);
    bench.sent(&["1 off"]);
    bench.done();
    turn(&bench, HOUSE);
    bench.is_refused("master_not_found");
    bench.holds_the_wire(false);
    turn(&bench, FLOOR);
    bench.is_refused("controller_passive");
    bench.sent_no_more();
}

#[test]
fn a_key_pressed_where_the_wire_is_not_ours_begins_no_night() {
    let bench = house_with(&Master { night: MasterNight::WholeHouse, ..floor(three_rooms()) });
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    shows(&bench, (EVERY, DARK), SECOND);
    bench.holds_the_wire(false);
    bench.press(TURNS);
    later(&bench, 2 * SECOND);
    assert!(remains_false_for(|| is_night(&bench), QUIET), "{:?}", bench.store.night());
}

#[test]
fn a_controller_that_loses_the_wire_stops_its_masters() {
    let bench = lit_house(three_rooms());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    bench.holds_the_wire(false);
    later(&bench, 2 * SECOND);
    bench.has_heard_everything();
    bench.holds_the_wire(true);
    later(&bench, AT_REST);
    bench.sent_no_more();
    bench.holds_the_wire(false);
    bench.press(TURNS);
    later(&bench, 2 * AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_list_saved_on_the_way_is_for_the_next_press_and_this_one_ends_as_it_began() {
    let mut bench = lit_house(three_rooms());
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    bench.save_master(FLOOR, &floor(vec![room(HALL), room(BATH)]));
    later(&bench, SECOND + LONG_PAUSE);
    bench.sent(&["2 off"]);
    later(&bench, 2 * SECOND + LONG_PAUSE);
    bench.sent(&["3 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    later(&bench, AT_REST + LONG_PAUSE);
    bench.sent(&["1 on 200"]);
    bench.sent_no_more();
}

#[test]
fn a_master_that_breaks_the_rules_is_refused_by_name_and_the_table_stays() {
    let mut bench = house_with(&floor(three_rooms()));
    let before = bench.store.rooms_table().rooms.clone();
    bench.commit_master(HOUSE, &Master { rows: vec![room(HALL), light(lamp(1))], ..Master::named("House") });
    bench.is_refused("master_light_twice");
    bench.commit_master(HOUSE, &floor(vec![room(KITCHEN)]));
    bench.is_refused("master_name_taken");
    assert_eq!(bench.store.rooms_table().rooms.clone(), before);
}

#[test]
fn a_key_of_a_room_lights_it_again_after_its_master() {
    let bench = lit_house(three_rooms());
    goes_dark(&bench);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
}
