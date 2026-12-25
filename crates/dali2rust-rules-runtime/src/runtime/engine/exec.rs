use std::collections::VecDeque;

use dali2rust_rules_model::limits::MAX_ACTIONS_EXPANDED;
use dali2rust_rules_model::{Action, AskedTarget, Condition, LightOp, LightTarget, Rule, ValueExpr};

use super::ask;
use super::cause::{Asked, Cause, EventCtx};
use super::counters::{bump, EngineCounters};
use super::eval::{eval_condition, eval_value, false_because, EvalEnv, Unevaluable};
use super::outcome::{ActivationOutcome, Effect, LightVerb, PartialReason};
use super::rulebook::Rulebook;
use super::state::Volatile;
use super::steps::{flatten, FlatStep};
use super::verbs::{self, Stop};
use super::wheel::Continuation;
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

pub(crate) struct Job {
    pub rule: String,
    pub cause: Cause,
    pub hold_hcl: bool,
    pub dim: Option<LightVerb>,
    overtaken: bool,
    budget_left: u32,
    steps: VecDeque<FlatStep>,
    effects: Vec<Effect>,
    partial: Option<PartialReason>,
}

impl Job {
    fn new(rule: String, cause: Cause, hold_hcl: bool, budget_left: u32, steps: VecDeque<FlatStep>) -> Job {
        Job { rule, cause, hold_hcl, dim: None, overtaken: false, budget_left, steps, effects: Vec::new(), partial: None }
    }

    pub fn of(rule: &Rule, cause: Cause, env: &ExecEnv<'_>) -> Job {
        let steps = flatten(&rule.actions, &env.book.set().blocks);
        Job::new(rule.name.clone(), cause, rule.hold_hcl, MAX_ACTIONS_EXPANDED as u32, steps)
    }

    pub fn resumed(held: Continuation, env: &ExecEnv<'_>) -> Job {
        let hold_hcl = env.book.rule(&held.rule).is_none_or(|rule| rule.hold_hcl);
        let overtaken = held.overtaken;
        Job { overtaken, ..Job::new(held.rule, held.cause, hold_hcl, held.budget_left, held.steps.into()) }
    }

    pub fn dimmed_next(&self) -> impl Iterator<Item = AskedTarget> + '_ {
        self.steps.iter().map_while(|step| match step {
            FlatStep::Prim(Action::Light(light)) if light.op == LightOp::DimAlternate => Some(AskedTarget::Local(light.target)),
            FlatStep::Prim(Action::ClusterLight(light)) if light.op == LightOp::DimAlternate => Some(AskedTarget::Cluster(light.target)),
            _ => None,
        })
    }

    pub fn held_before(mut self, step: FlatStep, asked: Asked) -> Continuation {
        self.steps.push_front(step);
        self.cause.ctx.asked = Some(asked);
        let Self { rule, cause, budget_left, overtaken, steps, .. } = self;
        Continuation { rule, cause, budget_left: budget_left + 1, steps: steps.into(), overtaken }
    }

    fn split_off_done(&mut self) -> Option<Job> {
        let (effects, partial) = (std::mem::take(&mut self.effects), self.partial.take());
        if effects.is_empty() && partial.is_none() {
            return None;
        }
        let done = Job::new(self.rule.clone(), self.cause.clone(), self.hold_hcl, 0, VecDeque::new());
        Some(Job { effects, partial, ..done })
    }

    fn note(&mut self, reason: PartialReason) {
        self.partial.get_or_insert(reason);
    }

    fn next_step(&mut self) -> Option<FlatStep> {
        let step = self.steps.pop_front()?;
        if self.budget_left == 0 {
            self.note(PartialReason::EffectBudget);
            return None;
        }
        self.budget_left -= 1;
        Some(step)
    }

    fn take_steps(&mut self, count: usize) -> Vec<FlatStep> {
        let count = count.min(self.steps.len());
        self.steps.drain(..count).collect()
    }

    fn put_first(&mut self, steps: Vec<FlatStep>) {
        for step in steps.into_iter().rev() {
            self.steps.push_front(step);
        }
    }
}

pub(crate) fn run(env: &mut ExecEnv<'_>, mut job: Job) -> Option<ActivationOutcome> {
    while let Some(step) = job.next_step() {
        if let Some(target) = ask::unknown_to(env, &job, &step) {
            return wait_for_an_answer(env, job, step, target);
        }
        match step {
            FlatStep::Prim(action) => match verbs::act(env, &mut job, &action) {
                Ok(effect) => job.effects.extend(effect),
                Err(stop) => stopped(env, &mut job, stop),
            },
            FlatStep::Wait(ms) => {
                if !pause(env, &mut job, ms) {
                    break;
                }
            }
            FlatStep::Branch { condition, then_len, else_len } => branch(env, &mut job, &condition, (then_len, else_len)),
            FlatStep::AfterSched { delay_ms, body } => after(env, &mut job, delay_ms, body),
            FlatStep::Fail => stopped(env, &mut job, Stop::Unevaluable),
        }
        job.cause.ctx.asked = None;
    }
    Some(finished(env, job))
}

fn wait_for_an_answer(env: &mut ExecEnv<'_>, mut job: Job, step: FlatStep, target: LightTarget) -> Option<ActivationOutcome> {
    let done = job.split_off_done();
    ask::ask(env, job, step, target);
    done.map(|done| finished(env, done))
}

fn finished(env: &mut ExecEnv<'_>, job: Job) -> ActivationOutcome {
    let outcome = ActivationOutcome {
        rule: job.rule,
        dry: job.cause.is_dry(),
        effects: job.effects,
        partial: job.partial,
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

fn stopped(env: &mut ExecEnv<'_>, job: &mut Job, stop: Stop) {
    match stop {
        Stop::Unevaluable => {
            bump(&mut env.counters.actions_failed);
            job.note(PartialReason::ConditionUnevaluable);
        }
        Stop::Refused(cause) => job.note(cause),
    }
}

fn pause(env: &mut ExecEnv<'_>, job: &mut Job, ms: u32) -> bool {
    if job.cause.is_dry() {
        return continuation_fits(env, job);
    }
    if job.overtaken {
        bump(&mut env.counters.continuations_dropped);
        return false;
    }
    let rest = job.steps.drain(..).collect();
    suspend(env, job, ms, rest);
    false
}

fn after(env: &mut ExecEnv<'_>, job: &mut Job, delay_ms: u32, body: Vec<FlatStep>) {
    if !job.cause.is_dry() {
        suspend(env, job, delay_ms, body);
    } else if continuation_fits(env, job) {
        job.steps.extend(body);
    }
}

fn continuation_fits(env: &ExecEnv<'_>, job: &mut Job) -> bool {
    let fits = env.vol.wheel.has_room_for_continuation(&job.rule);
    if !fits {
        job.note(PartialReason::EffectBudget);
    }
    fits
}

fn suspend(env: &mut ExecEnv<'_>, job: &mut Job, delay_ms: u32, steps: Vec<FlatStep>) {
    if !continuation_fits(env, job) {
        bump(&mut env.counters.continuations_dropped);
        return;
    }
    let (rule, cause) = (job.rule.clone(), job.cause.clone());
    let held = Continuation { rule, cause, budget_left: job.budget_left, steps, overtaken: job.overtaken };
    env.vol.wheel.suspend(held, env.world.now_ms.saturating_add(u64::from(delay_ms)));
    bump(&mut env.counters.continuations_scheduled);
}

fn branch(env: &mut ExecEnv<'_>, job: &mut Job, condition: &Condition, (then_len, else_len): (usize, usize)) {
    let ctx = job.cause.ctx;
    let verdict = eval_condition(&env.reading(&ctx), condition);
    let then_steps = job.take_steps(then_len);
    let else_steps = job.take_steps(else_len);
    match verdict {
        Ok(true) => job.put_first(then_steps),
        Ok(false) => {
            if let Some(cause) = job.cause.is_dry().then(|| false_because(&env.reading(&ctx), condition)).flatten() {
                job.note(cause);
            }
            job.put_first(else_steps);
        }
        Err(Unevaluable) => stopped(env, job, Stop::Unevaluable),
    }
}
