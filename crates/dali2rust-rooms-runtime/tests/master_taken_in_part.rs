use dali2rust_contracts::msg::{PowerState, RoomVerb, RuntimeSource};
use dali2rust_domain::rooms::masters::{Master, MasterOff, MasterOn, MasterRow};
use dali2rust_domain::rooms::{Room, RoomRow, RoomTarget, WHOLE_HOUSE};

use bench::masters::{
    as_it_was, floor, goes_dark_by, house_with, light, lit_house, room, shows_the_way, AT_REST, FLOOR, HOUSE, KITCHEN, LEAVES, NIGHT, NIGHT_LIGHT_S,
    ONLY_LIGHTS, ONLY_PUTS_OUT, TURNS, TURNS_THE_HOUSE,
};
use bench::sensing::{later, moves, shows, DARK, SECOND};
use bench::{lamp, room_of, row, Bench, BATH, CHANNEL, GROUP, HALL};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const HALF: u64 = SECOND / 2;
const NIGHT_LIGHT: u64 = NIGHT_LIGHT_S as u64 * SECOND;
const LIGHTS_THE_HOUSE: u8 = 17;
const GARDEN: u8 = 40;

fn with_a_house(bench: &mut Bench, rows: Vec<MasterRow>) {
    bench.save_master(HOUSE, &Master { rows, pause_ms: 1_000, ..Master::named("House") });
    bench.bind(TURNS_THE_HOUSE, HOUSE, RoomVerb::Toggle);
    bench.bind(LIGHTS_THE_HOUSE, HOUSE, RoomVerb::On);
}

fn finds(bench: &Bench, lit: &[u8], after_ms: u64) {
    later(bench, after_ms);
    bench.sees(lit, DARK);
}

fn nothing_more_till_the_end(bench: &Bench) {
    later(bench, AT_REST);
    bench.sent_no_more();
}

fn a_hall_of(bench: &mut Bench, ids: &[u8]) {
    let rows = ids.iter().map(|id| RoomRow { night: Some(20), ..row(lamp(*id)) }).collect();
    bench.save(HALL, &Room { rows, ..room_of("Hall", 0, &[]) });
}

#[test]
fn a_room_that_waits_and_is_not_put_out_by_the_second_master_stays_with_the_first() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    let left = MasterRow { off: MasterOff::LeaveAlone, ..as_it_was(room(HALL)) };
    with_a_house(&mut bench, vec![room(BATH), left, room(KITCHEN)]);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["2 off"]);
    finds(&bench, &[1, 3], SECOND + HALF);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&["2 on 77"]);
    later(&bench, SECOND + NIGHT_LIGHT);
    bench.sent(&["1 off"]);
    nothing_more_till_the_end(&bench);
}

#[test]
fn a_press_back_on_the_way_lights_a_waiting_room_its_master_never_puts_out() {
    let bench = house_with(&floor(vec![MasterRow { off: MasterOff::LeaveAlone, ..room(HALL) }, room(BATH), room(KITCHEN)]));
    shows(&bench, (DARK, DARK), SECOND);
    bench.press(TURNS);
    bench.sent(&["3 on 200"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 on 200"]);
    finds(&bench, &[2, 3], 2 * SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["2 off"]);
    finds(&bench, &[3], 3 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 200"]);
    later(&bench, 4 * SECOND);
    bench.sent(&["1 on 200"]);
    nothing_more_till_the_end(&bench);
}

#[test]
fn a_room_that_waited_for_its_light_is_lit_on_the_way_back_only_whole_and_only_where_its_master_lights_it() {
    let never_lit = MasterRow { on: MasterOn::LeaveAlone, ..room(HALL) };
    let channel = RoomTarget::Channel(CHANNEL);
    let cases = [
        (room(HALL), room(HALL), &[lamp(1)][..], Some("1 on 200")),
        (room(HALL), never_lit, &[lamp(1)], None),
        (light(lamp(1)), room(HALL), &[lamp(1), lamp(4)], None),
        (light(lamp(1)), room(HALL), &[lamp(1), channel], None),
    ];
    for (waits, taken, lights, expected) in cases {
        let mut bench = house_with(&floor(vec![waits, room(BATH)]));
        bench.save(HALL, &room_of("Hall", 0, lights));
        with_a_house(&mut bench, vec![room(KITCHEN), taken, light(lamp(GARDEN))]);
        shows(&bench, (&[3, GARDEN], DARK), SECOND);
        bench.press(ONLY_LIGHTS);
        bench.sent(&["2 on 200"]);
        finds(&bench, &[2, 3, GARDEN], SECOND + HALF);
        bench.press(TURNS_THE_HOUSE);
        bench.sent(&["3 off"]);
        bench.sees(&[2, GARDEN], DARK);
        bench.press(TURNS_THE_HOUSE);
        bench.has_heard_everything();
        later(&bench, AT_REST);
        let told: Vec<String> = std::iter::from_fn(|| bench.next_soon()).collect();
        let expected: Vec<&str> = expected.into_iter().chain(["3 on 200"]).collect();
        assert_eq!(told, expected, "{waits:?} {taken:?} {lights:?}");
    }
}

#[test]
fn a_master_that_lights_one_lamp_of_a_waiting_room_takes_the_room_from_the_first() {
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    a_hall_of(&mut bench, &[1, 4]);
    with_a_house(&mut bench, vec![light(lamp(1))]);
    finds(&bench, &[1, 4], 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20", "4 on 20"]);
    bench.press(LIGHTS_THE_HOUSE);
    bench.sent(&["1 on 200"]);
    nothing_more_till_the_end(&bench);
}

#[test]
fn a_master_that_puts_out_one_lamp_of_a_room_still_to_be_lit_leaves_the_room_dark() {
    let mut bench = house_with(&floor(vec![room(HALL), room(BATH)]));
    a_hall_of(&mut bench, &[1, 4]);
    with_a_house(&mut bench, vec![light(lamp(1)), light(lamp(GARDEN))]);
    shows(&bench, (&[GARDEN], DARK), SECOND);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["2 on 200"]);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&[&format!("{GARDEN} off")]);
    nothing_more_till_the_end(&bench);
}

#[test]
fn a_lamp_nobody_knew_of_comes_back_by_the_table_only_with_a_room_taken_over_whole() {
    for (grows, expected) in [(false, &["1 on 120", "4 on 200"][..]), (true, &["1 on 120"])] {
        let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
        with_a_house(&mut bench, vec![room(BATH), as_it_was(room(HALL))]);
        a_hall_of(&mut bench, if grows { &[1] } else { &[1, 4] });
        later(&bench, 2 * SECOND);
        bench.sees(&[1, 2], &[4]);
        bench.press(TURNS);
        bench.sent(if grows { &["1 on 20"] } else { &["1 on 20", "4 on 20"] });
        a_hall_of(&mut bench, &[1, 4]);
        bench.press(TURNS_THE_HOUSE);
        bench.sent(&["2 off"]);
        bench.press(TURNS_THE_HOUSE);
        bench.sent(expected);
        later(&bench, 3 * SECOND);
        bench.sent(&["2 on 77"]);
        nothing_more_till_the_end(&bench);
    }
}

#[test]
fn a_master_that_lights_other_rooms_leaves_the_memory_of_the_waiting_ones() {
    let mut bench = lit_house(vec![as_it_was(shows_the_way(room(HALL))), as_it_was(room(BATH))]);
    with_a_house(&mut bench, vec![room(KITCHEN)]);
    finds(&bench, &[2], 2 * SECOND);
    bench.press(TURNS);
    bench.sent(&["1 on 20"]);
    later(&bench, 3 * SECOND);
    bench.sent(&["2 off"]);
    bench.press(LIGHTS_THE_HOUSE);
    bench.sent(&["3 on 200"]);
    moves(&bench, 1, PowerState::Off, RuntimeSource::Sniffer);
    shows(&bench, (&[3], DARK), 5 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    nothing_more_till_the_end(&bench);
}

#[test]
fn a_lamp_that_was_dark_before_the_night_light_goes_out_when_the_room_comes_back() {
    let mut bench = lit_house(vec![as_it_was(shows_the_way(room(HALL)))]);
    a_hall_of(&mut bench, &[1, 4]);
    later(&bench, 2 * SECOND);
    bench.sees(&[1], &[4]);
    goes_dark_by(&bench, TURNS);
    bench.press(ONLY_PUTS_OUT);
    bench.sent(&["1 on 20", "4 on 20"]);
    finds(&bench, &[1, 4], AT_REST + HALF);
    bench.press(ONLY_LIGHTS);
    bench.sent(&["4 off", "1 on 120"]);
}

#[test]
fn a_row_taken_out_of_the_list_on_the_way_back_does_not_come_back_after_the_next_press() {
    let mut bench = lit_house(vec![room(HALL), room(BATH), room(KITCHEN)]);
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["2 off"]);
    finds(&bench, &[3], 2 * SECOND + HALF);
    bench.press(TURNS);
    bench.sent(&["2 on 77"]);
    bench.save_master(FLOOR, &floor(vec![room(BATH), room(KITCHEN)]));
    finds(&bench, &[2, 3], 3 * SECOND);
    bench.press(TURNS);
    bench.sent(&["2 off"]);
    later(&bench, 4 * SECOND);
    bench.sent(&["3 off"]);
    nothing_more_till_the_end(&bench);
}

#[test]
fn a_channel_that_burnt_is_remembered_by_the_master_that_took_its_room_over() {
    let channel = RoomRow { night: Some(30), ..row(RoomTarget::Channel(CHANNEL)) };
    let mut bench = lit_house(vec![shows_the_way(room(HALL))]);
    with_a_house(&mut bench, vec![as_it_was(room(HALL)), as_it_was(room(BATH))]);
    bench.save(HALL, &Room { rows: vec![channel], ..room_of("Hall", 0, &[]) });
    let is_lit = |bench: &Bench| bench.seen.sight.lock().expect("sight lock").lit_channels = vec![CHANNEL];
    finds(&bench, DARK, 2 * SECOND);
    is_lit(&bench);
    bench.press(TURNS);
    bench.sent(&[&format!("channel {CHANNEL} on 30")]);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&[&format!("channel {CHANNEL} off")]);
    shows(&bench, (DARK, DARK), AT_REST);
    bench.press(TURNS_THE_HOUSE);
    bench.sent(&[&format!("channel {CHANNEL} on 200")]);
    later(&bench, 2 * AT_REST);
    bench.sent_no_more();
}

#[test]
fn the_steps_of_a_group_that_wait_are_taken_back_by_a_good_night_and_by_everybody_leaving() {
    for key in [NIGHT, LEAVES] {
        let lamps = (GARDEN..GARDEN + 7).map(|id| light(lamp(id)));
        let group = as_it_was(light(RoomTarget::Group { adapter_id: 0, id: GROUP }));
        let mut bench = house_with(&Master { rows: std::iter::once(group).chain(lamps).collect(), ..Master::named("Garden") });
        bench.save(KITCHEN, &room_of("Kitchen", 0, &[lamp(21), lamp(22), lamp(23)]));
        bench.bind(NIGHT, WHOLE_HOUSE, RoomVerb::GoodNight);
        bench.leaves_by(LEAVES);
        bench.burn_at(&[(20, 90), (21, 91), (22, 92), (23, 93)]);
        shows(&bench, (&[20, 21, 22, 23], DARK), SECOND);
        goes_dark_by(&bench, ONLY_PUTS_OUT);
        bench.press(TURNS);
        for id in (GARDEN..GARDEN + 7).rev() {
            bench.sent(&[&format!("{id} on")]);
        }
        bench.sent(&["20 on 90"]);
        bench.press(key);
        bench.has_heard_everything();
        later(&bench, 2 * AT_REST);
        let told: Vec<String> = std::iter::from_fn(|| bench.next_soon()).collect();
        assert!(told.iter().all(|told| told.ends_with("off")), "{key}: {told:?}");
    }
}
