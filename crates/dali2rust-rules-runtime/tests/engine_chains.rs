mod support;

use dali2rust_rules_model::{GroupRef, LampRef, LightTarget};
use dali2rust_rules_runtime::runtime::engine::{CHAIN_WINDOW_MS, MAX_CHAIN_DEPTH};
use dali2rust_rules_runtime::{ActivationOutcome, Engine, EngineInput, PartialReason, WorldSnapshot};
use support::{engine, fired, group, is_cut, lamp_turned, run, world};

const STEP_MS: u64 = 100;

fn turns_until_cut(eng: &mut Engine, echo: impl Fn(u32) -> EngineInput<'static>) -> Option<u32> {
    (0..=MAX_CHAIN_DEPTH + 2).find(|turn| {
        let at = 1_000 + u64::from(*turn) * STEP_MS;
        is_cut(&eng.handle(echo(*turn), &world(at)))
    })
}

fn answering(trigger: &str, verb: &str) -> Engine {
    engine(&format!("rule \"loop\" cooldown 0ms {{ when {trigger} do {verb} }}"))
}

fn lamp_lit(_: u32) -> EngineInput<'static> {
    lamp_turned(1, true)
}

fn group_lit(_: u32) -> EngineInput<'static> {
    EngineInput::GroupChanged { adapter_id: 0, group_id: 2, any_on: true, was_any_on: false }
}

fn scene_heard(_: u32) -> EngineInput<'static> {
    EngineInput::SceneRecalled { adapter_id: 0, scene_id: 5 }
}

fn override_started(target: LightTarget) -> impl Fn(u32) -> EngineInput<'static> {
    move |_| EngineInput::HclOverride { started: true, target }
}

fn message(_: u32) -> EngineInput<'static> {
    EngineInput::MqttMessage { topic: "t", payload: b"x", truncated: false }
}

fn cut_after_echoes(source: &str, at: impl Fn(u64) -> WorldSnapshot, echo: impl Fn(u32) -> EngineInput<'static>) -> Option<u32> {
    let mut eng = engine(source);
    (0..=MAX_CHAIN_DEPTH + 2).find(|turn| is_cut(&eng.handle(echo(*turn), &at(1_000 + u64::from(*turn) * STEP_MS))))
}

#[test]
fn a_command_to_a_lamp_is_a_link_to_the_groups_it_is_a_member_of() {
    let source = "rule \"dark\" cooldown 0ms { when group(2) becomes any_on do lamp(1).off() }\n\
                  rule \"lit\" cooldown 0ms { when group(2) becomes all_off do lamp(1).on() }";
    let of = |members: u64| move |now| world(now).with_view(|view| view.groups = vec![group(2, true, members)]);
    let echo = |turn: u32| {
        let lit = turn.is_multiple_of(2);
        EngineInput::GroupChanged { adapter_id: 0, group_id: 2, any_on: lit, was_any_on: !lit }
    };
    assert_eq!(cut_after_echoes(source, of(0b10), echo), Some(MAX_CHAIN_DEPTH + 1));
    assert_eq!(cut_after_echoes(source, of(0b01), echo), None, "another lamp of the group");
}

const LAMP: &str = "lamp(1) turns on";
const GROUP: &str = "group(2) becomes any_on";
const SCENE: &str = "scene(5) recalled";

#[test]
fn every_effect_that_moves_what_its_trigger_hears_is_cut_at_the_depth() {
    let lamp = LightTarget::Lamp(LampRef { adapter_id: 0, id: 1 });
    let group = LightTarget::Group(GroupRef { adapter_id: 0, id: 2 });
    let line = LightTarget::Broadcast { adapter_id: 0 };
    let cut = |trigger: &str, verb: &str, echo: &dyn Fn(u32) -> EngineInput<'static>| {
        let mut eng = answering(trigger, verb);
        assert_eq!(turns_until_cut(&mut eng, echo), Some(MAX_CHAIN_DEPTH + 1), "{trigger} -> {verb}");
        assert_eq!(eng.counters().chain_depth_exceeded, 1, "{trigger} -> {verb}");
    };
    for verb in [
        "lamp(1).off()",
        "group(2).off()",
        "broadcast.off()",
        "scene(5).recall()",
        "scene(5).recall(group(2))",
        "scene(5).recall(lamp(1))",
        "scene(5).apply()",
        "scene.cycle(5, 6)",
    ] {
        cut(LAMP, verb, &lamp_lit);
    }
    for verb in ["group(2).off()", "broadcast.off()", "scene(5).recall()", "scene(5).recall(broadcast)", "scene(5).apply()"] {
        cut(GROUP, verb, &group_lit);
    }
    for verb in ["scene(5).recall(lamp(1))", "scene(5).recall()", "scene(5).apply()", "broadcast.off()"] {
        cut(SCENE, verb, &scene_heard);
    }
    cut("hcl override starts for lamp(1)", "hcl.hold(lamp(1))", &override_started(lamp));
    cut("hcl override starts for group(2)", "hcl.resume(group(2))", &override_started(group));
    cut("hcl override starts for broadcast", "hcl.hold(broadcast)", &override_started(line));
    cut("mqtt \"t\"", "mqtt.publish(\"t\", \"x\")", &message);
}

#[test]
fn an_effect_elsewhere_makes_no_link_of_a_chain() {
    let free = |trigger: &str, verb: &str, echo: &dyn Fn(u32) -> EngineInput<'static>| {
        assert_eq!(turns_until_cut(&mut answering(trigger, verb), echo), None, "{trigger} -> {verb}");
    };
    for verb in ["lamp(3).off()", "lamp(1, adapter=1).off()", "group(2, adapter=1).off()", "log(\"x\")", "hcl.hold(lamp(1))"] {
        free(LAMP, verb, &lamp_lit);
    }
    free(GROUP, "lamp(1).off()", &group_lit);
    free(SCENE, "scene(6).recall(lamp(1))", &scene_heard);
    free("mqtt \"t\"", "mqtt.publish(\"u\", \"x\")", &message);
    let lamp = LightTarget::Lamp(LampRef { adapter_id: 0, id: 1 });
    free("hcl override starts for lamp(1)", "hcl.hold(lamp(3))", &override_started(lamp));
}

#[test]
fn two_rules_that_answer_each_other_with_scenes_stop_at_the_depth() {
    let mut eng = engine(
        "rule \"dark\" cooldown 0ms { when lamp(1) turns on do scene(1).recall() }\n\
         rule \"lit\" cooldown 0ms { when lamp(1) turns off do scene(2).recall() }",
    );
    let cut = turns_until_cut(&mut eng, |turn| lamp_turned(1, turn.is_multiple_of(2)));
    assert_eq!(cut, Some(MAX_CHAIN_DEPTH + 1));
}

#[test]
fn a_chain_link_holds_for_its_window_to_the_millisecond() {
    let depth_after = |quiet_ms: u64| {
        let mut eng = answering(LAMP, "lamp(1).off()");
        eng.handle(lamp_lit(0), &world(1_000));
        eng.handle(lamp_lit(0), &world(1_000 + quiet_ms))[0].depth
    };
    assert_eq!(depth_after(CHAIN_WINDOW_MS), 1);
    assert_eq!(depth_after(CHAIN_WINDOW_MS + 1), 0);
}

fn with_failures(eng: &mut Engine, input: EngineInput<'_>, at: u64) -> Vec<ActivationOutcome> {
    let mut out = eng.handle(input, &world(at));
    let failed: Vec<(String, u32)> =
        out.iter().filter(|o| o.partial.is_some()).map(|o| (o.rule.clone(), o.depth)).collect();
    for (name, depth) in &failed {
        out.extend(eng.handle(EngineInput::RuleFailed { name, depth: *depth }, &world(at)));
    }
    out
}

const WATCHED_LOOP: &str = "rule \"loop\" cooldown 0ms { when lamp(1) turns on do lamp(1).off() }\n\
     rule \"watch\" cooldown 0ms { when rule(\"loop\") fails do lamp(1).off() }";

#[test]
fn a_rule_that_watches_a_failure_is_as_deep_as_the_rule_that_failed() {
    let mut eng = engine(WATCHED_LOOP);
    for depth in [0, 2, MAX_CHAIN_DEPTH] {
        let out = eng.handle(EngineInput::RuleFailed { name: "loop", depth }, &world(1_000));
        assert_eq!((fired(&out), out[0].depth, out[0].partial), (vec!["watch"], depth, None));
    }
}

#[test]
fn a_cut_loop_wakes_the_rule_that_watches_it_once_and_stays_cut() {
    let mut eng = engine(WATCHED_LOOP);
    let mut at = 1_000;
    let mut told = 0;
    for _ in 0..40 {
        let out = with_failures(&mut eng, lamp_turned(1, true), at);
        told += out.iter().filter(|o| o.rule == "watch" && o.partial.is_none()).count();
        at += STEP_MS;
    }
    assert_eq!(told, 1, "the notice of a cut chain is part of that chain");
    let quiet = at + CHAIN_WINDOW_MS + 1;
    let fresh = eng.handle(lamp_turned(1, true), &world(quiet));
    assert_eq!((fresh[0].depth, fresh[0].partial), (0, None), "a quiet window ends the chain");
}

#[test]
fn a_rule_that_fails_for_its_own_reason_tells_its_watcher_every_time() {
    let mut eng = engine(
        "rule \"bad\" cooldown 0ms { when http trigger do lamp(1).level(var(\"none\")) }\n\
         rule \"watch\" cooldown 0ms { when rule(\"bad\") fails do log(\"!\") }",
    );
    for turn in 0..10 {
        let out = with_failures(&mut eng, run("bad"), 1_000 + turn);
        assert_eq!(fired(&out), ["bad", "watch"]);
        assert_eq!(out[0].partial, Some(PartialReason::ConditionUnevaluable));
    }
}
