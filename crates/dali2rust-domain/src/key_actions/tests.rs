use dali2rust_button_record::{Condition, PortMode, Settings, SettingsWriter, Step, Target, SETTINGS_BYTES};

use super::standin::{adopted, does_the_same, gesture_of, sources_of, standin_in, standin_of, with_standin, Standin};
use super::*;

const HALL: KeyTarget = KeyTarget::Group { adapter_id: 0, id: 2 };
const DESK: KeyTarget = KeyTarget::Lamp { adapter_id: 0, id: 7 };
const FLOOR: KeyTarget = KeyTarget::Channel(5);
const PRESS: KeyGesture = KeyGesture::Button(ButtonEvent::ShortPress);
const HOLD: KeyGesture = KeyGesture::Button(ButtonEvent::LongPressStart);

fn deed(targets: &[KeyTarget], effect: KeyEffect) -> KeyAction {
    KeyAction { targets: targets.to_vec(), effect }
}

fn list(depends_on: Option<KeyTarget>, lit: &[KeyStep], dark: &[KeyStep], repeats: bool) -> KeyAction {
    let commands = KeyCommands { depends_on, lit: lit.to_vec(), dark: dark.to_vec(), repeats };
    deed(&[], KeyEffect::Commands(commands))
}

fn light(target: KeyTarget, verb: KeyVerb) -> KeyStep {
    KeyStep::Light { target, verb }
}

fn on_the_wire(target: KeyTarget) -> Option<Target> {
    match target {
        KeyTarget::Lamp { adapter_id: 0, id: 7 } => Some(Target::Short(17)),
        KeyTarget::Group { adapter_id: 0, id } => Some(Target::Group(id)),
        KeyTarget::All { adapter_id: 0 } => Some(Target::Broadcast),
        _ => None,
    }
}

fn back(target: Target) -> Option<KeyTarget> {
    match target {
        Target::Short(17) => Some(DESK),
        Target::Short(_) => None,
        Target::Group(id) => Some(KeyTarget::Group { adapter_id: 0, id }),
        Target::Broadcast => Some(KeyTarget::All { adapter_id: 0 }),
    }
}

#[test]
fn a_bad_action_names_the_field_that_is_wrong() {
    let night = |level, night_level, from_min, to_min| {
        deed(&[HALL], KeyEffect::Night { level, night_level, from_min, to_min })
    };
    let eight = [light(HALL, KeyVerb::Off); MAX_KEY_STEPS + 1];
    let cases = [
        (deed(&[], KeyEffect::Off), "targets"),
        (deed(&[HALL], KeyEffect::AllOff), "targets"),
        (deed(&[HALL, HALL], KeyEffect::Off), "targets[1]"),
        (deed(&[HALL, KeyTarget::Group { adapter_id: 0, id: 16 }], KeyEffect::Off), "targets[1]"),
        (deed(&[KeyTarget::Lamp { adapter_id: 8, id: 0 }], KeyEffect::Off), "targets[0]"),
        (deed(&[FLOOR], KeyEffect::Scene { scene: 1 }), "targets[0]"),
        (deed(&[HALL, DESK], KeyEffect::NextScene { scenes: vec![1, 2] }), "targets"),
        (deed(&[HALL], KeyEffect::Toggle { level: Some(0) }), "level"),
        (deed(&[HALL], KeyEffect::On { level: 255 }), "level"),
        (deed(&[HALL], KeyEffect::Scene { scene: 16 }), "scene"),
        (deed(&[HALL], KeyEffect::Temperature { kelvin: 999, level: None }), "kelvin"),
        (deed(&[HALL], KeyEffect::OnThenOff { level: None, seconds: 0 }), "seconds"),
        (night(None, 0, 60, 120), "night_level"),
        (night(None, 10, MINUTES_PER_DAY, 120), "from"),
        (night(None, 10, 60, 60), "to"),
        (deed(&[], KeyEffect::NextScene { scenes: vec![1] }), "scenes"),
        (deed(&[HALL], KeyEffect::Dim), "kind"),
        (list(None, &[], &[], false), "lit"),
        (list(None, &eight, &[], false), "lit"),
        (list(None, &eight[..1], &eight[..1], false), "dark"),
        (list(Some(HALL), &eight[..1], &[light(FLOOR, KeyVerb::Scene(1))], false), "dark[0]"),
        (list(None, &[light(HALL, KeyVerb::Off), KeyStep::Wait(0)], &[], false), "lit[1]"),
        (list(None, &eight[..1], &[], true), "repeats"),
    ];
    for (action, field) in cases {
        assert_eq!(action.check(PRESS), Err(field.to_owned()), "{action:?}");
    }
    let waits = list(None, &[light(HALL, KeyVerb::StepUp), KeyStep::Wait(10)], &[], true);
    assert_eq!(waits.check(HOLD), Err("repeats".to_owned()));
}

#[test]
fn a_standin_repeats_the_deed_and_a_deed_beyond_the_button_becomes_the_nearest_one() {
    let (hall, desk) = (Target::Group(2), Target::Short(17));
    let toggle = |on: Vec<Step>| Standin {
        repeats: false,
        condition: Condition::Lamp(hall),
        lit: vec![Step::Off(hall), Step::Off(desk)],
        dark: on,
        back: None,
    };
    let last = toggle(vec![Step::LastActive(hall), Step::LastActive(desk)]);
    let both = [HALL, FLOOR, DESK];
    let standin = |effect| standin_of(&deed(&both, effect), &on_the_wire);
    assert_eq!(standin(KeyEffect::Toggle { level: None }), Some(last.clone()));
    assert_eq!(standin(KeyEffect::OnThenOff { level: None, seconds: 60 }), Some(last));
    let night = KeyEffect::Night { level: Some(200), night_level: 10, from_min: 0, to_min: 60 };
    assert_eq!(standin(night), Some(toggle(vec![Step::Level(hall, 200), Step::Level(desk, 200)])));

    let always = |lit: Vec<Step>| Some(Standin::always(lit));
    let warm = KeyEffect::Temperature { kelvin: 2_700, level: Some(90) };
    assert_eq!(standin_of(&deed(&[HALL], warm), &on_the_wire), always(vec![Step::Temperature(hall, 370), Step::Level(hall, 90)]));
    let cycle = deed(&[], KeyEffect::NextScene { scenes: vec![4, 5] });
    assert_eq!(standin_of(&cycle, &on_the_wire), always(vec![Step::Scene(Target::Broadcast, 4)]));
    assert_eq!(standin_of(&deed(&[], KeyEffect::AllOff), &on_the_wire), always(vec![Step::Off(Target::Broadcast)]));
    assert_eq!(standin_of(&deed(&[FLOOR], KeyEffect::Off), &on_the_wire), None, "a lamp of another wire is not reached");
}

#[test]
fn a_list_keeps_its_steps_and_a_condition_the_button_cannot_ask_falls_back_to_its_memory() {
    let steps = [light(DESK, KeyVerb::StepUp), KeyStep::Wait(500), light(FLOOR, KeyVerb::Off)];
    let action = list(Some(FLOOR), &steps, &[light(HALL, KeyVerb::Colour([200, 40, 255]))], false);
    let expected = Standin {
        repeats: false,
        condition: Condition::Remembered,
        lit: vec![Step::StepUp(Target::Short(17)), Step::Pause(500)],
        dark: vec![Step::Colour(Target::Group(2), [147, 5, 254])],
        back: None,
    };
    assert_eq!(standin_of(&action, &on_the_wire), Some(expected));
}

#[test]
fn what_the_button_carries_is_adopted_as_the_deed_it_stands_for() {
    let deeds = [
        (PRESS, deed(&[HALL, DESK], KeyEffect::Toggle { level: None })),
        (PRESS, deed(&[HALL], KeyEffect::Toggle { level: Some(120) })),
        (PRESS, deed(&[HALL], KeyEffect::On { level: 254 })),
        (PRESS, deed(&[DESK], KeyEffect::Off)),
        (PRESS, deed(&[HALL], KeyEffect::Scene { scene: 3 })),
        (PRESS, deed(&[HALL], KeyEffect::Colour { rgb: [200, 0, 255], level: None })),
        (HOLD, deed(&[HALL], KeyEffect::Dim)),
        (PRESS, list(Some(DESK), &[light(HALL, KeyVerb::Max)], &[KeyStep::Wait(9), light(HALL, KeyVerb::Off)], false)),
        (PRESS, list(None, &[light(HALL, KeyVerb::Off), light(DESK, KeyVerb::Max)], &[], false)),
        (HOLD, list(None, &[light(HALL, KeyVerb::StepUp)], &[], true)),
    ];
    for (event, action) in deeds {
        assert_eq!(action.check(event), Ok(()));
        let standin = standin_of(&action, &on_the_wire).expect("the button can do it");
        assert_eq!(adopted(&standin, event, &back), Some(action));
    }
}

#[test]
fn a_step_the_controller_has_no_verb_for_is_not_adopted() {
    let raw = Step::Raw16 { frame: 0xFF00, twice: false };
    for step in [raw, Step::Warmer(Target::Group(2)), Step::Off(Target::Short(3))] {
        let standin = Standin::always(vec![step]);
        assert_eq!(adopted(&standin, PRESS, &back), None, "{step:?}");
    }
}

fn record(keys: &[(u8, KeyGesture, &KeyAction)]) -> Settings {
    let mut settings = SettingsWriter::new(PortMode::FourKeys).indicators(true).encoder(true, 2).finish().expect("empty");
    for (instance, event, action) in keys {
        let standin = standin_of(action, &on_the_wire);
        settings = with_standin(&settings, Some(9), (*instance, *event), standin.as_ref()).expect("fits");
    }
    settings
}

#[test]
fn replacing_one_key_of_a_record_keeps_the_others_and_their_order() {
    let (off, on) = (deed(&[HALL], KeyEffect::Off), deed(&[HALL], KeyEffect::On { level: 100 }));
    let held = record(&[(0, PRESS, &off), (1, PRESS, &on), (0, HOLD, &off)]);
    let same = with_standin(&held, Some(9), (0, PRESS), standin_of(&off, &on_the_wire).as_ref()).expect("fits");
    assert_eq!(same, held);
    let changed = with_standin(&held, Some(9), (1, PRESS), standin_of(&off, &on_the_wire).as_ref()).expect("fits");
    let keys = |settings: &Settings| -> Vec<(u8, Option<KeyGesture>)> {
        settings.actions().map(|(_, action)| (action.instance, gesture_of(action.source))).collect()
    };
    assert_eq!(keys(&changed), keys(&held));
    assert_eq!((changed.indicators_fitted(), changed.encoder_reversed(), changed.transitions_per_detent()), (true, true, 2));
    let cleared = with_standin(&held, Some(9), (0, PRESS), None).expect("fits");
    assert_eq!(keys(&cleared), [(1, Some(PRESS)), (0, Some(HOLD))]);
    assert_eq!(cleared.controllers_group(), Some(9));
}

#[test]
fn a_record_with_no_room_left_refuses_one_more_key() {
    let coloured = deed(&[HALL, DESK], KeyEffect::Colour { rgb: [1, 2, 3], level: Some(9) });
    let (mut settings, mut kept) = (Settings::DEFAULT, 0);
    let refused = ButtonEvent::ALL.into_iter().flat_map(|event| (0..4).map(move |key| (key, KeyGesture::Button(event)))).find_map(|key| {
        match with_standin(&settings, None, key, standin_of(&coloured, &on_the_wire).as_ref()) {
            Ok(next) => {
                (settings, kept) = (next, kept + 1);
                None
            }
            Err(error) => Some(error),
        }
    });
    assert_eq!(refused, Some(dali2rust_button_record::RecordError::Full));
    assert!(kept > 4 && settings.bytes().len() == SETTINGS_BYTES);
}

#[test]
fn every_gesture_has_its_own_name_code_and_source_in_the_record() {
    let mut known = Vec::new();
    for gesture in KeyGesture::all() {
        let (forward, back) = sources_of(gesture);
        for source in std::iter::once(forward).chain(back) {
            assert!(!known.contains(&source), "{source:?}");
            assert_eq!(gesture_of(source), Some(gesture));
            known.push(source);
        }
        assert_eq!((KeyGesture::from_code(gesture.code()), KeyGesture::from_name(gesture.name())), (Some(gesture), Some(gesture)));
    }
}

fn every_simple_effect() -> [KeyEffect; 11] {
    let level = Some(90);
    [
        KeyEffect::Toggle { level },
        KeyEffect::OnThenOff { level, seconds: 60 },
        KeyEffect::Night { level, night_level: 10, from_min: 0, to_min: 60 },
        KeyEffect::On { level: 90 },
        KeyEffect::Off,
        KeyEffect::Scene { scene: 3 },
        KeyEffect::Temperature { kelvin: 2_700, level },
        KeyEffect::Temperature { kelvin: 2_700, level: None },
        KeyEffect::Colour { rgb: [1, 2, 3], level },
        KeyEffect::Colour { rgb: [1, 2, 3], level: None },
        KeyEffect::Dim,
    ]
}

#[test]
fn every_simple_action_on_as_many_targets_as_it_may_have_fits_an_empty_record() {
    let several: Vec<KeyTarget> = (0..8).map(|id| KeyTarget::Group { adapter_id: 0, id }).collect();
    assert_eq!(several.len(), MAX_KEY_TARGETS);
    for effect in every_simple_effect() {
        let standin = standin_of(&deed(&several, effect.clone()), &on_the_wire).expect("the button can do it");
        let fits = with_standin(&Settings::DEFAULT, Some(9), (0, HOLD), Some(&standin));
        assert!(fits.is_ok(), "{effect:?}: {fits:?}");
    }
}

#[test]
fn a_colour_with_a_level_on_more_targets_than_the_steps_allow_keeps_the_level_only() {
    let groups = |count| -> Vec<KeyTarget> { (0..count).map(|id| KeyTarget::Group { adapter_id: 0, id }).collect() };
    let (warm, red) = (
        KeyEffect::Temperature { kelvin: 2_700, level: Some(90) },
        KeyEffect::Colour { rgb: [254, 0, 0], level: Some(90) },
    );
    for effect in [warm, red] {
        let of = |count| standin_of(&deed(&groups(count), effect.clone()), &on_the_wire).expect("a stand-in");
        assert_eq!((of(4).lit.len(), does_the_same(&effect, &of(4))), (8, true));
        let levels: Vec<Step> = (0..5).map(|id| Step::Level(Target::Group(id), 90)).collect();
        assert_eq!((of(5).lit, does_the_same(&effect, &of(5))), (levels, false));
    }
}

const TURN: KeyGesture = KeyGesture::Turn;
const PUSHED: KeyGesture = KeyGesture::PushAndTurn;
const WARM_TO_COOL: KeyEffect = KeyEffect::TurnTemperature { from_kelvin: 2_700, to_kelvin: 6_500 };
const COOL_TO_WARM: KeyEffect = KeyEffect::TurnTemperature { from_kelvin: 6_500, to_kelvin: 2_700 };

#[test]
fn a_turn_takes_only_the_actions_of_a_turn_and_a_press_takes_none_of_them() {
    let turns = [KeyEffect::TurnBrightness, WARM_TO_COOL, KeyEffect::TurnColour];
    for effect in turns.clone() {
        assert_eq!(deed(&[HALL, FLOOR], effect.clone()).check(TURN), Ok(()));
        assert_eq!(deed(&[HALL], effect.clone()).check(PUSHED), Ok(()));
        assert_eq!(deed(&[HALL], effect).check(PRESS), Err("kind".to_owned()));
    }
    assert_eq!(deed(&[HALL], KeyEffect::Dim).check(TURN), Err("kind".to_owned()));
    assert_eq!(list(None, &[light(HALL, KeyVerb::StepUp)], &[], false).check(TURN), Err("kind".to_owned()));
    let white = |from_kelvin, to_kelvin| deed(&[HALL], KeyEffect::TurnTemperature { from_kelvin, to_kelvin }).check(TURN);
    assert_eq!(white(999, 6_500), Err("from_kelvin".to_owned()));
    assert_eq!(white(2_700, 10_001), Err("to_kelvin".to_owned()));
    assert_eq!(white(2_700, 2_700), Err("to_kelvin".to_owned()));
}

fn both_ways(forward: Standin, back: &[Step]) -> Option<Standin> {
    Some(Standin { back: Some(Box::new(Standin::always(back.to_vec()))), ..forward })
}

#[test]
fn a_button_turns_its_lamps_both_ways_by_itself() {
    let (hall, desk) = (Target::Group(2), Target::Short(17));
    let of = |targets: &[KeyTarget], effect| standin_of(&deed(targets, effect), &on_the_wire);
    let brighter = Standin {
        condition: Condition::Lamp(hall),
        dark: vec![Step::OnAndStepUp(hall), Step::OnAndStepUp(desk)],
        ..Standin::always(vec![Step::Up(hall), Step::Up(desk)])
    };
    let dimmer = [Step::Down(hall), Step::Down(desk)];
    assert_eq!(of(&[HALL, FLOOR, DESK], KeyEffect::TurnBrightness), both_ways(brighter, &dimmer));
    let (cooler, warmer) = ([Step::Cooler(hall); 4], [Step::Warmer(hall); 4]);
    assert_eq!(of(&[HALL], WARM_TO_COOL), both_ways(Standin::always(cooler.to_vec()), &warmer));
    assert_eq!(of(&[HALL], COOL_TO_WARM), both_ways(Standin::always(warmer.to_vec()), &cooler));
    let hues = both_ways(Standin::always(vec![Step::HueForward(hall)]), &[Step::HueBack(hall)]);
    assert_eq!(of(&[HALL], KeyEffect::TurnColour), hues);
    assert_eq!(of(&[FLOOR], KeyEffect::TurnBrightness), None);
    let same = |effect: KeyEffect| does_the_same(&effect, &of(&[HALL], effect.clone()).expect("a stand-in"));
    assert!(same(KeyEffect::TurnBrightness) && same(KeyEffect::TurnColour));
    assert!(!same(WARM_TO_COOL), "the button does not know the limits");
}

#[test]
fn both_ways_of_a_knob_are_adopted_as_one_action() {
    for effect in [KeyEffect::TurnBrightness, WARM_TO_COOL, COOL_TO_WARM, KeyEffect::TurnColour] {
        let action = deed(&[HALL, DESK], effect);
        let standin = standin_of(&action, &on_the_wire).expect("the button can do it");
        assert_eq!(adopted(&standin, TURN, &back), Some(action));
        assert_eq!(adopted(&Standin { back: None, ..standin }, TURN, &back), None, "one way only");
    }
    let hall = Target::Group(2);
    let of = |ahead, behind| both_ways(Standin::always(vec![ahead]), &[behind]).expect("two ways");
    let brighter = Some(deed(&[HALL], KeyEffect::TurnBrightness));
    assert_eq!(adopted(&of(Step::StepUp(hall), Step::StepDownAndOff(hall)), TURN, &back), brighter);
    assert_eq!(adopted(&of(Step::StepDown(hall), Step::StepUp(hall)), TURN, &back), None, "the other way round");
    assert_eq!(adopted(&of(Step::Max(hall), Step::Off(hall)), TURN, &back), None);
}

#[test]
fn a_knob_is_replaced_in_the_record_as_a_pair_and_leaves_no_half_behind() {
    let empty = SettingsWriter::new(PortMode::EncoderWithPushAndKey).finish().expect("empty");
    let brightness = standin_of(&deed(&[HALL], KeyEffect::TurnBrightness), &on_the_wire).expect("a stand-in");
    let hues = standin_of(&deed(&[HALL], KeyEffect::TurnColour), &on_the_wire).expect("a stand-in");
    let turned = with_standin(&empty, Some(9), (0, TURN), Some(&brightness)).expect("fits");
    let both = with_standin(&turned, Some(9), (0, PUSHED), Some(&hues)).expect("fits");
    assert_eq!((standin_in(&both, 0, TURN), standin_in(&both, 0, PUSHED)), (Some(brightness.clone()), Some(hues.clone())));
    let changed = with_standin(&both, Some(9), (0, TURN), Some(&hues)).expect("fits");
    assert_eq!((changed.actions().count(), standin_in(&changed, 0, TURN)), (4, Some(hues.clone())));
    let one_way = Standin { back: None, ..hues.clone() };
    let halved = with_standin(&both, Some(9), (0, TURN), Some(&one_way)).expect("fits");
    assert_eq!((halved.actions().count(), standin_in(&halved, 0, TURN)), (3, Some(one_way)));
    let back_only = Standin { back: hues.back, ..Standin::always(Vec::new()) };
    let other_half = with_standin(&empty, Some(9), (0, TURN), Some(&back_only)).expect("fits");
    assert_eq!((other_half.actions().count(), standin_in(&other_half, 0, TURN)), (1, Some(back_only)));
    let cleared = with_standin(&both, Some(9), (0, TURN), None).expect("fits");
    assert_eq!((cleared.actions().count(), standin_in(&cleared, 0, TURN)), (2, None));
}

#[test]
fn a_knob_action_on_as_many_targets_as_it_may_have_fits_an_empty_record() {
    let several: Vec<KeyTarget> = (0..8).map(|id| KeyTarget::Group { adapter_id: 0, id }).collect();
    let empty = SettingsWriter::new(PortMode::EncoderWithPushAndKey).finish().expect("empty");
    for effect in [KeyEffect::TurnBrightness, WARM_TO_COOL, KeyEffect::TurnColour] {
        let standin = standin_of(&deed(&several, effect.clone()), &on_the_wire).expect("the button can do it");
        let fits = with_standin(&empty, Some(9), (0, TURN), Some(&standin));
        assert!(fits.is_ok(), "{effect:?}: {fits:?}");
    }
}
