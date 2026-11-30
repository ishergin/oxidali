use dali2rust_rules_model::{GroupAggregate, GroupRef, ReadScope};

use super::outcome::PartialReason;
use super::world::WorldSnapshot;
use crate::runtime::cluster_port::{ClusterChannelReading, RulesClusterPort};

pub(crate) type Lit = Result<bool, PartialReason>;

#[must_use]
pub(crate) fn scoped_on(reading: ClusterChannelReading, reads: ReadScope) -> Option<bool> {
    match reads {
        ReadScope::Reachable => reading.reachable,
        ReadScope::Cluster | ReadScope::Local => reading.any_on,
    }
}

pub(crate) fn channel_on(port: &dyn RulesClusterPort, number: u8, reads: ReadScope) -> Lit {
    scoped_on(port.channel(number)?, reads).ok_or(PartialReason::ClusterStateUnknown)
}

#[must_use]
pub(crate) fn linked_channel(port: Option<&dyn RulesClusterPort>, adapter: u8, group: u16) -> Option<u8> {
    port?.group_channel(adapter, u8::try_from(group).ok()?)
}

#[must_use]
pub(crate) fn channel_read(world: &WorldSnapshot, group: &GroupRef, reads: ReadScope) -> Option<Lit> {
    if reads == ReadScope::Local {
        return None;
    }
    let port = world.cluster();
    let number = linked_channel(port, group.adapter_id, group.id)?;
    Some(port.map_or(Err(PartialReason::ClusterOff), |port| channel_on(port, number, reads)))
}

#[must_use]
pub(crate) const fn holds(state: GroupAggregate, lit: bool) -> bool {
    match state {
        GroupAggregate::AnyOn => lit,
        GroupAggregate::AllOff => !lit,
    }
}
