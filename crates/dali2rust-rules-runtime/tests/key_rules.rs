mod support;

use dali2rust_contracts::msg::StepKind;
use dali2rust_domain::registry::LevelLimits;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::{KeyAction, KeyCommands, KeyEffect, KeyStep, KeyTarget, KeyVerb};
use dali2rust_rules_lang::RulesLangV1;
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{key_rules, reserved_name, InputRef, KeyOrigin, LampRef, LightTarget, Rule, RuleCompiler, RuleSet};
use dali2rust_rules_runtime::{
    rules_started_by, Effect, Engine, EngineInput, GroupState, InputEventKind, KeySource, LampState, LightVerb, WallTime, WorldSnapshot,
};

use support::{answered, NEWS_WITHIN_MS};

const HALL: u8 = 6;
const PORCH: u8 = 7;
const SCENE: u8 = 3;
const SECOND: u64 = 1_000;

fn lamp(id: u8) -> KeyTarget {
    KeyTarget::Lamp { adapter_id: 0, id }
}

fn rules(instance_number: u8, event: ButtonEvent, targets: &[KeyTarget], effect: KeyEffect) -> Vec<Rule> {
    let key = InputRef { adapter_id: 0, device_short_address: 5, instance_number };
    let name = reserved_name(key, event);
    let action = KeyAction { targets: targets.to_vec(), effect };
    action.check(event.into()).expect("a key may do this");
    key_rules(&KeyOrigin { key, event, name: &name, adapters: &[0, 1], clock_is_set: true }, &action)
}

fn short(targets: &[KeyTarget], effect: KeyEffect) -> Vec<Rule> {
    rules(0, ButtonEvent::ShortPress, targets, effect)
}

fn timed() -> Vec<Rule> {
    short(&[lamp(HALL)], KeyEffect::OnThenOff { level: Some(200), seconds: 5 })
}

fn slow() -> Vec<Rule> {
    let lit = [KeyVerb::Max, KeyVerb::Off].map(|verb| KeyStep::Light { target: lamp(HALL), verb });
    let lit = vec![lit[0], KeyStep::Wait(1_000), lit[1]];
    short(&[], KeyEffect::Commands(KeyCommands { depends_on: None, lit, dark: Vec::new(), repeats: false }))
}

fn compile(source: &str) -> RuleSet {
    RulesLangV1.compile(source, &StubResolver::permissive()).unwrap_or_else(|error| panic!("{error}\n{source}"))
}

fn with(keys: Vec<Rule>) -> Engine {
    let mut engine = Engine::new(0);
    engine.set_key_rules(keys, 0);
    engine
}

fn world(now_ms: u64, lit: &[u8]) -> WorldSnapshot {
    let state = |id: u8| {
        let is_on = lit.contains(&id);
        let level = Some(if is_on { 200 } else { 0 });
        LampState { adapter_id: 0, id: u16::from(id), is_on, level, cct_kelvin: None, last_level: level, bound: true, power_known: true, limits: LevelLimits::default() }
    };
    WorldSnapshot::empty(now_ms).with_view(|view| view.lamps.extend([HALL, PORCH].map(state)))
}

fn event(instance: u8, kind: InputEventKind, value: u16) -> EngineInput<'static> {
    EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(5),
        instance_number: Some(instance),
        instance_type: Some(1),
        instance_groups: [None; 3],
        kind,
        value,
    }
}

fn press() -> EngineInput<'static> {
    event(0, InputEventKind::ShortPress, ButtonEvent::ShortPress.code())
}

fn effects(engine: &mut Engine, input: EngineInput<'_>, world: &WorldSnapshot) -> Vec<Effect> {
    engine.handle(input, world).into_iter().flat_map(|outcome| outcome.effects).collect()
}

fn on(id: u8, verb: LightVerb) -> Effect {
    let target = LightTarget::Lamp(LampRef { adapter_id: 0, id: u16::from(id) });
    Effect::Light { target, verb, hold_hcl: true }
}

#[test]
fn the_first_lamp_decides_for_all_the_lamps_of_a_toggle() {
    let mut engine = with(short(&[lamp(HALL), lamp(PORCH)], KeyEffect::Toggle { level: None }));
    let both = |verb: LightVerb| vec![on(HALL, verb), on(PORCH, verb)];
    assert_eq!(effects(&mut engine, press(), &world(0, &[HALL])), both(LightVerb::Off));
    assert_eq!(effects(&mut engine, press(), &world(1, &[PORCH])), both(LightVerb::On { level: None }));
}

fn powered(states: &[(u8, Option<bool>)]) -> WorldSnapshot {
    let state = |&(id, power): &(u8, Option<bool>)| LampState {
        adapter_id: 0,
        id: u16::from(id),
        is_on: power == Some(true),
        level: None,
        cct_kelvin: None,
        last_level: None,
        bound: true,
        power_known: power.is_some(),
        limits: LevelLimits::default(),
    };
    WorldSnapshot::empty(0).with_view(|view| view.lamps.extend(states.iter().map(state)))
}

fn verb_of(engine: &mut Engine, world: &WorldSnapshot) -> Option<LightVerb> {
    let mut acted = effects(engine, press(), world);
    while let Some(target) = engine.take_asks().pop() {
        acted.extend(answered(engine, target, None, world).into_iter().flat_map(|outcome| outcome.effects));
    }
    match acted.first() {
        Some(Effect::Light { verb, .. }) => Some(*verb),
        _ => None,
    }
}

#[test]
fn the_first_lamp_whose_state_is_known_decides_a_toggle() {
    let mut engine = with(short(&[lamp(HALL), lamp(PORCH)], KeyEffect::Toggle { level: None }));
    let (lit, dark, unknown) = (Some(true), Some(false), None);
    let (off, on) = (Some(LightVerb::Off), Some(LightVerb::On { level: None }));
    for (hall, porch, verb) in [
        (unknown, lit, off),
        (unknown, dark, on),
        (dark, lit, on),
        (lit, dark, off),
        (unknown, unknown, on),
    ] {
        assert_eq!(verb_of(&mut engine, &powered(&[(HALL, hall), (PORCH, porch)])), verb, "{hall:?} {porch:?}");
    }
    let mut alone = with(short(&[lamp(HALL)], KeyEffect::Toggle { level: None }));
    assert_eq!(verb_of(&mut alone, &powered(&[(HALL, unknown)])), on, "one lamp nobody knows goes on");
}

#[test]
fn a_line_with_a_lamp_nobody_knows_is_dark_only_when_the_others_say_nothing_better() {
    let line = KeyTarget::All { adapter_id: 0 };
    let of = |hall, porch| powered(&[(HALL, hall), (PORCH, porch)]);
    let group = KeyTarget::Group { adapter_id: 0, id: 1 };
    let with_a_group = |world: WorldSnapshot, any_on, power_known| {
        let group = GroupState { adapter_id: 0, id: 1, any_on, all_off: !any_on, members: 0b11, power_known };
        world.with_view(|view| view.groups.push(group))
    };
    let mut engine = with(short(&[line, group], KeyEffect::Toggle { level: None }));
    let beside = |hall, porch, lit_group| with_a_group(of(hall, porch), lit_group, true);
    assert_eq!(verb_of(&mut engine, &beside(None, Some(true), false)), Some(LightVerb::Off), "one lit lamp lights the line");
    assert_eq!(verb_of(&mut engine, &beside(None, Some(false), true)), Some(LightVerb::Off), "the group answers for the line");
    assert_eq!(verb_of(&mut engine, &beside(Some(false), Some(false), true)), Some(LightVerb::On { level: None }));
    let empty = with_a_group(WorldSnapshot::empty(0), true, true);
    assert_eq!(verb_of(&mut engine, &empty), Some(LightVerb::Off), "a line without lamps says nothing");
    let mut group_first = with(short(&[group, lamp(PORCH)], KeyEffect::Toggle { level: None }));
    let grouped = |any_on, power_known| with_a_group(of(None, Some(true)), any_on, power_known);
    assert_eq!(verb_of(&mut group_first, &grouped(false, false)), Some(LightVerb::Off), "the lamp answers for the group");
    assert_eq!(verb_of(&mut group_first, &grouped(false, true)), Some(LightVerb::On { level: None }));
}

#[test]
fn commands_that_depend_on_a_lamp_nobody_knows_ask_the_lamps_they_drive() {
    let step = |id, verb| vec![KeyStep::Light { target: lamp(id), verb }];
    let commands = KeyCommands {
        depends_on: Some(lamp(HALL)),
        lit: step(PORCH, KeyVerb::Min),
        dark: step(PORCH, KeyVerb::Max),
        repeats: false,
    };
    let mut engine = with(short(&[], KeyEffect::Commands(commands)));
    let of = |hall, porch| powered(&[(HALL, hall), (PORCH, porch)]);
    assert_eq!(verb_of(&mut engine, &of(None, Some(true))), Some(LightVerb::RecallMin));
    assert_eq!(verb_of(&mut engine, &of(Some(false), Some(true))), Some(LightVerb::RecallMax));
}

#[test]
fn a_whole_line_asked_first_is_lit_when_any_of_its_lamps_is() {
    let line = KeyTarget::All { adapter_id: 0 };
    let mut engine = with(short(&[line, KeyTarget::All { adapter_id: 1 }], KeyEffect::Toggle { level: None }));
    let broadcast = |verb: LightVerb| {
        let one = |adapter_id| Effect::Light { target: LightTarget::Broadcast { adapter_id }, verb, hold_hcl: true };
        vec![one(0), one(1)]
    };
    assert_eq!(effects(&mut engine, press(), &world(0, &[PORCH])), broadcast(LightVerb::Off));
    assert_eq!(effects(&mut engine, press(), &world(1, &[])), broadcast(LightVerb::On { level: None }));
    let mut leaving = with(short(&[], KeyEffect::AllOff));
    assert_eq!(effects(&mut leaving, press(), &world(0, &[])), broadcast(LightVerb::Off));
}

#[test]
fn a_light_with_a_time_goes_out_by_itself_and_a_second_press_starts_the_time_again() {
    let mut engine = with(timed());
    let lit = vec![on(HALL, LightVerb::On { level: Some(200) })];
    assert_eq!(effects(&mut engine, press(), &world(0, &[])), lit);
    assert_eq!(effects(&mut engine, press(), &world(3 * SECOND, &[HALL])), lit);
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(6 * SECOND, &[HALL])), vec![]);
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(8 * SECOND, &[HALL])), vec![on(HALL, LightVerb::Off)]);
}

#[test]
fn a_light_with_a_time_goes_out_though_another_action_of_its_key_has_switched_it_on_again() {
    let mut keys = timed();
    keys.extend(rules(0, ButtonEvent::DoublePress, &[lamp(HALL)], KeyEffect::On { level: 200 }));
    let mut engine = with(keys);
    effects(&mut engine, press(), &world(0, &[]));
    let twice = event(0, InputEventKind::DoublePress, ButtonEvent::DoublePress.code());
    assert_eq!(effects(&mut engine, twice, &world(SECOND, &[HALL])), vec![on(HALL, LightVerb::On { level: Some(200) })]);
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(5 * SECOND, &[HALL])), vec![on(HALL, LightVerb::Off)]);
}

#[test]
fn a_night_level_holds_from_its_first_minute_to_the_one_before_its_last() {
    let night = KeyEffect::Night { level: None, night_level: 30, from_min: 23 * 60, to_min: 7 * 60 };
    let mut engine = with(short(&[lamp(HALL)], night));
    for (minute, level) in [(23 * 60 - 1, None), (23 * 60, Some(30)), (7 * 60 - 1, Some(30)), (7 * 60, None)] {
        let mut now = world(0, &[]);
        now.wall = Some(WallTime { minutes_of_day: minute, weekday: 0 });
        assert_eq!(effects(&mut engine, press(), &now), vec![on(HALL, LightVerb::On { level })], "{minute}");
        let mut lit = world(0, &[HALL]);
        lit.wall = now.wall;
        assert_eq!(effects(&mut engine, press(), &lit), vec![on(HALL, LightVerb::Off)], "{minute}");
    }
}

#[test]
fn a_hold_dims_the_other_way_each_time_and_scenes_follow_one_another() {
    let mut keys = rules(0, ButtonEvent::LongPressStart, &[lamp(HALL)], KeyEffect::Dim);
    keys.extend(rules(1, ButtonEvent::ShortPress, &[], KeyEffect::NextScene { scenes: vec![1, SCENE] }));
    let mut engine = with(keys);
    let start = || event(0, InputEventKind::LongPressStart, ButtonEvent::LongPressStart.code());
    let repeat = || event(0, InputEventKind::LongPressRepeat, ButtonEvent::LongPressRepeat.code());
    for verb in [LightVerb::DimUp, LightVerb::DimDown] {
        assert_eq!(effects(&mut engine, start(), &world(0, &[HALL])), vec![on(HALL, verb)]);
        assert_eq!(effects(&mut engine, repeat(), &world(1, &[HALL])), vec![on(HALL, verb)]);
    }
    let second = || event(1, InputEventKind::ShortPress, ButtonEvent::ShortPress.code());
    let scenes = [0, 1, 2].map(|at| match effects(&mut engine, second(), &world(at, &[])).first() {
        Some(Effect::SceneRecall { scene, .. }) => Some(*scene),
        _ => None,
    });
    assert_eq!(scenes, [Some(1), Some(SCENE), Some(1)]);
}

#[test]
fn the_first_lamp_decides_how_a_hold_dims_all_the_lamps() {
    let both = |verb| vec![on(HALL, verb), on(PORCH, verb)];
    for (lit, verb) in [
        (&[HALL][..], LightVerb::DimUp),
        (&[PORCH], LightVerb::Step(StepKind::OnAndUp)),
        (&[], LightVerb::Step(StepKind::OnAndUp)),
    ] {
        let mut engine = with(rules(0, ButtonEvent::LongPressStart, &[lamp(HALL), lamp(PORCH)], KeyEffect::Dim));
        let start = event(0, InputEventKind::LongPressStart, ButtonEvent::LongPressStart.code());
        assert_eq!(effects(&mut engine, start, &world(0, lit)), both(verb), "lit {lit:?}");
    }
}

const RAISED: LightVerb = LightVerb::Step(StepKind::OnAndUp);

fn holds(engine: &mut Engine, world: &WorldSnapshot) -> Vec<LightVerb> {
    let hold = |engine: &mut Engine| {
        let start = event(0, InputEventKind::LongPressStart, ButtonEvent::LongPressStart.code());
        let verbs: Vec<_> = effects(engine, start, world).iter().filter_map(verb_in).collect();
        assert!(verbs.windows(2).all(|two| two[0] == two[1]), "one hold, one way: {verbs:?}");
        verbs[0]
    };
    vec![hold(engine), hold(engine)]
}

fn verb_in(effect: &Effect) -> Option<LightVerb> {
    match effect {
        Effect::Light { verb, .. } | Effect::ClusterLight { verb, .. } => Some(*verb),
        _ => None,
    }
}

#[test]
fn the_first_lamp_that_is_there_and_known_decides_how_a_hold_dims() {
    let (up, down) = (LightVerb::DimUp, LightVerb::DimDown);
    let unbound = |mut world: WorldSnapshot, is_on| {
        world = world.with_view(|view| (view.lamps[0].bound, view.lamps[0].is_on, view.lamps[0].power_known) = (false, is_on, is_on));
        world
    };
    let of = |hall, porch| powered(&[(HALL, hall), (PORCH, porch)]);
    for (said, world, expected) in [
        ("deleted, then lit", powered(&[(PORCH, Some(true))]), [up, down]),
        ("deleted, then dark", powered(&[(PORCH, Some(false))]), [RAISED, RAISED]),
        ("deleted, then unknown", powered(&[(PORCH, None)]), [RAISED, RAISED]),
        ("unbound, then lit", unbound(of(None, Some(true)), false), [up, down]),
        ("unbound, then dark", unbound(of(None, Some(false)), false), [RAISED, RAISED]),
        ("unbound with an old state, then dark", unbound(of(None, Some(false)), true), [RAISED, RAISED]),
        ("unknown, then lit", of(None, Some(true)), [up, down]),
        ("unknown, then dark", of(None, Some(false)), [RAISED, RAISED]),
        ("dark, then lit", of(Some(false), Some(true)), [RAISED, RAISED]),
        ("lit, then dark", of(Some(true), Some(false)), [up, down]),
        ("nobody known", of(None, None), [RAISED, RAISED]),
    ] {
        let mut engine = with(rules(0, ButtonEvent::LongPressStart, &[lamp(HALL), lamp(PORCH)], KeyEffect::Dim));
        assert_eq!(holds(&mut engine, &world), expected, "{said}");
    }
}

#[test]
fn a_group_without_lamps_lets_the_next_one_decide_how_a_hold_dims() {
    let group = KeyTarget::Group { adapter_id: 0, id: 1 };
    for (members, any_on, power_known, porch, expected) in [
        (0, false, true, true, [LightVerb::DimUp, LightVerb::DimDown]),
        (0b11, false, false, true, [LightVerb::DimUp, LightVerb::DimDown]),
        (0b11, false, true, true, [RAISED, RAISED]),
        (0b11, true, false, false, [LightVerb::DimUp, LightVerb::DimDown]),
    ] {
        let row = GroupState { adapter_id: 0, id: 1, any_on, all_off: !any_on, members, power_known };
        let world = powered(&[(PORCH, Some(porch))]).with_view(|view| view.groups.push(row));
        let mut engine = with(rules(0, ButtonEvent::LongPressStart, &[group, lamp(PORCH)], KeyEffect::Dim));
        assert_eq!(holds(&mut engine, &world), expected, "{row:?}");
    }
}

#[test]
fn another_action_of_the_same_key_ends_the_pause_of_the_last_one() {
    let hold = || event(0, InputEventKind::LongPressStart, ButtonEvent::LongPressStart.code());
    let mut keys = slow();
    keys.extend(rules(0, ButtonEvent::LongPressStart, &[lamp(PORCH)], KeyEffect::Off));
    keys.extend(rules(1, ButtonEvent::ShortPress, &[lamp(PORCH)], KeyEffect::Off));
    let another_key = || event(1, InputEventKind::ShortPress, ButtonEvent::ShortPress.code());
    let nexts: [(fn() -> EngineInput<'static>, u32); 3] = [(press, 1), (hold, 1), (another_key, 0)];
    for (next, dropped) in nexts {
        let mut engine = with(keys.clone());
        effects(&mut engine, press(), &world(0, &[]));
        effects(&mut engine, next(), &world(500, &[HALL]));
        let rest = effects(&mut engine, EngineInput::Tick, &world(SECOND, &[HALL]));
        assert_eq!(rest.is_empty(), dropped == 1, "what the first press still owed");
        assert_eq!(engine.counters().continuations_dropped, dropped);
    }
}

const fn at(id: u8) -> LightTarget {
    LightTarget::Lamp(LampRef { adapter_id: 0, id: id as u16 })
}

fn unread(now_ms: u64) -> WorldSnapshot {
    WorldSnapshot { now_ms, ..powered(&[(HALL, None), (PORCH, None)]) }
}

fn effects_of_the_answer(engine: &mut Engine, id: u8, lit: Option<bool>, now_ms: u64) -> Vec<Effect> {
    answered(engine, at(id), lit, &unread(now_ms)).into_iter().flat_map(|outcome| outcome.effects).collect()
}

#[test]
fn a_second_press_while_the_lamp_is_asked_takes_nothing_from_the_first() {
    let mut engine = with(short(&[lamp(HALL)], KeyEffect::Toggle { level: None }));
    assert_eq!((effects(&mut engine, press(), &unread(0)), effects(&mut engine, press(), &unread(50))), (vec![], vec![]));
    assert_eq!(engine.take_asks(), [at(HALL)], "one question on the wire");
    assert_eq!(effects_of_the_answer(&mut engine, HALL, Some(true), 60), [on(HALL, LightVerb::Off)]);
    let dark = WorldSnapshot { now_ms: SECOND, ..powered(&[(HALL, Some(false))]) };
    assert_eq!(effects(&mut engine, EngineInput::Tick, &dark), [on(HALL, LightVerb::On { level: None })]);
    assert_eq!(engine.counters().continuations_dropped, 0);
}

#[test]
fn two_gestures_of_one_press_act_both_when_the_first_waits_for_a_lamp() {
    let mut keys = rules(0, ButtonEvent::Press, &[lamp(HALL)], KeyEffect::Toggle { level: None });
    keys.extend(short(&[lamp(PORCH)], KeyEffect::Off));
    let mut engine = with(keys);
    let down = event(0, InputEventKind::Press, ButtonEvent::Press.code());
    assert_eq!(effects(&mut engine, down, &unread(0)), []);
    assert_eq!(effects(&mut engine, press(), &unread(200)), [on(PORCH, LightVerb::Off)]);
    assert_eq!(effects_of_the_answer(&mut engine, HALL, Some(false), 210), [on(HALL, LightVerb::On { level: None })]);
}

#[test]
fn a_list_overtaken_while_it_asks_acts_up_to_its_pause_and_leaves_none() {
    let step = |id, verb| KeyStep::Light { target: lamp(id), verb };
    let lit = vec![step(HALL, KeyVerb::Max), KeyStep::Wait(1_000), step(HALL, KeyVerb::Off)];
    let list = KeyCommands { depends_on: Some(lamp(HALL)), lit, dark: vec![step(PORCH, KeyVerb::Min)], repeats: false };
    let mut keys = short(&[], KeyEffect::Commands(list));
    keys.extend(rules(0, ButtonEvent::DoublePress, &[lamp(PORCH)], KeyEffect::Off));
    keys.extend(rules(1, ButtonEvent::DoublePress, &[lamp(PORCH)], KeyEffect::Off));
    for (key, silent_first, owed) in [(0, false, false), (0, true, false), (1, false, true), (1, true, true)] {
        let mut engine = with(keys.clone());
        assert_eq!(effects(&mut engine, press(), &unread(0)), []);
        let other = event(key, InputEventKind::DoublePress, ButtonEvent::DoublePress.code());
        assert_eq!(effects(&mut engine, other, &unread(20)), [on(PORCH, LightVerb::Off)]);
        let asked = if silent_first { PORCH } else { HALL };
        if silent_first {
            assert_eq!(effects_of_the_answer(&mut engine, HALL, None, 40), []);
        }
        assert_eq!(engine.take_asks().last(), Some(&at(asked)));
        let answered_ms = 60 + NEWS_WITHIN_MS;
        assert_eq!(effects_of_the_answer(&mut engine, asked, Some(true), answered_ms), [on(HALL, LightVerb::RecallMax)]);
        let rest = effects(&mut engine, EngineInput::Tick, &unread(3 * SECOND));
        assert_eq!(rest == [on(HALL, LightVerb::Off)], owed, "key {key}, {silent_first}: {rest:?}");
        assert_eq!(engine.counters().continuations_dropped, u32::from(!owed));
    }
}

#[test]
fn rules_written_as_text_end_no_pause_however_they_are_named() {
    let document = "rule \"hall on\" { when input(5, 0) is short_press do lamp(6).off() wait 1s lamp(7).off() }\n\
                    rule \"hall off\" { when input(5, 0) is double_press do lamp(6).recall_max() }";
    let mut engine = with(Vec::new());
    engine.set_rules(Some(compile(document)), 0);
    let double = event(0, InputEventKind::DoublePress, ButtonEvent::DoublePress.code());
    for (input, now_ms) in [(press(), 0), (press(), 200), (double, 400)] {
        effects(&mut engine, input, &world(now_ms, &[HALL]));
    }
    let rest = effects(&mut engine, EngineInput::Tick, &world(2 * SECOND, &[HALL]));
    assert_eq!(rest, [on(PORCH, LightVerb::Off), on(PORCH, LightVerb::Off)], "each press carries its list to the end");
}

#[test]
fn a_light_that_goes_out_by_itself_ends_no_pause_of_its_key() {
    let mut keys = timed();
    let owed = [KeyStep::Wait(10_000), KeyStep::Light { target: lamp(PORCH), verb: KeyVerb::Max }];
    let list = KeyCommands { depends_on: None, lit: owed.to_vec(), dark: Vec::new(), repeats: false };
    keys.extend(rules(0, ButtonEvent::DoublePress, &[], KeyEffect::Commands(list)));
    let mut engine = with(keys);
    effects(&mut engine, press(), &world(0, &[]));
    effects(&mut engine, event(0, InputEventKind::DoublePress, ButtonEvent::DoublePress.code()), &world(1, &[HALL]));
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(5 * SECOND, &[HALL])), vec![on(HALL, LightVerb::Off)]);
    let rest = effects(&mut engine, EngineInput::Tick, &world(10 * SECOND + 1, &[]));
    assert_eq!(rest, vec![on(PORCH, LightVerb::RecallMax)]);
}

#[test]
fn a_saved_document_leaves_the_keys_at_work_and_a_saved_key_leaves_the_document() {
    let document = "rule \"doc\" { when input(5, 0) is short_press do lamp(7).off() wait 1s lamp(7).recall_max() }";
    let mut engine = with(slow());
    engine.set_rules(Some(compile(document)), 0);
    let first = vec![on(HALL, LightVerb::RecallMax), on(PORCH, LightVerb::Off)];
    assert_eq!(effects(&mut engine, press(), &world(0, &[])), first, "both answer one press");
    engine.set_rules(Some(compile(document)), 10);
    assert_eq!(engine.counters().continuations_dropped, 1, "only the document's own wait");
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(SECOND, &[])), vec![on(HALL, LightVerb::Off)]);

    effects(&mut engine, press(), &world(2 * SECOND, &[]));
    engine.set_key_rules(slow(), 2_010);
    assert_eq!(engine.counters().continuations_dropped, 1, "the same key goes on");
    engine.set_key_rules(timed(), 2_020);
    assert_eq!(engine.counters().continuations_dropped, 2, "a changed one does not");
    let rest = effects(&mut engine, EngineInput::Tick, &world(3 * SECOND, &[]));
    assert_eq!(rest, vec![on(PORCH, LightVerb::RecallMax)]);
    assert_eq!(engine.counters().rules_loaded, 1, "the rules of the document");
}

#[test]
fn a_rule_switched_off_by_a_rule_stays_off_when_a_key_is_saved() {
    let document = "rule \"a\" { when input(5, 0) is short_press do lamp(7).off() }\nrule \"b\" { when http trigger do rule(\"a\").disable() }";
    let mut engine = with(Vec::new());
    engine.set_rules(Some(compile(document)), 0);
    engine.handle(EngineInput::RunRule { name: "b", dry: false }, &world(0, &[]));
    engine.set_key_rules(slow(), 1);
    assert_eq!(effects(&mut engine, press(), &world(2, &[])), vec![on(HALL, LightVerb::RecallMax)]);
}

#[test]
fn the_timers_of_the_document_leave_room_for_a_key() {
    let timers: String = (0..16).map(|index| format!("timer(\"t{index}\").start(1h)\n")).collect();
    let (one, two) = timers.split_at(timers.find("timer(\"t8\")").expect("the ninth"));
    let document = format!("rule \"a\" {{ when http trigger do {one} }}\nrule \"b\" {{ when http trigger do {two} }}");
    let mut engine = with(timed());
    engine.set_rules(Some(compile(&document)), 0);
    effects(&mut engine, press(), &world(0, &[]));
    for name in ["a", "b"] {
        engine.handle(EngineInput::RunRule { name, dry: false }, &world(0, &[]));
    }
    assert_eq!(engine.counters().timers_active, 17, "neither takes the room of the other");
    effects(&mut engine, press(), &world(0, &[]));
    assert_eq!(engine.counters().timers_active, 17);
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(5 * SECOND, &[HALL])), vec![on(HALL, LightVerb::Off)]);
    effects(&mut engine, press(), &world(6 * SECOND, &[]));
    engine.set_key_rules(Vec::new(), 7 * SECOND);
    assert_eq!(engine.counters().timers_active, 16, "a cleared key takes its time along");
}

#[test]
fn a_timer_of_the_document_waits_for_it_to_compile_again_while_a_key_goes_on() {
    let document = "rule \"start\" { when http trigger do timer(\"hall\").start(5s) }\nrule \"out\" { when timer(\"hall\") fires do lamp(7).off() }";
    let mut engine = with(timed());
    engine.set_rules(Some(compile(document)), 0);
    engine.handle(EngineInput::RunRule { name: "start", dry: false }, &world(0, &[]));
    engine.set_rules(None, SECOND);
    effects(&mut engine, press(), &world(SECOND, &[]));
    assert_eq!(engine.next_deadline_ms(), Some(6 * SECOND), "only the time of the key is served");
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(5 * SECOND, &[])), vec![], "no rule hears this timer now");
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(6 * SECOND, &[HALL])), vec![on(HALL, LightVerb::Off)]);
    assert_eq!(engine.next_deadline_ms(), None, "an overdue timer must not keep the worker awake");
    engine.set_rules(Some(compile(document)), 7 * SECOND);
    assert_eq!(effects(&mut engine, EngineInput::Tick, &world(7 * SECOND, &[PORCH])), vec![on(PORCH, LightVerb::Off)]);
}

#[test]
fn a_key_names_the_rules_its_event_would_start() {
    let set = compile(
        "rule \"by group\" { when input(group=4, type=button) is short_press do log(\"x\") }\n\
         rule \"here\" { when input(dev=5, inst=0) is short_press do log(\"x\") }\n\
         rule \"next key\" { when input(dev=5, inst=1) is short_press do log(\"x\") }\n\
         rule \"off\" enabled false { when input(dev=5, inst=0) is short_press do log(\"x\") }\n\
         rule \"other gesture\" { when input(dev=5, inst=0) is double_press do log(\"x\") }\n\
         rule \"our node\" { when cluster.input(2, 5, 0) is short_press do log(\"x\") }\n\
         rule \"their node\" { when cluster.input(3, 5, 0) is short_press do log(\"x\") }",
    );
    let key = InputRef { adapter_id: 0, device_short_address: 5, instance_number: 0 };
    let source = KeySource { key, instance_groups: [Some(4), None, None], own_node: Some(2) };
    assert_eq!(rules_started_by(&set, &source, ButtonEvent::ShortPress.into()), ["by group", "here", "our node"]);
    assert_eq!(rules_started_by(&set, &source, ButtonEvent::DoublePress.into()), ["other gesture"]);
    let alone = KeySource { instance_groups: [None; 3], own_node: None, ..source };
    assert_eq!(rules_started_by(&set, &alone, ButtonEvent::ShortPress.into()), ["here"]);
}
