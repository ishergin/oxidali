use dali2rust_rules_model::{Action, AskedTarget, ClusterLightTarget, Condition, GroupRef, LightOp, LightTarget};

use super::cause::{Asked, EventCtx};
use super::cluster::{our_groups, part_is_lit, sender, target_is_lit};
use super::counters::bump;
use super::exec::{ExecEnv, Job};
use super::steps::FlatStep;
use super::world::WorldSnapshot;

pub(crate) const ANSWER_WITHIN_MS: u64 = 400;
pub(crate) const NEWS_WITHIN_MS: u64 = 100;

pub(crate) fn unknown_to(env: &ExecEnv<'_>, job: &Job, step: &FlatStep) -> Option<LightTarget> {
    if job.cause.is_dry() || !env.world.controller_active || !env.vol.wheel.has_room_for_continuation(&job.rule) {
        return None;
    }
    let target = match step {
        FlatStep::Prim(action) => toggled(env.world, action),
        FlatStep::Branch { condition: Condition::FirstKnownIs { targets, .. }, .. } => first_unknown(env.world, targets),
        _ => None,
    }?;
    job.cause.ctx.asked.is_none_or(|asked| asked.target != target).then_some(target)
}

fn toggled(world: &WorldSnapshot, action: &Action) -> Option<LightTarget> {
    match action {
        Action::Light(light) if matches!(light.op, LightOp::Toggle { .. }) => unread(world, light.target),
        Action::ClusterLight(light) if matches!(light.op, LightOp::Toggle { .. }) => unread_part(world, &light.target),
        _ => None,
    }
}

fn first_unknown(world: &WorldSnapshot, targets: &[AskedTarget]) -> Option<LightTarget> {
    let is_known = |target: &AskedTarget| match target {
        AskedTarget::Local(target) => world.known_to_be_lit(target).is_some(),
        AskedTarget::Cluster(target) => target_is_lit(world, target).or_else(|| part_is_lit(world, target)).is_some(),
    };
    if targets.iter().any(is_known) {
        return None;
    }
    targets.iter().find_map(|target| match target {
        AskedTarget::Local(target) => unread(world, *target),
        AskedTarget::Cluster(target) => unread_part(world, target),
    })
}

fn unread_part(world: &WorldSnapshot, target: &ClusterLightTarget) -> Option<LightTarget> {
    match target {
        ClusterLightTarget::Lamp(lamp) => {
            (world.own_node() == Some(lamp.node())).then(|| unread(world, LightTarget::Lamp(lamp.lamp()))).flatten()
        }
        ClusterLightTarget::Channel(channel) => {
            sender(world).ok()?;
            let is_unknown = target_is_lit(world, target).or_else(|| part_is_lit(world, target)).is_none();
            let mut ours = our_groups(world, *channel).map(|group| GroupRef { adapter_id: group.adapter_id, id: group.id });
            ours.find_map(|group| unread(world, LightTarget::Group(group))).filter(|_| is_unknown)
        }
    }
}

fn unread(world: &WorldSnapshot, target: LightTarget) -> Option<LightTarget> {
    let is_there = match target {
        LightTarget::Lamp(lamp) => world.lamp_at(lamp).is_some_and(|lamp| lamp.bound),
        LightTarget::Group(group) => world.group(group.adapter_id, group.id).is_some_and(|group| group.members != 0),
        LightTarget::Broadcast { adapter_id } => world.view().lamps.iter().any(|lamp| lamp.adapter_id == adapter_id && lamp.bound),
    };
    (is_there && world.own_lamps_lit(&target).is_none()).then_some(target)
}

pub(crate) fn answer(ctx: &EventCtx, target: &LightTarget) -> Option<bool> {
    ctx.asked.filter(|asked| asked.target == *target)?.lit
}

pub(crate) fn answer_of_any(world: &WorldSnapshot, ctx: &EventCtx, targets: &[AskedTarget]) -> Option<bool> {
    targets.iter().find_map(|target| match target {
        AskedTarget::Local(target) => answer(ctx, target),
        AskedTarget::Cluster(target) => answer_of_our_part(world, ctx, target),
    })
}

pub(crate) fn answer_of_our_part(world: &WorldSnapshot, ctx: &EventCtx, target: &ClusterLightTarget) -> Option<bool> {
    match target {
        ClusterLightTarget::Lamp(lamp) => {
            (world.own_node() == Some(lamp.node())).then(|| answer(ctx, &LightTarget::Lamp(lamp.lamp()))).flatten()
        }
        ClusterLightTarget::Channel(channel) => our_groups(world, *channel)
            .find_map(|group| answer(ctx, &LightTarget::Group(GroupRef { adapter_id: group.adapter_id, id: group.id }))),
    }
}

pub(crate) fn ask(env: &mut ExecEnv<'_>, job: Job, step: FlatStep, target: LightTarget) {
    let at_ms = env.world.now_ms;
    if !env.vol.wheel.waits_for(target) {
        env.vol.asks.push(target);
    }
    let held = job.held_before(step, Asked { target, at_ms, lit: None });
    env.vol.wheel.suspend(held, at_ms.saturating_add(ANSWER_WITHIN_MS));
    bump(&mut env.counters.continuations_scheduled);
}

pub(crate) fn touches(world: &WorldSnapshot, target: &LightTarget, adapter_id: u8, lamp_id: u8) -> bool {
    match target {
        LightTarget::Lamp(lamp) => (lamp.adapter_id, lamp.id) == (adapter_id, u16::from(lamp_id)),
        LightTarget::Group(group) => {
            let member = 1_u64.checked_shl(u32::from(lamp_id)).unwrap_or(0);
            group.adapter_id == adapter_id && world.group(adapter_id, group.id).is_some_and(|group| group.members & member != 0)
        }
        LightTarget::Broadcast { adapter_id: line } => *line == adapter_id,
    }
}
