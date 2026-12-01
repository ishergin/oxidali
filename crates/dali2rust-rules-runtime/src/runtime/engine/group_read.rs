use dali2rust_rules_model::{GroupAggregate, GroupRef, ReadScope};

use super::outcome::PartialReason;
use super::world::WorldSnapshot;
use crate::runtime::cluster_port::{ClusterChannelReading, ClusterRead, RulesClusterPort};

pub(crate) type Lit = Result<bool, PartialReason>;

pub(crate) fn read_channel(port: &dyn RulesClusterPort, number: u8, reads: ReadScope) -> ClusterRead<ClusterChannelReading> {
    let mut out = [Err(PartialReason::ClusterTargetUnknown)];
    port.channels(&[(number, reads)], &mut out);
    let [reading] = out;
    reading
}

pub(crate) fn channel_on(port: &dyn RulesClusterPort, number: u8, reads: ReadScope) -> Lit {
    read_channel(port, number, reads)?.on.ok_or(PartialReason::ClusterStateUnknown)
}

#[must_use]
pub(crate) fn channel_read(world: &WorldSnapshot, group: &GroupRef, reads: ReadScope) -> Option<Lit> {
    if reads == ReadScope::Local {
        return None;
    }
    let number = world.linked_channel(group.adapter_id, group.id)?;
    Some(channel_on(world.cluster()?, number, reads))
}

#[must_use]
pub(crate) const fn holds(state: GroupAggregate, lit: bool) -> bool {
    match state {
        GroupAggregate::AnyOn => lit,
        GroupAggregate::AllOff => !lit,
    }
}
