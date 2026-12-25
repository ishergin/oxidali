use dali2rust_domain::dali::db4b::record::{NewAction, PortMode, SettingsWriter};
use dali2rust_domain::dali::dev103::event::ButtonEvent;
use serde_json::{json, Value};

use super::*;

fn shown(settings: &Settings) -> Value {
    serde_json::to_value(ButtonRecordDto::from(settings)).expect("a record is JSON")
}

fn with_action(mode: PortMode, action: &NewAction<'_>) -> Settings {
    let mut writer = SettingsWriter::new(mode);
    writer.action(action).expect("room");
    writer.finish().expect("a valid record")
}

#[test]
fn a_button_nobody_read_shows_nulls_and_not_factory_settings() {
    let dto = serde_json::to_value(ButtonSettingsDto::new(None, Some(true))).expect("JSON");
    assert_eq!(dto, json!({ "generation": null, "mode": null, "read_at_ms": null, "settings": null }));
}

#[test]
fn the_general_settings_and_a_two_way_action_are_spelled_out() {
    let mut writer = SettingsWriter::new(PortMode::EncoderAndTwoKeys)
        .indicators(true)
        .controllers_group(Some(31))
        .encoder(true, 2);
    let action = NewAction {
        instance: 1,
        source: Source::Key(Gesture::Short),
        repeats: false,
        condition: Condition::Lamp(Target::Group(3)),
        lit: &[Step::Off(Target::Group(3))],
        dark: &[Step::Level(Target::Short(7), 200), Step::Scene(Target::Broadcast, 4)],
    };
    writer.action(&action).expect("room");
    let settings = writer.finish().expect("a valid record");
    let expected = json!({
        "port_mode": "encoder_and_two_keys",
        "indicators_fitted": true,
        "controllers_group": 31,
        "encoder_reversed": true,
        "transitions_per_detent": 2,
        "actions": [{
            "instance": 1,
            "gesture": "short_press",
            "repeats": false,
            "condition": { "kind": "lamp", "target": { "scope": "group", "address": 3 } },
            "lit": [{ "command": "off", "target": { "scope": "group", "address": 3 } }],
            "dark": [
                { "command": "level", "target": { "scope": "short", "address": 7 }, "level": 200 },
                { "command": "scene", "target": { "scope": "broadcast" }, "scene": 4 },
            ],
        }],
    });
    assert_eq!(shown(&settings), expected);
}

#[test]
fn an_unconditional_list_is_shown_once_with_every_kind_of_operand() {
    let steps = [
        Step::Temperature(Target::Broadcast, 370),
        Step::Colour(Target::Broadcast, [254, 0, 147]),
        Step::Pause(500),
        Step::Raw16 { frame: 0xFF05, twice: false },
        Step::Raw24 { frame: [0xC1, 0x30, 0x0A], twice: true },
    ];
    let action = NewAction {
        instance: 0,
        source: Source::Knob(Turn::PressedClockwise),
        repeats: false,
        condition: Condition::Always,
        lit: &steps,
        dark: &[],
    };
    let record = shown(&with_action(PortMode::EncoderWithPushAndKey, &action));
    let shown = &record["actions"][0];
    assert_eq!((&shown["gesture"], &shown["condition"]), (&json!("pressed_clockwise"), &json!({ "kind": "always" })));
    assert_eq!(shown["dark"], json!([]));
    let everyone = json!({ "scope": "broadcast" });
    assert_eq!(
        shown["lit"],
        json!([
            { "command": "temperature", "target": everyone, "mirek": 370 },
            { "command": "colour", "target": everyone, "rgb": [255, 0, 200] },
            { "command": "pause", "pause_ms": 500 },
            { "command": "raw16", "frame": "FF05", "twice": false },
            { "command": "raw24", "frame": "C1300A", "twice": true },
        ])
    );
}

#[test]
fn a_gesture_is_named_as_the_event_it_sends() {
    let events = [
        (Gesture::Released, ButtonEvent::Release),
        (Gesture::Pressed, ButtonEvent::Press),
        (Gesture::Short, ButtonEvent::ShortPress),
        (Gesture::Double, ButtonEvent::DoublePress),
        (Gesture::LongStart, ButtonEvent::LongPressStart),
        (Gesture::LongRepeat, ButtonEvent::LongPressRepeat),
        (Gesture::LongStop, ButtonEvent::LongPressStop),
        (Gesture::Free, ButtonEvent::ButtonFree),
        (Gesture::Stuck, ButtonEvent::ButtonStuck),
    ];
    for (gesture, event) in events {
        assert_eq!(source_name(Source::Key(gesture)), event.name());
    }
}
