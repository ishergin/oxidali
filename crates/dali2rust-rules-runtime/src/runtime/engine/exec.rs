use std::collections::VecDeque;

use dali2rust_rules_model::{Condition, LightTarget, ValueExpr};

use super::ask;
use super::cause::EventCtx;
use super::counters::{bump, EngineCounters};
use super::eval::{eval_condition, eval_value, false_because, EvalEnv, Unevaluable};
pub(crate) use super::job::Job;
use super::outcome::{ActivationOutcome, Effect, PartialReason};
use super::rulebook::Rulebook;
use super::state::Volatile;
use super::steps::FlatStep;
use super::verbs::{self, Stop};
use super::world::WorldSnapshot;

pub(crate) struct ExecEnv<'a> {
    pub world: &'a WorldSnapshot,
    pub book: &'a mut Rulebook,
    pub vol: &'a mut Volatile,
    pub counters: &'a mut EngineCounters,
}

impl ExecEnv<'_> {
    pub fn reading<'e>(&'e self, ctx: &'e EventCtx) -> EvalEnv<'e> {
        EvalEnv { world: self.world, vol: self.vol, book: self.book, ctx }
    }

    pub fn value(&self, job: &Job, expr: &ValueExpr) -> Result<i64, Unevaluable> {
        eval_value(&self.reading(&job.cause.ctx), expr)
    }
}

pub(crate) fn switch_rule(
    (book, vol, counters): (&mut Rulebook, &mut Volatile, &mut EngineCounters),
    name: &str,
    on: bool,
) -> bool {
    let known = book.switch(name, on);
    if known && !on {
        counters.note_dropped(vol.wheel.keep_continuations(&|held| held != name));
    }
    known
}

struct Running {
    job: Job,
    effects: Vec<Effect>,
    partial: Option<PartialReason>,
}

impl Running {
    fn note(&mut self, reason: PartialReason) {
        self.partial.get_or_insert(reason);
    }

    fn next_step(&mut self) -> Option<FlatStep> {
        if self.job.is_out_of_budget() {
            self.note(PartialReason::EffectBudget);
            return None;
        }
        self.job.next_step()
    }
}

pub(crate) fn run(env: &mut ExecEnv<'_>, job: Job) -> Option<ActivationOutcome> {
    let mut run = Running { job, effects: Vec::new(), partial: None };
    while let Some(step) = run.next_step() {
        if let Some(target) = ask::unknown_to(env, &run.job, &step) {
            return wait_for_an_answer(env, run, step, target);
        }
        match step {
            FlatStep::Prim(action) => match verbs::act(env, &mut run.job, &action) {
                Ok(effect) => run.effects.extend(effect),
                Err(stop) => stopped(env, &mut run, stop),
            },
            FlatStep::Wait(ms) => {
                if !pause(env, &mut run, ms) {
                    break;
                }
            }
            FlatStep::Branch { condition, then_len, else_len } => branch(env, &mut run, &condition, (then_len, else_len)),
            FlatStep::AfterSched { delay_ms, body } => after(env, &mut run, delay_ms, body),
            FlatStep::Fail => stopped(env, &mut run, Stop::Unevaluable),
        }
        run.job.cause.ctx.asked = None;
    }
    Some(finished(env, run))
}

fn wait_for_an_answer(env: &mut ExecEnv<'_>, run: Running, step: FlatStep, target: LightTarget) -> Option<ActivationOutcome> {
    let Running { job, effects, partial } = run;
    let did_something = !effects.is_empty() || partial.is_some();
    let done = did_something.then(|| Running { job: job.with_steps(VecDeque::new()), effects, partial });
    ask::ask(env, job, step, target);
    done.map(|done| finished(env, done))
}

fn finished(env: &mut ExecEnv<'_>, run: Running) -> ActivationOutcome {
    let Running { job, effects, partial } = run;
    let outcome = ActivationOutcome {
        rule: job.rule,
        dry: job.cause.is_dry(),
        effects,
        partial,
        trigger_kind: job.cause.kind.name(),
        depth: job.cause.depth,
    };
    if !outcome.dry {
        env.vol.chain.started_by(job.cause.starter);
        note_outcome(env.vol, env.counters, env.world, &outcome);
    }
    outcome
}

pub(crate) fn note_outcome(vol: &mut Volatile, counters: &mut EngineCounters, world: &WorldSnapshot, outcome: &ActivationOutcome) {
    for effect in &outcome.effects {
        vol.chain.effect(world, effect, outcome.depth);
        vol.own_light.note(&outcome.rule, effect, world.now_ms);
    }
    counters.effects_emitted = counters.effects_emitted.saturating_add(outcome.effects.len() as u32);
    if outcome.partial.is_some() {
        bump(&mut counters.partial_outcomes);
    }
}

fn stopped(env: &mut ExecEnv<'_>, run: &mut Running, stop: Stop) {
    match stop {
        Stop::Unevaluable => {
            bump(&mut env.counters.actions_failed);
            run.note(PartialReason::ConditionUnevaluable);
        }
        Stop::Refused(cause) => run.note(cause),
    }
}

fn pause(env: &mut ExecEnv<'_>, run: &mut Running, ms: u32) -> bool {
    if run.job.cause.is_dry() {
        return continuation_fits(env, run);
    }
    if run.job.overtaken {
        bump(&mut env.counters.continuations_dropped);
        return false;
    }
    let rest = run.job.take_the_rest();
    suspend(env, run, ms, rest);
    false
}

fn after(env: &mut ExecEnv<'_>, run: &mut Running, delay_ms: u32, body: Vec<FlatStep>) {
    if !run.job.cause.is_dry() {
        suspend(env, run, delay_ms, body.into());
    } else if continuation_fits(env, run) {
        run.job.put_last(body);
    }
}

fn continuation_fits(env: &ExecEnv<'_>, run: &mut Running) -> bool {
    let fits = env.vol.wheel.has_room_for_continuation(&run.job.rule);
    if !fits {
        run.note(PartialReason::EffectBudget);
    }
    fits
}

fn suspend(env: &mut ExecEnv<'_>, run: &mut Running, delay_ms: u32, steps: VecDeque<FlatStep>) {
    if !continuation_fits(env, run) {
        bump(&mut env.counters.continuations_dropped);
        return;
    }
    env.vol.wheel.suspend(run.job.with_steps(steps), env.world.now_ms.saturating_add(u64::from(delay_ms)));
    bump(&mut env.counters.continuations_scheduled);
}

fn branch(env: &mut ExecEnv<'_>, run: &mut Running, condition: &Condition, (then_len, else_len): (usize, usize)) {
    let ctx = run.job.cause.ctx;
    let verdict = eval_condition(&env.reading(&ctx), condition);
    let then_steps = run.job.take_steps(then_len);
    let else_steps = run.job.take_steps(else_len);
    match verdict {
        Ok(true) => run.job.put_first(then_steps),
        Ok(false) => {
            if let Some(cause) = run.job.cause.is_dry().then(|| false_because(&env.reading(&ctx), condition)).flatten() {
                run.note(cause);
            }
            run.job.put_first(else_steps);
        }
        Err(Unevaluable) => stopped(env, run, Stop::Unevaluable),
    }
}
