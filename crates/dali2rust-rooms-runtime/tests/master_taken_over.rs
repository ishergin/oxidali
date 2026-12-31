use dali2rust_contracts::msg::{NightScope, NightTurnCommand, PowerState, RoomVerb, RuntimeSource};
use dali2rust_domain::rooms::masters::{Master, MasterNight, MasterOff, MasterOn, MasterRow};
use dali2rust_domain::rooms::night::{NightBegins, NightReadPort, OwnNight, RoomSet};
use dali2rust_domain::rooms::together::{ComesOnWith, LightSource, Link, LinkTime};
use dali2rust_domain::rooms::{Room, RoomRow, RoomTarget, WHOLE_HOUSE};
use dali2rust_test_support::try_wait_until;

use bench::masters::{
    as_it_was, floor, goes_dark_by, house_with, light, lit_house, room, shows_the_way, three_rooms, with_a_night, AT_REST, ELEVEN, EVERY, HOUSE,
    KITCHEN, LEAVES, NIGHT, NIGHT_LIGHT_S, ONLY_LIGHTS, ONLY_PUTS_OUT, TURNS, TURNS_THE_HOUSE,
};
use bench::sensing::{later, moves, shows, DARK, SECOND};
use bench::{lamp, room_of, row, Bench, BATH, CHANNEL, DEADLINE, HALL};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const NIGHT_LIGHT: u64 = NIGHT_LIGHT_S as u64 * SECOND;
const LIGHTS_THE_HOUSE: u8 = 17;
const OF_THE_KITCHEN: u8 = 18;
const SHARED: u8 = 9;
const HALF: u64 = SECOND / 2;

fn with_a_house(bench: &mut Bench, rows: Vec<MasterRow>) {
    bench.save_master(HOUSE, &Master { rows, pause_ms: 1_000, ..Master::named("House") });
    bench.bind(TURNS_THE_HOUSE, HOUSE, RoomVerb::Toggle);
    bench.bind(LIGHTS_THE_HOUSE, HOUSE, RoomVerb::On);
}

fn finds(bench: &Bench, lit: &[u8], after_ms: u64) {
    later(bench, after_ms);
    bench.sees(lit, DARK);
}

fn hall_waits_for_the_house(of_the_house: MasterRow) -> Bench {
    hall_waits_among(&[1, 2], vec![as_it_was(room(BATH)), of_the_house])
}

fn hall_waits_among(lit: &[u8], rows: Vec<MasterRow>) -> Bench {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    with_a_house(&mut bench, rows);
    bench.sees(lit, DARK);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.burn_at(&[(1, 20), (2, 77)]);
    shows(&bench, (lit, DARK), 4 * SECOND);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["2 off"]);
    finds(&bench, &[1], 4 * SECOND + HALF);
    bench
}

#[test]
fn a_room_taken_over_at_its_night_light_comes_back_though_its_turn_never_came() {
    let bench = hall_waits_for_the_house(as_it_was(room(HALL)));
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["1 on 120"]);
    later(&bench, 5 * SECOND + HALF);
    bench.sent(&["2 on 77"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_room_taken_over_at_its_night_light_is_raised_by_a_key_that_only_lights() {
    for (on, expected) in [(MasterOn::AsItWas, "1 on 120"), (MasterOn::ByTheTable, "1 on 200")] {
        let bench = hall_waits_for_the_house(MasterRow { on, ..room(HALL) });
        bench.press(LIGHTS_THE_HOUSE);
        bench.sent(&[expected]);
        later(&bench, 5 * SECOND + HALF);
        bench.sent(&["2 on 77"]);
        later(&bench, AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_room_taken_over_that_the_master_never_lights_goes_out_in_its_turn() {
    let bench = hall_waits_for_the_house(MasterRow { on: MasterOn::LeaveAlone, ..room(HALL) });
    bench.press(LIGHTS_THE_HOUSE);
    bench.sent(&["2 on 77"]);
    later(&bench, 5 * SECOND);
    bench.sent(&["1 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_room_a_hand_moved_while_it_waited_for_its_turn_is_left_to_the_hand() {
    let bench = hall_waits_among(EVERY, vec![as_it_was(room(BATH)), as_it_was(room(HALL)), room(KITCHEN)]);
    moves(&bench, 1, PowerState::Off, RuntimeSource::Sniffer);
    finds(&bench, &[3], 4 * SECOND + HALF);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["2 on 77"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn one_master_pressed_again_and_again_leaves_no_room_at_its_night_light() {
    let bench = lit_house(vec![as_it_was(shows_the_way(room(BATH))), as_it_was(shows_the_way(room(HALL))), as_it_was(room(KITCHEN))]);
    bench.press(TURNS);
    bench.sent(&["2 on 20"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["1 on 20"]);
    later(&bench, 3 * SECOND);
    bench.sent(&["3 off"]);
    bench.burn_at(&[(1, 20), (2, 20)]);
    shows(&bench, (&[1, 2], DARK), 4 * SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    finds(&bench, EVERY, 4 * SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["2 on 20"]);
    later(&bench, 5 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 120"]);
    later(&bench, 6 * SECOND);
    bench.sent(&["2 on 77"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_fourth_press_lights_what_the_second_was_still_to_light() {
    for (on, level, [bath, hall]) in [(MasterOn::AsItWas, 77, ["2 on 77", "1 on 120"]), (MasterOn::ByTheTable, 200, ["2 on 200", "1 on 200"])] {
        let rows = [HALL, BATH, KITCHEN].map(|id| MasterRow { on, ..room(id) });
        let bench = lit_house(rows.to_vec());
        goes_dark_by(&bench, TURNS);
        bench.press(TURNS);
        bench.sent(&["3 on 200"]);
        later(&bench, AT_REST + SECOND);
        bench.sent(&[bath]);
        bench.burn_at(&[(2, level), (3, 200)]);
        finds(&bench, &[2, 3], AT_REST + SECOND + HALF);
        bench.press(TURNS);
        bench.sent(&["2 off"]);
        finds(&bench, &[3], AT_REST + 2 * SECOND);
        bench.press(TURNS);
        bench.sent(&[bath]);
        later(&bench, AT_REST + 3 * SECOND);
        bench.sent(&[hall]);
        later(&bench, 2 * AT_REST);
        bench.sent_no_more();
    }
}

#[test]
fn a_fourth_press_lights_a_room_its_master_never_puts_out() {
    let bench = house_with(&floor(vec![MasterRow { off: MasterOff::LeaveAlone, ..room(HALL) }, room(BATH), room(KITCHEN)]));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    finds(&bench, &[3], SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["3 off"]);
    finds(&bench, DARK, 2 * SECOND);
    bench.press(TURNS);
    for (told, at) in [("3 on 200", 3), ("2 on 200", 4), ("1 on 200", 5)] {
        bench.sent(&[told]);
        later(&bench, at * SECOND);
    }
    bench.sent_no_more();
}

#[test]
fn a_master_that_puts_out_one_lamp_of_a_room_leaves_the_rest_their_turn() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    let rows = [1, 4].map(|id| RoomRow { night: Some(20), ..row(lamp(id)) });
    bench.save(HALL, &Room { rows: rows.to_vec(), ..room_of("Hall", 0, &[]) });
    with_a_house(&mut bench, vec![light(lamp(1))]);
    finds(&bench, &[1, 4], 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "4 on 20"]);
    later(&bench, 3 * SECOND);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["1 off"]);
    shows(&bench, (&[4], DARK), 4 * SECOND);
    later(&bench, 2 * SECOND + NIGHT_LIGHT);
    bench.sent(&["4 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_key_that_only_lights_during_a_night_light_from_the_dark_keeps_the_memory() {
    for lights in [ONLY_LIGHTS, LIGHTS_THE_HOUSE] {
        let mut bench = lit_house(vec![as_it_was(shows_the_way(room(HALL))), as_it_was(room(BATH))]);
        with_a_house(&mut bench, vec![as_it_was(room(BATH))]);
        finds(&bench, &[1, 2], 2 * SECOND);
        goes_dark_by(&bench, TURNS);
        bench.press(ONLY_PUTS_OUT);
        bench.sent(&["1 on 20", "2 off"]);
        bench.burn_at(&[(1, 20)]);
        finds(&bench, &[1], AT_REST + HALF);
        bench.press(lights);
        bench.sent(&["2 on 77"]);
        if lights == LIGHTS_THE_HOUSE {
            finds(&bench, &[1, 2], AT_REST + NIGHT_LIGHT);
            bench.sent(&["1 off"]);
            finds(&bench, &[2], AT_REST + NIGHT_LIGHT + SECOND);
            bench.press(ONLY_LIGHTS);
        } else {
            later(&bench, AT_REST + SECOND + HALF);
        }
        bench.sent(&["1 on 120"]);
        bench.sent_no_more();
    }
}

#[test]
fn a_room_taken_over_in_part_is_filled_from_the_memory() {
    let mut bench = lit_house(vec![as_it_was(light(lamp(1))), as_it_was(room(KITCHEN))]);
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1), lamp(4)]));
    with_a_house(&mut bench, vec![as_it_was(room(HALL))]);
    bench.burn_at(&[(1, 120), (3, 200), (4, 90)]);
    finds(&bench, &[1, 3, 4], 2 * SECOND);
    goes_dark_by(&bench, TURNS_THE_HOUSE);
    bench.burn_at(&[(1, 60), (3, 200)]);
    shows(&bench, (&[1, 3], DARK), AT_REST + SECOND);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(&bench, AT_REST + 2 * SECOND);
    bench.sent(&["3 off"]);
    finds(&bench, DARK, AT_REST + 2 * SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    finds(&bench, &[3], AT_REST + 3 * SECOND);
    bench.press(LIGHTS_THE_HOUSE);
    bench.sent(&["1 on 60", "4 on 90"]);
    later(&bench, 2 * AT_REST);
    bench.sent_no_more();
}

fn hall_with_a_nightlight(bench: &mut Bench) {
    let small = RoomRow { usual: None, night: Some(5), is_nightlight: true, ..row(lamp(5)) };
    let rows = with_a_night("Hall", 1).rows.into_iter().chain([small]).collect();
    bench.save(HALL, &Room { rows, ..room_of("Hall", 0, &[]) });
}

#[test]
fn a_nightlight_lit_to_show_the_way_goes_out_with_the_master_that_took_the_room_over() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    hall_with_a_nightlight(&mut bench);
    with_a_house(&mut bench, vec![room(HALL)]);
    bench.sees(&[1], DARK);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "5 on 5"]);
    shows(&bench, (&[1, 5], DARK), 4 * SECOND);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["5 off", "1 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_nightlight_lit_to_show_the_way_goes_out_after_a_third_press_too() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL)), room(KITCHEN)]);
    hall_with_a_nightlight(&mut bench);
    shows(&bench, (&[1, 3], DARK), 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "5 on 5"]);
    later(&bench, 3 * SECOND);
    bench.sent(&["3 off"]);
    finds(&bench, &[1, 5], 4 * SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    finds(&bench, &[1, 3, 5], 4 * SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "5 on 5"]);
    later(&bench, 5 * SECOND + HALF);
    bench.sent(&["3 off"]);
    finds(&bench, &[1, 5], 6 * SECOND);
    later(&bench, 4 * SECOND + HALF + NIGHT_LIGHT);
    bench.sent(&["5 off", "1 off"]);
}

fn night_begins(bench: &mut Bench, room: u8) {
    bench.send(NightTurnCommand { begins: true, scope: NightScope::Rooms(RoomSet::one(room).mask()) });
    bench.done();
}

#[test]
fn a_room_its_master_never_lights_comes_back_by_the_night_at_night() {
    let mut bench = lit_house(vec![MasterRow { on: MasterOn::LeaveAlone, ..room(HALL) }, room(BATH)]);
    let channel = RoomRow { usual: Some(200), night: Some(20), ..row(RoomTarget::Channel(CHANNEL)) };
    bench.save(HALL, &Room { rows: vec![channel], ..room_of("Hall", 0, &[]) });
    night_begins(&mut bench, HALL);
    finds(&bench, &[2], 2 * SECOND);
    bench.seen.sight.lock().expect("sight lock").lit_channels = vec![CHANNEL];
    bench.press(TURNS);
    bench.sent(&[&format!("channel {CHANNEL} off")]);
    bench.press(TURNS);
    bench.sent(&[&format!("channel {CHANNEL} on 20")]);
}

#[test]
fn a_room_put_back_leaves_the_level_its_neighbour_gave_a_light_that_burnt_before() {
    let mut bench = house_with(&floor(vec![as_it_was(room(HALL)), room(BATH), light(lamp(40))]));
    let with = ComesOnWith { own: true, others: vec![Link { source: LightSource::Room(KITCHEN), when: LinkTime::Always }] };
    let hall = vec![row(lamp(1)), RoomRow { with, ..row(lamp(SHARED)) }];
    bench.save(HALL, &Room { rows: hall, ..room_of("Hall", 0, &[]) });
    bench.bind(NIGHT, KITCHEN, RoomVerb::Toggle);
    bench.burn_at(&[(1, 120), (SHARED, 90)]);
    shows(&bench, (&[1, 2, SHARED, 40], DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["9 off", "1 off"]);
    bench.press(NIGHT);
    bench.sent(&["3 on 200"]);
    shows(&bench, (&[2, 3, 40], DARK), 2 * SECOND);
    let told = [bench.next(), bench.next()].map(Option::unwrap_or_default);
    assert!(told.contains(&"2 off".to_owned()) && told.contains(&"9 on 200".to_owned()), "{told:?}");
    finds(&bench, &[3, SHARED, 40], 2 * SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    later(&bench, 4 * SECOND);
    bench.sent(&["1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn a_night_of_a_room_asked_for_on_the_way_takes_its_neighbours_from_the_master() {
    let mut bench = house_with(&Master { night: MasterNight::ItsRooms, ..floor(three_rooms()) });
    let along = OwnNight { takes_along: RoomSet::one(BATH), ..OwnNight::default() };
    bench.save(HALL, &Room { night: NightBegins::ByItself(along), ..with_a_night("Hall", 1) });
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench.bind(NIGHT, HALL, RoomVerb::GoodNight);
    shows(&bench, (EVERY, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    let at_night = |expected: &[u8]| {
        let expected: RoomSet = expected.iter().copied().collect();
        try_wait_until(|| bench.store.night().rooms == expected, DEADLINE)
    };
    assert!(at_night(&[HALL, BATH, KITCHEN]), "{:?}", bench.store.night().rooms);
    bench.press(NIGHT);
    while bench.next_soon().is_some() {}
    bench.press(TURNS);
    bench.has_heard_everything();
    assert!(at_night(&[HALL, BATH]), "{:?}", bench.store.night().rooms);
}

#[test]
fn a_light_of_no_room_that_was_still_to_be_lit_comes_on_at_its_level() {
    let at_a_level = MasterRow { on: MasterOn::AtLevel(60), ..light(lamp(40)) };
    let bench = house_with(&floor(vec![at_a_level, room(BATH)]));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    finds(&bench, &[2], SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["2 off"]);
    finds(&bench, DARK, 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    later(&bench, 3 * SECOND);
    bench.sent(&["40 on 60"]);
    bench.sent_no_more();
}

#[test]
fn a_press_that_puts_out_stops_the_light_of_a_room_its_master_never_puts_out() {
    let bench = house_with(&floor(vec![MasterRow { off: MasterOff::LeaveAlone, ..room(HALL) }, room(BATH)]));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    finds(&bench, &[2], SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["2 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_press_that_lights_leaves_burning_what_was_still_to_go_out_and_the_next_one_puts_out() {
    let left_dark = |id| MasterRow { on: MasterOn::LeaveAlone, ..room(id) };
    let bench = lit_house(vec![shows_the_way(left_dark(HALL)), room(KITCHEN), left_dark(BATH)]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["3 off"]);
    finds(&bench, &[1, 2], 2 * SECOND + HALF);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["3 on 200"]);
    finds(&bench, EVERY, 4 * SECOND);
    bench.sent_no_more();
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 5 * SECOND);
    bench.sent(&["3 off"]);
}

fn comes_to_rest(bench: &Bench, after_ms: u64) {
    later(bench, after_ms);
    while bench.next_soon().is_some() {}
    shows(bench, (DARK, DARK), after_ms + SECOND);
}

fn channel_lit(bench: &Bench) {
    bench.seen.sight.lock().expect("sight lock").lit_channels = vec![CHANNEL];
}

#[test]
fn a_channel_still_to_be_lit_stays_remembered_whichever_key_puts_out() {
    for key in [TURNS, ONLY_PUTS_OUT] {
        let bench = house_with(&floor(vec![as_it_was(light(RoomTarget::Channel(CHANNEL))), as_it_was(room(BATH))]));
        bench.burn_at(&[(2, 77)]);
        shows(&bench, (&[2], DARK), SECOND);
        channel_lit(&bench);
        goes_dark_by(&bench, TURNS);
        bench.press(TURNS);
        bench.sent(&["2 on 77"]);
        finds(&bench, &[2], AT_REST + HALF);
        bench.press(key);
        comes_to_rest(&bench, 2 * AT_REST);
        bench.press(TURNS);
        bench.sent(&["2 on 77"]);
        later(&bench, 2 * AT_REST + 2 * SECOND);
        bench.sent(&[&format!("channel {CHANNEL} on")]);
    }
}

#[test]
fn a_channel_still_to_be_lit_goes_to_the_master_that_takes_it_over() {
    let channel = || light(RoomTarget::Channel(CHANNEL));
    let mut bench = house_with(&floor(vec![channel(), room(BATH)]));
    with_a_house(&mut bench, vec![light(lamp(40)), channel()]);
    shows(&bench, (&[40], DARK), 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["40 off"]);
    later(&bench, AT_REST);
    bench.sent_no_more();
}

#[test]
fn a_channel_lit_only_to_show_the_way_stays_remembered_as_dark() {
    let mut bench = lit_house(vec![as_it_was(shows_the_way(room(HALL)))]);
    let channel = RoomRow { night: Some(30), ..row(RoomTarget::Channel(CHANNEL)) };
    bench.save(HALL, &Room { rows: with_a_night("Hall", 1).rows.into_iter().chain([channel]).collect(), ..room_of("Hall", 0, &[]) });
    shows(&bench, (&[1], DARK), 2 * SECOND);
    let shown = ["1 on 20".to_owned(), format!("channel {CHANNEL} on 30")];
    for (key, after) in [(TURNS, 1), (ONLY_PUTS_OUT, 2)] {
        bench.press(key);
        assert_eq!([bench.next(), bench.next()].map(Option::unwrap_or_default), shown);
        comes_to_rest(&bench, after * AT_REST);
    }
    bench.press(TURNS);
    bench.sent(&["1 on 120"]);
    bench.sent_no_more();
}

#[test]
fn a_light_nobody_knew_of_comes_back_at_its_own_level_and_not_at_an_older_one() {
    let bench = house_with(&floor(vec![as_it_was(light(lamp(40))), shows_the_way(room(HALL))]));
    bench.burn_at(&[(40, 90)]);
    shows(&bench, (&[40], DARK), SECOND);
    goes_dark_by(&bench, TURNS);
    shows(&bench, (DARK, &[40]), AT_REST + SECOND);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["40 off"]);
    bench.press(TURNS);
    bench.sent(&["40 on"]);
}

fn eight_lights_after(first: MasterRow) -> Bench {
    let lamps = (40..48).map(|id| light(lamp(id)));
    let mut bench = house_with(&Master { rows: std::iter::once(first).chain(lamps).collect(), ..Master::named("Garden") });
    bench.save(KITCHEN, &room_of("Kitchen", 0, &[lamp(3), RoomTarget::Channel(CHANNEL)]));
    bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
    bench.bind(OF_THE_KITCHEN, KITCHEN, RoomVerb::Off);
    bench.leaves_by(LEAVES);
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    for id in (40..48).rev() {
        bench.sent(&[&format!("{id} on")]);
    }
    bench
}

#[test]
fn a_step_that_waits_for_the_wire_is_taken_back_by_whoever_puts_its_light_out() {
    let channel = RoomTarget::Channel(CHANNEL);
    for (first, key) in [(channel, OF_THE_KITCHEN), (channel, NIGHT), (lamp(1), NIGHT), (lamp(60), LEAVES)] {
        let bench = eight_lights_after(light(first));
        bench.press(key);
        bench.has_heard_everything();
        later(&bench, AT_REST);
        let told: Vec<String> = std::iter::from_fn(|| bench.next_soon()).collect();
        assert!(told.iter().all(|told| told.ends_with("off")), "{first:?} {key}: {told:?}");
    }
}

#[test]
fn a_good_night_takes_a_channel_of_a_room_and_a_room_that_was_given_other_lamps_from_the_master() {
    for rows in [vec![light(RoomTarget::Channel(CHANNEL)), light(lamp(40))], vec![room(HALL), light(lamp(40))]] {
        let mut bench = house_with(&floor(rows));
        let mut kitchen = room_of("Kitchen", 0, &[lamp(3), RoomTarget::Channel(CHANNEL)]);
        kitchen.rows.iter_mut().for_each(|row| row.night = Some(30));
        bench.save(KITCHEN, &kitchen);
        bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
        shows(&bench, (DARK, DARK), SECOND);
        bench.press(TURNS);
        bench.sent(&["40 on"]);
        bench.save(HALL, &with_a_night("Hall", 4));
        bench.press(NIGHT);
        bench.has_heard_everything();
        later(&bench, AT_REST);
        let told: Vec<String> = std::iter::from_fn(|| bench.next_soon()).collect();
        assert!(told.iter().all(|told| told.ends_with("off")), "{told:?}");
    }
}
