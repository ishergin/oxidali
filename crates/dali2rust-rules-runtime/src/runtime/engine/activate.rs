use dali2rust_rules_model::{are_of_one_key, TriggerKind};

use super::cause::{Cause, EventCtx, Mode};
use super::chain::{starter_of, ChainKey, MAX_CHAIN_DEPTH};
use super::counters::bump;
use super::eval::{eval_condition, false_because, Unevaluable};
use super::exec::{run, ExecEnv, Job};
use super::hearing::{heard, Occasion};
use super::outcome::{ActivationOutcome, PartialReason};

pub(crate) fn wake(env: &mut ExecEnv<'_>, occasion: &Occasion<'_>, out: &mut Vec<ActivationOutcome>) {
    let mut told: Option<(u32, Option<ChainKey>)> = None;
    for idx in env.book.in_turn() {
        let rule = &env.book.rules()[idx];
        if !rule.enabled && occasion.is_of_the_clock() {
            continue;
        }
        let Some(kind) = heard(rule, occasion, &env.vol.light_seen, env.world) else {
            continue;
        };
        if !may_start(env, idx) {
            continue;
        }
        let (depth, starter) = told.get_or_insert_with(|| told_by(env, occasion)).clone();
        out.extend(activate(env, idx, Cause { kind, ctx: ctx_of(occasion), depth, mode: Mode::Auto, starter }));
    }
}

fn may_start(env: &mut ExecEnv<'_>, idx: usize) -> bool {
    if !env.book.rules()[idx].enabled {
        bump(&mut env.counters.suppressed_disabled);
        return false;
    }
    let rested = !in_cooldown(env, idx);
    if !rested {
        bump(&mut env.counters.suppressed_cooldown);
    }
    rested
}

fn told_by(env: &mut ExecEnv<'_>, occasion: &Occasion<'_>) -> (u32, Option<ChainKey>) {
    match occasion {
        Occasion::Input(input) => (env.vol.chain.depth_of(env.world, input), starter_of(env.world, input)),
        _ => (0, None),
    }
}

fn ctx_of(occasion: &Occasion<'_>) -> EventCtx {
    match occasion {
        Occasion::Input(input) => EventCtx::of(input),
        _ => EventCtx::default(),
    }
}

pub(crate) fn activate(env: &mut ExecEnv<'_>, idx: usize, cause: Cause) -> Option<ActivationOutcome> {
    if cause.depth > MAX_CHAIN_DEPTH {
        bump(&mut env.counters.chain_depth_exceeded);
        return Some(refusal(env, idx, cause, PartialReason::ChainDepth));
    }
    match conditions_hold(env, idx, &cause) {
        Ok(true) => execute(env, idx, cause),
        Ok(false) => {
            bump(&mut env.counters.conditions_rejected);
            None
        }
        Err(reason) => {
            if !cause.is_dry() {
                bump(&mut env.counters.partial_outcomes);
            }
            Some(refusal(env, idx, cause, reason))
        }
    }
}

fn in_cooldown(env: &ExecEnv<'_>, idx: usize) -> bool {
    let rule = &env.book.rules()[idx];
    let last = env.vol.last_activation_ms.get(&rule.name);
    last.is_some_and(|at| env.world.now_ms.saturating_sub(*at) < u64::from(rule.cooldown_ms))
}

fn conditions_hold(env: &ExecEnv<'_>, idx: usize, cause: &Cause) -> Result<bool, PartialReason> {
    let reading = env.reading(&cause.ctx);
    for condition in &env.book.rules()[idx].conditions {
        let holds = eval_condition(&reading, condition).map_err(|Unevaluable| PartialReason::ConditionUnevaluable)?;
        if !holds {
            let unknown = cause.is_dry().then(|| false_because(&reading, condition)).flatten();
            return unknown.map_or(Ok(false), Err);
        }
    }
    Ok(true)
}

fn refusal(env: &ExecEnv<'_>, idx: usize, cause: Cause, reason: PartialReason) -> ActivationOutcome {
    ActivationOutcome {
        rule: env.book.rules()[idx].name.clone(),
        dry: cause.is_dry(),
        effects: Vec::new(),
        partial: Some(reason),
        trigger_kind: cause.kind.name(),
        depth: cause.depth,
    }
}

fn execute(env: &mut ExecEnv<'_>, idx: usize, cause: Cause) -> Option<ActivationOutcome> {
    let job = Job::of(&env.book.rules()[idx], cause, env.vol.next_activation(), &env.book.set().blocks);
    if job.cause.is_dry() {
        bump(&mut env.counters.activations_dry);
    } else {
        bump(&mut env.counters.activations_total);
        env.vol.last_activation_ms.insert(job.rule.clone(), env.world.now_ms);
        cut_the_pauses_of_its_key(env, &job);
    }
    run(env, job)
}

fn cut_the_pauses_of_its_key(env: &mut ExecEnv<'_>, job: &Job) {
    if job.cause.kind == TriggerKind::InputEvent {
        let cut = env.vol.wheel.overtake(&|held| are_of_one_key(&job.rule, held));
        env.counters.note_dropped(cut);
    }
}
