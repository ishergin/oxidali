use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::ClusterWireGroupsReadPort;

use crate::frame::NODE_COUNT;
use crate::info::ClusterInfoReadPort;

use super::lamp_announce::ANNOUNCED_ADAPTER;
use super::shared::ClusterPresenceReadPort;
use crate::presence::OwnMode;

pub struct ClusterWireGroups {
    presence: Arc<dyn ClusterPresenceReadPort>,
    info: Arc<dyn ClusterInfoReadPort>,
}

impl ClusterWireGroups {
    pub fn new(presence: Arc<dyn ClusterPresenceReadPort>, info: Arc<dyn ClusterInfoReadPort>) -> Self {
        Self { presence, info }
    }

    fn neighbours(&self, adapter: u8) -> impl Iterator<Item = u8> + '_ {
        let own = self.presence.own_status();
        let shared = adapter == ANNOUNCED_ADAPTER && own.mode != OwnMode::Off;
        let on_wire = move |node: &u8| {
            *node != own.node && self.presence.heard_node(*node).is_some_and(|view| view.live && view.wire == own.wire)
        };
        (0..NODE_COUNT).filter(move |_| shared).filter(on_wire)
    }

    fn taken_parts(&self, node: u8, adapter: u8) -> impl Iterator<Item = (u8, ClusterRecordRef)> + '_ {
        let keys = self.info.info_part_keys(node, ClusterRecordKind::Channel);
        let parts = keys.iter().filter(move |(held, _)| *held == adapter);
        let part = move |(_, group): (u8, u8)| self.info.info_part(node, ClusterRecordKind::Channel, adapter, group);
        parts.filter_map(part).filter(|view| view.lamps.taken).map(|view| (view.local, view.record))
    }
}

impl ClusterWireGroupsReadPort for ClusterWireGroups {
    fn neighbours_occupied(&self, adapter: u8) -> u16 {
        let of_node = |node: u8| {
            let parts = self.taken_parts(node, adapter).fold(0_u16, |mask, (group, _)| mask | 1 << group);
            self.info.info_group_map(node, adapter).unwrap_or(0) | parts
        };
        self.neighbours(adapter).fold(0, |mask, node| mask | of_node(node))
    }

    fn neighbour_taken_group(&self, adapter: u8, record: ClusterRecordRef) -> Option<u8> {
        let mut held = self.neighbours(adapter).flat_map(|node| self.taken_parts(node, adapter));
        held.find(|(_, taken)| *taken == record).map(|(group, _)| group)
    }
}
