use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef, RulesPartialCause};
use dali2rust_rules_model::InputRef;

pub const MAX_OWN_PARTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClusterLampReading {
    pub is_on: bool,
    pub level: Option<u8>,
    pub kelvin: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClusterChannelReading {
    pub record: ClusterRecordRef,
    pub any_on: Option<bool>,
    pub reachable: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClusterInputReading {
    pub occupied: Option<bool>,
    pub light: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnPart {
    pub adapter: u8,
    pub local: u8,
}

pub type OwnParts = [Option<OwnPart>; MAX_OWN_PARTS];

pub type ClusterRead<T> = Result<T, RulesPartialCause>;

pub trait RulesClusterPort: Send + Sync {
    fn own_node(&self) -> u8;
    fn refusal(&self) -> Option<RulesPartialCause>;
    fn lamp(&self, node: u8, adapter: u8, lamp: u8) -> ClusterRead<Option<ClusterLampReading>>;
    fn channel(&self, number: u8) -> ClusterRead<ClusterChannelReading>;
    fn scene(&self, number: u8) -> ClusterRead<ClusterRecordRef>;
    fn input(&self, node: u8, input: InputRef) -> ClusterRead<ClusterInputReading>;
    fn own_parts(&self, kind: ClusterRecordKind, number: u8) -> OwnParts;
    fn part_nodes(&self, kind: ClusterRecordKind, number: u8) -> u8;
    fn group_channel(&self, adapter: u8, group: u8) -> Option<u8>;
}

#[derive(Clone)]
pub struct ClusterReader(pub Arc<dyn RulesClusterPort>);

impl core::fmt::Debug for ClusterReader {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ClusterReader")
    }
}
