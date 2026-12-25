use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::{KeyAction, KeyCommands, KeyEffect, KeyStep, KeyTarget, KeyVerb};
use dali2rust_rules_lang::RulesLangV1;
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{is_reserved_name, key_rules, reserved_name, rule_text, InputRef, KeyOrigin, Rule, RuleCompiler};

const KEY: InputRef = InputRef { adapter_id: 1, device_short_address: 5, instance_number: 2 };
const LAMP: KeyTarget = KeyTarget::Lamp { adapter_id: 0, id: 6 };
const GROUP: KeyTarget = KeyTarget::Group { adapter_id: 1, id: 3 };
const ALL: KeyTarget = KeyTarget::All { adapter_id: 0 };
const CHANNEL: KeyTarget = KeyTarget::Channel(9);
const PLAIN_VERBS: [KeyVerb; 15] = [
    KeyVerb::Off,
    KeyVerb::LastActive,
    KeyVerb::Max,
    KeyVerb::Min,
    KeyVerb::Up,
    KeyVerb::Down,
    KeyVerb::StepUp,
    KeyVerb::StepDown,
    KeyVerb::OnAndStepUp,
    KeyVerb::StepDownAndOff,
    KeyVerb::StopFading,
    KeyVerb::Level(0),
    KeyVerb::Scene(4),
    KeyVerb::Temperature(2700),
    KeyVerb::Colour([255, 0, 7]),
];

fn resolver() -> StubResolver {
    StubResolver::strict().with_adapter(1)
}

fn converted(action: &KeyAction, event: ButtonEvent, adapters: &[u8]) -> Vec<Rule> {
    key_rules(&KeyOrigin { key: KEY, event, name: "hall key", adapters, clock_is_set: true }, action)
}

fn action(targets: &[KeyTarget], effect: KeyEffect) -> KeyAction {
    KeyAction { targets: targets.to_vec(), effect }
}

fn list(depends_on: Option<KeyTarget>, lit: &[KeyStep], dark: &[KeyStep]) -> KeyAction {
    let commands = KeyCommands { depends_on, lit: lit.to_vec(), dark: dark.to_vec(), repeats: false };
    action(&[], KeyEffect::Commands(commands))
}

fn step(target: KeyTarget, verb: KeyVerb) -> KeyStep {
    KeyStep::Light { target, verb }
}

fn simple_actions() -> Vec<KeyAction> {
    let several = [LAMP, GROUP, ALL, CHANNEL];
    let mut actions: Vec<KeyAction> = Vec::new();
    for level in [None, Some(200)] {
        for targets in [&several[..1], &several[1..2], &several[2..3], &several[3..], &several[..], &several[2..]] {
            actions.push(action(targets, KeyEffect::Toggle { level }));
        }
        actions.push(action(&[GROUP, CHANNEL], KeyEffect::Toggle { level }));
        actions.push(action(&[CHANNEL, GROUP], KeyEffect::Toggle { level }));
        actions.push(action(&several[..3], KeyEffect::Temperature { kelvin: 2700, level }));
        actions.push(action(&several, KeyEffect::Colour { rgb: [1, 2, 255], level: level.filter(|_| false) }));
        actions.push(action(&several[..2], KeyEffect::OnThenOff { level, seconds: 90 }));
        actions.push(action(&several[..2], KeyEffect::Night { level, night_level: 30, from_min: 1380, to_min: 0 }));
    }
    actions.push(action(&several, KeyEffect::On { level: 254 }));
    actions.push(action(&several, KeyEffect::Off));
    actions.push(action(&several[..3], KeyEffect::Scene { scene: 7 }));
    actions.push(action(&[GROUP], KeyEffect::NextScene { scenes: vec![1, 3, 9] }));
    actions.push(action(&[], KeyEffect::AllOff));
    actions.push(action(&several, KeyEffect::Dim));
    actions
}

fn lists() -> Vec<KeyAction> {
    let everywhere = |target| PLAIN_VERBS.map(|verb| list(None, &[step(target, verb), KeyStep::Wait(1500)], &[]));
    let mut actions: Vec<KeyAction> = [LAMP, GROUP, ALL].into_iter().flat_map(everywhere).collect();
    for asked in [LAMP, GROUP, ALL, CHANNEL] {
        let (lit, dark) = ([step(LAMP, KeyVerb::Min)], [step(GROUP, KeyVerb::Max), KeyStep::Wait(2000)]);
        actions.push(list(Some(asked), &lit, &dark));
        actions.push(list(Some(asked), &lit, &[]));
    }
    actions
}

fn compiled(text: &str) -> Vec<Rule> {
    let set = RulesLangV1.compile(text, &resolver());
    set.unwrap_or_else(|error| panic!("{error}\n{text}")).rules
}

#[test]
fn the_text_of_a_key_action_compiles_into_the_rules_that_run_it() {
    for action in simple_actions().iter().chain(&lists()) {
        let event = if action.effect == KeyEffect::Dim { ButtonEvent::LongPressStart } else { ButtonEvent::DoublePress };
        action.check(event.into()).unwrap_or_else(|field| panic!("{field}: {action:?}"));
        let rules = converted(action, event, &[0]);
        let text = rule_text(&rules, 0).unwrap_or_else(|| panic!("no text: {action:?}"));
        assert_eq!(compiled(&text), rules, "{text}");
    }
}

#[test]
fn an_action_the_language_cannot_say_has_no_text() {
    let on_the_other_wire = action(&[KeyTarget::All { adapter_id: 1 }], KeyEffect::Off);
    let only_when_dark = list(Some(LAMP), &[], &[step(LAMP, KeyVerb::Max)]);
    let lamps: Vec<KeyTarget> = (0..8).map(|id| KeyTarget::Lamp { adapter_id: 0, id }).collect();
    let nine_actions = action(&lamps, KeyEffect::OnThenOff { level: None, seconds: 1 });
    for action in [&on_the_other_wire, &only_when_dark, &nine_actions] {
        assert_eq!(rule_text(&converted(action, ButtonEvent::ShortPress, &[0]), 0), None, "{action:?}");
    }
    let both_wires = converted(&action(&[], KeyEffect::AllOff), ButtonEvent::ShortPress, &[0, 1]);
    assert_eq!(both_wires[0].actions.len(), 2);
    assert_eq!(rule_text(&both_wires, 0), None);
}

#[test]
fn an_edge_of_a_key_starts_its_rule_also_from_the_event_that_is_sent_in_its_place() {
    for (edge, started_by) in [
        (ButtonEvent::Press, vec!["press", "double_press"]),
        (ButtonEvent::Release, vec!["release", "long_press_stop", "button_free"]),
        (ButtonEvent::LongPressStop, vec!["long_press_stop"]),
    ] {
        let rules = converted(&action(&[LAMP], KeyEffect::Off), edge, &[0]);
        let text = rule_text(&rules, 0).expect("text");
        let told: Vec<&str> = text.lines().filter_map(|line| line.split(" is ").nth(1)).collect();
        assert_eq!(told, started_by, "{text}");
        assert_eq!(compiled(&text), rules, "{text}");
    }
}

#[test]
fn a_held_key_starts_its_rule_at_the_hold_and_at_every_repeat() {
    let held = converted(&action(&[LAMP], KeyEffect::Dim), ButtonEvent::LongPressStart, &[0]);
    let text = rule_text(&held, 0).expect("text");
    assert!(text.contains("is long_press_start\n") && text.contains("is long_press_repeat\n"), "{text}");
}

#[test]
fn without_a_clock_the_night_action_is_the_action_of_the_day() {
    let night = action(&[LAMP], KeyEffect::Night { level: Some(200), night_level: 30, from_min: 1380, to_min: 420 });
    let origin = KeyOrigin { key: KEY, event: ButtonEvent::ShortPress, name: "k", adapters: &[0], clock_is_set: false };
    let by_day = key_rules(&origin, &action(&[LAMP], KeyEffect::Toggle { level: Some(200) }));
    assert_eq!(key_rules(&origin, &night), by_day);
}

#[test]
fn the_name_of_a_key_rule_cannot_be_written_in_a_document() {
    let name = reserved_name(KEY, ButtonEvent::LongPressStart);
    let night = KeyEffect::Night { level: None, night_level: 30, from_min: 0, to_min: 1 };
    let origin = KeyOrigin { key: KEY, event: ButtonEvent::ShortPress, name: &name, adapters: &[0], clock_is_set: true };
    let rules = key_rules(&origin, &action(&[LAMP], night));
    assert_eq!(rules.len(), 2);
    for rule in &rules {
        assert!(is_reserved_name(&rule.name));
        let text = format!("rule \"{}\" {{ when http trigger do lamp(1).off() }}", rule.name);
        assert!(RulesLangV1.compile(&text, &resolver()).is_err(), "{text}");
    }
    assert!(!is_reserved_name("hall key"));
}

#[test]
fn a_list_that_drives_more_lamps_than_may_be_asked_still_has_its_rule() {
    let off = |ids: std::ops::Range<u8>| -> Vec<KeyStep> { ids.map(|id| step(KeyTarget::Lamp { adapter_id: 0, id }, KeyVerb::Off)).collect() };
    let rules = converted(&list(Some(GROUP), &off(0..8), &off(8..16)), ButtonEvent::ShortPress, &[0]);
    let text = rule_text(&rules, 0).expect("text");
    assert_eq!(compiled(&text), rules, "{text}");
}
