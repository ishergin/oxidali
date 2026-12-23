use super::*;
use serde_json::{json, Value};

const SHORT: ButtonEvent = ButtonEvent::ShortPress;
const HOLD: ButtonEvent = ButtonEvent::LongPressStart;

fn lamp(id: u8) -> Value {
    json!({ "scope": "virtual_lamp", "adapter_id": 0, "id": id })
}

fn parsed(action: &Value, event: ButtonEvent) -> Result<Option<KeyAction>, String> {
    let body = json!({ "action": action });
    parse_key_save(body.as_object().expect("an object"), event).map(|save| save.action)
}

fn every_kind() -> Vec<Value> {
    let group = json!({ "scope": "group", "adapter_id": 1, "id": 15 });
    let line = json!({ "scope": "broadcast", "adapter_id": 0 });
    let channel = json!({ "scope": "cluster_channel", "id": 12 });
    let steps = json!([
        { "command": "off", "target": lamp(1) },
        { "command": "level", "target": group, "level": 0 },
        { "command": "scene", "target": line, "scene": 15 },
        { "command": "temperature", "target": channel, "kelvin": 2700 },
        { "command": "colour", "target": lamp(1), "rgb": [1, 2, 3] },
        { "command": "pause", "pause_ms": 500 },
        { "command": "on_and_step_up", "target": lamp(63) },
    ]);
    vec![
        json!({ "kind": "toggle", "targets": [lamp(1), group, line, channel], "level": null }),
        json!({ "kind": "on", "targets": [lamp(1)], "level": 1 }),
        json!({ "kind": "off", "targets": [lamp(1)] }),
        json!({ "kind": "scene", "targets": [group], "scene": 3 }),
        json!({ "kind": "temperature", "targets": [lamp(1)], "kelvin": 4000, "level": 100 }),
        json!({ "kind": "colour", "targets": [lamp(1)], "rgb": [255, 0, 9], "level": null }),
        json!({ "kind": "commands", "depends_on": group, "lit": steps, "dark": [], "repeats": false }),
        json!({ "kind": "on_then_off", "targets": [lamp(1)], "level": 200, "seconds": 90 }),
        json!({ "kind": "night", "targets": [lamp(1)], "level": null, "night_level": 20, "from": "22:05", "to": "07:00" }),
        json!({ "kind": "next_scene", "targets": [], "scenes": [1, 2, 5] }),
        json!({ "kind": "all_off" }),
    ]
}

#[test]
fn every_kind_of_action_is_read_back_as_it_was_written() {
    let hold = json!({ "kind": "dim", "targets": [lamp(1)] });
    let kinds = every_kind().into_iter().map(|action| (action, SHORT)).chain(std::iter::once((hold, HOLD)));
    for (written, event) in kinds {
        let action = parsed(&written, event).expect("a valid action").expect("an action");
        assert_eq!(serde_json::to_value(KeyActionDto::from(&action)).expect("json"), written);
    }
}

#[test]
fn a_refusal_names_the_field() {
    let toggle = |target: Value| json!({ "kind": "toggle", "targets": [lamp(1), target] });
    let night = |from: &str| json!({ "kind": "night", "targets": [lamp(1)], "night_level": 9, "from": from, "to": "07:00" });
    let list = |step: Value| json!({ "kind": "commands", "lit": [step], "dark": [], "repeats": false });
    let cases = [
        (json!({ "targets": [] }), "action.kind"),
        (json!({ "kind": "raw16", "targets": [] }), "action.kind"),
        (json!({ "kind": "off", "targets": [lamp(1)], "level": 3 }), "action.level"),
        (json!({ "kind": "off", "targets": [] }), "action.targets"),
        (toggle(lamp(1)), "action.targets[1]"),
        (toggle(lamp(64)), "action.targets[1]"),
        (toggle(json!({ "scope": "short", "id": 1 })), "action.targets[1].scope"),
        (toggle(json!({ "scope": "group", "id": 1 })), "action.targets[1].adapter_id"),
        (toggle(json!({ "scope": "broadcast", "adapter_id": 0, "id": 1 })), "action.targets[1].id"),
        (json!({ "kind": "on", "targets": [lamp(1)] }), "action.level"),
        (json!({ "kind": "toggle", "targets": [lamp(1)], "level": 256 }), "action.level"),
        (night("24:00"), "action.from"),
        (night("7:000"), "action.from"),
        (night("+7:00"), "action.from"),
        (night("22:60"), "action.from"),
        (night("07:00"), "action.to"),
        (json!({ "kind": "dim", "targets": [lamp(1)] }), "action.kind"),
        (list(json!({ "command": "raw16", "frame": "FF00" })), "action.lit[0].command"),
        (list(json!({ "command": "off", "target": lamp(1), "level": 1 })), "action.lit[0].level"),
        (list(json!({ "command": "level", "target": lamp(1) })), "action.lit[0].level"),
        (list(json!({ "command": "pause", "pause_ms": 0 })), "action.lit[0]"),
        (list(json!({ "command": "off" })), "action.lit[0].target"),
    ];
    for (action, field) in cases {
        assert_eq!(parsed(&action, SHORT), Err(field.to_owned()), "{action}");
    }
}

#[test]
fn what_the_button_does_by_itself_is_said_or_left_as_it_was() {
    let save = |without: Value| {
        let body = json!({ "action": null, "without_controller": without });
        parse_key_save(body.as_object().expect("an object"), SHORT).map(|save| save.without_controller)
    };
    let own = json!({
        "repeats": false,
        "condition": { "kind": "lamp", "target": { "scope": "short", "address": 7 } },
        "lit": [{ "command": "off", "target": { "scope": "short", "address": 7 } }],
        "dark": [{ "command": "last_active", "target": { "scope": "short", "address": 7 } }],
    });
    let without = save(json!({ "same": false, "action": own })).expect("a stand-in");
    let WithoutController::Own(Some(standin)) = without else { panic!("an own stand-in: {without:?}") };
    assert_eq!(serde_json::to_value(ButtonStandinDto::from(&standin)).expect("json"), own);
    assert_eq!(save(json!({ "same": false, "action": null })), Ok(WithoutController::Own(None)));
    assert_eq!(save(json!({ "same": true, "simpler": true, "action": own })), Ok(WithoutController::Same));
    assert_eq!(save(json!({ "action": null })), Err("without_controller.same".to_owned()));
    let mut wrong = own.clone();
    wrong["lit"][0]["target"]["address"] = json!(64);
    let refused = save(json!({ "same": false, "action": wrong }));
    assert_eq!(refused, Err("without_controller.action.lit[0].target.address".to_owned()));
}

#[test]
fn a_save_without_an_action_field_is_refused_and_a_silent_button_side_stays() {
    let of = |body: Value| parse_key_save(body.as_object().expect("an object"), SHORT);
    assert_eq!(of(json!({})), Err("action".to_owned()));
    let kept = KeySave { action: None, without_controller: WithoutController::AsItWas };
    assert_eq!(of(json!({ "action": null })), Ok(kept));
}
