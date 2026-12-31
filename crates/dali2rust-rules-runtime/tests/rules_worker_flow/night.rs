use std::sync::Arc;

use dali2rust_contracts::msg::{BusCommandPayload, NightScope, NightTurnCommand, RoomLightCommand, RoomVerb};
use dali2rust_contracts::CORRELATION_NONE;
use dali2rust_domain::rooms::night::{NightCause, NightReadPort};
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_test_support::fs::temp_slice_store;
use dali2rust_test_support::night::ELEVEN_IN_THE_EVENING;
use dali2rust_test_support::HeldNight;

use crate::{
    bound_lamp, commands_before_the_marker, empty_world, harness_spawn, publish_bus_event, publish_document, recv_signal, run_rule,
    EmptyWorld, Harness, HeldKeys, EFFECT_LAMP,
};

const MARKER: &str = "lamp({marker}).level(77)";

fn house(label: &str, night: HeldNight, rules: &str) -> (Harness, Arc<HeldNight>) {
    let night = Arc::new(night);
    let keys = Arc::new(HeldKeys::at_night(Arc::clone(&night)));
    let world = EmptyWorld { lamps: vec![bound_lamp(EFFECT_LAMP)], keys, ..empty_world() };
    let h = harness_spawn(Arc::new(temp_slice_store(label)), world, Arc::new(StubResolver::permissive()));
    publish_document(&h, 11, &rules.replace(MARKER, &format!("lamp({EFFECT_LAMP}).level(77)")), 0);
    assert_eq!(recv_signal(&h, 11).error, None);
    (h, night)
}

fn tell(h: &Harness, night: &HeldNight) {
    publish_bus_event(h, CORRELATION_NONE, night.night().news());
}

fn asked(h: &Harness) -> Vec<BusCommandPayload> {
    commands_before_the_marker(h, EFFECT_LAMP as u8)
}

fn turn(begins: bool, scope: NightScope) -> BusCommandPayload {
    NightTurnCommand { begins, scope }.into()
}

#[test]
fn a_rule_turns_the_night_of_the_house_or_of_a_room_and_a_room_that_is_gone_refuses_that_command_alone() {
    let verbs = "night.start() night.end(room(\"Bedroom\")) night.start(room(\"Attic\")) night.end(room(9)) night.start(room(1))";
    let rules = format!("rule \"turn\" {{\n  when http trigger\n  do {verbs}\n     {MARKER}\n}}\n");
    let (h, _night) = house("rules-night-turn", HeldNight::in_the_evening(&["Hall", "Bedroom"]), &rules);
    run_rule(&h, 12, "turn");
    let of_a_room = NightScope::RoomAndItsOwn;
    assert_eq!(asked(&h), [turn(true, NightScope::House), turn(false, of_a_room(2)), turn(true, of_a_room(1))]);
}

const TOLD: &str = "rule \"bedroom\" { when night starts in room(\"Bedroom\") do room(2).off() lamp({marker}).level(77) }\n\
                    rule \"house\" { when night starts do room(1).off() lamp({marker}).level(77) }\n\
                    rule \"morning\" { when night ends in room(2) do room(2).on() lamp({marker}).level(77) }\n\
                    rule \"still\" { when http trigger do lamp({marker}).level(77) }";

fn is_heard_in_silence(h: &Harness) {
    run_rule(h, 12, "still");
    assert_eq!(asked(h), []);
}

fn light(room_id: u8, verb: RoomVerb) -> BusCommandPayload {
    RoomLightCommand { room_id, verb }.into()
}

#[test]
fn a_rule_hears_the_night_start_in_its_room_then_in_the_house_and_end_there() {
    let (h, night) = house("rules-night-heard", HeldNight::in_the_evening(&["Hall", "Bedroom"]), TOLD);
    tell(&h, &night);
    is_heard_in_silence(&h);
    night.turned(true, NightScope::RoomAndItsOwn(2), NightCause::Screen);
    tell(&h, &night);
    assert_eq!(asked(&h), [light(2, RoomVerb::Off)]);
    night.turned(true, NightScope::RoomAndItsOwn(1), NightCause::Screen);
    tell(&h, &night);
    assert_eq!(asked(&h), [light(1, RoomVerb::Off)], "the bedroom slept already");
    night.turned(false, NightScope::RoomAndItsOwn(2), NightCause::Screen);
    tell(&h, &night);
    assert_eq!(asked(&h), [light(2, RoomVerb::On)]);
}

#[test]
fn a_morning_that_followed_before_the_rules_were_reading_is_heard() {
    let found = HeldNight::just_started(&["Hall", "Bedroom"]);
    found.turned(true, NightScope::House, NightCause::Restart);
    let night_news = found.night().news();
    found.turned(false, NightScope::RoomAndItsOwn(2), NightCause::Screen);
    let (h, night) = house("rules-night-behind", found, TOLD);
    publish_bus_event(&h, CORRELATION_NONE, night_news);
    tell(&h, &night);
    assert_eq!(asked(&h), [light(2, RoomVerb::On)]);
}

#[test]
fn a_night_found_after_a_restart_starts_no_rule_and_one_begun_by_hand_before_the_clock_does() {
    let found = HeldNight::just_started(&["Hall", "Bedroom"]);
    found.turned(true, NightScope::House, NightCause::Restart);
    let (h, night) = house("rules-night-found", found, TOLD);
    tell(&h, &night);
    is_heard_in_silence(&h);
    night.clock_says(ELEVEN_IN_THE_EVENING);
    tell(&h, &night);
    is_heard_in_silence(&h);
    night.turned(false, NightScope::RoomAndItsOwn(2), NightCause::Screen);
    tell(&h, &night);
    assert_eq!(asked(&h), [light(2, RoomVerb::On)], "only the morning was news");
    let by_hand = HeldNight::just_started(&["Hall", "Bedroom"]);
    by_hand.turned(true, NightScope::RoomAndItsOwn(2), NightCause::Screen);
    let (h, night) = house("rules-night-by-hand", by_hand, TOLD);
    tell(&h, &night);
    assert_eq!(asked(&h), [light(2, RoomVerb::Off)]);
    night.clock_says(ELEVEN_IN_THE_EVENING);
    tell(&h, &night);
    is_heard_in_silence(&h);
}
