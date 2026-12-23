use dali2rust_contracts::msg::{ClusterLampAddress, ClusterRecallScope, ClusterTarget};
use dali2rust_rules_model::{
    CctSpec, ClusterChannelRef, ClusterInputRef, ClusterLampRef, ClusterLightAction, ClusterLightTarget,
    ClusterSceneAction, Cmp, Condition, DimDirection, LevelSpec, LightAction, LightOp, LightTarget, ReadScope,
    ValueExpr,
};

use super::eval::{compare_i64, eval_value, EvalEnv, EvalResult, Unevaluable};
use super::group_read::{channel_on, holds, read_channel};
use super::exec::{bare_verb, clamp_kelvin, clamp_level, opt_level, prim_light, value_in, ExecEnv, Job};
use super::outcome::{Effect, LightVerb, PartialReason};
use super::state::INPUT_VALUE_MASK_10BIT;
use super::world::WorldSnapshot;
use crate::runtime::cluster_port::{ClusterInputReading, ClusterLampReading, RulesClusterPort};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    Unevaluable,
    Refused(PartialReason),
}

impl From<Unevaluable> for Stop {
    fn from(_: Unevaluable) -> Stop {
        Stop::Unevaluable
    }
}

impl From<PartialReason> for Stop {
    fn from(cause: PartialReason) -> Stop {
        Stop::Refused(cause)
    }
}

pub(crate) type Acted = Result<Option<Effect>, Stop>;

pub(crate) fn sender(world: &WorldSnapshot) -> Result<&dyn RulesClusterPort, PartialReason> {
    if !world.controller_active {
        return Err(PartialReason::ControllerPassive);
    }
    let port = world.cluster().ok_or(PartialReason::ClusterOff)?;
    port.refusal().map_or(Ok(port), Err)
}

pub(crate) fn light(env: &mut ExecEnv<'_>, job: &Job, action: &ClusterLightAction) -> Acted {
    let hold_hcl = action.hold_hcl.unwrap_or(job.hold_hcl);
    match action.target {
        ClusterLightTarget::Lamp(lamp) if env.world.own_node() == Some(lamp.node()) => {
            let local = LightAction { op: action.op.clone(), target: LightTarget::Lamp(lamp.lamp()), hold_hcl: action.hold_hcl };
            Ok(prim_light(env, job, &local)?)
        }
        ClusterLightTarget::Lamp(lamp) => lamp_light(env, job, &action.op, lamp, hold_hcl),
        ClusterLightTarget::Channel(channel) => channel_light(env, job, &action.op, channel, hold_hcl),
    }
}

fn lamp_light(env: &ExecEnv<'_>, job: &Job, op: &LightOp, lamp: ClusterLampRef, hold_hcl: bool) -> Acted {
    let port = sender(env.world)?;
    let reading = remote_lamp(port, lamp)?;
    shared(port, lamp)?;
    let Some(verb) = lamp_verb(env, job, op, reading)? else {
        return Ok(None);
    };
    let at = lamp.lamp();
    let address = ClusterLampAddress { node: lamp.node(), adapter: at.adapter_id, lamp: lamp_byte(at.id) };
    Ok(Some(Effect::ClusterLight { target: ClusterTarget::Lamp(address), verb, hold_hcl }))
}

fn channel_light(env: &ExecEnv<'_>, job: &Job, op: &LightOp, channel: ClusterChannelRef, hold_hcl: bool) -> Acted {
    let port = sender(env.world)?;
    let reading = read_channel(port, channel.number(), ReadScope::Cluster)?;
    let verb = channel_verb(env, job, op, reading.on)?;
    Ok(Some(Effect::ClusterLight { target: ClusterTarget::Channel(reading.record), verb, hold_hcl }))
}

pub(crate) fn scene(env: &ExecEnv<'_>, job: &Job, action: &ClusterSceneAction) -> Acted {
    let ClusterSceneAction::Recall { scene, channel } = action;
    let port = sender(env.world)?;
    let record = port.scene(scene.number())?;
    let scope = match channel {
        None => ClusterRecallScope::Node,
        Some(channel) => ClusterRecallScope::Channel(read_channel(port, channel.number(), ReadScope::Cluster)?.record),
    };
    Ok(Some(Effect::ClusterScene { scene: record, scope, hold_hcl: job.hold_hcl }))
}

fn lamp_byte(id: u16) -> u8 {
    u8::try_from(id).unwrap_or(u8::MAX)
}

fn remote_lamp(port: &dyn RulesClusterPort, lamp: ClusterLampRef) -> Result<Option<ClusterLampReading>, PartialReason> {
    let at = lamp.lamp();
    port.lamp(lamp.node(), at.adapter_id, lamp_byte(at.id))
}

fn shared(port: &dyn RulesClusterPort, lamp: ClusterLampRef) -> Result<(), PartialReason> {
    let at = lamp.lamp();
    let shared = port.lamp_shared(lamp.node(), at.adapter_id, lamp_byte(at.id));
    if shared == Some(false) { Err(PartialReason::LampNotShared) } else { Ok(()) }
}

fn known<T>(value: Option<T>) -> Result<T, Stop> {
    value.ok_or(Stop::Refused(PartialReason::ClusterStateUnknown))
}

const fn unsupported() -> Stop {
    Stop::Refused(PartialReason::ClusterCommandUnsupported)
}

fn lamp_verb(env: &ExecEnv<'_>, job: &Job, op: &LightOp, reading: Option<ClusterLampReading>) -> Result<Option<LightVerb>, Stop> {
    match op {
        LightOp::Toggle { level } => Ok(Some(toggled(env, job, level, known(reading)?.is_on)?)),
        LightOp::Level { level: LevelSpec::Relative { delta } } => {
            let base = known(known(reading)?.level)?;
            Ok(Some(LightVerb::Level { level: clamp_level(i64::from(base) + i64::from(*delta)) }))
        }
        LightOp::Dim { delta } => dimmed(known(reading)?, *delta),
        LightOp::Cct { cct: CctSpec::Relative { delta_k } } => {
            let base = known(known(reading)?.kelvin)?;
            Ok(Some(LightVerb::Cct { kelvin: clamp_kelvin(i64::from(base) + i64::from(*delta_k)) }))
        }
        LightOp::DimHold { .. }
        | LightOp::StopFade
        | LightOp::StepUp
        | LightOp::StepDown
        | LightOp::OnAndStepUp
        | LightOp::StepDownAndOff => Err(unsupported()),
        absolute => Ok(Some(absolute_verb(env, job, absolute)?)),
    }
}

fn dimmed(reading: ClusterLampReading, delta: i16) -> Result<Option<LightVerb>, Stop> {
    if !reading.is_on {
        return Ok(None);
    }
    let base = known(reading.level)?;
    Ok(Some(LightVerb::Level { level: clamp_level(i64::from(base) + i64::from(delta)) }))
}

fn channel_verb(env: &ExecEnv<'_>, job: &Job, op: &LightOp, any_on: Option<bool>) -> Result<LightVerb, Stop> {
    match op {
        LightOp::Toggle { level } => toggled(env, job, level, known(any_on)?),
        LightOp::Level { level: LevelSpec::Relative { .. } }
        | LightOp::Dim { .. }
        | LightOp::Cct { cct: CctSpec::Relative { .. } } => Err(unsupported()),
        LightOp::DimHold { direction: DimDirection::Up } => Ok(LightVerb::DimUp),
        LightOp::DimHold { direction: DimDirection::Down } => Ok(LightVerb::DimDown),
        absolute => absolute_verb(env, job, absolute),
    }
}

fn toggled(env: &ExecEnv<'_>, job: &Job, level: &Option<ValueExpr>, lit: bool) -> Result<LightVerb, Stop> {
    if lit {
        return Ok(LightVerb::Off);
    }
    Ok(LightVerb::On { level: opt_level(env, job, level)? })
}

fn absolute_verb(env: &ExecEnv<'_>, job: &Job, op: &LightOp) -> Result<LightVerb, Stop> {
    Ok(match op {
        LightOp::On { level } => LightVerb::On { level: opt_level(env, job, level)? },
        LightOp::Off => LightVerb::Off,
        LightOp::Level { level: LevelSpec::Absolute(expr) } => {
            LightVerb::Level { level: clamp_level(value_in(env, &job.ctx, expr)?) }
        }
        LightOp::Cct { cct: CctSpec::Absolute(expr) } => {
            LightVerb::Cct { kelvin: clamp_kelvin(value_in(env, &job.ctx, expr)?) }
        }
        LightOp::Xy { x_1e4, y_1e4 } => LightVerb::Xy { x_1e4: *x_1e4, y_1e4: *y_1e4 },
        LightOp::Rgb { r, g, b } => LightVerb::Rgb { r: *r, g: *g, b: *b },
        bare => bare_verb(bare).ok_or_else(unsupported)?,
    })
}

pub(crate) type Reading<T> = Result<T, PartialReason>;

pub(crate) fn lamp_reading(world: &WorldSnapshot, lamp: ClusterLampRef) -> Reading<ClusterLampReading> {
    let at = lamp.lamp();
    if world.own_node() == Some(lamp.node()) {
        let local = world.lamp(at.adapter_id, at.id).ok_or(PartialReason::ClusterTargetUnknown)?;
        return Ok(ClusterLampReading { is_on: local.is_on, level: local.level, kelvin: local.cct_kelvin });
    }
    let port = world.cluster().ok_or(PartialReason::ClusterOff)?;
    remote_lamp(port, lamp)?.ok_or(PartialReason::ClusterStateUnknown)
}

pub(crate) fn channel_lit(world: &WorldSnapshot, channel: ClusterChannelRef, reads: ReadScope) -> Reading<bool> {
    let port = world.cluster().ok_or(PartialReason::ClusterOff)?;
    channel_on(port, channel.number(), reads)
}

pub(crate) fn target_is_lit(world: &WorldSnapshot, target: &ClusterLightTarget) -> Option<bool> {
    match target {
        ClusterLightTarget::Lamp(lamp) => lamp_reading(world, *lamp).ok().map(|reading| reading.is_on),
        ClusterLightTarget::Channel(channel) => channel_lit(world, *channel, ReadScope::Cluster).ok(),
    }
}

pub(crate) fn input_reading(world: &WorldSnapshot, input: ClusterInputRef) -> Reading<ClusterInputReading> {
    let at = input.input();
    if world.own_node() == Some(input.node()) {
        let local = world
            .input(at.adapter_id, at.device_short_address, at.instance_number)
            .ok_or(PartialReason::ClusterTargetUnknown)?;
        return Ok(ClusterInputReading { occupied: local.occupied, light: local.light });
    }
    world.cluster().ok_or(PartialReason::ClusterOff)?.input(input.node(), at)
}

fn light_value(reading: ClusterInputReading) -> Reading<u16> {
    reading.light.filter(|v| *v != INPUT_VALUE_MASK_10BIT).ok_or(PartialReason::ClusterStateUnknown)
}

enum Verdict {
    Holds(bool),
    Unknown(PartialReason),
}

fn verdict<T>(reading: Reading<T>, test: impl FnOnce(T) -> EvalResult<bool>) -> EvalResult<Verdict> {
    match reading {
        Ok(value) => Ok(Verdict::Holds(test(value)?)),
        Err(cause) => Ok(Verdict::Unknown(cause)),
    }
}

fn compared(env: &EvalEnv<'_>, left: Option<impl Into<i64>>, cmp: Cmp, value: &ValueExpr) -> Reading<EvalResult<bool>> {
    let left = left.ok_or(PartialReason::ClusterStateUnknown)?.into();
    Ok(eval_value(env, value).map(|right| compare_i64(cmp, left, right)))
}

fn flatten(reading: Reading<EvalResult<bool>>) -> EvalResult<Verdict> {
    match reading {
        Ok(holds) => Ok(Verdict::Holds(holds?)),
        Err(cause) => Ok(Verdict::Unknown(cause)),
    }
}

fn judge(env: &EvalEnv<'_>, condition: &Condition) -> EvalResult<Verdict> {
    let world = env.world;
    match condition {
        Condition::ClusterLampIs { lamp, on } => verdict(lamp_reading(world, *lamp), |r| Ok(r.is_on == *on)),
        Condition::ClusterLampLevel { lamp, cmp, value } => {
            flatten(lamp_reading(world, *lamp).and_then(|r| compared(env, r.level, *cmp, value)))
        }
        Condition::ClusterLampCct { lamp, cmp, value } => {
            flatten(lamp_reading(world, *lamp).and_then(|r| compared(env, r.kelvin, *cmp, value)))
        }
        Condition::ClusterChannelState { channel, state, reads } => {
            verdict(channel_lit(world, *channel, *reads), |lit| Ok(holds(*state, lit)))
        }
        Condition::ClusterInputOccupied { input, occupied } => {
            let reading = input_reading(world, *input).and_then(|r| r.occupied.ok_or(PartialReason::ClusterStateUnknown));
            verdict(reading, |held| Ok(held == *occupied))
        }
        Condition::ClusterInputLight { input, above, threshold } => {
            let reading = input_reading(world, *input).and_then(light_value);
            verdict(reading, |lux| {
                let bound = eval_value(env, threshold)?;
                Ok(if *above { i64::from(lux) > bound } else { i64::from(lux) < bound })
            })
        }
        _ => Err(Unevaluable),
    }
}

pub(crate) fn condition(env: &EvalEnv<'_>, condition: &Condition) -> EvalResult<bool> {
    Ok(matches!(judge(env, condition)?, Verdict::Holds(true)))
}

pub(crate) fn why_false(env: &EvalEnv<'_>, condition: &Condition) -> Option<PartialReason> {
    match judge(env, condition) {
        Ok(Verdict::Unknown(cause)) => Some(cause),
        _ => None,
    }
}
