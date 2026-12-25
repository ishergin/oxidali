use dali2rust_contracts::msg::StepKind;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_rules_model::{AskedTarget, ClusterLightTarget, DimDirection, LightOp, LightTarget};

use super::light::held;
use crate::runtime::engine::cluster::{part_is_lit, target_is_lit};
use crate::runtime::engine::exec::{ExecEnv, Job};
use crate::runtime::engine::outcome::LightVerb;
use crate::runtime::engine::world::WorldSnapshot;

enum Seen {
    Nobody,
    Unknown,
    Lit(bool),
}

impl From<Option<bool>> for Seen {
    fn from(lit: Option<bool>) -> Self {
        lit.map_or(Self::Unknown, Self::Lit)
    }
}

pub(super) fn alternated(env: &mut ExecEnv<'_>, job: &mut Job, op: &LightOp, target: AskedTarget) -> Option<LightVerb> {
    if *op != LightOp::DimAlternate {
        return None;
    }
    if let Some(decided) = job.dim {
        return Some(decided);
    }
    let lit = lit_of_the_first_known(env.world, std::iter::once(target).chain(job.dimmed_next()));
    let starts = job.cause.ctx.value == Some(i64::from(ButtonEvent::LongPressStart.code()));
    let verb = match env.vol.next_dim(&job.rule, starts.then_some(lit), job.cause.is_dry()) {
        DimDirection::Up if lit == Some(false) => LightVerb::Step(StepKind::OnAndUp),
        direction => held(direction),
    };
    job.dim = Some(verb);
    job.dim
}

fn lit_of_the_first_known(world: &WorldSnapshot, targets: impl Iterator<Item = AskedTarget>) -> Option<bool> {
    let mut dark = None;
    for target in targets {
        match seen(world, &target) {
            Seen::Lit(lit) => return Some(lit),
            Seen::Unknown => dark = Some(false),
            Seen::Nobody => {}
        }
    }
    dark
}

fn seen(world: &WorldSnapshot, target: &AskedTarget) -> Seen {
    match target {
        AskedTarget::Local(target) => ours(world, target),
        AskedTarget::Cluster(ClusterLightTarget::Lamp(lamp)) if world.own_node() == Some(lamp.node()) => {
            ours(world, &LightTarget::Lamp(lamp.lamp()))
        }
        AskedTarget::Cluster(ClusterLightTarget::Lamp(_)) => Seen::Nobody,
        AskedTarget::Cluster(channel) => target_is_lit(world, channel).or_else(|| part_is_lit(world, channel)).into(),
    }
}

fn ours(world: &WorldSnapshot, target: &LightTarget) -> Seen {
    let is_there = match target {
        LightTarget::Lamp(lamp) => world.lamp_at(*lamp).is_some_and(|lamp| lamp.bound),
        LightTarget::Group(group) => world.group(group.adapter_id, group.id).is_some_and(|group| group.members != 0),
        LightTarget::Broadcast { .. } => true,
    };
    if is_there { world.own_lamps_lit(target).into() } else { Seen::Nobody }
}
