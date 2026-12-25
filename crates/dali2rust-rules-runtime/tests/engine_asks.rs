mod support;

use dali2rust_rules_model::{GroupRef, LampRef, LightTarget};
use dali2rust_rules_runtime::runtime::engine::{Engine, EngineInput, GroupState, LampState, LightVerb, WorldSnapshot, MAX_PENDING_CONTINUATIONS};
use dali2rust_rules_runtime::Effect;

use support::{engine, event_at, group, lamp, world, NEWS_WITHIN_MS};
use dali2rust_rules_runtime::runtime::engine::InputEventKind;

const LAMP: u16 = 1;
const OTHER: u16 = 2;
const ANSWER_WITHIN_MS: u64 = 400;
const TOGGLE: &str = "rule \"key\" cooldown 0ms { when input(dev=5, inst=0) is press do lamp(1).toggle() }";

const fn at(id: u16) -> LightTarget {
    LightTarget::Lamp(LampRef { adapter_id: 0, id })
}

fn unread(id: u16) -> LampState {
    LampState { power_known: false, ..lamp(id, false, None) }
}

fn seen(now_ms: u64, lamps: Vec<LampState>) -> WorldSnapshot {
    world(now_ms).with_view(|view| view.lamps = lamps)
}

fn pressed(engine: &mut Engine, world: &WorldSnapshot) -> Vec<LightVerb> {
    told(engine, event_at((5, 0), InputEventKind::Press, 1), world)
}

fn told(engine: &mut Engine, input: EngineInput<'_>, world: &WorldSnapshot) -> Vec<LightVerb> {
    let effects = engine.handle(input, world).into_iter().flat_map(|outcome| outcome.effects);
    effects.filter_map(|effect| if let Effect::Light { verb, .. } = effect { Some(verb) } else { None }).collect()
}

const fn answer(id: u16, lit: Option<bool>) -> EngineInput<'static> {
    EngineInput::LitAnswered { target: at(id), lit }
}

fn answered(engine: &mut Engine, (id, lit): (u16, Option<bool>), at: &dyn Fn(u64) -> WorldSnapshot, now_ms: u64) -> Vec<LightVerb> {
    assert_eq!(told(engine, answer(id, lit), &at(now_ms)), [], "news of another controller may be on its way");
    assert_eq!(told(engine, EngineInput::Tick, &at(now_ms + NEWS_WITHIN_MS - 1)), []);
    told(engine, EngineInput::Tick, &at(now_ms + NEWS_WITHIN_MS))
}

const ON: LightVerb = LightVerb::On { level: None };

#[test]
fn a_toggle_of_a_lamp_nobody_read_waits_for_what_the_lamp_says() {
    for (lit, verb) in [(Some(true), LightVerb::Off), (Some(false), ON), (None, ON)] {
        let mut eng = engine(TOGGLE);
        assert_eq!(eng.handle(event_at((5, 0), InputEventKind::Press, 1), &seen(0, vec![unread(LAMP)])), [], "nothing is done yet");
        assert_eq!(eng.take_asks(), [at(LAMP)]);
        assert_eq!(answered(&mut eng, (LAMP, lit), &|now_ms| seen(now_ms, vec![unread(LAMP)]), 60), [verb], "{lit:?}");
        assert_eq!((eng.take_asks(), eng.counters().continuations_pending), (vec![], 0));
    }
}

#[test]
fn a_lamp_whose_state_is_known_is_not_asked() {
    for (is_on, verb) in [(true, LightVerb::Off), (false, ON)] {
        let mut eng = engine(TOGGLE);
        assert_eq!(pressed(&mut eng, &seen(0, vec![lamp(LAMP, is_on, None)])), [verb]);
        assert_eq!(eng.take_asks(), []);
    }
}

#[test]
fn of_several_lamps_none_is_asked_while_one_is_known_and_else_the_first_that_can_answer() {
    let several = "rule \"key\" cooldown 0ms { when input(dev=5, inst=0) is press do if first_known(lamp(1), lamp(2)) is on { lamp(1).off() } else { lamp(1).on() } }";
    let mut eng = engine(several);
    assert_eq!(pressed(&mut eng, &seen(0, vec![unread(LAMP), lamp(OTHER, true, None)])), [LightVerb::Off]);
    assert_eq!(eng.take_asks(), []);
    assert_eq!(pressed(&mut eng, &seen(10, vec![LampState { bound: false, ..unread(LAMP) }, unread(OTHER)])), []);
    assert_eq!(eng.take_asks(), [at(OTHER)]);
}

#[test]
fn a_passive_controller_a_dry_run_and_a_lamp_without_a_binding_ask_nothing() {
    let unknown = || seen(0, vec![unread(LAMP)]);
    let mut eng = engine(TOGGLE);
    assert_eq!(pressed(&mut eng, &WorldSnapshot { controller_active: false, ..unknown() }), [ON]);
    assert_eq!(told(&mut eng, EngineInput::RunRule { name: "key", dry: true }, &unknown()), [ON]);
    assert_eq!(pressed(&mut eng, &seen(0, vec![LampState { bound: false, ..unread(LAMP) }])), [ON]);
    assert_eq!(eng.take_asks(), []);
    assert_eq!((pressed(&mut eng, &unknown()), eng.take_asks()), (vec![], vec![at(LAMP)]), "a press while leading does ask");
}

#[test]
fn a_question_nobody_answers_ends_with_the_lamp_on() {
    let mut eng = engine(TOGGLE);
    assert_eq!(pressed(&mut eng, &seen(0, vec![unread(LAMP)])), []);
    assert_eq!(told(&mut eng, EngineInput::Tick, &seen(ANSWER_WITHIN_MS - 1, vec![unread(LAMP)])), []);
    assert_eq!(told(&mut eng, EngineInput::Tick, &seen(ANSWER_WITHIN_MS, vec![unread(LAMP)])), [ON]);
    assert_eq!(told(&mut eng, answer(LAMP, Some(true)), &seen(ANSWER_WITHIN_MS + 1, vec![unread(LAMP)])), [], "a late answer moves nothing");
}

#[test]
fn a_press_another_controller_did_meanwhile_is_not_done_again_and_the_steps_after_it_are() {
    let steps = "lamp(1).toggle() lamp(2).off()";
    let branch = "if first_known(lamp(1)) is on { lamp(1).off() } else { lamp(1).on() } lamp(2).off()";
    for body in [steps, branch] {
        let mut eng = engine(&format!("rule \"key\" cooldown 0ms {{ when input(dev=5, inst=0) is press do {body} }}"));
        let after = |now_ms| seen(now_ms, vec![lamp(LAMP, false, Some(0)), lamp(OTHER, true, None)]);
        assert_eq!(pressed(&mut eng, &seen(0, vec![unread(LAMP), lamp(OTHER, true, None)])), []);
        let commanded = |lamp_id| EngineInput::LampCommandedByOthers { adapter_id: 0, lamp_id };
        assert_eq!(told(&mut eng, commanded(OTHER as u8), &after(20)), [], "{body}: another lamp says nothing of this one");
        assert_eq!(told(&mut eng, commanded(LAMP as u8), &after(20)), [LightVerb::Off], "{body}: only lamp 2 is left");
        assert_eq!(told(&mut eng, answer(LAMP, Some(false)), &after(60)), [], "{body}");
    }
}

#[test]
fn a_command_of_another_controller_told_after_the_answer_still_stops_the_step() {
    let mut eng = engine(TOGGLE);
    let dark = |now_ms| seen(now_ms, vec![lamp(LAMP, false, Some(0))]);
    assert_eq!(pressed(&mut eng, &seen(0, vec![unread(LAMP)])), []);
    assert_eq!(told(&mut eng, answer(LAMP, Some(false)), &dark(60)), []);
    assert_eq!(told(&mut eng, EngineInput::LampCommandedByOthers { adapter_id: 0, lamp_id: LAMP as u8 }, &dark(61)), []);
    assert_eq!(told(&mut eng, EngineInput::Tick, &dark(60 + NEWS_WITHIN_MS)), []);
}

#[test]
fn what_the_lamp_said_outweighs_what_became_known_meanwhile() {
    for (lit, verb) in [(Some(false), ON), (None, LightVerb::Off)] {
        let mut eng = engine(TOGGLE);
        assert_eq!(pressed(&mut eng, &seen(0, vec![unread(LAMP)])), []);
        assert_eq!(answered(&mut eng, (LAMP, lit), &|now_ms| seen(now_ms, vec![lamp(LAMP, true, None)]), 60), [verb], "{lit:?}");
    }
}

#[test]
fn an_answer_just_before_the_deadline_does_not_prolong_the_wait() {
    let mut eng = engine(TOGGLE);
    let unknown = |now_ms| seen(now_ms, vec![unread(LAMP)]);
    assert_eq!(pressed(&mut eng, &unknown(0)), []);
    assert_eq!(told(&mut eng, answer(LAMP, Some(true)), &unknown(ANSWER_WITHIN_MS - 1)), []);
    assert_eq!(told(&mut eng, EngineInput::Tick, &unknown(ANSWER_WITHIN_MS)), [LightVerb::Off]);
}

#[test]
fn a_command_of_another_controller_to_a_member_counts_for_the_group_and_for_the_line() {
    let members = group(3, false, 0b10);
    let of = |now_ms| seen(now_ms, vec![unread(LAMP), unread(OTHER)]).with_view(|view| view.groups = vec![GroupState { power_known: false, ..members }]);
    for (place, target, stranger) in [
        ("group(3)", LightTarget::Group(GroupRef { adapter_id: 0, id: 3 }), (0, OTHER as u8)),
        ("broadcast", LightTarget::Broadcast { adapter_id: 0 }, (1, LAMP as u8)),
    ] {
        let mut eng = engine(&format!("rule \"key\" cooldown 0ms {{ when input(dev=5, inst=0) is press do {place}.toggle() }}"));
        assert_eq!((pressed(&mut eng, &of(0)), eng.take_asks()), (vec![], vec![target]), "{place}");
        let (adapter_id, lamp_id) = stranger;
        told(&mut eng, EngineInput::LampCommandedByOthers { adapter_id, lamp_id }, &of(1));
        assert_eq!(eng.counters().continuations_pending, 1, "{place}: a lamp outside says nothing");
        told(&mut eng, EngineInput::LampCommandedByOthers { adapter_id: 0, lamp_id: LAMP as u8 }, &of(1));
        assert_eq!(eng.counters().continuations_pending, 0, "{place}");
    }
}

#[test]
fn every_unread_lamp_of_a_rule_is_asked_in_its_turn_and_what_is_done_already_stays_done() {
    let mut eng = engine("rule \"key\" cooldown 0ms { when input(dev=5, inst=0) is press do lamp(3).off() lamp(1).toggle() lamp(2).toggle() }");
    let all = |now_ms| seen(now_ms, vec![unread(LAMP), unread(OTHER), lamp(3, true, None)]);
    assert_eq!(pressed(&mut eng, &all(0)), [LightVerb::Off]);
    assert_eq!(eng.take_asks(), [at(LAMP)]);
    assert_eq!(answered(&mut eng, (LAMP, Some(true)), &all, 50), [LightVerb::Off]);
    assert_eq!(eng.take_asks(), [at(OTHER)]);
    assert_eq!(answered(&mut eng, (OTHER, Some(false)), &all, 200), [ON]);
}

#[test]
fn a_second_press_waits_until_the_first_one_is_done_and_undoes_it() {
    let mut eng = engine(TOGGLE);
    let unknown = |now_ms| seen(now_ms, vec![unread(LAMP)]);
    assert_eq!((pressed(&mut eng, &unknown(0)), pressed(&mut eng, &unknown(100))), (vec![], vec![]));
    assert_eq!(eng.take_asks(), [at(LAMP)], "one question on the wire at a time");
    assert_eq!(answered(&mut eng, (LAMP, Some(true)), &unknown, 120), [LightVerb::Off]);
    let dark = seen(100 + ANSWER_WITHIN_MS, vec![lamp(LAMP, false, Some(0))]);
    assert_eq!(told(&mut eng, EngineInput::Tick, &dark), [ON]);
}

#[test]
fn a_toggle_after_a_wait_asks_again() {
    let mut eng = engine("rule \"key\" cooldown 0ms { when input(dev=5, inst=0) is press do lamp(1).toggle() wait 1s lamp(1).toggle() }");
    let unknown = |now_ms| seen(now_ms, vec![unread(LAMP)]);
    assert_eq!(pressed(&mut eng, &unknown(0)), []);
    assert_eq!(answered(&mut eng, (LAMP, Some(true)), &unknown, 50), [LightVerb::Off]);
    eng.take_asks();
    assert_eq!((told(&mut eng, EngineInput::Tick, &unknown(1_150)), eng.take_asks()), (vec![], vec![at(LAMP)]));
}

#[test]
fn a_toggle_with_no_room_to_wait_turns_the_lamp_on_at_once() {
    let mut eng = engine(&format!("{TOGGLE}\nrule \"slow\" cooldown 0ms {{ when input(dev=6, inst=0) is press do wait 60s lamp(2).off() }}"));
    let unknown = seen(0, vec![unread(LAMP)]);
    for _ in 0..MAX_PENDING_CONTINUATIONS {
        eng.handle(event_at((6, 0), InputEventKind::Press, 1), &unknown);
    }
    assert_eq!((pressed(&mut eng, &unknown), eng.take_asks()), (vec![ON], vec![]));
}
