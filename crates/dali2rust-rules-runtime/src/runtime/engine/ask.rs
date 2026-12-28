use dali2rust_rules_model::{Action, AskedTarget, ClusterLightTarget, Condition, GroupRef, LightOp, LightTarget};

use super::cause::{Asked, EventCtx};
use super::cluster::{known_to_be_lit, our_groups, sender};
use super::counters::bump;
use super::exec::{ExecEnv, Job};
use super::steps::FlatStep;
use super::world::{GroupState, WorldSnapshot};

pub(crate) const ANSWER_WITHIN_MS: u64 = 400;
pub(crate) const NEWS_WITHIN_MS: u64 = 100;
pub(crate) const ALL_ANSWERS_WITHIN_MS: u64 = 1_000;

pub(crate) fn unknown_to(env: &ExecEnv<'_>, job: &Job, step: &FlatStep) -> Option<LightTarget> {
    if job.cause.is_dry() || !env.world.controller_active || !env.vol.wheel.has_room_for_continuation(&job.rule) {
        return None;
    }
    let is_over = |asked: Asked| !asked.has_room() || env.world.now_ms.saturating_sub(asked.since_ms) >= ALL_ANSWERS_WITHIN_MS;
    if job.cause.ctx.asked.is_some_and(is_over) {
        return None;
    }
    match step {
        FlatStep::Prim(action) => toggled(env.world, &job.cause.ctx, action),
        FlatStep::Branch { condition: Condition::FirstKnownIs { targets, .. }, .. } => first_unknown(env.world, &job.cause.ctx, targets),
        _ => None,
    }
}

fn toggled(world: &WorldSnapshot, ctx: &EventCtx, action: &Action) -> Option<LightTarget> {
    match action {
        Action::Light(light) if matches!(light.op, LightOp::Toggle { .. }) => unread(world, ctx, light.target),
        Action::ClusterLight(light) if matches!(light.op, LightOp::Toggle { .. }) => unread_part(world, ctx, &light.target),
        _ => None,
    }
}

fn first_unknown(world: &WorldSnapshot, ctx: &EventCtx, targets: &[AskedTarget]) -> Option<LightTarget> {
    let is_known = |target: &AskedTarget| match target {
        AskedTarget::Local(target) => world.known_to_be_lit(target).is_some(),
        AskedTarget::Cluster(target) => known_to_be_lit(world, target).is_some(),
    };
    if targets.iter().any(is_known) {
        return None;
    }
    for target in targets {
        let unread = match target {
            AskedTarget::Local(target) => unread(world, ctx, *target),
            AskedTarget::Cluster(target) => unread_part(world, ctx, target),
        };
        if unread.is_some() || answer_of_any(world, ctx, std::slice::from_ref(target)).is_some() {
            return unread;
        }
    }
    None
}

fn unread_part(world: &WorldSnapshot, ctx: &EventCtx, target: &ClusterLightTarget) -> Option<LightTarget> {
    match target {
        ClusterLightTarget::Lamp(lamp) => {
            (world.own_node() == Some(lamp.node())).then(|| unread(world, ctx, LightTarget::Lamp(lamp.lamp()))).flatten()
        }
        ClusterLightTarget::Channel(channel) => {
            sender(world).ok()?;
            let is_known = known_to_be_lit(world, target).is_some();
            let is_lit = is_known || answer_of_our_part(world, ctx, target) == Some(true);
            our_groups(world, *channel).find_map(|group| unread(world, ctx, whole(group))).filter(|_| !is_lit)
        }
    }
}

const fn whole(group: &GroupState) -> LightTarget {
    LightTarget::Group(GroupRef { adapter_id: group.adapter_id, id: group.id })
}

fn unread(world: &WorldSnapshot, ctx: &EventCtx, target: LightTarget) -> Option<LightTarget> {
    if ctx.asked.is_some_and(|asked| asked.includes(&target)) {
        return None;
    }
    (is_there(world, target) && world.own_lamps_lit(&target).is_none()).then_some(target)
}

fn is_there(world: &WorldSnapshot, target: LightTarget) -> bool {
    match target {
        LightTarget::Lamp(lamp) => world.lamp_at(lamp).is_some_and(|lamp| lamp.bound),
        LightTarget::Group(group) => world.group(group.adapter_id, group.id).is_some_and(|group| group.members != 0),
        LightTarget::Broadcast { adapter_id } => world.view().lamps.iter().any(|lamp| lamp.adapter_id == adapter_id && lamp.bound),
    }
}

pub(crate) fn own_lights(world: &WorldSnapshot, target: &AskedTarget) -> Vec<LightTarget> {
    let own: Vec<LightTarget> = match target {
        AskedTarget::Local(target) => vec![*target],
        AskedTarget::Cluster(ClusterLightTarget::Lamp(lamp)) if world.own_node() == Some(lamp.node()) => vec![LightTarget::Lamp(lamp.lamp())],
        AskedTarget::Cluster(ClusterLightTarget::Lamp(_)) => Vec::new(),
        AskedTarget::Cluster(ClusterLightTarget::Channel(channel)) => our_groups(world, *channel).map(whole).collect(),
    };
    own.into_iter().filter(|target| is_there(world, *target)).collect()
}

pub(crate) fn answer(ctx: &EventCtx, target: &LightTarget) -> Option<bool> {
    ctx.asked?.rows().find(|(asked, _)| asked == target)?.1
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
        ClusterLightTarget::Channel(channel) => {
            let ours = our_groups(world, *channel).map(whole);
            let is_asked = ours.clone().any(|group| ctx.asked.is_some_and(|asked| asked.includes(&group)));
            let told = ours.filter_map(|group| answer(ctx, &group).or_else(|| world.own_lamps_lit(&group)));
            told.filter(|_| is_asked).reduce(|one, other| one || other)
        }
    }
}

pub(crate) fn ask(env: &mut ExecEnv<'_>, job: Job, step: FlatStep, target: LightTarget) {
    let now_ms = env.world.now_ms;
    let asked = job.cause.ctx.asked.map_or_else(|| Asked::first(target, now_ms), |asked| asked.then(target));
    if !env.vol.wheel.waits_for(target) {
        env.vol.asks.push(target);
    }
    let due_ms = now_ms.saturating_add(ANSWER_WITHIN_MS).min(asked.since_ms.saturating_add(ALL_ANSWERS_WITHIN_MS));
    env.vol.wheel.suspend(job.held_before(step, asked), due_ms);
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
