use dali2rust_rules_model::{
    ClusterChannelRef, ClusterInputRef, ClusterLampRef, ClusterLightTarget, Cmp, Condition, ReadScope, ValueExpr,
};

use super::eval::{compare_i64, eval_value, EvalEnv, EvalResult, Unevaluable};
use super::group_read::{channel_on, holds};
use super::outcome::PartialReason;
use super::world::{known_lit, GroupState, WorldSnapshot, INPUT_VALUE_MASK_10BIT};
use crate::runtime::cluster_port::{ClusterInputReading, ClusterLampReading, RulesClusterPort};

pub(crate) fn sender(world: &WorldSnapshot) -> Result<&dyn RulesClusterPort, PartialReason> {
    let port = active_port(world)?;
    port.refusal().map_or(Ok(port), Err)
}

pub(crate) fn channel_sender(world: &WorldSnapshot, channel: ClusterChannelRef) -> Result<&dyn RulesClusterPort, PartialReason> {
    let port = active_port(world)?;
    port.channel_refusal(channel.number()).map_or(Ok(port), Err)
}

fn active_port(world: &WorldSnapshot) -> Result<&dyn RulesClusterPort, PartialReason> {
    if !world.controller_active {
        return Err(PartialReason::ControllerPassive);
    }
    world.cluster().ok_or(PartialReason::ClusterOff)
}

pub(super) fn lamp_byte(id: u16) -> u8 {
    u8::try_from(id).unwrap_or(u8::MAX)
}

pub(super) fn remote_lamp(port: &dyn RulesClusterPort, lamp: ClusterLampRef) -> Result<Option<ClusterLampReading>, PartialReason> {
    let at = lamp.lamp();
    port.lamp(lamp.node(), at.adapter_id, lamp_byte(at.id))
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

pub(crate) fn known_to_be_lit(world: &WorldSnapshot, target: &ClusterLightTarget) -> Option<bool> {
    target_is_lit(world, target).or_else(|| part_is_lit(world, target))
}

pub(crate) fn part_is_lit(world: &WorldSnapshot, target: &ClusterLightTarget) -> Option<bool> {
    let ClusterLightTarget::Channel(channel) = target else { return None };
    let mut ours = our_groups(world, *channel).peekable();
    ours.peek()?;
    known_lit(ours.clone().any(|group| group.any_on), ours.all(|group| group.power_known))
}

pub(crate) fn our_groups(world: &WorldSnapshot, channel: ClusterChannelRef) -> impl Iterator<Item = &GroupState> + Clone {
    let is_ours = move |group: &&GroupState| {
        group.members != 0 && world.linked_channel(group.adapter_id, group.id) == Some(channel.number())
    };
    world.view().groups.iter().filter(is_ours)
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
