use std::sync::Arc;

use dali2rust_views::http::cluster_info_state::{ClusterInfoHttpState, ClusterInfoNodeDto};
use dali2rust_views::http::cluster_parts_state::ClusterPartDto;
use dali2rust_views::http::cluster_records_state::ClusterRecordDto;
use dali2rust_contracts::msg::{ClusterChannelKind, ClusterRecordKind};
use dali2rust_domain::registry::{ClusterPartKeys, ClusterRecordNumbers, NoClusterFace};

use super::{ClusterCommandGate, ClusterHaPorts};

const DETACHED: &str = "cluster_not_running";

struct Detached;

impl ClusterCommandGate for Detached {
    fn command_refusal(&self, _channel: ClusterChannelKind) -> Option<&'static str> {
        Some(DETACHED)
    }
}

impl ClusterInfoHttpState for Detached {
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
        commands: Arc::clone(&detached) as _,
        info: detached,
    }
}
