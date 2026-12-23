use dali2rust_rules_model::TriggerKind;

use super::counters::{bump, EngineCounters};
use super::eval::{eval_condition, false_because, EvalEnv, Unevaluable};
use super::exec::{flatten_rule, record_effect_chain, run_steps, ExecEnv, Job};
use super::outcome::{ActivationOutcome, Effect, PartialReason};
use super::state::{EventCtx, Volatile, MAX_CHAIN_DEPTH};
use super::world::WorldSnapshot;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Auto,
    Manual,
    Dry,
}

pub(crate) fn activate(
    env: &mut ExecEnv<'_>,
    rule_idx: usize,
    kind: TriggerKind,
    ctx: EventCtx,
    depth: u32,
    mode: Mode,
    out: &mut Vec<ActivationOutcome>,
) {
    let Some(rule) = env.rules.rules.get(rule_idx) else {
        return;
    };
    let name = rule.name.clone();
    if mode == Mode::Auto && in_cooldown(env, &name, rule.cooldown_ms) {
        bump(&mut env.counters.suppressed_cooldown);
        return;
    }
    if depth > MAX_CHAIN_DEPTH {
        bump(&mut env.counters.chain_depth_exceeded);
        out.push(refusal(name, mode, kind, depth, PartialReason::ChainDepth));
        return;
    }
    match conditions_hold(env, rule_idx, &ctx, mode) {
        Ok(true) => {}
        Ok(false) => {
            bump(&mut env.counters.conditions_rejected);
            return;
        }
        Err(cause) => {
            note_wet_partial(env, mode);
            out.push(refusal(name, mode, kind, depth, cause));
            return;
        }
    }
    out.push(execute(env, rule_idx, name, kind, ctx, depth, mode));
}

fn in_cooldown(env: &ExecEnv<'_>, name: &str, cooldown_ms: u32) -> bool {
    if cooldown_ms == 0 {
        return false;
    }
    match env.vol.last_activation_ms.get(name) {
        Some(at) => env.world.now_ms.saturating_sub(*at) < u64::from(cooldown_ms),
        None => false,
    }
}

fn conditions_hold(
    env: &ExecEnv<'_>,
    rule_idx: usize,
    ctx: &EventCtx,
    mode: Mode,
) -> Result<bool, PartialReason> {
    let rule = &env.rules.rules[rule_idx];
    let eval_env = EvalEnv {
        world: env.world,
        vol: env.vol,
        rules: env.rules,
        enabled: env.enabled,
        ctx,
    };
    for condition in &rule.conditions {
        let holds = eval_condition(&eval_env, condition).map_err(|Unevaluable| PartialReason::ConditionUnevaluable)?;
        if !holds {
            return dry_cause(&eval_env, condition, mode).map_or(Ok(false), Err);
        }
    }
    Ok(true)
}

fn dry_cause(env: &EvalEnv<'_>, condition: &dali2rust_rules_model::Condition, mode: Mode) -> Option<PartialReason> {
    if mode != Mode::Dry {
        return None;
    }
    false_because(env, condition)
}

fn refusal(
    rule: String,
    mode: Mode,
    kind: TriggerKind,
    depth: u32,
    reason: PartialReason,
) -> ActivationOutcome {
    ActivationOutcome {
        rule,
        dry: mode == Mode::Dry,
        effects: Vec::new(),
        partial: Some(reason),
        trigger_kind: kind.name(),
        depth,
    }
}

fn note_wet_partial(env: &mut ExecEnv<'_>, mode: Mode) {
    if mode != Mode::Dry {
        bump(&mut env.counters.partial_outcomes);
    }
}

fn execute(
    env: &mut ExecEnv<'_>,
    rule_idx: usize,
    name: String,
    kind: TriggerKind,
    ctx: EventCtx,
    depth: u32,
    mode: Mode,
) -> ActivationOutcome {
    let rule = &env.rules.rules[rule_idx];
    let dry = mode == Mode::Dry;
    let job = Job {
        rule: name.clone(),
        trigger_kind: kind.name(),
        depth,
        dry,
        hold_hcl: rule.hold_hcl,
        ctx,
        budget_left: Job::budget_for_activation(),
        steps: flatten_rule(&rule.actions, &env.rules.blocks),
        dim: None,
    };
    if dry {
        bump(&mut env.counters.activations_dry);
    } else {
        bump(&mut env.counters.activations_total);
        env.vol.last_activation_ms.insert(name.clone(), env.world.now_ms);
    }
    let run = run_steps(env, job);
    finish_wet(env, &run, depth, dry);
    ActivationOutcome {
        rule: name,
        dry,
        effects: run.effects,
        partial: run.partial,
        trigger_kind: kind.name(),
        depth,
    }
}

pub(crate) fn finish_wet(env: &mut ExecEnv<'_>, run: &super::exec::RunOutput, depth: u32, dry: bool) {
    if dry {
        return;
    }
    note_effects((env.vol, env.counters), env.world, (&run.effects, run.partial), depth);
}

pub(crate) fn note_effects(
    (vol, counters): (&mut Volatile, &mut EngineCounters),
    world: &WorldSnapshot,
    (effects, partial): (&[Effect], Option<PartialReason>),
    depth: u32,
) {
    for effect in effects {
        record_effect_chain(vol, effect, depth, world.now_ms);
        super::cluster_chain::record_cluster_effect(vol, world, effect, depth);
    }
    counters.effects_emitted = counters.effects_emitted.saturating_add(effects.len() as u32);
    if partial.is_some() {
        bump(&mut counters.partial_outcomes);
    }
}
