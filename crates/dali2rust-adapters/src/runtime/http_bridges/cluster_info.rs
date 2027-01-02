use std::sync::Arc;

use dali2rust_cluster_runtime::{BlockState, ClusterPresenceReadPort, HomeReads, RecordStanding, own_standing};
use dali2rust_cluster_runtime::info::{ClusterInfoReadPort, InfoHeldView, Naming};
use dali2rust_contracts::msg::{ClusterChannelKind, ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::{
    ChannelPartLit, ClusterCopyReadPort, ClusterPartKeys, ClusterPartReadPort, ClusterRecordNumbers,
    ClusterRecordReadPort, ClusterRecordView, ClusterSettingsReadPort, ClusterSwitchReadPort, ClusterSwitchView,
    ClusterWire, cluster_node_of,
};
use dali2rust_views::http::cluster_info_state::{
    CLUSTER_BLOCK_UNSETTLED, CLUSTER_NODE_CONTESTED, ClusterGroupMap, ClusterInfoHttpState, ClusterInfoNodeDto,
    ClusterInfoSource, ClusterPartLink,
};
use dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState;
use dali2rust_views::http::cluster_parts_state::{ClusterPartDto, cluster_part_view_to_dto};
use dali2rust_views::http::cluster_records_state::{ClusterRecordDto, cluster_record_view_to_dto};

pub(crate) struct ClusterRegistryPorts {
    pub settings: Arc<dyn ClusterSettingsReadPort>,
    pub records: Arc<dyn ClusterRecordReadPort>,
    pub parts: Arc<dyn ClusterPartReadPort>,
    pub copies: Arc<dyn ClusterCopyReadPort>,
    pub groups: Arc<dyn dali2rust_domain::registry::ClusterGroupMapReadPort>,
}

pub(crate) struct ClusterInfoBridge {
    registry: ClusterRegistryPorts,
    info: Arc<dyn ClusterInfoReadPort>,
    lamps: Arc<dyn ClusterLampsHttpState>,
    presence: Arc<dyn ClusterPresenceReadPort>,
    switches: Arc<dyn ClusterSwitchReadPort>,
}

enum Home {
    Own,
    Other(ClusterInfoSource),
}

impl ClusterInfoBridge {
    pub(crate) fn new(
        registry: ClusterRegistryPorts,
        (info, lamps): (Arc<dyn ClusterInfoReadPort>, Arc<dyn ClusterLampsHttpState>),
        (presence, switches): (Arc<dyn ClusterPresenceReadPort>, Arc<dyn ClusterSwitchReadPort>),
    ) -> Self {
        Self { registry, info, lamps, presence, switches }
    }

    fn known_by_its_switch(&self, view: ClusterRecordView) -> ClusterRecordView {
        let held = self.switches.cluster_switch(view.number);
        let is_switch = view.kind == ClusterRecordKind::Channel && held.is_some_and(|held| held.record.mark == view.mark);
        ClusterRecordView { holds: if is_switch { ClusterChannelKind::Switch } else { view.holds }, ..view }
    }

    fn own_node(&self) -> u8 {
        self.registry.settings.cluster_settings_view().node_number
    }

    fn home(&self, node: u8) -> Home {
        if node == self.own_node() {
            return Home::Own;
        }
        let heard = self.presence.heard_node(node).filter(|view| view.live).map(|view| view.mac);
        Home::Other(neighbour_source(heard, self.info.info_held(node).map(|held| held.mac)))
    }

    fn own_info(&self, node: u8) -> ClusterInfoNodeDto {
        let (channels, channel_parts) = self.own_counts(ClusterRecordKind::Channel);
        let (scenes, scene_parts) = self.own_counts(ClusterRecordKind::Scene);
        let source = ClusterInfoSource::Own;
        ClusterInfoNodeDto { node, source, set: None, age_ms: None, channels, scenes, channel_parts, scene_parts, skipped: 0 }
    }

    fn own_counts(&self, kind: ClusterRecordKind) -> (u8, u8) {
        let records = self.registry.records.cluster_record_numbers(kind).iter().count();
        let parts = self.registry.parts.cluster_part_keys(kind).iter().count();
        (saturating_u8(records), saturating_u8(parts))
    }
}

fn neighbour_source(heard: Option<[u8; 6]>, held: Option<[u8; 6]>) -> ClusterInfoSource {
    match (heard, held) {
        (Some(board), Some(sender)) if board != sender => ClusterInfoSource::Stale,
        (Some(_), _) => ClusterInfoSource::Cached,
        (None, _) => ClusterInfoSource::Stale,
    }
}

const fn part_link(standing: RecordStanding) -> ClusterPartLink {
    match standing {
        RecordStanding::Live => ClusterPartLink::Live,
        RecordStanding::Orphan => ClusterPartLink::Orphan,
        RecordStanding::Unknown => ClusterPartLink::Unknown,
    }
}

fn saturating_u8(count: usize) -> u8 {
    u8::try_from(count).unwrap_or(u8::MAX)
}

fn cached_info(held: InfoHeldView, source: ClusterInfoSource) -> ClusterInfoNodeDto {
    ClusterInfoNodeDto {
        node: held.node,
        source,
        set: Some(held.set),
        age_ms: Some(held.age_ms),
        channels: held.channels,
        scenes: held.scenes,
        channel_parts: held.channel_parts,
        scene_parts: held.scene_parts,
        skipped: held.skipped,
    }
}

impl ClusterInfoHttpState for ClusterInfoBridge {
    fn node_info(&self, node: u8) -> Option<ClusterInfoNodeDto> {
        match self.home(node) {
            Home::Own => Some(self.own_info(node)),
            Home::Other(source) => self.info.info_held(node).map(|held| cached_info(held, source)),
        }
    }

    fn record(&self, node: u8, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordDto> {
        match self.home(node) {
            Home::Own => self.registry.records.cluster_record(kind, number).map(cluster_record_view_to_dto),
            Home::Other(source) => {
                let view = self.known_by_its_switch(self.info.info_record(node, kind, number)?);
                Some(ClusterRecordDto { source, ..cluster_record_view_to_dto(view) })
            }
        }
    }

    fn record_numbers(&self, node: u8, kind: ClusterRecordKind) -> ClusterRecordNumbers {
        match self.home(node) {
            Home::Own => self.registry.records.cluster_record_numbers(kind),
            Home::Other(_) => self.info.info_record_numbers(node, kind),
        }
    }

    fn part(&self, node: u8, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartDto> {
        let view = match self.home(node) {
            Home::Own => self.registry.parts.cluster_part(kind, adapter, local),
            Home::Other(_) => self.info.info_part(node, kind, adapter, local),
        };
        view.map(cluster_part_view_to_dto)
    }

    fn part_keys(&self, node: u8, kind: ClusterRecordKind) -> ClusterPartKeys {
        match self.home(node) {
            Home::Own => self.registry.parts.cluster_part_keys(kind),
            Home::Other(_) => self.info.info_part_keys(node, kind),
        }
    }

    fn copy_at(&self, kind: ClusterRecordKind, index: usize) -> Option<ClusterRecordDto> {
        let view = self.registry.copies.cluster_copy_at(kind, index)?;
        Some(ClusterRecordDto { source: ClusterInfoSource::Copy, ..cluster_record_view_to_dto(view) })
    }

    fn link(&self, kind: ClusterRecordKind, record: ClusterRecordRef, held_here: bool) -> ClusterPartLink {
        if cluster_node_of(record.number) == self.own_node() {
            let block = self.presence.own_status().block;
            return part_link(own_standing(&*self.registry.records, block, kind, record));
        }
        let naming = if held_here { Naming::Held } else { Naming::Seen };
        part_link(HomeReads { presence: &*self.presence, info: &*self.info }.standing(kind, record, naming))
    }

    fn wire(&self, node: u8) -> Option<u8> {
        if node == self.own_node() {
            let settings = self.registry.settings.cluster_settings_view();
            return Some(match settings.wire {
                ClusterWire::Own => settings.node_number,
                ClusterWire::SameAs(wire) => wire,
            });
        }
        self.presence.heard_node(node).map(|view| view.wire)
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        let status = self.presence.own_status();
        record_write_block(status.block, status.node, self.own_node())
    }

    fn own_number(&self) -> u8 {
        self.own_node()
    }

    fn relay_home(&self) -> Option<u8> {
        let status = self.presence.own_status();
        (status.block == BlockState::Settled && status.node == self.own_node()).then_some(status.node)
    }

    fn group_map(&self, node: u8, adapter: u8) -> Option<ClusterGroupMap> {
        match self.home(node) {
            Home::Own => {
                let held = self.registry.groups.group_occupancy(adapter)?;
                Some(ClusterGroupMap { occupied: held.occupied(), held: Some(held) })
            }
            Home::Other(_) => self.info.info_group_map(node, adapter).map(|occupied| ClusterGroupMap { occupied, held: None }),
        }
    }

    fn group_name(&self, node: u8, adapter: u8, group: u8) -> Option<dali2rust_contracts::msg::FixedText64> {
        match self.home(node) {
            Home::Own => self.registry.groups.group_name(adapter, group),
            Home::Other(_) => self.info.info_group_name(node, adapter, group),
        }
    }

    fn part_lit(&self, node: u8, adapter: u8, group: u8, channel: ClusterRecordRef) -> ChannelPartLit {
        self.lamps.part_lit(node, adapter, group, channel)
    }

    fn channel_tombstone(&self, node: u8, number: u8) -> Option<dali2rust_contracts::msg::ClusterBirthMark> {
        match self.home(node) {
            Home::Own => self.registry.records.cluster_tombstone(ClusterRecordKind::Channel, number),
            Home::Other(_) => self.info.info_tombstone(node, number),
        }
    }

    fn scene_select_homes(&self, node: u8) -> u8 {
        match self.home(node) {
            Home::Own => self.info.own_scene_select_homes(node),
            Home::Other(_) => self.info.info_scene_select_homes(node),
        }
    }

    fn held_scene_select_homes(&self) -> u8 {
        self.info.held_scene_select_homes()
    }

    fn info_behind(&self, node: u8) -> bool {
        node != self.own_node() && self.info.info_behind(node)
    }

    fn switch(&self, number: u8) -> Option<ClusterSwitchView> {
        self.switches.cluster_switch(number)
    }
}

const fn record_write_block(block: BlockState, block_node: u8, numbered: u8) -> Result<u8, &'static str> {
    match block {
        BlockState::Listening => Err(CLUSTER_BLOCK_UNSETTLED),
        BlockState::Contested => Err(CLUSTER_NODE_CONTESTED),
        BlockState::Settled if block_node != numbered => Err(CLUSTER_BLOCK_UNSETTLED),
        BlockState::Settled => Ok(block_node),
        BlockState::Off | BlockState::Passive => Ok(numbered),
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_cluster_runtime::BlockState;
    use dali2rust_views::http::cluster_info_state::{CLUSTER_BLOCK_UNSETTLED, CLUSTER_NODE_CONTESTED, ClusterInfoSource};

    use super::{neighbour_source, record_write_block};

    #[test]
    fn a_set_sent_by_another_board_than_the_one_heard_at_its_number_is_stale() {
        const KEEPER: [u8; 6] = [2, 0, 0, 0, 0, 1];
        const LEAVER: [u8; 6] = [2, 0, 0, 0, 0, 2];
        assert_eq!(neighbour_source(Some(KEEPER), Some(KEEPER)), ClusterInfoSource::Cached);
        assert_eq!(neighbour_source(Some(KEEPER), Some(LEAVER)), ClusterInfoSource::Stale, "the board that left for another number");
        assert_eq!(neighbour_source(Some(KEEPER), None), ClusterInfoSource::Cached);
        assert_eq!(neighbour_source(None, Some(KEEPER)), ClusterInfoSource::Stale);
    }

    #[test]
    fn a_block_settled_for_another_node_number_issues_no_number() {
        assert_eq!(record_write_block(BlockState::Settled, 2, 2), Ok(2));
        assert_eq!(record_write_block(BlockState::Settled, 2, 3), Err(CLUSTER_BLOCK_UNSETTLED));
        assert_eq!(record_write_block(BlockState::Listening, 3, 3), Err(CLUSTER_BLOCK_UNSETTLED));
        assert_eq!(record_write_block(BlockState::Contested, 3, 3), Err(CLUSTER_NODE_CONTESTED));
        assert_eq!(record_write_block(BlockState::Passive, 2, 3), Ok(3));
    }
}
