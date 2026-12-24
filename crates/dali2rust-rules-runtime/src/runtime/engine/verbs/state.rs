use dali2rust_rules_model::limits::MAX_VAR_TEXT_BYTES;
use dali2rust_rules_model::{FlowAction, StateAction, ValueExpr, VarValue};

use super::{Acted, Stop};
use crate::runtime::engine::eval::Unevaluable;
use crate::runtime::engine::exec::{switch_rule as switch, ExecEnv, Job};
use crate::runtime::engine::outcome::Effect;

pub(super) fn act(env: &mut ExecEnv<'_>, job: &Job, action: &StateAction) -> Acted {
    match action {
        StateAction::VarSet { name, value } => put_var(env, job, name, value.clone())?,
        StateAction::VarAdd { name, delta } => add_to_var(env, job, name, delta)?,
        StateAction::RuleEnable { rule } => switch_rule(env, job, rule, true)?,
        StateAction::RuleDisable { rule } => switch_rule(env, job, rule, false)?,
        StateAction::StatCount { name } => {
            if !job.cause.is_dry() {
                env.vol.count_stat(name);
            }
        }
        StateAction::MqttPublish { topic, payload, retain } => {
            return Ok(Some(Effect::MqttPublish { topic: topic.clone(), payload: payload.clone(), retain: *retain }));
        }
        StateAction::Log { text } => return Ok(Some(Effect::Log { text: text.clone() })),
    }
    Ok(None)
}

pub(super) fn timer(env: &mut ExecEnv<'_>, job: &Job, action: &FlowAction) -> Acted {
    match action {
        FlowAction::TimerStart { timer, .. } if env.vol.wheel.runs_timer(timer) => {}
        FlowAction::TimerStart { timer, duration_ms } | FlowAction::TimerRestart { timer, duration_ms } => {
            arm_timer(env, job, timer, duration_ms.0)?;
        }
        FlowAction::TimerCancel { timer } => {
            if !job.cause.is_dry() {
                env.vol.wheel.cancel_timer(timer);
            }
        }
        _ => return Err(Stop::Unevaluable),
    }
    Ok(None)
}

fn arm_timer(env: &mut ExecEnv<'_>, job: &Job, name: &str, duration_ms: u32) -> Result<(), Unevaluable> {
    if !env.vol.wheel.has_room_for_timer(name) {
        return Err(Unevaluable);
    }
    if !job.cause.is_dry() {
        env.vol.wheel.restart_timer(name, env.world.now_ms.saturating_add(u64::from(duration_ms)));
    }
    Ok(())
}

fn put_var(env: &mut ExecEnv<'_>, job: &Job, name: &str, value: VarValue) -> Result<(), Unevaluable> {
    let too_long = matches!(&value, VarValue::Text(text) if text.len() > MAX_VAR_TEXT_BYTES);
    if too_long || !env.vol.has_room_for_var(name) {
        return Err(Unevaluable);
    }
    if !job.cause.is_dry() {
        env.vol.vars.insert(name.to_owned(), value);
    }
    Ok(())
}

fn add_to_var(env: &mut ExecEnv<'_>, job: &Job, name: &str, delta: &ValueExpr) -> Result<(), Unevaluable> {
    let step = env.value(job, delta)?;
    let next = match env.vol.vars.get(name) {
        Some(VarValue::Int(held)) => held.saturating_add(step),
        Some(VarValue::Text(_)) => return Err(Unevaluable),
        None => step,
    };
    put_var(env, job, name, VarValue::Int(next))
}

fn switch_rule(env: &mut ExecEnv<'_>, job: &Job, name: &str, on: bool) -> Result<(), Unevaluable> {
    let known = if job.cause.is_dry() { env.book.rule(name).is_some() } else { switch((env.book, env.vol, env.counters), name, on) };
    known.then_some(()).ok_or(Unevaluable)
}
