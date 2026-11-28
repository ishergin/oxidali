use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef, FixedText64};
use dali2rust_domain::registry::{
    ClusterGroupMapReadPort, ClusterPartKeys, ClusterPartReadPort, ClusterPartView, ClusterWireGroupsReadPort,
    GroupOccupancy,
};

pub struct NoChannelParts;

impl ClusterGroupMapReadPort for NoChannelParts {
    fn group_occupancy(&self, _adapter: u8) -> Option<GroupOccupancy> {
        None
    }

    fn group_name(&self, _adapter: u8, _group: u8) -> Option<FixedText64> {
        None
    }

    fn unapplied_groups(&self, _adapter: u8) -> u16 {
        0
    }

    fn bound_lamps(&self, _adapter: u8) -> u64 {
        0
    }
}

impl ClusterPartReadPort for NoChannelParts {
    fn cluster_part(&self, _kind: ClusterRecordKind, _adapter: u8, _local: u8) -> Option<ClusterPartView> {
        None
    }

    fn cluster_part_keys(&self, _kind: ClusterRecordKind) -> ClusterPartKeys {
        ClusterPartKeys::default()
    }
}

pub struct NoWireNeighbours;

impl ClusterWireGroupsReadPort for NoWireNeighbours {
    fn neighbours_occupied(&self, _adapter: u8) -> u16 {
        0
    }

    fn neighbour_taken_group(&self, _adapter: u8, _record: ClusterRecordRef) -> Option<u8> {
        None
    }
}
