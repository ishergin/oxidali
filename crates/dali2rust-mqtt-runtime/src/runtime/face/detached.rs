use std::sync::Arc;

use dali2rust_api::http::cluster_info_state::{ClusterInfoHttpState, ClusterInfoNodeDto};
use dali2rust_api::http::cluster_parts_state::ClusterPartDto;
use dali2rust_api::http::cluster_lamps_state::{ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto};
use dali2rust_api::http::cluster_records_state::ClusterRecordDto;
use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::{ChannelPartLit, ClusterPartKeys, ClusterRecordNumbers, NoClusterFace};

use super::ClusterHaPorts;

const DETACHED: &str = "cluster_not_running";

struct Detached;

impl ClusterLampsHttpState for Detached {
    fn lamps_node(&self, _node: u8) -> Option<ClusterLampsNodeDto> {
        None
    }

    fn lamp_ids(&self, _node: u8) -> u64 {
        0
    }

    fn lamp(&self, _node: u8, _lamp: u8) -> Option<ClusterLampDto> {
        None
    }

    fn part_lit(&self, _node: u8, _adapter: u8, _group: u8, _channel: ClusterRecordRef) -> ChannelPartLit {
        ChannelPartLit::UNHEARD
    }

    fn own_node(&self) -> u8 {
        0
    }

    fn command_refusal(&self) -> Option<&'static str> {
        Some(DETACHED)
    }
}

impl ClusterInfoHttpState for Detached {
    fn info_behind(&self, _node: u8) -> bool {
        false
    }

    fn node_info(&self, _node: u8) -> Option<ClusterInfoNodeDto> {
        None
    }

    fn record(&self, _node: u8, _kind: ClusterRecordKind, _number: u8) -> Option<ClusterRecordDto> {
        None
    }

    fn record_numbers(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterRecordNumbers {
        ClusterRecordNumbers::default()
    }

    fn part(&self, _node: u8, _kind: ClusterRecordKind, _adapter: u8, _local: u8) -> Option<ClusterPartDto> {
        None
    }

    fn part_keys(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterPartKeys {
        ClusterPartKeys::default()
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        Err(DETACHED)
    }

    fn own_number(&self) -> u8 {
        0
    }

    fn relay_home(&self) -> Option<u8> {
        None
    }
}

pub(super) fn ports() -> ClusterHaPorts {
    let detached = Arc::new(Detached);
    ClusterHaPorts {
        face: Arc::new(NoClusterFace),
        lamps: Arc::clone(&detached) as _,
        info: detached,
    }
}
