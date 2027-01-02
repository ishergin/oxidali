use std::sync::atomic::Ordering;

use dali2rust_bus::{BusChannel, BusFrame};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusEventPayload, DaliLampPowerReadEvent, DaliTargetScope, IdSet, LightSetpoint, NightAdoptCommand, NightMarks, NightScope, NightSettingsSetCommand, NightTurnCommand,
    Origin, PowerState, RoomDeleteCommand, RoomLightCommand, RoomVerb, RuntimeObservation, RuntimeSource, RuntimeStateChangedEvent, SetpointDimensions,
};
use dali2rust_contracts::{rules_chain_correlation, rules_echo_correlation, CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::rooms::night::{NightBegins, NightCause, NightClock, NightReadPort, NightSettings, OwnNight};
use dali2rust_domain::rooms::{Room, RoomRow, RoomsReadPort, Sight, WHOLE_HOUSE};
use dali2rust_rooms_runtime::RoomsStore;
use dali2rust_test_support::{publish_queued, remains_false_for, try_wait_until};

use bench::sensing::later;
use bench::{lamp, lamps, room_of, row, Bench, BATH, BRIGHTER, DEADLINE, DIMMER, HALL, HOLD, LEVEL, ONLY_OFF, QUIET, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

const MINUTE: u64 = 60_000;
const A_TICK: u64 = 1_000;
const LOOKS_ANYWAY: u64 = 5_000;
const DARK_LONG_ENOUGH: u64 = 3 * MINUTE;
const WEDNESDAY: u64 = 1_782_259_200_000;
const ELEVEN: u64 = WEDNESDAY + 23 * 60 * MINUTE;
const DAY: u64 = 24 * 60 * MINUTE;
const LATE_AFTER_ELEVEN: u64 = 3 * 60 * MINUTE;
const QUIET_LONG_ENOUGH: u64 = 61 * MINUTE;
const UNTIL_NOON: u64 = 10 * 60 * MINUTE;
const NO_ONE: &[u8] = &[];
const A_FEW_TURNS: usize = 50;

fn house_of(store: RoomsStore) -> Bench {
    let bench = Bench::on(store, &[(HALL, room_of("Hall", 0, &[lamp(1), lamp(2)])), (BATH, room_of("Bath", 0, &[lamp(3)]))]);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench
}

fn house() -> Bench {
    house_of(RoomsStore::new())
}

fn begins_by_itself(name: &str, id: u8) -> Room {
    Room { night: NightBegins::ByItself(OwnNight::default()), ..room_of(name, 0, &[lamp(id)]) }
}

fn goes(bench: &Bench, lamp: u8, power: PowerState, commit_source: RuntimeSource) {
    bench.event(RuntimeStateChangedEvent {
        adapter_id: 0,
        virtual_lamps: IdSet::one(lamp),
        short_addresses: IdSet::one(lamp),
        state_setpoint: LightSetpoint { power, ..LightSetpoint::default() },
        state_observation: RuntimeObservation::default(),
        commit_source,
        commit_dimensions: SetpointDimensions { level: true, color: false },
        commit_holds_hcl: false,
    });
}

fn answers(bench: &Bench, lamp: u8, lit: Option<bool>) {
    bench.event(DaliLampPowerReadEvent { registry_adapter_id: 0, scope: DaliTargetScope::VirtualLamp, virtual_lamp_id: lamp, group_id: 0, lit });
}

fn at_night(bench: &Bench) -> Vec<u8> {
    bench.store.night().rooms.iter().collect()
}

fn is_night_in(bench: &Bench, rooms: &[u8]) {
    assert!(try_wait_until(|| at_night(bench) == rooms, DEADLINE), "{rooms:?}: {:?}", bench.store.night());
}

fn stays_night_in(bench: &Bench, rooms: &[u8]) {
    assert!(remains_false_for(|| at_night(bench) != rooms, QUIET), "{rooms:?}: {:?}", bench.store.night());
}

fn is_dark_since(bench: &Bench, is_counted: bool) {
    let house = || bench.store.night().view.house.dark_since.is_some();
    assert!(try_wait_until(|| house() == is_counted, DEADLINE), "{:?}", bench.store.night());
}

fn asks_lamps(bench: &mut Bench) {
    let settings = NightSettings { asks_lamps: true, ..NightSettings::default() };
    let NightClock { not_before, at_latest, until_weekday, until_weekend } = settings.clock;
    bench.send(NightSettingsSetCommand {
        not_before,
        at_latest,
        until_weekday,
        until_weekend,
        dark_minutes: settings.dark_minutes,
        quiet_minutes: settings.quiet_minutes,
        asks_lamps: true,
        seen_revision: bench.store.rooms_table().rooms.night().revision(),
    });
    bench.done();
}

fn told(bench: &mut Bench, begins: bool, scope: NightScope) {
    bench.send(NightTurnCommand { begins, scope });
    bench.done();
}

fn told_by_the_peer(bench: &Bench, house: bool, rooms: u32) {
    let begun = NightMarks { house, rooms };
    let nowhere = NightMarks { house: false, rooms: 0 };
    bench.send(NightAdoptCommand { begun, usual_till_evening: 0, waits_for_dark: begun, is_over: nowhere, is_left: false });
}

#[test]
fn a_house_that_went_dark_is_at_night_after_three_minutes() {
    let bench = house();
    bench.sees(&[1, 3], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    stays_night_in(&bench, &[]);
    bench.sees(NO_ONE, NO_ONE);
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH - A_TICK);
    stays_night_in(&bench, &[]);
    bench.at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    is_night_in(&bench, &[HALL, BATH]);
}

#[test]
fn a_lamp_lit_and_put_out_between_two_looks_starts_the_count() {
    let bench = house();
    goes(&bench, 1, PowerState::On, RuntimeSource::Sniffer);
    goes(&bench, 1, PowerState::Off, RuntimeSource::Sniffer);
    bench.looks_at(A_TICK);
    is_dark_since(&bench, true);
    bench.looks_at(A_TICK + DARK_LONG_ENOUGH);
    is_night_in(&bench, &[HALL, BATH]);
}

#[test]
fn a_lamp_lit_between_two_looks_and_unread_at_the_next_one_starts_no_count() {
    let bench = house();
    goes(&bench, 1, PowerState::On, RuntimeSource::Sniffer);
    bench.sees(NO_ONE, &[1]);
    bench.looks_at(A_TICK);
    bench.looks_at(A_TICK + DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
}

#[test]
fn a_first_room_made_after_the_latest_hour_waits_for_the_next_evening() {
    let mut bench = Bench::with(&[]);
    assert!(try_wait_until(|| bench.store.night().is_known, DEADLINE), "there is no night, and that is known");
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench.at(LATE_AFTER_ELEVEN);
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1)]));
    for after in [LOOKS_ANYWAY, QUIET_LONG_ENOUGH, UNTIL_NOON] {
        bench.looks_at(LATE_AFTER_ELEVEN + after);
        stays_night_in(&bench, &[]);
    }
    bench.looks_at(DAY + LATE_AFTER_ELEVEN);
    is_night_in(&bench, &[HALL]);
}

#[test]
fn a_lamp_that_was_dark_all_along_starts_no_count() {
    let bench = house();
    bench.looks_at(LOOKS_ANYWAY);
    goes(&bench, 1, PowerState::Off, RuntimeSource::Sniffer);
    bench.looks_at(LOOKS_ANYWAY + A_TICK);
    bench.looks_at(LOOKS_ANYWAY + A_TICK + DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
}

#[test]
fn an_unknown_lamp_somebody_puts_out_starts_the_count_and_one_that_is_read_dark_does_not() {
    let read = house();
    read.sees(NO_ONE, &[1]);
    read.looks_at(LOOKS_ANYWAY);
    goes(&read, 1, PowerState::Off, RuntimeSource::Poller);
    read.sees(NO_ONE, NO_ONE);
    read.looks_at(LOOKS_ANYWAY + A_TICK);
    read.looks_at(LOOKS_ANYWAY + A_TICK + DARK_LONG_ENOUGH);
    stays_night_in(&read, &[]);
    let put_out = house();
    put_out.sees(NO_ONE, &[1]);
    put_out.looks_at(LOOKS_ANYWAY);
    is_dark_since(&put_out, false);
    goes(&put_out, 1, PowerState::Off, RuntimeSource::Sniffer);
    put_out.sees(NO_ONE, NO_ONE);
    put_out.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&put_out, true);
}

#[test]
fn unknown_lamps_are_asked_once_an_evening_a_tenth_of_a_second_apart_and_a_lit_one_puts_the_night_off() {
    let mut bench = house();
    asks_lamps(&mut bench);
    bench.sees(&[3], &[1, 2]);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sent_no_more();
    bench.sees(NO_ONE, &[1, 2]);
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
    bench.looks_at(2 * LOOKS_ANYWAY + 2 * MINUTE);
    bench.sent(&["1 read"]);
    bench.sent_no_more();
    bench.at(2 * LOOKS_ANYWAY + 2 * MINUTE + 100);
    bench.sent(&["2 read"]);
    answers(&bench, 1, Some(false));
    answers(&bench, 2, Some(true));
    bench.looks_at(2 * LOOKS_ANYWAY + 2 * MINUTE + A_TICK);
    is_dark_since(&bench, false);
    bench.looks_at(2 * LOOKS_ANYWAY + 2 * DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
    bench.sent_no_more();
}

#[test]
fn a_lamp_to_be_asked_waits_for_the_next_turn_without_a_loop() {
    let nightlight = |id| RoomRow { is_nightlight: true, ..row(lamp(id)) };
    let first = RoomRow { pause_ms: Some(MINUTE as u16), ..nightlight(10) };
    let shelf = Room { rows: std::iter::once(first).chain((11..20).map(nightlight)).collect(), ..room_of("Shelf", 0, &[]) };
    let mut bench = Bench::with(&[(HALL, room_of("Hall", 0, &[lamp(1)])), (BATH, shelf)]);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench.bind(LIGHT, BATH, RoomVerb::On);
    asks_lamps(&mut bench);
    bench.sees(&[1], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(NO_ONE, &[1]);
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
    bench.at(2 * LOOKS_ANYWAY + MINUTE);
    bench.press(LIGHT);
    bench.sent(&["10 on 200"]);
    bench.looks_at(2 * LOOKS_ANYWAY + 2 * MINUTE);
    (11..19).for_each(|id| bench.sent(&[&format!("{id} on 200")]));
    let turns = || bench.seen.turns.load(Ordering::Relaxed);
    let before = turns();
    assert!(remains_false_for(|| turns() > before + A_FEW_TURNS, QUIET), "it waits without a pause");
    bench.at(2 * LOOKS_ANYWAY + 2 * MINUTE + 100);
    bench.sent(&["19 on 200", "1 read"]);
}

#[test]
fn an_answer_counts_only_while_the_lamp_is_unknown() {
    let mut bench = house();
    asks_lamps(&mut bench);
    bench.sees(NO_ONE, &[1]);
    answers(&bench, 1, Some(true));
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(NO_ONE, NO_ONE);
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
    bench.sees(NO_ONE, &[1]);
    bench.looks_at(3 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    is_night_in(&bench, &[HALL, BATH]);
}

#[test]
fn a_question_without_an_answer_is_asked_once_more_that_evening() {
    let mut bench = house();
    asks_lamps(&mut bench);
    bench.sees(&[3], &[1]);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(NO_ONE, &[1]);
    bench.looks_at(2 * LOOKS_ANYWAY);
    let asked_at = 2 * LOOKS_ANYWAY + 2 * MINUTE;
    bench.looks_at(asked_at);
    for after in [100, 200] {
        bench.sent(&["1 read"]);
        answers(&bench, 1, None);
        bench.at(asked_at + after);
    }
    bench.looks_at(asked_at + A_TICK);
    bench.sent_no_more();
}

#[test]
fn an_answer_of_a_group_or_of_silence_lights_no_lamp() {
    let mut bench = house();
    asks_lamps(&mut bench);
    bench.sees(&[3], &[1]);
    bench.looks_at(LOOKS_ANYWAY);
    answers(&bench, 1, Some(true));
    answers(&bench, 1, None);
    bench.event(DaliLampPowerReadEvent { registry_adapter_id: 0, scope: DaliTargetScope::Group, virtual_lamp_id: 1, group_id: 1, lit: Some(true) });
    bench.sees(NO_ONE, &[1]);
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
}

#[test]
fn a_bedroom_lit_a_moment_ago_is_put_out_for_the_night_by_its_own_key() {
    let bench = Bench::with(&[(HALL, begins_by_itself("Bedroom", 1)), (BATH, room_of("Bath", 0, &[lamp(3)]))]);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench.sees(&[3], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(&[1, 3], NO_ONE);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    bench.sees(&[3], NO_ONE);
    bench.looks_at(2 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    is_night_in(&bench, &[HALL]);
    assert!(matches!(bench.store.night().view.rooms[0].1.begun, Some(begun) if begun.by == NightCause::Dark));
}

#[test]
fn a_good_night_leaves_a_pass_nothing_to_light() {
    let mut bench = Bench::with(&[(HALL, room_of("Hall", 1_000, &[lamp(1), lamp(2)]))]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.bind(ONLY_OFF, HALL, RoomVerb::GoodNight);
    bench.sees(&[1], NO_ONE);
    bench.press(ONLY_OFF);
    bench.sent(&["1 off", "2 off"]);
    bench.looks_at(10_000);
    bench.sent_no_more();
    is_night_in(&bench, &[HALL]);
    told(&mut bench, false, NightScope::House);
    is_night_in(&bench, &[]);
}

#[test]
fn a_controller_that_does_not_lead_neither_begins_the_night_nor_asks_a_lamp() {
    let mut bench = house();
    asks_lamps(&mut bench);
    bench.holds_the_wire(false);
    bench.sees(&[1], &[2]);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(NO_ONE, &[2]);
    bench.looks_at(2 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
    bench.sent_no_more();
    told_by_the_peer(&bench, true, 0b11);
    is_night_in(&bench, &[HALL, BATH]);
}

#[test]
fn a_controller_that_waits_for_its_peer_keeps_no_time_until_it_has_asked() {
    let bench = house_of(RoomsStore::that_waits_for_the_peer(true));
    bench.sees(&[1], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(NO_ONE, NO_ONE);
    bench.looks_at(2 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
    bench.store.peer_was_asked();
    bench.at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH + A_TICK);
    is_night_in(&bench, &[HALL, BATH]);
}

#[test]
fn a_night_turned_by_hand_before_the_peer_answered_goes_over_what_the_peer_says() {
    let mut bench = house_of(RoomsStore::that_waits_for_the_peer(true));
    told(&mut bench, false, NightScope::Rooms(0b10));
    told_by_the_peer(&bench, true, 0b11);
    is_night_in(&bench, &[HALL]);
    assert_eq!(bench.store.night().news().found, 0b01, "the hall was at night before this controller came back");
    assert!(!bench.store.waits_for_the_peer());
    told_by_the_peer(&bench, false, 0);
    stays_night_in(&bench, &[HALL]);
}

#[test]
fn a_controller_that_lost_the_lead_takes_the_night_of_the_leader_and_forgets_what_was_turned_here() {
    let mut bench = house_of(RoomsStore::that_waits_for_the_peer(true));
    told(&mut bench, false, NightScope::Rooms(0b10));
    bench.holds_the_wire(false);
    told_by_the_peer(&bench, true, 0b11);
    is_night_in(&bench, &[HALL, BATH]);
}

#[test]
fn a_key_for_the_night_does_nothing_at_a_controller_that_does_not_lead_nor_in_a_house_without_rooms() {
    let mut bench = Bench::with(&[]);
    bench.bind(ONLY_OFF, WHOLE_HOUSE, RoomVerb::GoodNight);
    bench.press(ONLY_OFF);
    assert!(remains_false_for(|| bench.store.night().view.is_everywhere, QUIET));
    bench.save(HALL, &room_of("Hall", 0, &[lamp(1)]));
    bench.sees(&[1], NO_ONE);
    bench.holds_the_wire(false);
    bench.press(ONLY_OFF);
    bench.sent_no_more();
    stays_night_in(&bench, &[]);
    bench.holds_the_wire(true);
    bench.press(ONLY_OFF);
    bench.sent(&["1 off"]);
    is_night_in(&bench, &[HALL]);
}

#[test]
fn a_silent_lamp_that_answers_puts_the_night_off_until_the_next_evening() {
    let mut bench = house();
    asks_lamps(&mut bench);
    bench.sees(&[3], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    let silent = Sight { unknown: lamps(&[1]), silent: lamps(&[1]), ..Sight::default() };
    *bench.seen.sight.lock().expect("sight") = silent;
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
    answers(&bench, 1, Some(true));
    bench.looks_at(2 * LOOKS_ANYWAY + A_TICK);
    is_dark_since(&bench, false);
    bench.looks_at(DAY);
    bench.looks_at(DAY + LOOKS_ANYWAY);
    bench.sees(&[3], &[1]);
    bench.looks_at(DAY + 2 * LOOKS_ANYWAY);
    bench.sees(NO_ONE, &[1]);
    bench.looks_at(DAY + 3 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
}

#[test]
fn a_lamp_that_became_a_nightlight_starts_no_count() {
    let mut bench = house();
    bench.sees(&[3], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    let mut bath = room_of("Bath", 0, &[lamp(3)]);
    bath.rows[0].is_nightlight = true;
    bench.save(BATH, &bath);
    bench.looks_at(2 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
}

#[test]
fn a_rule_that_turns_the_bedroom_takes_the_night_from_its_key() {
    let bench = Bench::with(&[(HALL, begins_by_itself("Bedroom", 1)), (BATH, room_of("Bath", 0, &[lamp(3)]))]);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench.sees(&[1, 3], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    bench.send(RoomLightCommand { room_id: HALL, verb: RoomVerb::On });
    bench.sent(&["1 on 200"]);
    bench.sees(&[3], NO_ONE);
    bench.looks_at(2 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    stays_night_in(&bench, &[]);
}

#[test]
fn a_hold_that_stops_the_putting_out_takes_the_night_from_its_key() {
    let bedroom = Room { night: NightBegins::ByItself(OwnNight::default()), ..room_of("Bedroom", 60_000, &[lamp(1), lamp(2)]) };
    for (instance, step) in [(BRIGHTER, "1 up"), (DIMMER, "1 down"), (HOLD, "1 up")] {
        let bench = Bench::with(&[(HALL, bedroom.clone()), (BATH, room_of("Bath", 0, &[lamp(3)]))]);
        bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
        bench.sees(&[1, 2, 3], NO_ONE);
        bench.looks_at(LOOKS_ANYWAY);
        bench.press(TOGGLE);
        bench.sent(&["2 off"]);
        bench.sees(&[1, 3], NO_ONE);
        bench.heard(instance, ButtonEvent::LongPressStart, false);
        bench.sent(&[step]);
        bench.sees(&[3], NO_ONE);
        bench.looks_at(2 * LOOKS_ANYWAY);
        bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
        stays_night_in(&bench, &[]);
    }
}

#[test]
fn a_hold_that_dims_a_dark_bedroom_leaves_the_night_to_its_key() {
    let bench = Bench::with(&[(HALL, begins_by_itself("Bedroom", 1)), (BATH, room_of("Bath", 0, &[lamp(3)]))]);
    bench.wall.set_manual_ms(ELEVEN).expect("the wall clock is set");
    bench.sees(&[1, 3], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    bench.sees(&[3], NO_ONE);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.sent_no_more();
    bench.looks_at(2 * LOOKS_ANYWAY);
    bench.looks_at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    is_night_in(&bench, &[HALL]);
}

fn news_until_it_is_quiet(bench: &Bench) -> usize {
    std::iter::from_fn(|| bench.news.recv_timeout(QUIET).ok()).count()
}

#[test]
fn a_change_of_what_the_night_waits_for_is_no_news() {
    let bench = house();
    let news = || std::iter::from_fn(|| bench.news.try_recv().ok()).count();
    told_by_the_peer(&bench, false, 0);
    news_until_it_is_quiet(&bench);
    bench.sees(&[1], NO_ONE);
    bench.looks_at(LOOKS_ANYWAY);
    bench.sees(NO_ONE, NO_ONE);
    bench.looks_at(2 * LOOKS_ANYWAY);
    is_dark_since(&bench, true);
    assert_eq!(news(), 0);
    bench.at(2 * LOOKS_ANYWAY + DARK_LONG_ENOUGH);
    is_night_in(&bench, &[HALL, BATH]);
    let heard = bench.news.recv_timeout(DEADLINE).expect("the news of the night");
    assert!(matches!(heard, BusFrame::Event(event) if matches!(&event.payload, BusEventPayload::NightChangedEvent(night) if night.everywhere)));
}

fn news_of_a_turn_by(bench: &Bench, begins: bool, (origin, correlation_id): (Origin, u64)) -> (Origin, u64) {
    let turn = NightTurnCommand { begins, scope: NightScope::House };
    let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, Some(origin), turn);
    publish_queued(&bench.publisher, BusChannel::Commands, BusFrame::command(envelope));
    let BusFrame::Event(news) = bench.news.recv_timeout(DEADLINE).expect("the news of the night") else { panic!("not an event") };
    (news.meta.origin, news.meta.correlation_id)
}

#[test]
fn the_news_of_a_night_names_the_broker_and_the_depth_of_the_rule_behind_it() {
    const DEPTH: u8 = 3;
    const OF_A_REQUEST: u64 = 77;
    let bench = house();
    news_until_it_is_quiet(&bench);
    let by_a_rule = (Origin::Rules, rules_chain_correlation(DEPTH, 1));
    assert_eq!(news_of_a_turn_by(&bench, true, by_a_rule), (Origin::Rooms, rules_echo_correlation(DEPTH)));
    assert_eq!(news_of_a_turn_by(&bench, false, (Origin::Mqtt, OF_A_REQUEST)), (Origin::Mqtt, CORRELATION_NONE));
    assert_eq!(news_of_a_turn_by(&bench, true, (Origin::Api, OF_A_REQUEST)), (Origin::Rooms, CORRELATION_NONE));
}

#[test]
fn the_first_room_and_the_last_one_to_go_are_news_and_the_second_is_not() {
    let mut bench = Bench::with(&[]);
    news_until_it_is_quiet(&bench);
    let (hall, bath) = (room_of("Hall", 0, &[lamp(1)]), room_of("Bath", 0, &[]));
    bench.save(HALL, &hall);
    assert_ne!(news_until_it_is_quiet(&bench), 0, "the first room");
    bench.save(BATH, &bath);
    assert_eq!(news_until_it_is_quiet(&bench), 0, "the second one");
    for (room_id, room, is_news) in [(BATH, bath, false), (HALL, hall, true)] {
        bench.send(RoomDeleteCommand { room_id, seen_revision: room.revision() });
        bench.done();
        assert_eq!(news_until_it_is_quiet(&bench) != 0, is_news, "room {room_id} gone");
    }
}

const USUAL_LIGHT: u8 = 9;
const LIGHT: u8 = 10;
const PAUSE: u64 = 1_000;

fn a_room_of_two_columns() -> Bench {
    let rows = (1..=3).map(|id| RoomRow { night: Some(3), ..row(lamp(id)) }).collect();
    let bench = Bench::with(&[(HALL, Room { rows, ..room_of("Hall", PAUSE as u16, &[]) })]);
    bench.bind(USUAL_LIGHT, HALL, RoomVerb::UsualOn);
    bench.bind(LIGHT, HALL, RoomVerb::On);
    bench
}

#[test]
fn a_light_asked_for_while_another_column_comes_on_takes_its_place() {
    for (first, then, from, to) in [(TOGGLE, USUAL_LIGHT, 3, LEVEL), (USUAL_LIGHT, LIGHT, LEVEL, 3)] {
        let mut bench = a_room_of_two_columns();
        told(&mut bench, true, NightScope::House);
        bench.press(first);
        bench.sent(&[&format!("1 on {from}")]);
        bench.press(then);
        bench.sent(&[&format!("1 on {to}"), &format!("2 on {to}")]);
        bench.press(then);
        bench.sent_no_more();
        later(&bench, PAUSE);
        bench.sent(&[&format!("3 on {to}")]);
        bench.sent_no_more();
    }
}

#[test]
fn a_light_asked_for_after_the_night_began_on_the_way_is_that_of_the_night() {
    let mut bench = a_room_of_two_columns();
    bench.press(LIGHT);
    bench.sent(&[&format!("1 on {LEVEL}")]);
    told(&mut bench, true, NightScope::House);
    bench.press(LIGHT);
    bench.sent(&["1 on 3", "2 on 3"]);
}
