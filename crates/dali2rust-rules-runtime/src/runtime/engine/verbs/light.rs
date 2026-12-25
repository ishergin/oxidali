use dali2rust_contracts::msg::StepKind;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_rules_model::limits::MAX_LEVEL;
use dali2rust_rules_model::{CctSpec, DimDirection, LampRef, LevelSpec, LightAction, LightOp, LightTarget, ValueExpr};

use super::Acted;
use crate::runtime::engine::ask;
use crate::runtime::engine::eval::Unevaluable;
use crate::runtime::engine::exec::{ExecEnv, Job};
use crate::runtime::engine::outcome::{Effect, LightVerb};
use crate::runtime::engine::world::LampState;

pub(super) fn act(env: &mut ExecEnv<'_>, job: &mut Job, action: &LightAction) -> Acted {
    let lit = ask::answer(&job.cause.ctx, &action.target).map_or_else(|| is_lit(env, &action.target), Ok);
    let verb = match alternated(env, job, &action.op, lit.ok()) {
        Some(verb) => verb,
        None => verb_of(env, job, &action.op, &action.target, lit)?,
    };
    Ok(Some(Effect::Light { target: action.target, verb, hold_hcl: action.hold_hcl.unwrap_or(job.hold_hcl) }))
}

pub(super) fn alternated(env: &mut ExecEnv<'_>, job: &mut Job, op: &LightOp, lit: Option<bool>) -> Option<LightVerb> {
    if *op != LightOp::DimAlternate {
        return None;
    }
    let starts = job.cause.ctx.value == Some(i64::from(ButtonEvent::LongPressStart.code()));
    let dry = job.cause.is_dry();
    let direction = *job.dim.get_or_insert_with(|| env.vol.next_dim(&job.rule, starts.then_some(lit), dry));
    Some(match direction {
        DimDirection::Up if lit == Some(false) => LightVerb::Step(StepKind::OnAndUp),
        direction => held(direction),
    })
}

pub(super) const fn held(direction: DimDirection) -> LightVerb {
    match direction {
        DimDirection::Up => LightVerb::DimUp,
        DimDirection::Down => LightVerb::DimDown,
    }
}

fn is_lit(env: &ExecEnv<'_>, target: &LightTarget) -> Result<bool, Unevaluable> {
    Ok(match target {
        LightTarget::Lamp(lamp) => env.world.lamp(lamp.adapter_id, lamp.id).ok_or(Unevaluable)?.is_on,
        LightTarget::Group(group) => env.world.group(group.adapter_id, group.id).ok_or(Unevaluable)?.any_on,
        LightTarget::Broadcast { adapter_id } => env.world.any_lamp_on(*adapter_id),
    })
}

fn verb_of(
    env: &ExecEnv<'_>,
    job: &Job,
    op: &LightOp,
    target: &LightTarget,
    lit: Result<bool, Unevaluable>,
) -> Result<LightVerb, Unevaluable> {
    match op {
        LightOp::Toggle { level } => toggled(env, job, level, lit?),
        LightOp::Level { level: LevelSpec::Relative { delta } } => {
            let base = known_lamp(env, target)?.level.ok_or(Unevaluable)?;
            Ok(LightVerb::Level { level: moved_level(base, i64::from(*delta)) })
        }
        LightOp::Dim { delta } => Ok(LightVerb::Dim { delta: *delta }),
        LightOp::DimHold { direction } => Ok(held(*direction)),
        LightOp::Cct { cct: CctSpec::Relative { delta_k } } => {
            let base = env.world.lamp_at(lamp_of(target)?).and_then(|lamp| lamp.cct_kelvin);
            Ok(base.map_or(LightVerb::CctRelative { delta_k: *delta_k }, |base| LightVerb::Cct { kelvin: moved_kelvin(base, *delta_k) }))
        }
        stated => absolute(env, job, stated)?.ok_or(Unevaluable),
    }
}

fn lamp_of(target: &LightTarget) -> Result<LampRef, Unevaluable> {
    match target {
        LightTarget::Lamp(lamp) => Ok(*lamp),
        LightTarget::Group(_) | LightTarget::Broadcast { .. } => Err(Unevaluable),
    }
}

fn known_lamp<'e>(env: &'e ExecEnv<'_>, target: &LightTarget) -> Result<&'e LampState, Unevaluable> {
    env.world.lamp_at(lamp_of(target)?).ok_or(Unevaluable)
}

pub(super) fn toggled(env: &ExecEnv<'_>, job: &Job, level: &Option<ValueExpr>, lit: bool) -> Result<LightVerb, Unevaluable> {
    if lit {
        return Ok(LightVerb::Off);
    }
    Ok(LightVerb::On { level: stated_level(env, job, level)? })
}

pub(super) fn absolute(env: &ExecEnv<'_>, job: &Job, op: &LightOp) -> Result<Option<LightVerb>, Unevaluable> {
    Ok(Some(match op {
        LightOp::On { level } => LightVerb::On { level: stated_level(env, job, level)? },
        LightOp::Off => LightVerb::Off,
        LightOp::Level { level: LevelSpec::Absolute(level) } => LightVerb::Level { level: clamp_level(env.value(job, level)?) },
        LightOp::Cct { cct: CctSpec::Absolute(kelvin) } => LightVerb::Cct { kelvin: clamp_kelvin(env.value(job, kelvin)?) },
        LightOp::Xy { x_1e4, y_1e4 } => LightVerb::Xy { x_1e4: *x_1e4, y_1e4: *y_1e4 },
        LightOp::Rgb { r, g, b } => LightVerb::Rgb { r: *r, g: *g, b: *b },
        LightOp::LastActive => LightVerb::LastActive,
        LightOp::StopFade => LightVerb::StopFade,
        LightOp::RecallMax => LightVerb::RecallMax,
        LightOp::RecallMin => LightVerb::RecallMin,
        LightOp::StepUp => LightVerb::Step(StepKind::Up),
        LightOp::StepDown => LightVerb::Step(StepKind::Down),
        LightOp::OnAndStepUp => LightVerb::Step(StepKind::OnAndUp),
        LightOp::StepDownAndOff => LightVerb::Step(StepKind::DownAndOff),
        _ => return Ok(None),
    }))
}

fn stated_level(env: &ExecEnv<'_>, job: &Job, level: &Option<ValueExpr>) -> Result<Option<u8>, Unevaluable> {
    level.as_ref().map(|level| env.value(job, level).map(clamp_level)).transpose()
}

pub(super) fn moved_level(base: u8, delta: i64) -> u8 {
    clamp_level(i64::from(base) + delta)
}

pub(super) fn moved_kelvin(base: u16, delta_k: i32) -> u16 {
    clamp_kelvin(i64::from(base) + i64::from(delta_k))
}

fn clamp_level(value: i64) -> u8 {
    value.clamp(0, i64::from(MAX_LEVEL)) as u8
}

fn clamp_kelvin(value: i64) -> u16 {
    value.clamp(0, i64::from(u16::MAX)) as u16
}
