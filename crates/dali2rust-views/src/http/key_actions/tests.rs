use super::*;
use dali2rust_domain::dali::db4b::record::{Condition, Step, Target};
use dali2rust_domain::dali::db4b::Settings;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::save::ButtonNow;
use dali2rust_domain::key_actions::MAX_KEY_STEPS;
use serde_json::{json, Value};

const SHORT: KeyGesture = KeyGesture::Button(ButtonEvent::ShortPress);
const HOLD: KeyGesture = KeyGesture::Button(ButtonEvent::LongPressStart);

fn lamp(id: u8) -> Value {
    json!({ "scope": "virtual_lamp", "adapter_id": 0, "id": id })
}

fn parsed(action: &Value, event: KeyGesture) -> Result<Option<KeyAction>, String> {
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
    let kept = KeySave { replace: false, without_controller: WithoutController::AsItWas, ..KeySave::NOTHING };
    assert_eq!(of(json!({ "action": null })), Ok(kept.clone()));
    assert_eq!(of(json!({ "action": null, "without_controller": null })), Ok(kept), "as a standard button is read");
}

#[test]
fn a_room_and_what_the_save_says_about_it_are_read() {
    let of = |body: Value, gesture| parse_key_save(body.as_object().expect("an object"), gesture);
    for (name, verb) in ROOM_VERBS {
        let gesture = if verb.dims() { HOLD } else { SHORT };
        let room = KeyRoom { room_id: 2, verb };
        let led = KeySave { room: Some(room), replace: true, node: Some(3), without_controller: WithoutController::AsItWas, action: None };
        let body = json!({ "room": { "room_id": 2, "verb": name }, "replace": true, "node": 3 });
        assert_eq!(of(body, gesture), Ok(led), "{name}");
        let shown = KeyRoomDto { room_id: Some(2), verb };
        assert_eq!(serde_json::to_value(shown).expect("json"), json!({ "room_id": 2, "verb": name }));
    }
    let refused = [
        (json!({ "room_id": 0, "verb": "toggle" }), "room.room_id"),
        (json!({ "room_id": 33, "verb": "toggle" }), "room.room_id"),
        (json!({ "room_id": 101, "verb": "toggle" }), "room.room_id"),
        (json!({ "room_id": 2, "verb": "dim" }), "room.verb"),
        (json!({ "room_id": 2, "verb": "blink" }), "room.verb"),
        (json!({ "room_id": 2 }), "room.verb"),
        (json!({ "room_id": 2, "verb": "on", "level": 7 }), "room.level"),
    ];
    for (room, field) in refused {
        assert_eq!(of(json!({ "room": room }), SHORT), Err(field.to_owned()), "{room}");
    }
    assert_eq!(of(json!({ "room": null }), SHORT), Err("action".to_owned()));
    assert_eq!(of(json!({ "action": null, "replace": "yes" }), SHORT), Err("replace".to_owned()));
    assert_eq!(of(json!({ "action": null, "node": 300 }), SHORT), Err("node".to_owned()));
}

#[test]
fn a_master_switch_is_read_beside_the_room_and_not_together_with_it() {
    let of = |body: Value| parse_key_save(body.as_object().expect("an object"), SHORT);
    for (name, verb) in ROOM_VERBS {
        let read = of(json!({ "master": { "master_id": 8, "verb": name } }));
        let led = matches!(verb, RoomVerb::Toggle | RoomVerb::On | RoomVerb::Off).then_some(KeyRoom { room_id: 108, verb });
        assert_eq!(read.map(|save| save.room), led.map(Some).ok_or_else(|| "master.verb".to_owned()), "{name}");
    }
    let refused = [
        (json!({ "master_id": 0, "verb": "toggle" }), "master.master_id"),
        (json!({ "master_id": 9, "verb": "toggle" }), "master.master_id"),
        (json!({ "master_id": 101, "verb": "toggle" }), "master.master_id"),
        (json!({ "master_id": null, "verb": "toggle" }), "master.master_id"),
        (json!({ "master_id": 1 }), "master.verb"),
        (json!({ "master_id": 1, "verb": "on", "level": 7 }), "master.level"),
        (json!(7), "master"),
    ];
    for (master, field) in refused {
        assert_eq!(of(json!({ "master": master })), Err(field.to_owned()), "{master}");
    }
    let both = json!({ "room": { "room_id": 2, "verb": "on" }, "master": { "master_id": 1, "verb": "on" } });
    assert_eq!(of(both), Err("master".to_owned()));
    let key = KeyAddress { registry_adapter_id: 0, short_address: 2, instance_number: 0, gesture: SHORT.code() };
    for (room_id, room, master) in [(2, json!({ "room_id": 2, "verb": "off" }), Value::Null), (108, Value::Null, json!({ "master_id": 8, "verb": "off" }))] {
        let now = KeyNow { room: Some(KeyRoom { room_id, verb: RoomVerb::Off }), ..KeyNow::default() };
        let row = serde_json::to_value(KeyDto::new(&key, SHORT, &now, Vec::new())).expect("json");
        assert_eq!((&row["room"], &row["master"]), (&room, &master));
        let back = json!({ "action": null, "room": row["room"], "master": row["master"] });
        assert_eq!(of(back).map(|save| save.room), Ok(now.room));
    }
}

#[test]
fn an_older_version_in_the_button_and_a_lamp_nobody_knows_are_said_on_the_row() {
    let off = |short| Standin { repeats: false, condition: Condition::Always, lit: vec![Step::Off(Target::Short(short))], dark: Vec::new(), back: None };
    let action = KeyAction { targets: vec![KeyTarget::Lamp { adapter_id: 0, id: 7 }], effect: KeyEffect::Off };
    let button = ButtonNow {
        generation: 1,
        settings: Settings::DEFAULT,
        controllers_group: Some(4),
        application_controller: Some(true),
        standin: Some(off(17)),
        follower: Some(off(18)),
        loses_targets: false,
        names_an_unknown_lamp: true,
    };
    let key = KeyAddress { registry_adapter_id: 0, short_address: 2, instance_number: 0, gesture: SHORT.code() };
    let now = KeyNow { action: Some(action), button: Some(button), ..KeyNow::default() };
    let row = serde_json::to_value(KeyDto::new(&key, SHORT, &now, Vec::new())).expect("json");
    let without = &row["without_controller"];
    let flags = ["same", "simpler", "outdated", "unknown_lamp"].map(|flag| without[flag].as_bool());
    assert_eq!(flags, [Some(true), Some(false), Some(true), Some(true)]);
    let body = json!({ "action": row["action"], "without_controller": without });
    let back = parse_key_save(body.as_object().expect("an object"), SHORT).expect("what was read is accepted");
    assert_eq!((back.action, back.without_controller), (now.action, WithoutController::Same));
}

#[test]
fn a_turn_takes_its_own_kinds_and_a_press_takes_none_of_them() {
    let targets = json!([lamp(1)]);
    let turns = [
        json!({ "kind": "turn_brightness", "targets": targets }),
        json!({ "kind": "turn_temperature", "targets": targets, "from_kelvin": 6500, "to_kelvin": 2700 }),
        json!({ "kind": "turn_colour", "targets": targets }),
    ];
    for turn in turns {
        for gesture in KeyGesture::TURNS {
            let read = parsed(&turn, gesture).expect("a turn may do this").expect("an action");
            assert_eq!(serde_json::to_value(KeyActionDto::from(&read)).expect("json"), turn);
        }
        assert_eq!(parsed(&turn, SHORT), Err("action.kind".to_owned()));
    }
    assert_eq!(parsed(&json!({ "kind": "off", "targets": targets }), KeyGesture::Turn), Err("action.kind".to_owned()));
    let degenerate = json!({ "kind": "turn_temperature", "targets": targets, "from_kelvin": 2700, "to_kelvin": 2700 });
    assert!(parsed(&degenerate, KeyGesture::Turn).is_err());
}

#[test]
fn only_a_turn_has_another_way_round_without_the_controller() {
    let half = |command| json!({ "repeats": false, "condition": { "kind": "always" }, "lit": [{ "command": command, "target": { "scope": "group", "address": 3 } }], "dark": [] });
    let mut both = half("hue_forward");
    both["back"] = half("hue_back");
    let body = json!({ "action": null, "without_controller": { "same": false, "action": both } });
    let read = |gesture| parse_key_save(body.as_object().expect("an object"), gesture).map(|save| save.without_controller);
    let Ok(WithoutController::Own(Some(standin))) = read(KeyGesture::Turn) else { panic!("a turn has two halves") };
    assert_eq!(serde_json::to_value(ButtonStandinDto::from(&standin)).expect("json"), both);
    assert_eq!(read(SHORT), Err("without_controller.action.back".to_owned()));
}

const KEYS_AT_MOST: usize = 128;
const INSTANCES_AT_MOST: usize = 32;
const ROW_CEILING_BYTES: usize = 512;
const LIST_CEILING_BYTES: usize = 512 * 1024;

struct Fullest;

fn widest_row() -> KeyDto {
    let target = KeyTargetDto::VirtualLamp { adapter_id: 7, id: 63 };
    let step = KeyStepDto { command: "colour", target: Some(target), rgb: Some([u8::MAX; 3]), ..KeyStepDto::default() };
    let lit = vec![step; MAX_KEY_STEPS];
    let action = KeyActionDto::Commands { depends_on: Some(target), dark: lit.clone(), lit, repeats: false };
    let steps = vec![Step::Colour(Target::Short(63), [254; 3]); MAX_KEY_STEPS];
    let standin = Standin { repeats: false, condition: Condition::Lamp(Target::Short(63)), lit: steps.clone(), dark: steps, back: None };
    let alone = ButtonStandinDto::from(&standin);
    KeyDto {
        instance: 31,
        gesture: KeyGesture::from(ButtonEvent::LongPressRepeat).name(),
        action: Some(action),
        room: Some(KeyRoomDto { room_id: Some(32), verb: RoomVerb::UsualOn }),
        master: Some(KeyMasterDto { master_id: 8, verb: RoomVerb::Toggle }),
        events_ready: false,
        without_controller: Some(WithoutControllerDto { same: false, simpler: false, outdated: false, unknown_lamp: false, action: Some(alone) }),
        rules: vec!["x".repeat(48); 2],
    }
}

fn widest_turn(gesture: KeyGesture) -> KeyDto {
    let mut row = KeyDto { gesture: gesture.name(), ..widest_row() };
    if let Some(alone) = row.without_controller.as_mut().and_then(|without| without.action.as_mut()) {
        alone.back = Some(Box::new(alone.clone()));
    }
    row
}

impl KeyActionsHttpState for Fullest {
    fn each_key(&self, _adapter_id: u8, _short_address: u8, tell: &mut dyn FnMut(KeyDto)) {
        let silent = KeyDto { action: None, without_controller: None, rules: Vec::new(), ..widest_row() };
        let turns = KeyGesture::TURNS.map(widest_turn);
        let keys = std::iter::repeat_with(widest_row).take(KEYS_AT_MOST - turns.len());
        for row in keys.chain(turns) {
            tell(row);
            tell(silent.clone());
        }
    }

    fn key(&self, _key: &KeyAddress, _event: KeyGesture) -> Option<KeyDetailDto> {
        None
    }

    fn now(&self, _key: &KeyAddress, _event: KeyGesture) -> KeyNow {
        KeyNow::default()
    }

    fn standin_of(&self, _adapter_id: u8, _action: &KeyAction) -> Option<Standin> {
        None
    }

    fn room_action(&self, _room: &KeyRoom) -> Result<KeyAction, NoRoomAction> {
        Err(NoRoomAction::Unknown)
    }

    fn own_node(&self) -> u8 {
        1
    }

    fn indicators(&self, _adapter_id: u8, _short_address: u8) -> Vec<KeyIndicatorDto> {
        vec![KeyIndicatorDto { channel: Some(31), ..KeyIndicatorDto::off(31) }; INSTANCES_AT_MOST]
    }
}

#[test]
fn a_list_of_every_action_the_controller_can_hold_stays_within_its_ceilings() {
    let row = core::mem::size_of::<KeyDto>();
    assert!(row <= ROW_CEILING_BYTES, "one row is {row} B of {ROW_CEILING_BYTES} B on the stack of httpd");
    let mut body = Vec::new();
    write_keys(&Fullest, (0, 0), &mut body).expect("a vector takes it all");
    assert!(body.len() <= LIST_CEILING_BYTES, "{} B", body.len());
    let list: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(list["keys"].as_array().map(Vec::len), Some(KEYS_AT_MOST), "a key with nothing to say is not told");
}

const FAILED_WRITE: usize = 40;

struct FailsOnce(usize);

impl std::io::Write for FailsOnce {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += 1;
        if self.0 == FAILED_WRITE { Err(std::io::ErrorKind::BrokenPipe.into()) } else { Ok(bytes.len()) }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_row_that_did_not_reach_the_client_ends_the_list_with_an_error() {
    assert!(write_keys(&Fullest, (0, 0), &mut FailsOnce(0)).is_err());
}
