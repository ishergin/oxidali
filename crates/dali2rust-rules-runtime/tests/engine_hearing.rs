mod support;

use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::rooms::night::RoomSet;
use dali2rust_rules_model::{GroupRef, LampRef, LightTarget, NightTransition};
use dali2rust_rules_runtime::runtime::engine::{NightHere, NightTurned};
use dali2rust_rules_runtime::{ChangeOrigin, EngineInput, InputEventKind, PartialReason, WorldSnapshot};
use dali2rust_test_support::HeldNight;
use support::{engine, event_at, fired, world};

use EngineInput as In;
use InputEventKind as Kind;

const AT: (u8, u8) = (3, 1);
const CODE: u16 = 7;

fn wakes(trigger: &str, input: &EngineInput<'_>) -> bool {
    wakes_in(trigger, input, &world(0))
}

fn wakes_in(trigger: &str, input: &EngineInput<'_>, at: &WorldSnapshot) -> bool {
    let mut eng = engine(&format!("rule \"r\" {{ when {trigger} do log(\"x\") }}"));
    let heard = eng.reads_the_view(input, at);
    let woke = !eng.handle(input.clone(), at).is_empty();
    assert_eq!(heard, woke, "{trigger}: the view is read for the inputs that wake a rule and no other");
    woke
}

const BUTTON_WORDS: [(&str, Kind); 11] = [
    ("press", Kind::Press),
    ("release", Kind::Release),
    ("short_press", Kind::ShortPress),
    ("double_press", Kind::DoublePress),
    ("long_press_start", Kind::LongPressStart),
    ("long_press_repeat", Kind::LongPressRepeat),
    ("long_press_stop", Kind::LongPressStop),
    ("button_free", Kind::ButtonFree),
    ("button_stuck", Kind::ButtonStuck),
    ("movement", Kind::Movement),
    ("no_movement", Kind::NoMovement),
];

const EVERY_KIND: [Kind; 18] = [
    Kind::Press,
    Kind::Release,
    Kind::ShortPress,
    Kind::DoublePress,
    Kind::LongPressStart,
    Kind::LongPressRepeat,
    Kind::LongPressStop,
    Kind::ButtonStuck,
    Kind::ButtonFree,
    Kind::BecameOccupied,
    Kind::BecameVacant,
    Kind::Movement,
    Kind::NoMovement,
    Kind::OccupancyRepeat,
    Kind::LightCrossedAbove,
    Kind::LightCrossedBelow,
    Kind::PositionChanged,
    Kind::Generic,
];

#[test]
fn an_event_word_hears_its_own_event_and_no_other() {
    for (word, own) in BUTTON_WORDS {
        for kind in EVERY_KIND {
            let woke = wakes(&format!("input(dev=3, inst=1) is {word}"), &event_at(AT, kind, CODE));
            assert_eq!(woke, kind == own, "{word} on {kind:?}");
        }
    }
}

#[test]
fn any_event_and_a_raw_code_hear_a_report_once_and_never_its_derived_edge() {
    for kind in EVERY_KIND {
        let derived = matches!(kind, Kind::BecameOccupied | Kind::BecameVacant);
        assert_eq!(wakes("input(dev=3, inst=1) is any_event", &event_at(AT, kind, CODE)), !derived, "{kind:?}");
        assert_eq!(wakes("input(dev=3, inst=1) is event(data=7)", &event_at(AT, kind, CODE)), !derived, "{kind:?}");
        assert!(!wakes("input(dev=3, inst=1) is event(data=8)", &event_at(AT, kind, CODE)), "{kind:?}");
    }
}

#[test]
fn a_becomes_word_hears_the_edge_and_no_report() {
    for kind in EVERY_KIND {
        let input = event_at(AT, kind, CODE);
        assert_eq!(wakes("input(dev=3, inst=1) becomes occupied", &input), kind == Kind::BecameOccupied, "{kind:?}");
        assert_eq!(wakes("input(dev=3, inst=1) becomes vacant", &input), kind == Kind::BecameVacant, "{kind:?}");
        assert_eq!(wakes("input(dev=3, inst=1).position changes", &input), kind == Kind::PositionChanged, "{kind:?}");
    }
}

fn event_from(adapter_id: u8, short_address: Option<u8>, instance_number: Option<u8>, kind: Kind) -> In<'static> {
    In::InputEvent {
        adapter_id,
        short_address,
        instance_number,
        instance_type: Some(instance_type::PUSH_BUTTON),
        instance_groups: [Some(2), None, Some(9)],
        kind,
        value: CODE,
    }
}

#[test]
fn an_instance_is_its_adapter_its_device_and_its_number() {
    for (words, kind) in [
        ("is press", Kind::Press),
        ("becomes occupied", Kind::BecameOccupied),
        (".position changes", Kind::PositionChanged),
    ] {
        let trigger = format!("input(dev=3, inst=1) {words}").replace(") .", ").");
        assert!(wakes(&trigger, &event_from(0, Some(3), Some(1), kind)), "{trigger}");
        for (adapter, short, instance) in
            [(1, Some(3), Some(1)), (0, Some(4), Some(1)), (0, Some(3), Some(0)), (0, None, Some(1)), (0, Some(3), None)]
        {
            assert!(!wakes(&trigger, &event_from(adapter, short, instance, kind)), "{trigger} {adapter} {short:?} {instance:?}");
        }
    }
}

#[test]
fn an_instance_group_is_heard_from_any_of_the_three_slots_and_only_of_its_type() {
    let press = |adapter| event_from(adapter, None, None, Kind::Press);
    assert!(wakes("input(group=2) is press", &press(0)));
    assert!(wakes("input(group=9, type=button) is press", &press(0)));
    assert!(wakes("input(group=9, adapter=1) is press", &press(1)));
    for trigger in ["input(group=3) is press", "input(group=9, type=light) is press", "input(group=9, adapter=1) is press"] {
        assert!(!wakes(trigger, &press(0)), "{trigger}");
    }
    let untyped = event_at(AT, Kind::Press, CODE);
    assert!(!wakes("input(group=2) is press", &untyped), "no group, no match");
}

fn crossing(words: &str, from: u16, to: u16) -> bool {
    let mut eng = engine(&format!("rule \"r\" {{ when input(dev=3, inst=1).light crosses {words} do log(\"x\") }}"));
    assert!(eng.handle(event_at(AT, Kind::LightCrossedAbove, from), &world(0)).is_empty(), "the first value is a baseline");
    !eng.handle(event_at(AT, Kind::LightCrossedAbove, to), &world(1)).is_empty()
}

#[test]
fn light_crosses_its_threshold_only_from_the_other_side() {
    for (words, from, to, woke) in [
        ("above 100", 100, 101, true),
        ("above 100", 101, 102, false),
        ("above 100", 99, 100, false),
        ("below 100", 100, 99, true),
        ("below 100", 99, 98, false),
        ("below 100", 101, 100, false),
        ("above 300", 100, 0x3FE, true),
        ("above 300", 100, 0x3FF, false),
    ] {
        assert_eq!(crossing(words, from, to), woke, "{words}: {from} -> {to}");
    }
}

fn lamp_moved(adapter_id: u8, lamp_id: u16, (was_on, previous_level): (bool, Option<u8>), (is_on, level): (bool, Option<u8>)) -> In<'static> {
    In::LampChanged { adapter_id, lamp_id, is_on, level, was_on, previous_level, origin: ChangeOrigin::Unproven }
}

#[test]
fn a_lamp_turns_when_its_power_moves_and_crosses_when_its_level_does() {
    let (dark, dim, bright) = ((false, Some(0)), (true, Some(100)), (true, Some(101)));
    for (trigger, from, to, woke) in [
        ("lamp(1) turns on", dark, dim, true),
        ("lamp(1) turns on", dim, dark, false),
        ("lamp(1) turns on", dim, bright, false),
        ("lamp(1) turns off", dim, dark, true),
        ("lamp(1) turns off", dark, dim, false),
        ("lamp(1) turns off", dark, dark, false),
        ("lamp(1).level crosses above 100", dim, bright, true),
        ("lamp(1).level crosses above 100", bright, bright, false),
        ("lamp(1).level crosses above 100", dark, dim, false),
        ("lamp(1).level crosses below 101", bright, dim, true),
        ("lamp(1).level crosses below 101", dim, dark, false),
        ("lamp(1).level crosses below 100", bright, dim, false),
    ] {
        assert_eq!(wakes(trigger, &lamp_moved(0, 1, from, to)), woke, "{trigger}: {from:?} -> {to:?}");
        assert!(!wakes(trigger, &lamp_moved(0, 2, from, to)), "{trigger}: another lamp");
        assert!(!wakes(trigger, &lamp_moved(1, 1, from, to)), "{trigger}: another adapter");
    }
}

fn group_moved(adapter_id: u8, group_id: u16, was_any_on: bool, any_on: bool) -> In<'static> {
    In::GroupChanged { adapter_id, group_id, any_on, was_any_on, origin: ChangeOrigin::Unproven }
}

#[test]
fn a_group_becomes_lit_or_dark_only_when_it_was_not() {
    for (words, was, now, woke) in [
        ("any_on", false, true, true),
        ("any_on", true, true, false),
        ("any_on", true, false, false),
        ("all_off", true, false, true),
        ("all_off", false, false, false),
        ("all_off", false, true, false),
    ] {
        let trigger = format!("group(2) becomes {words}");
        assert_eq!(wakes(&trigger, &group_moved(0, 2, was, now)), woke, "{words}: {was} -> {now}");
        assert!(!wakes(&trigger, &group_moved(0, 3, was, now)), "{words}: another group");
        assert!(!wakes(&trigger, &group_moved(1, 2, was, now)), "{words}: another adapter");
    }
}

#[test]
fn a_scene_a_device_and_an_input_device_are_heard_by_their_whole_address() {
    let scene = |adapter_id, scene_id| In::SceneRecalled { adapter_id, scene_id, origin: ChangeOrigin::Unproven };
    assert!(wakes("scene(3) recalled", &scene(0, 3)));
    assert!(!wakes("scene(3) recalled", &scene(0, 4)));
    assert!(!wakes("scene(3) recalled", &scene(1, 3)));
    for (words, online) in [("comes online", true), ("goes offline", false)] {
        let trigger = format!("device(3) {words}");
        let seen = |adapter_id, short_address, online| In::DevicePresence { adapter_id, short_address, online };
        assert!(wakes(&trigger, &seen(0, 3, online)), "{words}");
        assert!(!wakes(&trigger, &seen(0, 3, !online)), "{words}: the other way");
        assert!(!wakes(&trigger, &seen(0, 4, online)), "{words}: another device");
        assert!(!wakes(&trigger, &seen(1, 3, online)), "{words}: another adapter");
    }
    let cycled = |adapter_id, short_address| In::PowerCycled { adapter_id, short_address };
    let cycle = "input device(dev=3) power cycled";
    assert!(wakes(cycle, &cycled(0, Some(3))));
    assert!(!wakes(cycle, &cycled(0, Some(4))) && !wakes(cycle, &cycled(1, Some(3))) && !wakes(cycle, &cycled(0, None)));
    let turned = |adapter_id, short_address| In::ManualConfigChanged { adapter_id, short_address };
    let manual = "input device(dev=3) manual config changed";
    assert!(wakes(manual, &turned(0, 3)));
    assert!(!wakes(manual, &turned(0, 4)) && !wakes(manual, &turned(1, 3)) && !wakes(manual, &cycled(0, Some(3))));
    assert!(!wakes(cycle, &turned(0, 3)));
}

const NIGHT_WORDS: [&str; 7] = [
    "night starts",
    "night ends",
    "night starts in room(1)",
    "night ends in room(\"Hall\")",
    "night starts in room(\"Bedroom\")",
    "night ends in room(2)",
    "night starts in room(\"Attic\")",
];

#[test]
fn a_night_is_heard_in_its_own_room_and_as_a_whole_only_when_it_is_everywhere() {
    let night = HeldNight::in_the_evening(&["Hall", "Bedroom"]);
    let at = WorldSnapshot { night: NightHere::read(&night, &night), ..world(0) };
    let rooms = |ids: &[u8]| ids.iter().copied().collect::<RoomSet>();
    let turned = |started: &[u8], ended: &[u8], everywhere| In::NightTurned {
        turned: NightTurned { started: rooms(started), ended: rooms(ended), everywhere },
        origin: ChangeOrigin::Outside,
    };
    for (input, heard) in [
        (turned(&[1], &[], None), vec!["night starts in room(1)"]),
        (turned(&[2], &[1], None), vec!["night ends in room(\"Hall\")", "night starts in room(\"Bedroom\")"]),
        (turned(&[2], &[], Some(NightTransition::Starts)), vec!["night starts", "night starts in room(\"Bedroom\")"]),
        (turned(&[], &[2], Some(NightTransition::Ends)), vec!["night ends", "night ends in room(2)"]),
        (turned(&[9], &[], Some(NightTransition::Ends)), vec!["night ends"]),
    ] {
        let woken: Vec<&str> = NIGHT_WORDS.into_iter().filter(|word| wakes_in(word, &input, &at)).collect();
        assert_eq!(woken, heard, "{input:?}");
    }
}

#[test]
fn an_override_edge_is_heard_by_its_target_and_its_direction() {
    let on = |id| LightTarget::Group(GroupRef { adapter_id: 0, id });
    let edge = |started, target| In::HclOverride { started, target };
    for (words, started) in [("starts", true), ("clears", false)] {
        let trigger = format!("hcl override {words} for group(2)");
        assert!(wakes(&trigger, &edge(started, on(2))), "{words}");
        assert!(!wakes(&trigger, &edge(!started, on(2))), "{words}: the other edge");
        assert!(!wakes(&trigger, &edge(started, on(3))), "{words}: another group");
        let lamp = LightTarget::Lamp(LampRef { adapter_id: 0, id: 2 });
        assert!(!wakes(&trigger, &edge(started, lamp)), "{words}: a lamp of the same number");
    }
}

#[test]
fn the_engine_s_own_facts_are_heard_by_their_own_triggers() {
    let failed = |name| In::RuleFailed { name, depth: 0 };
    let mqtt = |topic, payload, truncated| In::MqttMessage { topic, payload, truncated };
    assert!(wakes("controller starts", &In::ControllerStarts));
    assert!(!wakes("controller starts", &In::ControllerActive { active: true }));
    assert!(wakes("controller becomes active", &In::ControllerActive { active: true }));
    assert!(!wakes("controller becomes active", &In::ControllerActive { active: false }));
    assert!(!wakes("controller becomes active", &In::ControllerStarts));
    assert!(wakes("rule(\"r\") fails", &failed("r")) && !wakes("rule(\"r\") fails", &failed("s")));
    assert!(wakes("mqtt \"t\"", &mqtt("t", b"", true)) && !wakes("mqtt \"t\"", &mqtt("u", b"", false)));
    assert!(wakes("mqtt \"t\" is \"a\"", &mqtt("t", b"a", false)));
    assert!(!wakes("mqtt \"t\" is \"a\"", &mqtt("t", b"a", true)), "a cut payload");
    assert!(!wakes("mqtt \"t\" is \"a\"", &mqtt("t", b"b", false)), "another payload");
}

#[test]
fn a_rule_with_two_triggers_on_one_event_runs_once() {
    let mut eng = engine(
        "rule \"r\" cooldown 0ms { when input(dev=3, inst=1) is press when input(dev=3, inst=1) is any_event do log(\"x\") }",
    );
    assert_eq!(fired(&eng.handle(event_at(AT, Kind::Press, 1), &world(0))), ["r"]);
}

#[test]
fn a_disabled_rule_counts_what_it_heard_and_nothing_else() {
    let mut eng = engine("rule \"r\" enabled false { when input(dev=3, inst=1) is press do log(\"x\") }");
    assert!(eng.handle(event_at(AT, Kind::Press, 1), &world(0)).is_empty());
    assert!(eng.handle(event_at(AT, Kind::Release, 0), &world(1)).is_empty());
    assert_eq!(eng.counters().suppressed_disabled, 1);
}

#[test]
fn a_local_trigger_is_heard_by_a_passive_controller_too() {
    let mut eng = engine("rule \"r\" { when input(dev=3, inst=1) is press do log(\"x\") }");
    let passive = WorldSnapshot { controller_active: false, ..world(0) };
    assert_eq!(fired(&eng.handle(event_at(AT, Kind::Press, 1), &passive)), ["r"]);
}

#[test]
fn a_reading_of_the_event_is_what_the_event_carried() {
    let value_of = |trigger: &str, words: &str, input: EngineInput<'static>| {
        let mut eng = engine(&format!("rule \"r\" {{ when {trigger} do var(\"v\").add({words}) if var(\"v\") == 7 {{ log(\"x\") }} }}"));
        let out = eng.handle(input, &world(0)).remove(0);
        (out.effects.len(), out.partial)
    };
    let press = event_from(0, Some(7), Some(7), Kind::Press);
    let any = "input(dev=7, inst=7) is press";
    assert_eq!(value_of(any, "event.value", press.clone()), (1, None));
    assert_eq!(value_of(any, "event.device", press.clone()), (1, None));
    assert_eq!(value_of(any, "event.instance", press.clone()), (1, None));
    assert_eq!(value_of(any, "event.option + 5", press), (1, None));
    let scene = In::SceneRecalled { adapter_id: 0, scene_id: 7, origin: ChangeOrigin::Unproven };
    assert_eq!(value_of("scene(7) recalled", "event.value", scene.clone()), (1, None));
    for words in ["event.device", "event.instance", "event.option"] {
        assert_eq!(value_of("scene(7) recalled", words, scene.clone()), (0, Some(PartialReason::ConditionUnevaluable)));
    }
    assert_eq!(value_of("lamp(1).level crosses above 5", "event.value", lamp_moved(0, 1, (true, Some(5)), (true, Some(7)))), (1, None));
    assert_eq!(value_of("group(2) becomes any_on", "event.value + 6", group_moved(0, 2, false, true)), (1, None));
}
