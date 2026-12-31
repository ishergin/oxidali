mod support;

use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterHintTarget, ClusterSourceClass, ClusterTarget};
use dali2rust_rules_model::{LightTarget, NightVerb, ReadScope};
use dali2rust_rules_runtime::runtime::engine::{MAX_CHAIN_DEPTH, MAX_KEY_ROUNDS, MAX_PENDING_CONTINUATIONS, MAX_TIMERS, MAX_VARS};
use dali2rust_rules_runtime::{ActivationOutcome, ChangeOrigin, ClusterReader, Effect, Engine, EngineInput, WorldSnapshot};
use support::cluster::{known_cluster, CHANNEL, FAR, LAMP, SCENE};
use support::random::{document, input, seen, Rng, RULES};
use support::{compile, dry_run, group_turned, lamp_turned, made_by, night_turned, scene_recalled};

const DOCUMENTS: u64 = 3_000;
const STEPS: usize = 60;
const STRIDES_MS: &[u64] = &[0, 50, 900, 1_000, 3_000, 70_000];

struct Play {
    source: String,
    engine: Engine,
    rng: Rng,
    now_ms: u64,
}

impl Play {
    fn of(seed: u64) -> Play {
        let mut rng = Rng::new(seed);
        let source = document(&mut rng);
        let mut engine = Engine::new(0);
        engine.set_rules(Some(compile(&source)), 0);
        Play { source, engine, rng, now_ms: 0 }
    }

    fn step(&mut self) -> (EngineInput<'static>, WorldSnapshot) {
        self.now_ms += *self.rng.pick(STRIDES_MS);
        let at = in_a_cluster(seen(&mut self.rng, self.now_ms, self.now_ms));
        let what = if self.rng.chance(2) { EngineInput::Tick } else { input(&mut self.rng) };
        (what, at)
    }

    fn stays_off(&self, rule: &str) -> bool {
        let head = format!("rule \"{rule}\"");
        let own = self.source.lines().find(|line| line.starts_with(&head)).expect("the rule is in the document");
        self.engine.document_rule_enabled(rule) == Some(false)
            && !self.source.contains(&format!("rule(\"{rule}\").enable()"))
            && !own.contains(&format!("rule(\"{rule}\").disable()"))
    }
}

fn in_a_cluster(at: WorldSnapshot) -> WorldSnapshot {
    WorldSnapshot { cluster: Some(ClusterReader(Arc::new(known_cluster()))), ..at }
}

fn every_step(mut judge: impl FnMut(&mut Play, EngineInput<'static>, WorldSnapshot)) {
    for seed in 1..=DOCUMENTS {
        let mut play = Play::of(seed);
        for _ in 0..STEPS {
            let (what, at) = play.step();
            judge(&mut play, what, at);
        }
    }
}

#[test]
fn a_rule_that_is_off_and_that_nobody_switches_on_does_nothing() {
    let mut held_back = 0;
    every_step(|play, what, at| {
        let off: Vec<String> = (0..RULES).map(|n| format!("r{n}")).filter(|rule| play.stays_off(rule)).collect();
        let before = play.engine.counters().suppressed_disabled;
        let out = play.engine.handle(what, &at);
        assert!(!out.iter().any(|outcome| off.contains(&outcome.rule)), "{out:?}\n{}", play.source);
        held_back += play.engine.counters().suppressed_disabled - before;
    });
    assert!(held_back > 0, "a rule that is off was called at least once");
}

fn speaks_to_the_cluster(outcome: &ActivationOutcome) -> bool {
    outcome.effects.iter().any(|effect| matches!(effect, Effect::ClusterLight { .. } | Effect::ClusterScene { .. }))
}

#[test]
fn a_passive_controller_neither_hears_the_cluster_nor_speaks_to_it() {
    let (mut heard, mut spoke) = (0, 0);
    every_step(|play, what, at| {
        let of_the_clock = matches!(what, EngineInput::Tick);
        let out = play.engine.handle(what, &at);
        let hearing = out.iter().filter(|outcome| !of_the_clock && outcome.trigger_kind.starts_with("cluster_")).count();
        let speaking = out.iter().filter(|outcome| speaks_to_the_cluster(outcome)).count();
        assert!(at.controller_active || hearing + speaking == 0, "{out:?}\n{}", play.source);
        heard += hearing;
        spoke += speaking;
    });
    assert!(heard > 0 && spoke > 0, "an active controller did both");
}

#[test]
fn one_cause_starts_a_rule_once() {
    let mut started = 0;
    every_step(|play, what, at| {
        let of_the_clock = matches!(what, EngineInput::Tick);
        let out = play.engine.handle(what, &at);
        let mut rules: Vec<&str> = out.iter().map(|outcome| outcome.rule.as_str()).collect();
        rules.sort_unstable();
        rules.dedup();
        assert!(of_the_clock || rules.len() == out.len(), "{out:?}\n{}", play.source);
        started += usize::from(!of_the_clock) * out.len();
    });
    assert!(started > 0);
}

#[test]
fn a_tick_leaves_no_deadline_behind_it_and_the_limits_hold() {
    let mut waited = 0;
    every_step(|play, what, at| {
        play.engine.handle(what, &at);
        play.engine.handle(EngineInput::Tick, &at);
        let next = play.engine.next_deadline_ms();
        assert!(next.is_none_or(|due| due > at.now_ms), "{next:?} at {}\n{}", at.now_ms, play.source);
        let counters = play.engine.counters();
        assert!(counters.continuations_pending as usize <= MAX_PENDING_CONTINUATIONS);
        assert!(counters.timers_active as usize <= MAX_TIMERS);
        assert!(counters.vars_in_use as usize <= MAX_VARS);
        waited += usize::from(next.is_some());
    });
    assert!(waited > 0);
}

#[test]
fn an_input_said_to_read_no_view_starts_nothing() {
    let mut unread = 0;
    every_step(|play, what, at| {
        let reads = play.engine.reads_the_view(&what, &at);
        let out = play.engine.handle(what, &at);
        assert!(reads || out.is_empty(), "{out:?}\n{}", play.source);
        unread += usize::from(!reads);
    });
    assert!(unread > 0);
}

#[test]
fn a_dry_run_between_the_steps_changes_none_of_them() {
    for seed in 1..=DOCUMENTS {
        let (mut plain, mut watched) = (Play::of(seed), Play::of(seed));
        for step in 0..STEPS {
            let (what, at) = plain.step();
            let (same, _) = watched.step();
            for outcome in watched.engine.handle(dry_run(&format!("r{}", step % RULES)), &at) {
                assert!(outcome.dry, "{outcome:?}");
            }
            assert_eq!(plain.engine.handle(what, &at), watched.engine.handle(same, &at), "{}", plain.source);
            assert_eq!(plain.engine.next_deadline_ms(), watched.engine.next_deadline_ms(), "{}", plain.source);
        }
    }
}

type Echo = fn(&Effect, u8) -> Option<EngineInput<'static>>;

fn confirmed(effect: &Effect, depth: u8) -> Option<EngineInput<'static>> {
    let heard = read_back(effect, depth)?;
    let on_the_line = matches!(effect, Effect::Light { .. } | Effect::SceneRecall { .. } | Effect::SceneApply { .. } | Effect::NightTurn { .. });
    Some(if on_the_line { made_by(ChangeOrigin::Rule { depth }, heard) } else { heard })
}

fn read_back(effect: &Effect, depth: u8) -> Option<EngineInput<'static>> {
    Some(match effect {
        Effect::Light { target: LightTarget::Lamp(lamp), .. } => lamp_turned(lamp.id, true),
        Effect::Light { target: LightTarget::Broadcast { .. }, .. } => lamp_turned(0, false),
        Effect::Light { target: LightTarget::Group(group), .. } => group_turned(group.id, false),
        Effect::SceneRecall { scene, .. } | Effect::SceneApply { scene, .. } => scene_recalled(*scene),
        Effect::HclHold { target } => EngineInput::HclOverride { started: true, target: *target },
        Effect::MqttPublish { .. } => EngineInput::MqttMessage { topic: "t", payload: b"1", truncated: false },
        Effect::ClusterScene { .. } => scene_told(depth),
        Effect::NightTurn { verb, .. } => night_turned(*verb == NightVerb::Start),
        Effect::ClusterLight { target: ClusterTarget::Lamp(_), .. } => EngineInput::ClusterLampChanged {
            node: FAR,
            adapter_id: 0,
            lamp: LAMP,
            is_on: true,
            level: Some(200),
            was_on: false,
            previous_level: Some(0),
        },
        Effect::ClusterLight { .. } => {
            EngineInput::ClusterChannelChanged { channel: CHANNEL, reads: ReadScope::Cluster, any_on: true, was_any_on: false }
        }
        _ => return None,
    })
}

fn scene_told(depth: u8) -> EngineInput<'static> {
    EngineInput::ClusterCommandSeen {
        node: 1,
        outgoing: true,
        source: ClusterSourceClass::Rules,
        depth,
        target: ClusterHintTarget::Scene { scene: SCENE, channel: None },
    }
}

fn answers(play: &mut Play, echo: Echo, out: &[ActivationOutcome], at: &WorldSnapshot) -> Vec<ActivationOutcome> {
    let mut next = Vec::new();
    for outcome in out {
        assert!(outcome.depth <= MAX_CHAIN_DEPTH + 1, "{outcome:?}");
        assert!(outcome.depth <= MAX_CHAIN_DEPTH || outcome.effects.is_empty(), "{outcome:?}");
        for caused in outcome.effects.iter().filter_map(|effect| echo(effect, outcome.depth as u8)) {
            next.extend(play.engine.handle(caused, at));
        }
    }
    next
}

fn longest_chain(echo: Echo, most: u32) -> u32 {
    let mut longest = 0;
    every_step(|play, what, at| {
        let mut out = play.engine.handle(what, &at);
        let mut generation = 0;
        while !out.is_empty() {
            assert!(generation < most, "{out:?}\n{}", play.source);
            out = answers(play, echo, &out, &at);
            generation += 1;
        }
        longest = longest.max(generation);
    });
    longest
}

#[test]
fn a_world_that_answers_every_effect_at_once_falls_silent_within_the_chain_depth() {
    assert_eq!(longest_chain(confirmed, MAX_CHAIN_DEPTH + 2), MAX_CHAIN_DEPTH + 2, "a loop was closed and cut");
}

#[test]
fn a_world_whose_answers_are_only_read_falls_silent_too() {
    let longest = longest_chain(read_back, 2 * MAX_KEY_ROUNDS);
    assert!(longest > MAX_CHAIN_DEPTH + 2, "{longest}");
}
