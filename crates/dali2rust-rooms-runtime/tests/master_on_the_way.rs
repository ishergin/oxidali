use dali2rust_contracts::msg::{NightScope, NightTurnCommand, PowerState, RoomVerb, RuntimeSource};
use dali2rust_domain::rooms::masters::{Master, MasterNight, MasterOff, MasterOn, MasterRow};
use dali2rust_domain::rooms::night::{NightReadPort, RoomSet};
use dali2rust_domain::rooms::sensors::BySensor;
use dali2rust_domain::rooms::together::{ComesOnWith, LightSource, Link, LinkTime};
use dali2rust_domain::rooms::{Room, RoomRow, RoomTarget, WHOLE_HOUSE};
use dali2rust_test_support::try_wait_until;

use bench::masters::{
    as_it_was, floor, goes_dark_by, house_with, light, lights_in_turn, lit_house, room, shows_the_way, with_a_night, AT_REST, ELEVEN, FLOOR, HOUSE, KITCHEN, LEAVES,
    NIGHT, NIGHT_LIGHT_S, ONLY_LIGHTS, ONLY_PUTS_OUT, TURNS, TURNS_THE_HOUSE,
};
use bench::sensing::{later, moves, sees, sensed, sensor, shows, DARK, DOES, EMPTY_FOR, HALL_SENSOR, SECOND};
use bench::{lamp, room_of, row, Bench, A_TURN, BATH, CHANNEL, DEADLINE, GROUP, HALL, ONLY_ON, PAUSE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const NIGHT_LIGHT: u64 = NIGHT_LIGHT_S as u64 * SECOND;
const SHARED: u8 = 9;
const IN_THE_GROUP: u8 = 21;

fn two_as_they_were() -> Vec<MasterRow> {
    vec![as_it_was(room(HALL)), as_it_was(room(BATH))]
}

fn channel_lit(bench: &Bench, is_lit: bool) {
    bench.seen.sight.lock().expect("sight lock").lit_channels = if is_lit { vec![CHANNEL] } else { Vec::new() };
}

fn nightlight(id: u8, level: u8) -> RoomRow {
    RoomRow { usual: None, night: Some(level), is_nightlight: true, ..row(lamp(id)) }
}

fn with_another_master(bench: &mut Bench, rows: Vec<MasterRow>, verb: RoomVerb) {
    bench.save_master(HOUSE, &Master { rows, ..Master::named("House") });
    bench.bind(TURNS_THE_HOUSE, HOUSE, verb);
}

#[test]
fn a_night_light_leaves_the_lamps_without_a_night_level_burning_to_the_end() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    let rows = with_a_night("Hall", 1).rows.into_iter().chain([row(lamp(4))]).collect();
    bench.save(HALL, &Room { rows, ..room_of("Hall", 0, &[]) });
    shows(&bench, (&[1, 4], DARK), 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 2 * SECOND + NIGHT_LIGHT - 1);
    bench.sent_no_more();
    later(&bench, 2 * SECOND + NIGHT_LIGHT);
    bench.sent(&["4 off", "1 off"]);
}

#[test]
fn a_key_that_only_lights_raises_a_room_at_its_night_light() {
    let cases = [(MasterOn::ByTheTable, ["2 on 200", "1 on 200"]), (MasterOn::AsItWas, ["2 on 77", "1 on 120"])];
    for (on, expected) in cases {
        let bench = lit_house(vec![MasterRow { on, ..shows_the_way(room(HALL)) }, MasterRow { on, ..room(BATH) }]);
        bench.press(TURNS);
        bench.sent(&["1 on 20"]);
        bench.burn_at(&[(1, 20), (2, 77)]);
        later(&bench, 2 * SECOND);
        bench.sent(&["2 off"]);
        shows(&bench, (&[1], DARK), 5 * SECOND);
        bench.press(ONLY_LIGHTS);
        bench.sent(&[expected[0]]);
        later(&bench, 6 * SECOND);
        bench.sent(&[expected[1]]);
        later(&bench, AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_key_that_only_lights_raises_a_room_that_was_dark_before_its_night_light() {
    for was_put_out_before in [false, true] {
        let bench = lit_house(vec![as_it_was(shows_the_way(room(HALL))), as_it_was(room(BATH))]);
        shows(&bench, (&[2], DARK), 2 * SECOND);
        if was_put_out_before {
            goes_dark_by(&bench, TURNS);
            shows(&bench, (&[2], DARK), AT_REST + SECOND);
        }
        let start = if was_put_out_before { AT_REST + SECOND } else { 2 * SECOND };
        bench.press(TURNS);
        bench.sent(&["1 on 20"]);
        bench.burn_at(&[(1, 20), (2, 77)]);
        bench.sees(&[1, 2], DARK);
        later(&bench, start + SECOND);
        bench.sent(&["2 off"]);
        bench.sees(&[1], DARK);
        bench.press(ONLY_LIGHTS);
        bench.sent(&["2 on 77"]);
        later(&bench, start + 2 * SECOND);
        bench.sent(&["1 on 200"]);
        later(&bench, 2 * AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn another_master_that_lights_raises_a_room_at_its_night_light_too() {
    for (lit, expected) in [(&[1, 2][..], "1 on 120"), (&[2][..], "1 on 200")] {
        let mut bench = lit_house(vec![shows_the_way(room(HALL)), room(BATH)]);
        with_another_master(&mut bench, vec![as_it_was(room(HALL))], RoomVerb::On);
        shows(&bench, (lit, DARK), 2 * SECOND);
        bench.press(TURNS);
        bench.sent(&["1 on 20"]);
        shows(&bench, (&[1], DARK), 3 * SECOND);
        bench.press(TURNS_THE_HOUSE);
        bench.sent(&[expected]);
        later(&bench, AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_light_of_a_room_at_its_night_light_is_raised_by_a_row_of_its_own() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    with_another_master(&mut bench, vec![light(lamp(1))], RoomVerb::On);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["1 on 200"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_room_another_master_takes_at_its_night_light_is_remembered_as_it_burnt_before() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    with_another_master(&mut bench, vec![as_it_was(room(HALL))], RoomVerb::Toggle);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.burn_at(&[(1, 20)]);
    shows(&bench, (&[1], DARK), 3 * SECOND);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["1 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["1 on 120"]);
}

#[test]
fn a_nightlight_lit_to_show_the_way_goes_out_when_the_room_comes_back_as_it_was() {
    let mut bench = lit_house(vec![as_it_was(shows_the_way(room(HALL)))]);
    let rows = with_a_night("Hall", 1).rows.into_iter().chain([nightlight(5, 5), nightlight(6, 6)]).collect();
    bench.save(HALL, &Room { rows, ..room_of("Hall", 0, &[]) });
    shows(&bench, (&[1, 5], DARK), 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "5 on 5", "6 on 6"]);
    shows(&bench, (&[1, 5, 6], DARK), 3 * SECOND);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["6 off", "1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn of_two_nightlights_only_the_one_lit_to_show_the_way_goes_out() {
    for turns_back in [false, true] {
        let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
        let rows = with_a_night("Hall", 1).rows.into_iter().chain([nightlight(5, 5), nightlight(6, 6)]).collect();
        bench.save(HALL, &Room { rows, ..room_of("Hall", 0, &[]) });
        shows(&bench, (&[1, 5], DARK), 2 * SECOND);
        bench.press(TURNS);
        bench.sent(&["1 on 20", "5 on 5", "6 on 6"]);
        shows(&bench, (&[1, 5, 6], DARK), 3 * SECOND);
        if turns_back {
            bench.press(TURNS);
            bench.sent(&["6 off", "1 on 120"]);
        } else {
            later(&bench, 2 * SECOND + NIGHT_LIGHT);
            bench.sent(&["6 off", "1 off"]);
        }
        bench.sent_no_more();
    }
}

#[test]
fn a_nightlight_that_is_dark_is_not_put_out_by_a_master_that_never_lit_it() {
    let mut bench = lit_house(vec![room(HALL)]);
    let rows = with_a_night("Hall", 1).rows.into_iter().chain([nightlight(5, 5)]).collect();
    bench.save(HALL, &Room { rows, ..room_of("Hall", 0, &[]) });
    shows(&bench, (&[1], DARK), 2 * SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_third_press_keeps_what_was_still_to_come_back() {
    for key in [TURNS, ONLY_PUTS_OUT] {
        let bench = lit_house(two_as_they_were());
        bench.press(TURNS);
        bench.sent(&["1 off"]);
        later(&bench, 2 * SECOND);
        bench.sent(&["2 off"]);
        shows(&bench, (DARK, DARK), 3 * SECOND);
        bench.press(TURNS);
        bench.sent(&["2 on 77"]);
        bench.sees(&[2], DARK);
        goes_dark_by(&bench, key);
        lights_in_turn(&bench, &["2 on 77", "1 on 120"]);
    }
}

#[test]
fn a_press_on_the_way_to_the_light_keeps_what_was_still_to_be_lit() {
    for key in [TURNS, ONLY_PUTS_OUT] {
        for (was_lit, expected) in [(true, ["2 on 77", "1 on 120"]), (false, ["2 on 77", "1 on 200"])] {
            let bench = lit_house(two_as_they_were());
            if was_lit {
                goes_dark_by(&bench, TURNS);
            } else {
                shows(&bench, (DARK, DARK), AT_REST);
            }
            bench.press(TURNS);
            bench.sent(&[if was_lit { "2 on 77" } else { "2 on 200" }]);
            bench.sees(&[2], DARK);
            bench.press(key);
            bench.has_heard_everything();
            later(&bench, AT_REST + 2 * SECOND);
            while bench.next_soon().is_some() {}
            shows(&bench, (DARK, DARK), 2 * AT_REST);
            bench.press(TURNS);
            bench.sent(&[expected[0]]);
            later(&bench, 2 * AT_REST + SECOND);
            bench.sent(&[expected[1]]);
        }
    }
}

#[test]
fn a_third_press_remembers_a_room_as_it_burnt_before_its_night_light() {
    let bench = lit_house(vec![as_it_was(shows_the_way(room(HALL))), as_it_was(room(BATH))]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.burn_at(&[(1, 20), (2, 77)]);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (&[1], DARK), 3 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    bench.sees(&[1, 2], DARK);
    later(&bench, 3 * SECOND + SECOND / 2);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 5 * SECOND);
    bench.sent(&["2 off"]);
    later(&bench, 4 * SECOND + NIGHT_LIGHT);
    bench.sent(&["1 off"]);
    shows(&bench, (DARK, DARK), AT_REST);
    lights_in_turn(&bench, &["2 on 77", "1 on 120"]);
}

#[test]
fn a_room_a_hand_put_out_at_its_night_light_was_not_put_out_by_its_master() {
    for (lit, expected) in [(&[1, 2][..], &["2 on 77", "1 on 200"][..]), (&[2][..], &["2 on 77"][..])] {
        let bench = lit_house(vec![as_it_was(shows_the_way(room(HALL))), as_it_was(room(BATH))]);
        shows(&bench, (lit, DARK), 2 * SECOND);
        bench.press(TURNS);
        bench.sent(&["1 on 20"]);
        later(&bench, 3 * SECOND);
        bench.sent(&["2 off"]);
        moves(&bench, 1, PowerState::Off, RuntimeSource::Sniffer);
        shows(&bench, (DARK, DARK), AT_REST);
        lights_in_turn(&bench, expected);
    }
}

fn house_with_a_shared_light(rows: Vec<MasterRow>, shared: RoomRow) -> Bench {
    let mut bench = house_with(&floor(rows));
    let with = ComesOnWith { own: true, others: vec![Link { source: LightSource::Room(KITCHEN), when: LinkTime::Always }] };
    let hall = with_a_night("Hall", 1).rows.into_iter().chain([RoomRow { with, ..shared }]).collect();
    bench.save(HALL, &Room { rows: hall, ..room_of("Hall", 0, &[]) });
    bench.bind(NIGHT, KITCHEN, RoomVerb::Toggle);
    bench.burn_at(&[(1, 120), (SHARED, 90)]);
    bench
}

#[test]
fn a_room_put_back_leaves_the_light_its_neighbour_lit_on_the_way() {
    let bench = house_with_a_shared_light(vec![as_it_was(room(HALL)), room(BATH), light(lamp(40))], row(lamp(SHARED)));
    shows(&bench, (&[1, 2, 40], DARK), SECOND);
    bench.press(NIGHT);
    bench.sent(&["3 on 200"]);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    shows(&bench, (&[2, 3, 40], DARK), 2 * SECOND);
    let told = [bench.next(), bench.next()].map(Option::unwrap_or_default);
    assert!(told.contains(&"2 off".to_owned()) && told.contains(&"9 on 200".to_owned()), "{told:?}");
    bench.sees(&[3, SHARED, 40], DARK);
    later(&bench, 2 * SECOND + SECOND / 2);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    later(&bench, 4 * SECOND);
    bench.sent(&["1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn a_light_a_neighbour_lit_and_put_out_on_the_way_does_not_come_back_with_the_room() {
    let bench = house_with_a_shared_light(vec![as_it_was(room(HALL)), light(lamp(40)), light(lamp(41))], row(lamp(SHARED)));
    shows(&bench, (&[1, 40, 41], DARK), SECOND);
    bench.press(NIGHT);
    bench.sent(&["3 on 200"]);
    shows(&bench, (&[1, 3, 40, 41], DARK), 2 * SECOND);
    bench.sent(&["9 on 200"]);
    shows(&bench, (&[1, 3, SHARED, 40, 41], DARK), 4 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    bench.sees(&[3, SHARED, 40, 41], DARK);
    bench.press(NIGHT);
    bench.sent(&["3 off"]);
    shows(&bench, (&[SHARED, 40, 41], DARK), 5 * SECOND);
    let told = [bench.next(), bench.next()].map(Option::unwrap_or_default);
    assert!(told.contains(&"40 off".to_owned()) && told.contains(&"9 off".to_owned()), "{told:?}");
    bench.sees(&[41], DARK);
    bench.press(TURNS);
    bench.sent(&["40 on"]);
    later(&bench, 6 * SECOND);
    bench.sent(&["1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn a_night_light_leaves_the_light_of_a_neighbour_as_it_burns() {
    let bench = house_with_a_shared_light(vec![shows_the_way(room(HALL))], RoomRow { night: Some(20), ..row(lamp(SHARED)) });
    shows(&bench, (&[1], DARK), SECOND);
    bench.press(NIGHT);
    bench.sent(&["3 on 200"]);
    shows(&bench, (&[1, 3], DARK), 2 * SECOND);
    bench.sent(&["9 on 200"]);
    shows(&bench, (&[1, 3, SHARED], DARK), 4 * SECOND);
    for told in ["1 on 20", "1 on 120"] {
        bench.press(TURNS);
        bench.sent(&[told]);
        bench.sent_no_more();
    }
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 4 * SECOND + NIGHT_LIGHT);
    bench.sent(&["1 off"]);
    bench.sent_no_more();
}

#[test]
fn at_night_a_press_back_goes_by_the_night_column_where_nothing_was_read() {
    let mut bench = lit_house(vec![room(HALL), room(BATH)]);
    let own = row(RoomTarget::Channel(CHANNEL));
    let channel = RoomRow { usual: Some(180), night: Some(30), ..own };
    bench.save(HALL, &Room { rows: vec![channel, RoomRow { night: Some(25), ..row(lamp(1)) }], ..room_of("Hall", 0, &[]) });
    bench.send(NightTurnCommand { begins: true, scope: NightScope::Rooms(RoomSet::one(HALL).mask()) });
    bench.done();
    bench.burn_at(&[]);
    shows(&bench, (&[1, 2], DARK), 2 * SECOND);
    channel_lit(&bench, true);
    bench.press(TURNS);
    bench.sent(&["1 off", &format!("channel {CHANNEL} off")]);
    bench.press(TURNS);
    bench.sent(&[&format!("channel {CHANNEL} on 30"), "1 on 25"]);
}

#[test]
fn a_room_its_master_never_lights_comes_back_only_as_it_is_known_to_have_burnt() {
    for (lit, unknown) in [(&[1, 2, 3][..], DARK), (&[1, 3], &[2])] {
        let left_dark = MasterRow { on: MasterOn::LeaveAlone, ..room(BATH) };
        let bench = lit_house(vec![room(HALL), left_dark, room(KITCHEN)]);
        shows(&bench, (lit, unknown), 2 * SECOND);
        bench.press(TURNS);
        bench.sent(&["1 off"]);
        later(&bench, 3 * SECOND);
        bench.sent(&["2 off"]);
        bench.sees(&[3], DARK);
        later(&bench, 3 * SECOND + SECOND / 2);
        bench.press(TURNS);
        if unknown.is_empty() {
            bench.sent(&["2 on 77"]);
        }
        later(&bench, 5 * SECOND);
        bench.sent(&["1 on 120"]);
        bench.sent_no_more();
    }
}

#[test]
fn a_light_a_sensor_dimmed_is_remembered_as_it_burnt_before() {
    let hall = sensed("Hall", &[1, 2], &[HALL_SENSOR]).sensed_by(vec![sensor(HALL_SENSOR)], Some(BySensor { half_light_s: 60, ..DOES }));
    let mut bench = Bench::with(&[(HALL, hall)]);
    bench.save_master(FLOOR, &floor(vec![as_it_was(light(lamp(1)))]));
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
    bench.sent(&["1 off"]);
    bench.sees(&[2], DARK);
    bench.press(TURNS);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_light_that_stands_in_a_group_of_a_room_is_lit_by_the_row_of_the_group() {
    for (night, expected) in [(false, "21 on 150"), (true, "21 on 15")] {
        let mut bench = house_with(&floor(vec![light(lamp(IN_THE_GROUP)), light(lamp(1))]));
        let group = RoomRow { usual: Some(150), night: Some(15), ..row(RoomTarget::Group { adapter_id: 0, id: GROUP }) };
        bench.save(BATH, &Room { rows: vec![group], ..room_of("Bath", 0, &[]) });
        if night {
            bench.send(NightTurnCommand { begins: true, scope: NightScope::House });
            bench.done();
        }
        shows(&bench, (DARK, DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&[if night { "1 on 20" } else { "1 on 200" }]);
        later(&bench, 2 * SECOND);
        bench.sent(&[expected]);
    }
}

#[test]
fn a_room_lit_after_one_of_its_lamps_leaves_that_lamp_as_it_is() {
    let mut bench = house_with(&Master { rows: vec![as_it_was(room(HALL)), as_it_was(light(lamp(3)))], pause_ms: 1_000, ..Master::named("Floor") });
    bench.save(KITCHEN, &room_of("Kitchen", 0, &[lamp(40)]));
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1), lamp(3)]));
    bench.burn_at(&[(1, 120), (3, 90)]);
    shows(&bench, (&[1, 3], DARK), SECOND);
    goes_dark_by(&bench, TURNS);
    bench.press(TURNS);
    bench.sent(&["3 on 90"]);
    shows(&bench, (&[3], DARK), AT_REST + SECOND);
    bench.sent(&["1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn a_good_night_leaves_the_master_that_lights_only_its_lights_outside_the_rooms() {
    let rows = || vec![light(lamp(40)), room(HALL), light(lamp(2)), light(lamp(41))];
    let lights = |key| {
        let bench = house_with(&floor(rows()));
        bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
        bench.leaves_by(LEAVES);
        shows(&bench, (DARK, DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&["41 on"]);
        bench.press(key);
        bench
    };
    let bench = lights(NIGHT);
    let told: Vec<String> = std::iter::from_fn(|| bench.next_soon()).collect();
    assert!(told.len() == 3 && told.iter().all(|told| told.ends_with("off")), "{told:?}");
    later(&bench, 3 * SECOND);
    bench.sent_no_more();
    later(&bench, 4 * SECOND);
    bench.sent(&["40 on"]);
    let bench = lights(LEAVES);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_night_a_hand_asked_for_on_the_way_outlives_a_press_back() {
    for (by_hand, stays) in [(true, true), (false, false)] {
        let house_at_night = |bench: &Bench| bench.store.night().view.house.begun.is_some();
        let bench = house_with(&Master { night: MasterNight::WholeHouse, ..floor(vec![light(lamp(40)), room(HALL), light(lamp(41))]) });
        bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
        bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
        bench.burn_at(&[(40, 90)]);
        shows(&bench, (&[1, 40, 41], DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&["40 off"]);
        let is_night = || !bench.store.night().rooms.is_empty();
        assert!(try_wait_until(is_night, DEADLINE));
        if by_hand {
            bench.press(NIGHT);
            while bench.next_soon().is_some() {}
        }
        bench.press(TURNS);
        bench.sent(&["40 on 90"]);
        assert!(try_wait_until(|| is_night() == stays && house_at_night(&bench) == stays, DEADLINE), "{by_hand}");
    }
}

#[test]
fn a_channel_is_remembered_until_somebody_lights_it() {
    let on = format!("channel {CHANNEL} on");
    let hall_of_a_channel = || {
        let mut bench = lit_house(vec![as_it_was(light(RoomTarget::Channel(CHANNEL))), as_it_was(room(HALL)), as_it_was(room(BATH))]);
        bench.save(KITCHEN, &room_of("Kitchen", 0, &[RoomTarget::Channel(CHANNEL)]));
        shows(&bench, (&[1], DARK), 2 * SECOND);
        goes_dark_by(&bench, TURNS);
        bench
    };
    let bench = hall_of_a_channel();
    lights_in_turn(&bench, &["1 on 120"]);
    let bench = hall_of_a_channel();
    bench.bind(NIGHT, KITCHEN, RoomVerb::On);
    bench.press(NIGHT);
    bench.sent(&[&format!("{on} 200")]);
    shows(&bench, (DARK, DARK), 2 * AT_REST);
    bench.press(TURNS);
    bench.sent(&["1 on 120"]);
    later(&bench, 2 * AT_REST + SECOND);
    bench.sent(&[&format!("{on} 200")]);
}

#[test]
fn a_memory_of_darkness_alone_is_no_memory() {
    let left_dark = MasterRow { on: MasterOn::LeaveAlone, ..room(KITCHEN) };
    let bench = lit_house(vec![left_dark, as_it_was(room(HALL)), as_it_was(room(BATH))]);
    shows(&bench, (&[2, 3], DARK), 2 * SECOND);
    goes_dark_by(&bench, TURNS);
    moves(&bench, 2, PowerState::On, RuntimeSource::Sniffer);
    moves(&bench, 2, PowerState::Off, RuntimeSource::Sniffer);
    lights_in_turn(&bench, &["2 on 200", "1 on 200"]);
}

#[test]
fn a_light_read_as_dark_stays_remembered() {
    let bench = lit_house(two_as_they_were());
    goes_dark_by(&bench, TURNS);
    moves(&bench, 1, PowerState::Off, RuntimeSource::Poller);
    lights_in_turn(&bench, &["2 on 77", "1 on 120"]);
}

#[test]
fn a_light_told_by_another_master_is_not_told_again_by_the_first() {
    let mut bench = house_with(&floor(vec![room(HALL), room(BATH)]));
    with_another_master(&mut bench, vec![MasterRow { on: MasterOn::AtLevel(40), ..light(lamp(1)) }], RoomVerb::On);
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["1 on 40"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_room_lit_by_a_master_comes_on_at_once() {
    let mut bench = house_with(&floor(vec![room(HALL)]));
    bench.save(HALL, &room_of("Hall", 5_000, &[lamp(1), lamp(4)]));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 200", "4 on 200"]);
}

#[test]
fn a_row_with_a_night_light_that_is_left_alone_afterwards_goes_dark_and_stays() {
    let row = MasterRow { off: MasterOff::NightLightFirst { seconds: NIGHT_LIGHT_S }, on: MasterOn::LeaveAlone, ..room(HALL) };
    let bench = lit_house(vec![row, room(BATH)]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    shows(&bench, (&[1], DARK), 3 * SECOND);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["2 on 200"]);
    later(&bench, SECOND + NIGHT_LIGHT - 1);
    bench.sent_no_more();
    later(&bench, SECOND + NIGHT_LIGHT);
    bench.sent(&["1 off"]);
}

#[test]
fn a_key_that_only_lights_lets_the_room_lit_by_a_master_go_on() {
    let mut bench = house_with(&floor(vec![room(HALL)]));
    bench.save(HALL, &room_of("Hall", PAUSE, &(11..=22).map(lamp).collect::<Vec<_>>()));
    bench.press(ONLY_LIGHTS);
    (11..=18).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
    bench.press(ONLY_ON);
    later(&bench, A_TURN);
    (19..=22).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
    bench.sent_no_more();
}

#[test]
fn a_key_that_only_lights_brings_a_room_coming_back_as_it_was_to_its_table() {
    let every: Vec<u8> = (11..=19).collect();
    let mut bench = house_with(&floor(vec![as_it_was(room(HALL))]));
    bench.save(HALL, &room_of("Hall", 0, &every.iter().copied().map(lamp).collect::<Vec<_>>()));
    bench.burn_at(&every.iter().map(|id| (*id, 120)).collect::<Vec<_>>());
    shows(&bench, (&every, DARK), SECOND);
    goes_dark_by(&bench, TURNS);
    bench.press(ONLY_LIGHTS);
    (11..=18).for_each(|id| bench.sent(&[&format!("{id} on 120")]));
    bench.press(ONLY_ON);
    later(&bench, AT_REST + A_TURN);
    (11..=18).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
}
