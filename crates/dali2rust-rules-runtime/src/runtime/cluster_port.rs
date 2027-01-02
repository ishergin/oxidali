use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef, RulesPartialCause};
use dali2rust_domain::registry::{GROUP_COUNT, MAX_ADAPTERS};
use dali2rust_rules_model::{InputRef, ReadScope};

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
    pub on: Option<bool>,
}

const LINKED_SLOTS: usize = MAX_ADAPTERS as usize * GROUP_COUNT as usize;
const UNLINKED: u8 = u8::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkedGroups([u8; LINKED_SLOTS]);

impl Default for LinkedGroups {
    fn default() -> Self {
        Self([UNLINKED; LINKED_SLOTS])
    }
}

impl LinkedGroups {
    pub fn link(&mut self, adapter: u8, group: u8, channel: u8) {
        if let Some(slot) = linked_slot(adapter, u16::from(group)).and_then(|index| self.0.get_mut(index)) {
            *slot = channel;
        }
    }

    #[must_use]
    pub fn channel(&self, adapter: u8, group: u16) -> Option<u8> {
        let held = *self.0.get(linked_slot(adapter, group)?)?;
        (held != UNLINKED).then_some(held)
    }
}

fn linked_slot(adapter: u8, group: u16) -> Option<usize> {
    let group = u8::try_from(group).ok().filter(|group| *group < GROUP_COUNT)?;
    (adapter < MAX_ADAPTERS).then(|| usize::from(adapter) * usize::from(GROUP_COUNT) + usize::from(group))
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
    fn channel_refusal(&self, _number: u8) -> Option<RulesPartialCause> {
        self.refusal()
    }
    fn lamp(&self, node: u8, adapter: u8, lamp: u8) -> ClusterRead<Option<ClusterLampReading>>;
    fn lamp_shared(&self, node: u8, adapter: u8, lamp: u8) -> Option<bool>;
    fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]);
    fn scene(&self, number: u8) -> ClusterRead<ClusterRecordRef>;
    fn input(&self, node: u8, input: InputRef) -> ClusterRead<ClusterInputReading>;
    fn own_parts(&self, kind: ClusterRecordKind, number: u8) -> OwnParts;
    fn part_nodes(&self, kind: ClusterRecordKind, number: u8) -> u8;
    fn linked_groups(&self) -> LinkedGroups;
}

#[derive(Clone)]
pub struct ClusterReader(pub Arc<dyn RulesClusterPort>);

impl core::fmt::Debug for ClusterReader {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ClusterReader")
    }
}
