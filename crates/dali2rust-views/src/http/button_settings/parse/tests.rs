use dali2rust_domain::dali::db4b::record::{Gesture, Turn};
use serde_json::json;

use super::super::ButtonRecordDto;
use super::*;

const EVERYONE: Target = Target::Broadcast;
const GROUP: u8 = 31;

fn shown(settings: &Settings) -> Value {
    serde_json::to_value(ButtonRecordDto::from(settings)).expect("a record is JSON")
}

fn written(mode: PortMode, actions: &[NewAction<'_>]) -> Settings {
    let mut writer = SettingsWriter::new(mode).indicators(true).controllers_group(Some(GROUP)).encoder(false, 4);
    actions.iter().for_each(|action| writer.action(action).expect("room"));
    writer.finish().expect("a valid record")
}

fn always<'a>(instance: u8, source: Source, lit: &'a [Step]) -> NewAction<'a> {
    NewAction { instance, source, repeats: false, condition: Condition::Always, lit, dark: &[] }
}

fn assert_round_trip(settings: &Settings) {
    let shown = shown(settings);
    assert_eq!(parse_button_record(&shown, Some(GROUP)).as_ref(), Ok(settings), "{shown}");
}

#[test]
fn every_step_a_button_can_do_comes_back_as_it_was_shown() {
    let plain = PLAIN_STEPS.map(|(_, make)| make(Target::Short(7)));
    let with_operands = [
        Step::Level(Target::Group(3), 200),
        Step::Scene(EVERYONE, 4),
        Step::Temperature(EVERYONE, 370),
        Step::Colour(EVERYONE, [254, 0, 10]),
        Step::Pause(500),
        Step::Raw16 { frame: 0x0F05, twice: false },
        Step::Raw24 { frame: [0xC1, 0x30, 0x0A], twice: true },
    ];
    for step in plain.into_iter().chain(with_operands) {
        assert_round_trip(&written(PortMode::FourKeys, &[always(0, Source::Key(Gesture::Short), &[step])]));
    }
}

#[test]
fn every_gesture_and_condition_comes_back_as_it_was_shown() {
    let (on, off) = ([Step::Max(EVERYONE)], [Step::Off(EVERYONE)]);
    for source in SOURCES.map(|(source, _)| source) {
        let knob = matches!(source, Source::Knob(_));
        let mode = if knob { PortMode::EncoderWithPushAndKey } else { PortMode::FourKeys };
        assert_round_trip(&written(mode, &[always(0, source, &on)]));
    }
    for condition in [Condition::Remembered, Condition::Lamp(Target::Group(3)), Condition::Lamp(Target::Short(63))] {
        let source = Source::Key(Gesture::Double);
        assert_round_trip(&written(PortMode::FourKeys, &[NewAction { condition, dark: &off, ..always(3, source, &on) }]));
    }
    assert_round_trip(&written(PortMode::EncoderAndTwoKeys, &[]));
}

#[test]
fn the_controllers_group_is_the_registrys_and_not_the_clients() {
    let mut body = shown(&written(PortMode::FourKeys, &[]));
    body["controllers_group"] = json!(5);
    for group in [Some(9), None] {
        assert_eq!(parse_button_record(&body, group).map(|settings| settings.controllers_group()), Ok(group));
    }
}

fn body() -> Value {
    let lit = [Step::Off(Target::Group(3)), Step::Level(Target::Short(7), 200)];
    let key = NewAction {
        condition: Condition::Lamp(Target::Group(3)),
        dark: &[Step::Scene(EVERYONE, 4)],
        ..always(1, Source::Key(Gesture::Short), &lit)
    };
    let knob = always(0, Source::Knob(Turn::Clockwise), &[Step::StepUp(EVERYONE)]);
    shown(&written(PortMode::EncoderAndTwoKeys, &[knob, key]))
}

#[test]
fn a_refusal_names_the_field_that_is_wrong() {
    let cases = [
        ("/port_mode", json!("five_keys"), "settings.port_mode"),
        ("/indicators_fitted", json!(1), "settings.indicators_fitted"),
        ("/encoder_reversed", Value::Null, "settings.encoder_reversed"),
        ("/transitions_per_detent", json!(3), "settings.transitions_per_detent"),
        ("/transitions_per_detent", json!(256), "settings.transitions_per_detent"),
        ("/actions", json!({}), "settings.actions"),
        ("/actions/1", json!(1), "settings.actions[1]"),
        ("/actions/1/instance", json!(3), "settings.actions[1]"),
        ("/actions/1/gesture", json!("clockwise"), "settings.actions[1].gesture"),
        ("/actions/0/gesture", json!("short_press"), "settings.actions[0].gesture"),
        ("/actions/1/gesture", json!("tap"), "settings.actions[1].gesture"),
        ("/actions/1/condition/kind", json!("sometimes"), "settings.actions[1].condition.kind"),
        ("/actions/1/condition/target/address", json!(16), "settings.actions[1].condition.target.address"),
        ("/actions/1/lit/0/command", json!("explode"), "settings.actions[1].lit[0].command"),
        ("/actions/1/lit/0/target/scope", json!("room"), "settings.actions[1].lit[0].target.scope"),
        ("/actions/1/lit/1/level", json!(300), "settings.actions[1].lit[1].level"),
        ("/actions/1/lit/1/target/address", json!(64), "settings.actions[1].lit[1].target.address"),
        ("/actions/1/dark/0/scene", json!(16), "settings.actions[1].dark[0]"),
        ("/actions/1/lit/0", json!({ "command": "raw24", "frame": "C13", "twice": false }), "settings.actions[1].lit[0].frame"),
        ("/actions/1/lit/0", json!({ "command": "colour", "target": { "scope": "broadcast" }, "rgb": [1, 2] }), "settings.actions[1].lit[0].rgb"),
    ];
    for (place, value, field) in cases {
        let mut wrong = body();
        *wrong.pointer_mut(place).expect(place) = value.clone();
        assert_eq!(parse_button_record(&wrong, None), Err(field.to_string()), "{place} = {value}");
    }
    assert!(parse_button_record(&body(), None).is_ok(), "the body itself is right");
}

#[test]
fn a_missing_and_an_unknown_field_are_named() {
    for (place, name, field) in [
        ("", "encoder_reversed", "settings.encoder_reversed"),
        ("/actions/0", "repeats", "settings.actions[0].repeats"),
        ("/actions/1/lit/1", "level", "settings.actions[1].lit[1].level"),
    ] {
        let mut wrong = body();
        let object = |wrong: &mut Value| wrong.pointer_mut(place).and_then(Value::as_object_mut).expect(place).clone();
        let mut without = object(&mut wrong);
        without.remove(name);
        *wrong.pointer_mut(place).expect(place) = without.into();
        assert_eq!(parse_button_record(&wrong, None), Err(field.to_string()));
    }
    for (place, field) in [
        ("", "settings.surprise"),
        ("/actions/1", "settings.actions[1].surprise"),
        ("/actions/1/condition", "settings.actions[1].condition.surprise"),
        ("/actions/1/condition/target", "settings.actions[1].condition.target.surprise"),
        ("/actions/1/lit/0", "settings.actions[1].lit[0].surprise"),
    ] {
        let mut wrong = body();
        wrong.pointer_mut(place).expect(place)["surprise"] = json!(1);
        assert_eq!(parse_button_record(&wrong, None), Err(field.to_string()));
    }
    assert_eq!(parse_button_record(&Value::Null, None), Err("settings".to_string()));
}

#[test]
fn a_record_that_does_not_fit_and_an_action_named_twice_are_refused() {
    let mut twice = body();
    let again = twice["actions"][1].clone();
    twice["actions"].as_array_mut().expect("actions").push(again);
    assert_eq!(parse_button_record(&twice, None), Err("settings.actions[2]".to_string()));
    let mut full = body();
    let step = full["actions"][1]["lit"][1].clone();
    full["actions"][1]["lit"] = vec![step; 256].into();
    assert_eq!(parse_button_record(&full, None), Err("settings.actions[1]".to_string()));
}
