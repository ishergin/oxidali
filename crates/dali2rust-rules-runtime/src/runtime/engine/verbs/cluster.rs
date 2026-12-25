use dali2rust_contracts::msg::{ClusterLampAddress, ClusterRecallScope, ClusterTarget};
use dali2rust_rules_model::{
    AskedTarget, CctSpec, ClusterChannelRef, ClusterLampRef, ClusterLightAction, ClusterLightTarget, ClusterSceneAction, LevelSpec,
    LightAction, LightOp, LightTarget, ReadScope,
};

use super::dim::alternated;
use super::light::{absolute, held, moved_kelvin, moved_level, toggled};
use super::{Acted, Stop};
use crate::runtime::cluster_port::ClusterLampReading;
use crate::runtime::engine::ask;
use crate::runtime::engine::cluster::{lamp_byte, part_is_lit, remote_lamp, sender, target_is_lit};
use crate::runtime::engine::exec::{ExecEnv, Job};
use crate::runtime::engine::group_read::read_channel;
use crate::runtime::engine::outcome::{Effect, LightVerb, PartialReason};

pub(super) fn light(env: &mut ExecEnv<'_>, job: &mut Job, action: &ClusterLightAction) -> Acted {
    let hold_hcl = action.hold_hcl.unwrap_or(job.hold_hcl);
    match action.target {
        ClusterLightTarget::Lamp(lamp) if env.world.own_node() == Some(lamp.node()) => {
            let target = LightTarget::Lamp(lamp.lamp());
            super::light::act(env, job, &LightAction { op: action.op.clone(), target, hold_hcl: action.hold_hcl })
        }
        ClusterLightTarget::Lamp(lamp) => lamp_light(env, job, &action.op, lamp, hold_hcl),
        ClusterLightTarget::Channel(channel) => channel_light(env, job, &action.op, channel, hold_hcl),
    }
}

fn lamp_light(env: &ExecEnv<'_>, job: &Job, op: &LightOp, lamp: ClusterLampRef, hold_hcl: bool) -> Acted {
    let port = sender(env.world)?;
    let reading = remote_lamp(port, lamp)?;
    let at = lamp.lamp();
    let address = ClusterLampAddress { node: lamp.node(), adapter: at.adapter_id, lamp: lamp_byte(at.id) };
    if port.lamp_shared(address.node, address.adapter, address.lamp) == Some(false) {
        return Err(Stop::Refused(PartialReason::LampNotShared));
    }
    let verb = lamp_verb(env, job, op, reading)?;
    Ok(verb.map(|verb| Effect::ClusterLight { target: ClusterTarget::Lamp(address), verb, hold_hcl }))
}

fn channel_light(env: &mut ExecEnv<'_>, job: &mut Job, op: &LightOp, channel: ClusterChannelRef, hold_hcl: bool) -> Acted {
    let asked = ClusterLightTarget::Channel(channel);
    let told = ask::answer_of_our_part(env.world, &job.cause.ctx, &asked);
    let lit = told.or_else(|| target_is_lit(env.world, &asked)).or_else(|| part_is_lit(env.world, &asked));
    let alternated = alternated(env, job, op, AskedTarget::Cluster(asked));
    let port = sender(env.world)?;
    let reading = read_channel(port, channel.number(), ReadScope::Cluster)?;
    let verb = match alternated {
        Some(verb) => verb,
        None => channel_verb(env, job, op, lit)?,
    };
    Ok(Some(Effect::ClusterLight { target: ClusterTarget::Channel(reading.record), verb, hold_hcl }))
}

pub(super) fn scene(env: &ExecEnv<'_>, job: &Job, action: &ClusterSceneAction) -> Acted {
    let ClusterSceneAction::Recall { scene, channel } = action;
    let port = sender(env.world)?;
    let record = port.scene(scene.number())?;
    let scope = match channel {
        None => ClusterRecallScope::Node,
        Some(channel) => ClusterRecallScope::Channel(read_channel(port, channel.number(), ReadScope::Cluster)?.record),
    };
    Ok(Some(Effect::ClusterScene { scene: record, scope, hold_hcl: job.hold_hcl }))
}

fn known<T>(value: Option<T>) -> Result<T, Stop> {
    value.ok_or(Stop::Refused(PartialReason::ClusterStateUnknown))
}

const UNSUPPORTED: Stop = Stop::Refused(PartialReason::ClusterCommandUnsupported);

fn lamp_verb(env: &ExecEnv<'_>, job: &Job, op: &LightOp, reading: Option<ClusterLampReading>) -> Result<Option<LightVerb>, Stop> {
    match op {
        LightOp::Toggle { level } => Ok(Some(toggled(env, job, level, known(reading)?.is_on)?)),
        LightOp::Level { level: LevelSpec::Relative { delta } } => {
            let base = known(known(reading)?.level)?;
            Ok(Some(LightVerb::Level { level: moved_level(base, i64::from(*delta)) }))
        }
        LightOp::Dim { delta } => dimmed(known(reading)?, *delta),
        LightOp::Cct { cct: CctSpec::Relative { delta_k } } => {
            let base = known(known(reading)?.kelvin)?;
            Ok(Some(LightVerb::Cct { kelvin: moved_kelvin(base, *delta_k) }))
        }
        LightOp::StopFade | LightOp::StepUp | LightOp::StepDown | LightOp::OnAndStepUp | LightOp::StepDownAndOff => {
            Err(UNSUPPORTED)
        }
        stated => Ok(Some(absolute(env, job, stated)?.ok_or(UNSUPPORTED)?)),
    }
}

fn dimmed(reading: ClusterLampReading, delta: i16) -> Result<Option<LightVerb>, Stop> {
    if !reading.is_on {
        return Ok(None);
    }
    let base = known(reading.level)?;
    Ok(Some(LightVerb::Level { level: moved_level(base, i64::from(delta)) }))
}

fn channel_verb(env: &ExecEnv<'_>, job: &Job, op: &LightOp, lit: Option<bool>) -> Result<LightVerb, Stop> {
    match op {
        LightOp::Toggle { level } => Ok(toggled(env, job, level, known(lit)?)?),
        LightOp::DimHold { direction } => Ok(held(*direction)),
        stated => absolute(env, job, stated)?.ok_or(UNSUPPORTED),
    }
}
