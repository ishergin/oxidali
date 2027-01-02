use std::sync::atomic::Ordering;
use std::time::Duration;

use dali2rust_contracts::msg::{DaliTargetScope, PowerState, RoomDeleteCommand, RoomVerb, RuntimeSource};
use dali2rust_domain::rooms::masters::{Master, MasterRow, MasterTarget, FIRST_MASTER_ID};
use dali2rust_domain::rooms::night::{NightBegins, NightReadPort, OwnNight};
use dali2rust_domain::rooms::sensors::BySensor;
use dali2rust_domain::rooms::together::{ComesOnWith, LightSource, Link, LinkTime};
use dali2rust_domain::rooms::{Room, RoomRow, RoomTarget, WHOLE_HOUSE};
use dali2rust_test_support::{remains_false_for, try_wait_until};

use bench::sensing::{later, moves, sees, sensed, sensor, shows, DARK, DOES, EMPTY_FOR, HALL_SENSOR, MINUTE, SECOND};
use bench::{lamp, room_of, row, Bench, A_TURN, BATH, CHANNEL, DEADLINE, HALL, ONLY_OFF, PAUSE, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const SHARED: u8 = 5;
const KEY_OF_THE_BATH: u8 = 7;
const NIGHT_OF_THE_HOUSE: u8 = 8;
const OFF_IN_THE_BATH: u8 = 9;
const NIGHT_OF_THE_HALL: u8 = 10;
const MASTER_OF_THE_BATH: u8 = 11;
const STEPS_AT_ONCE: usize = 8;
const HALF_S: u8 = 60;
const A_FEW_TURNS: usize = 50;
const SHORT_OF_A_LOOK: Duration = Duration::from_millis(300);
const LOOKS_ANYWAY: u64 = 5 * SECOND;
const ELEVEN: u64 = 1_782_259_200_000 + 23 * 60 * MINUTE;
const SOON: u64 = 200;
const TEN_MINUTES: u64 = 10 * MINUTE;

fn led_by(source: LightSource, when: LinkTime) -> RoomRow {
    let with = ComesOnWith { own: true, others: vec![Link { source, when }] };
    RoomRow { with, ..row(lamp(SHARED)) }
}

fn bath(shared: RoomRow) -> Room {
    Room { rows: vec![row(lamp(4)), shared], pause_ms: PAUSE, ..Room::named("Bath") }
}

fn house_of(hall: Room, shared: RoomRow) -> Bench {
    let bench = Bench::with(&[(HALL, hall), (BATH, bath(shared))]);
    bench.bind(KEY_OF_THE_BATH, BATH, RoomVerb::Toggle);
    shows(&bench, (DARK, DARK), SECOND);
    bench
}

fn house() -> Bench {
    house_of(room_of("Hall", PAUSE, &[lamp(1), lamp(2)]), led_by(LightSource::Room(HALL), LinkTime::Always))
}

fn lit_with_the_hall() -> Bench {
    let bench = house();
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    later(&bench, SECOND + SOON);
    bench.sent(&["5 on 200"]);
    bench.sees(&[1, SHARED], DARK);
    later(&bench, 3 * SECOND);
    bench.sent(&["2 on 200"]);
    shows(&bench, (&[1, 2, SHARED], DARK), 4 * SECOND);
    bench
}

#[test]
fn a_light_comes_on_after_the_first_step_of_its_source_and_goes_out_after_the_last() {
    let bench = lit_with_the_hall();
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    shows(&bench, (&[1, SHARED], DARK), 4 * SECOND + 500);
    bench.sent_no_more();
    later(&bench, 6 * SECOND);
    bench.sent(&["1 off"]);
    shows(&bench, (&[SHARED], DARK), 7 * SECOND);
    bench.sent(&["5 off"]);
    bench.sent_no_more();
}

fn lit_by_the_bath_and_then_by_the_hall() -> Bench {
    let bench = house();
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["4 on 200"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["5 on 200"]);
    shows(&bench, (&[4, SHARED], DARK), 2 * SECOND + SOON);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.sees(&[1, 4, SHARED], DARK);
    later(&bench, 4 * SECOND);
    bench.sent(&["2 on 200"]);
    bench
}

#[test]
fn a_master_that_puts_a_room_out_leaves_the_light_to_the_neighbour_until_that_one_goes_out() {
    for mut bench in [lit_with_the_hall(), lit_by_the_bath_and_then_by_the_hall()] {
        let rows = vec![MasterRow::of(MasterTarget::Room(BATH))];
        bench.save_master(FIRST_MASTER_ID, &Master { rows, ..Master::named("Upstairs") });
        bench.bind(MASTER_OF_THE_BATH, FIRST_MASTER_ID, RoomVerb::Toggle);
        shows(&bench, (&[1, 2, 4, SHARED], DARK), 5 * SECOND);
        bench.press(MASTER_OF_THE_BATH);
        bench.sent(&["4 off"]);
        shows(&bench, (&[1, 2, SHARED], DARK), 6 * SECOND);
        bench.sent_no_more();
        bench.press(TOGGLE);
        bench.sent(&["2 off"]);
        later(&bench, 8 * SECOND);
        bench.sent(&["1 off"]);
        shows(&bench, (&[SHARED], DARK), 9 * SECOND);
        bench.sent(&["5 off"]);
    }
}

#[test]
fn a_master_that_only_puts_out_leaves_the_light_a_neighbour_asks_for() {
    let mut bench = lit_with_the_hall();
    bench.save_master(FIRST_MASTER_ID, &Master { rows: vec![MasterRow::of(MasterTarget::Room(BATH))], ..Master::named("Upstairs") });
    bench.bind(MASTER_OF_THE_BATH, FIRST_MASTER_ID, RoomVerb::Off);
    bench.press(MASTER_OF_THE_BATH);
    bench.sent(&["4 off"]);
    later(&bench, 6 * SECOND);
    bench.sent_no_more();
}

#[test]
fn a_light_asked_for_anew_is_taken_out_of_the_pass_that_puts_its_room_out() {
    let bench = house();
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["4 on 200"]);
    later(&bench, 2 * SECOND);
    bench.sent(&["5 on 200"]);
    shows(&bench, (&[4, SHARED], DARK), 3 * SECOND);
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["5 off"]);
    shows(&bench, (&[4], DARK), 3 * SECOND + 500);
    moves(&bench, 1, PowerState::On, RuntimeSource::Rooms);
    bench.sees(&[1, 4], &[]);
    later(&bench, 3 * SECOND + 700);
    bench.sent(&["5 on 200"]);
    later(&bench, 5 * SECOND);
    bench.sent(&["4 off"]);
    bench.sent_no_more();
}

#[test]
fn a_light_asked_for_before_its_turn_to_go_out_burns_on() {
    let shared = led_by(LightSource::Room(HALL), LinkTime::Always);
    let bath = Room { rows: vec![shared, row(lamp(4))], pause_ms: PAUSE, ..Room::named("Bath") };
    let bench = Bench::with(&[(HALL, room_of("Hall", PAUSE, &[lamp(1), lamp(2)])), (BATH, bath)]);
    bench.bind(KEY_OF_THE_BATH, BATH, RoomVerb::Toggle);
    shows(&bench, (&[4, SHARED], DARK), SECOND);
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["4 off"]);
    moves(&bench, 1, PowerState::On, RuntimeSource::Rooms);
    shows(&bench, (&[1, SHARED], DARK), SECOND + SOON);
    bench.sent(&["5 on 200"]);
    later(&bench, 4 * SECOND);
    bench.sent_no_more();
}

#[test]
fn the_controller_that_only_listens_tells_no_light_and_takes_what_it_finds_as_it_is() {
    let bench = house();
    bench.holds_the_wire(false);
    shows(&bench, (&[1], DARK), 2 * SECOND);
    bench.sent_no_more();
    bench.holds_the_wire(true);
    shows(&bench, (&[1], DARK), 4 * SECOND);
    bench.sent_no_more();
    shows(&bench, (&[1, SHARED], DARK), 6 * SECOND);
    shows(&bench, (&[SHARED], DARK), 8 * SECOND);
    bench.sent_no_more();
}

#[test]
fn only_a_hand_that_puts_the_light_out_holds_the_sensors_of_the_source_back() {
    let lit = &["5 on 200"][..];
    for (source, then) in [(RuntimeSource::Hcl, lit), (RuntimeSource::Poller, lit), (RuntimeSource::Rooms, lit), (RuntimeSource::Sniffer, &[])] {
        let bench = house_of(sensed("Hall", &[1], &[HALL_SENSOR]), led_by(LightSource::Room(HALL), LinkTime::Always));
        sees(&bench, HALL, HALL_SENSOR, true);
        bench.sent(&["1 on 200"]);
        shows(&bench, (&[1], DARK), 2 * SECOND);
        bench.sent(&["5 on 200"]);
        shows(&bench, (&[1, SHARED], DARK), 3 * SECOND);
        sees(&bench, HALL, HALL_SENSOR, false);
        later(&bench, 3 * SECOND + EMPTY_FOR - MINUTE);
        moves(&bench, SHARED, PowerState::Off, source);
        shows(&bench, (&[1], DARK), 4 * SECOND + EMPTY_FOR - MINUTE);
        later(&bench, 4 * SECOND + EMPTY_FOR);
        bench.sent(&["1 off"]);
        shows(&bench, (DARK, DARK), 5 * SECOND + EMPTY_FOR);
        sees(&bench, HALL, HALL_SENSOR, true);
        bench.sent(&["1 on 200"]);
        shows(&bench, (&[1], DARK), 6 * SECOND + EMPTY_FOR);
        bench.sent(then);
        bench.sent_no_more();
    }
}

#[test]
fn the_controller_that_only_listens_takes_its_time() {
    let bench = house();
    bench.holds_the_wire(false);
    later(&bench, 5 * SECOND);
    bench.has_heard_everything();
    let turns = || bench.seen.turns.load(Ordering::Relaxed);
    let before = turns();
    assert!(remains_false_for(|| turns() > before + A_FEW_TURNS, SHORT_OF_A_LOOK), "it looks without a pause");
}

#[test]
fn a_hand_of_another_master_puts_the_light_out_until_the_source_comes_on_anew() {
    let bench = lit_with_the_hall();
    moves(&bench, SHARED, PowerState::Off, RuntimeSource::Sniffer);
    shows(&bench, (&[1, 2], DARK), 5 * SECOND);
    shows(&bench, (&[1], DARK), 6 * SECOND);
    bench.sent_no_more();
    shows(&bench, (DARK, DARK), 7 * SECOND);
    shows(&bench, (&[1], DARK), 8 * SECOND);
    bench.sent(&["5 on 200"]);
}

#[test]
fn a_channel_leads_a_light_and_is_asked_for() {
    let bench = house_of(room_of("Hall", PAUSE, &[lamp(1)]), led_by(LightSource::Light(RoomTarget::Channel(CHANNEL)), LinkTime::Always));
    bench.seen.sight.lock().expect("sight lock").lit_channels = vec![CHANNEL];
    bench.looks_at(3 * SECOND);
    bench.sent(&["5 on 200"]);
    let asked = bench.seen.asked.lock().expect("asked lock").clone();
    assert_eq!(asked, [CHANNEL]);
}

#[test]
fn a_light_of_the_neighbour_does_not_hold_the_night_of_the_bedroom_off() {
    let bedroom = Room { night: NightBegins::ByItself(OwnNight::default()), ..bath(led_by(LightSource::Room(HALL), LinkTime::Always)) };
    let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bedroom)]);
    bench.bind(KEY_OF_THE_BATH, BATH, RoomVerb::Toggle);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    shows(&bench, (&[4], DARK), LOOKS_ANYWAY);
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["4 off"]);
    shows(&bench, (DARK, DARK), 2 * LOOKS_ANYWAY);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    later(&bench, 2 * LOOKS_ANYWAY + SOON);
    bench.sent(&["5 on 200"]);
    shows(&bench, (&[1, SHARED], DARK), 3 * LOOKS_ANYWAY);
    bench.looks_at(3 * LOOKS_ANYWAY + 3 * MINUTE);
    let nights = || bench.store.night().rooms.iter().collect::<Vec<_>>();
    assert!(try_wait_until(|| nights() == [BATH], DEADLINE), "{:?}", bench.store.night());
}

#[test]
fn a_light_a_neighbour_lit_for_a_moment_does_not_put_the_night_of_the_bedroom_off() {
    const WENT_DARK: u64 = 2 * LOOKS_ANYWAY;
    const A_MINUTE_BEFORE: u64 = WENT_DARK + 2 * MINUTE;
    let bedroom = Room { night: NightBegins::ByItself(OwnNight::default()), ..bath(led_by(LightSource::Room(HALL), LinkTime::Always)) };
    let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bedroom)]);
    bench.bind(KEY_OF_THE_BATH, BATH, RoomVerb::Toggle);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    shows(&bench, (&[4], DARK), LOOKS_ANYWAY);
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["4 off"]);
    shows(&bench, (DARK, DARK), WENT_DARK);
    bench.looks_at(A_MINUTE_BEFORE);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    later(&bench, A_MINUTE_BEFORE + SOON);
    bench.sent(&["5 on 200"]);
    moves(&bench, SHARED, PowerState::On, RuntimeSource::Rooms);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    later(&bench, A_MINUTE_BEFORE + 2 * SOON);
    bench.sent(&["5 off"]);
    moves(&bench, SHARED, PowerState::Off, RuntimeSource::Rooms);
    later(&bench, A_MINUTE_BEFORE + 3 * SOON);
    bench.looks_at(A_MINUTE_BEFORE + LOOKS_ANYWAY);
    bench.looks_at(WENT_DARK + 3 * MINUTE + LOOKS_ANYWAY);
    let is_night = || bench.store.night().rooms.contains(BATH);
    assert!(try_wait_until(is_night, DEADLINE), "{:?}", bench.store.night());
}

#[test]
fn a_key_that_puts_the_source_out_ends_the_ten_minutes_its_sensors_left() {
    let bench = house_of(sensed("Hall", &[1], &[HALL_SENSOR]), led_by(LightSource::Room(HALL), LinkTime::Always));
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200"]);
    shows(&bench, (&[1], DARK), 2 * SECOND);
    bench.sent(&["5 on 200"]);
    shows(&bench, (&[1, SHARED], DARK), 3 * SECOND);
    sees(&bench, HALL, HALL_SENSOR, false);
    later(&bench, 4 * SECOND + EMPTY_FOR);
    bench.sent(&["1 off"]);
    shows(&bench, (&[SHARED], DARK), 5 * SECOND + EMPTY_FOR);
    bench.sent_no_more();
    bench.press(ONLY_OFF);
    bench.sent(&["1 off"]);
    later(&bench, 6 * SECOND + EMPTY_FOR);
    bench.sent(&["5 off"]);
}

#[test]
fn the_night_of_the_source_puts_out_at_once_what_a_key_would_leave_for_ten_minutes() {
    let sleeps = |room: Room| Room { night: NightBegins::ByItself(OwnNight::default()), ..room };
    for (key, then) in [(NIGHT_OF_THE_HALL, &["5 off"][..]), (ONLY_OFF, &[])] {
        let shared = RoomRow { night: Some(20), ..led_by(LightSource::Room(HALL), LinkTime::AtNight) };
        let bench = Bench::with(&[(HALL, sleeps(room_of("Hall", 0, &[lamp(1)]))), (BATH, sleeps(bath(shared)))]);
        bench.bind(NIGHT_OF_THE_HALL, HALL, RoomVerb::GoodNight);
        bench.bind(NIGHT_OF_THE_HOUSE, BATH, RoomVerb::GoodNight);
        shows(&bench, (DARK, DARK), SECOND);
        bench.press(NIGHT_OF_THE_HOUSE);
        bench.sent(&["5 off", "4 off"]);
        bench.press(TOGGLE);
        bench.sent(&["1 on 200"]);
        shows(&bench, (&[1], DARK), 7 * SECOND);
        bench.sent(&["5 on 20"]);
        shows(&bench, (&[1, SHARED], DARK), 8 * SECOND);
        bench.press(key);
        bench.sent(&["1 off"]);
        shows(&bench, (&[SHARED], DARK), 9 * SECOND);
        bench.sent(then);
        bench.sent_no_more();
    }
}

#[test]
fn a_hand_in_another_room_takes_nothing_from_the_lights_that_wait_for_their_turn() {
    const CORRIDOR: u8 = 3;
    let shared: Vec<u8> = (10..20).collect();
    let rows = |id: &u8| RoomRow { target: lamp(*id), ..led_by(LightSource::Room(HALL), LinkTime::Always) };
    let bath = Room { rows: shared.iter().map(rows).collect(), ..Room::named("Bath") };
    let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bath), (CORRIDOR, room_of("Corridor", 0, &[lamp(30)]))]);
    bench.bind(OFF_IN_THE_BATH, CORRIDOR, RoomVerb::Off);
    shows(&bench, (DARK, DARK), SECOND);
    for (hall, told, after) in [(&[1][..], "on 200", 2 * SECOND), (DARK, "off", 4 * SECOND)] {
        let lit: Vec<u8> = if told == "off" { shared.clone() } else { hall.to_vec() };
        shows(&bench, (&lit, DARK), after);
        let first: Vec<String> = (0..STEPS_AT_ONCE).map_while(|_| bench.next()).collect();
        bench.press(OFF_IN_THE_BATH);
        later(&bench, after + SOON);
        later(&bench, after + 2 * SOON);
        let rest: Vec<String> = (0..=shared.len() - STEPS_AT_ONCE).map_while(|_| bench.next()).collect();
        let of_the_shared = first.iter().chain(&rest).filter(|one| **one != "30 off");
        let expected: Vec<String> = shared.iter().map(|id| format!("{id} {told}")).collect();
        assert_eq!(of_the_shared.cloned().collect::<Vec<_>>(), expected);
        bench.sent_no_more();
    }
}

#[test]
fn a_light_that_waits_for_its_turn_is_not_lit_once_it_is_put_out() {
    let shared: Vec<u8> = (10..20).collect();
    let rows = |id: &u8| RoomRow { target: lamp(*id), ..led_by(LightSource::Room(HALL), LinkTime::Always) };
    for (key, dark) in [(NIGHT_OF_THE_HOUSE, shared.len() + 1), (OFF_IN_THE_BATH, shared.len())] {
        let bath = Room { rows: shared.iter().map(rows).collect(), ..Room::named("Bath") };
        let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bath)]);
        bench.bind(NIGHT_OF_THE_HOUSE, WHOLE_HOUSE, RoomVerb::GoodNight);
        bench.bind(OFF_IN_THE_BATH, BATH, RoomVerb::Off);
        shows(&bench, (DARK, DARK), SECOND);
        shows(&bench, (&[1], DARK), 2 * SECOND);
        let lit: Vec<String> = shared.iter().take(STEPS_AT_ONCE).map(|id| format!("{id} on 200")).collect();
        bench.sent(&lit.iter().map(String::as_str).collect::<Vec<_>>());
        bench.press(key);
        (1..4).for_each(|turn| later(&bench, 2 * SECOND + turn * SOON));
        let told: Vec<String> = (0..dark).map_while(|_| bench.next()).collect();
        assert!(told.len() == dark && told.iter().all(|told| told.ends_with("off")), "{told:?}");
        bench.sent_no_more();
    }
}

#[test]
fn a_second_press_puts_out_what_a_neighbour_lit_meanwhile() {
    let shared = led_by(LightSource::Room(HALL), LinkTime::Always);
    let bath = Room { rows: vec![row(lamp(4)), shared, row(lamp(3))], pause_ms: PAUSE, ..Room::named("Bath") };
    let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bath)]);
    bench.bind(OFF_IN_THE_BATH, BATH, RoomVerb::Off);
    shows(&bench, (&[3, 4, SHARED], DARK), SECOND);
    bench.press(OFF_IN_THE_BATH);
    bench.sent(&["3 off"]);
    shows(&bench, (&[1, 4, SHARED], DARK), SECOND + SOON);
    bench.sent(&["5 on 200"]);
    bench.press(OFF_IN_THE_BATH);
    bench.sent(&["5 off"]);
    later(&bench, 4 * SECOND);
    bench.sent(&["4 off", "3 off"]);
    bench.sent_no_more();
}

#[test]
fn the_half_light_of_a_room_leaves_the_light_a_neighbour_asked_for() {
    let mut bath = sensed("Bath", &[4], &[HALL_SENSOR]);
    bath.rows.push(led_by(LightSource::Room(HALL), LinkTime::Always));
    let bath = bath.sensed_by(vec![sensor(HALL_SENSOR)], Some(BySensor { half_light_s: HALF_S, ..DOES }));
    let bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bath)]);
    sees(&bench, BATH, HALL_SENSOR, true);
    bench.sent(&["4 on 200", "5 on 200"]);
    shows(&bench, (&[1, 4, SHARED], DARK), SECOND);
    bench.burn_at(&[(1, 200), (4, 200), (SHARED, 200)]);
    shows(&bench, (&[1, 4, SHARED], DARK), 2 * SECOND);
    sees(&bench, BATH, HALL_SENSOR, false);
    later(&bench, 3 * SECOND + EMPTY_FOR);
    bench.sent(&["4 on 175"]);
    later(&bench, 4 * SECOND + EMPTY_FOR + u64::from(HALF_S) * SECOND);
    bench.sent(&["4 off"]);
    shows(&bench, (&[1, SHARED], DARK), 6 * SECOND + EMPTY_FOR + u64::from(HALF_S) * SECOND);
    bench.sent_no_more();
    shows(&bench, (&[SHARED], DARK), 8 * SECOND + EMPTY_FOR + u64::from(HALF_S) * SECOND);
    bench.sent(&["5 off"]);
}

#[test]
fn a_source_saved_over_a_burning_light_starts_no_count() {
    let mut bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, bath(row(lamp(SHARED))))]);
    shows(&bench, (&[SHARED], DARK), SECOND);
    let shared = led_by(LightSource::Room(HALL), LinkTime::Always);
    let with = ComesOnWith { own: false, ..shared.with.clone() };
    bench.save(BATH, &bath(RoomRow { with, ..shared }));
    shows(&bench, (&[SHARED], DARK), 2 * SECOND);
    shows(&bench, (&[SHARED], DARK), 3 * SECOND + TEN_MINUTES);
    bench.sent_no_more();
}

#[test]
fn a_light_that_could_not_be_put_out_is_led_by_its_room_again() {
    let bench = house_of(room_of("Hall", 0, &[lamp(1)]), led_by(LightSource::Room(HALL), LinkTime::Always));
    shows(&bench, (&[1], DARK), 2 * SECOND);
    bench.sent(&["5 on 200"]);
    shows(&bench, (&[1, SHARED], DARK), 3 * SECOND);
    shows(&bench, (&[SHARED], DARK), 4 * SECOND);
    bench.sent(&["5 off"]);
    bench.failed(DaliTargetScope::VirtualLamp, SHARED);
    later(&bench, 5 * SECOND);
    bench.press(KEY_OF_THE_BATH);
    bench.sent(&["5 off"]);
    bench.sent_no_more();
}

#[test]
fn a_room_its_sensor_puts_out_leaves_the_light_of_the_neighbour() {
    let mut bath = sensed("Bath", &[4], &[HALL_SENSOR]);
    bath.rows.push(led_by(LightSource::Room(HALL), LinkTime::Always));
    let bench = Bench::with(&[(HALL, room_of("Hall", PAUSE, &[lamp(1)])), (BATH, bath)]);
    shows(&bench, (&[1], DARK), SECOND);
    bench.sent(&["5 on 200"]);
    shows(&bench, (&[1, SHARED], DARK), 2 * SECOND);
    sees(&bench, BATH, HALL_SENSOR, true);
    bench.sent(&["5 on 200", "4 on 200"]);
    shows(&bench, (&[1, 4, SHARED], DARK), 3 * SECOND);
    sees(&bench, BATH, HALL_SENSOR, false);
    later(&bench, 4 * SECOND + EMPTY_FOR);
    bench.sent(&["4 off"]);
    shows(&bench, (&[1, SHARED], DARK), 5 * SECOND + EMPTY_FOR);
    bench.sent_no_more();
    shows(&bench, (&[SHARED], DARK), 6 * SECOND + EMPTY_FOR);
    bench.sent(&["5 off"]);
}

fn twelve_that_come_on_with_the_hall() -> (Bench, Room) {
    let with_the_hall = || ComesOnWith { own: true, others: vec![Link { source: LightSource::Room(HALL), when: LinkTime::Always }] };
    let rows = (30..42).map(|id| RoomRow { with: with_the_hall(), ..row(lamp(id)) }).collect();
    let bath = Room { rows, ..Room::named("Bath") };
    let bench = Bench::with(&[(HALL, room_of("Hall", PAUSE, &[lamp(1)])), (BATH, bath.clone())]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    later(&bench, SECOND);
    (30..38).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
    (bench, bath)
}

#[test]
fn a_deleted_room_lights_no_more_of_what_comes_on_with_another() {
    let (mut bench, bath) = twelve_that_come_on_with_the_hall();
    bench.send(RoomDeleteCommand { room_id: BATH, seen_revision: bath.revision() });
    bench.done();
    later(&bench, 2 * SECOND);
    bench.sent_no_more();
}

#[test]
fn a_lamp_turned_by_hand_before_it_came_on_with_another_is_left_to_the_hand() {
    let (bench, _) = twelve_that_come_on_with_the_hall();
    moves(&bench, 40, PowerState::Off, RuntimeSource::Api);
    later(&bench, SECOND + A_TURN);
    bench.sent(&["38 on 200", "39 on 200", "41 on 200"]);
    bench.sent_no_more();
}
