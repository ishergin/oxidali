use std::io::{self, Write};

use dali2rust_contracts::msg::{ClusterBirthMark, ClusterChannelKind, ClusterRecordKind, ClusterRecordRef, FixedText64};
use dali2rust_domain::registry::{
    channel_state, ChannelPartLit, ChannelStateView, ClusterPartKeys, ClusterSwitchView, GroupOccupancy, ClusterRecordConflict, ClusterRecordNumbers,
    CLUSTER_NODE_COUNT, CLUSTER_NUMBERS_PER_NODE, MAX_CLUSTER_COPIES_PER_KIND,
};
use serde::Serialize;

use crate::http::cluster_lamps_state::{channel_state_dto, part_state_dto, ClusterChannelStateDto, ClusterPartStateDto};
use crate::http::cluster_parts_state::{ClusterPartDto, ClusterPartRecordDto};
use crate::http::json_util::write_json_array_items;
use crate::http::cluster_records_state::ClusterRecordDto;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod channel_state_tests;

#[cfg(test)]
mod channel_reach_tests;

const NODES: usize = CLUSTER_NODE_COUNT as usize;

pub const CLUSTER_BLOCK_UNSETTLED: &str = ClusterRecordConflict::BlockUnsettled.message();

pub const CLUSTER_NODE_CONTESTED: &str = "cluster_node_contested";

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClusterInfoSource {
    Own,
    Cached,
    Stale,
    Copy,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClusterPartLink {
    Live,
    Orphan,
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct ClusterInfoNodeDto {
    pub node: u8,
    pub source: ClusterInfoSource,
    pub set: Option<u32>,
    pub age_ms: Option<u32>,
    pub channels: u8,
    pub scenes: u8,
    pub channel_parts: u8,
    pub scene_parts: u8,
    pub skipped: u16,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClusterWireHolding {
    OtherRecord,
    Nothing,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct ClusterWireFaultDto {
    pub node: u8,
    pub holds: ClusterWireHolding,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ClusterNodePartDto {
    pub node: u8,
    pub source: ClusterInfoSource,
    #[serde(flatten)]
    pub part: ClusterPartDto,
    pub link: ClusterPartLink,
    pub wire_fault: Option<ClusterWireFaultDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<ClusterPartStateDto>,
    #[serde(skip)]
    pub lit: Option<ChannelPartLit>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClusterRecordItemDto {
    #[serde(flatten)]
    pub record: ClusterRecordDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<ClusterChannelStateDto>,
}

pub trait ClusterInfoHttpState: Send + Sync {
    fn node_info(&self, node: u8) -> Option<ClusterInfoNodeDto>;

    fn record(&self, node: u8, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordDto>;

    fn record_numbers(&self, node: u8, kind: ClusterRecordKind) -> ClusterRecordNumbers;

    fn part(&self, node: u8, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartDto>;

    fn part_keys(&self, node: u8, kind: ClusterRecordKind) -> ClusterPartKeys;

    fn copy_at(&self, _kind: ClusterRecordKind, _index: usize) -> Option<ClusterRecordDto> {
        None
    }

    fn link(&self, _kind: ClusterRecordKind, _record: ClusterRecordRef, _held_here: bool) -> ClusterPartLink {
        ClusterPartLink::Unknown
    }

    fn wire(&self, _node: u8) -> Option<u8> {
        None
    }

    fn record_write_block(&self) -> Result<u8, &'static str>;

    fn own_number(&self) -> u8;

    fn relay_home(&self) -> Option<u8>;

    fn part_lit(&self, _node: u8, _adapter: u8, _group: u8, _channel: ClusterRecordRef) -> ChannelPartLit {
        ChannelPartLit::UNHEARD
    }

    fn group_map(&self, _node: u8, _adapter: u8) -> Option<ClusterGroupMap> {
        None
    }

    fn group_name(&self, _node: u8, _adapter: u8, _group: u8) -> Option<FixedText64> {
        None
    }

    fn channel_tombstone(&self, _node: u8, _number: u8) -> Option<ClusterBirthMark> {
        None
    }

    fn scene_select_homes(&self, _node: u8) -> u8 {
        0
    }

    fn held_scene_select_homes(&self) -> u8 {
        0
    }

    fn info_behind(&self, _node: u8) -> bool {
        true
    }

    fn switch(&self, _number: u8) -> Option<ClusterSwitchView> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterGroupMap {
    pub occupied: u16,
    pub held: Option<GroupOccupancy>,
}

#[derive(Clone, Copy)]
pub struct ClusterView<'a> {
    state: &'a dyn ClusterInfoHttpState,
    sources: [Option<ClusterInfoSource>; NODES],
    wires: [Option<u8>; NODES],
}

impl<'a> ClusterView<'a> {
    pub fn read(state: &'a dyn ClusterInfoHttpState) -> Self {
        let mut sources = [None; NODES];
        let mut wires = [None; NODES];
        for ((node, source), wire) in (0..CLUSTER_NODE_COUNT).zip(sources.iter_mut()).zip(wires.iter_mut()) {
            *source = state.node_info(node).map(|info| info.source);
            *wire = state.wire(node);
        }
        Self { state, sources, wires }
    }

    fn wire(&self, node: u8) -> Option<u8> {
        self.wires.get(usize::from(node)).copied().flatten()
    }

    pub fn source(&self, node: u8) -> Option<ClusterInfoSource> {
        self.sources.get(usize::from(node)).copied().flatten()
    }

    fn known_nodes(&self) -> impl Iterator<Item = (u8, ClusterInfoSource)> + '_ {
        (0..CLUSTER_NODE_COUNT).filter_map(|node| self.source(node).map(|source| (node, source)))
    }

    pub fn records(&self, kind: ClusterRecordKind) -> impl Iterator<Item = ClusterRecordDto> + '_ {
        let held = self.known_nodes().flat_map(move |(node, _)| {
            let numbers = self.state.record_numbers(node, kind).iter();
            numbers.filter_map(move |number| self.state.record(node, kind, number))
        });
        held.chain(self.copies(kind))
    }

    fn copies(&self, kind: ClusterRecordKind) -> impl Iterator<Item = ClusterRecordDto> + '_ {
        let mut copies = (0..MAX_CLUSTER_COPIES_PER_KIND).map_while(move |index| self.state.copy_at(kind, index)).peekable();
        core::iter::from_fn(move || {
            let copy = copies.next()?;
            let newest = copies.peek().is_none_or(|next| next.number != copy.number);
            Some(newest.then_some(copy))
        })
        .flatten()
        .filter(|copy| self.source(copy.home_node).is_none())
    }

    pub fn channel_tombstone(&self, number: u8) -> Option<ClusterBirthMark> {
        let home = home_node(number);
        self.source(home).and_then(|_| self.state.channel_tombstone(home, number))
    }

    pub fn record(&self, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordDto> {
        let home = home_node(number);
        if self.source(home).is_some() {
            return self.state.record(home, kind, number);
        }
        self.copies(kind).find(|copy| copy.number == number)
    }

    pub fn parts_of(&self, kind: ClusterRecordKind, record: &ClusterRecordDto) -> impl Iterator<Item = ClusterNodePartDto> + '_ {
        self.record_parts(kind, record).map(move |held| self.lit(kind, self.with_wire_fault(kind, held)))
    }

    fn record_parts(&self, kind: ClusterRecordKind, record: &ClusterRecordDto) -> impl Iterator<Item = ClusterNodePartDto> + '_ {
        let number = record.number;
        let all = self.known_nodes().flat_map(move |(node, _)| self.held_parts(node, kind));
        all.filter(move |held| held.part.record.number == number).map(move |held| self.linked(kind, held))
    }

    pub fn part_nodes(&self, kind: ClusterRecordKind, number: u8) -> u8 {
        let all = self.known_nodes().flat_map(move |(node, _)| self.held_parts(node, kind));
        let holders = all.filter(|held| held.part.record.number == number);
        holders.fold(0, |nodes, held| nodes | 1u8.checked_shl(u32::from(held.node)).unwrap_or(0))
    }

    pub fn node_parts(&self, node: u8, kind: ClusterRecordKind) -> impl Iterator<Item = ClusterNodePartDto> + '_ {
        let linked = self.held_parts(node, kind).map(move |held| self.linked(kind, held));
        linked.map(move |held| self.lit(kind, self.with_wire_fault(kind, held)))
    }

    fn linked(&self, kind: ClusterRecordKind, held: ClusterNodePartDto) -> ClusterNodePartDto {
        let held_here = held.source == ClusterInfoSource::Own;
        ClusterNodePartDto { link: self.state.link(kind, record_ref(held.part.record), held_here), ..held }
    }

    fn with_wire_fault(&self, kind: ClusterRecordKind, held: ClusterNodePartDto) -> ClusterNodePartDto {
        ClusterNodePartDto { wire_fault: self.wire_fault(kind, &held), ..held }
    }

    fn held_parts(&self, node: u8, kind: ClusterRecordKind) -> impl Iterator<Item = ClusterNodePartDto> + '_ {
        let source = self.source(node);
        let keys = source.map(|_| self.state.part_keys(node, kind)).unwrap_or_default();
        keys.iter().filter_map(move |(adapter, local)| {
            let part = self.state.part(node, kind, adapter, local)?;
            let link = ClusterPartLink::Unknown;
            Some(ClusterNodePartDto { node, source: source?, part, link, wire_fault: None, state: None, lit: None })
        })
    }

    fn wire_fault(&self, kind: ClusterRecordKind, held: &ClusterNodePartDto) -> Option<ClusterWireFaultDto> {
        let wire = self.wire(held.node)?;
        let (adapter, local) = (held.part.adapter, held.part.group.or(held.part.scene)?);
        let neighbours = self.known_nodes().filter(|(node, source)| {
            *node != held.node && matches!(source, ClusterInfoSource::Own | ClusterInfoSource::Cached)
        });
        neighbours.filter(|(node, _)| self.wire(*node) == Some(wire)).find_map(|(node, _)| {
            let holds = match self.state.part(node, kind, adapter, local) {
                None => ClusterWireHolding::Nothing,
                Some(other) if other.record.number != held.part.record.number => ClusterWireHolding::OtherRecord,
                Some(other) if other.record.birth_mark != held.part.record.birth_mark => ClusterWireHolding::OtherRecord,
                Some(_) => return None,
            };
            Some(ClusterWireFaultDto { node, holds })
        })
    }

    fn lit(&self, kind: ClusterRecordKind, held: ClusterNodePartDto) -> ClusterNodePartDto {
        let lit = self.part_lit(held.node, kind, &held.part);
        ClusterNodePartDto { state: lit.map(part_state_dto), lit, ..held }
    }

    fn part_lit(&self, node: u8, kind: ClusterRecordKind, part: &ClusterPartDto) -> Option<ChannelPartLit> {
        let group = part.group.filter(|_| kind == ClusterRecordKind::Channel)?;
        Some(self.state.part_lit(node, part.adapter, group, record_ref(part.record)))
    }

    pub fn with_state(&self, kind: ClusterRecordKind, record: ClusterRecordDto) -> ClusterRecordItemDto {
        let state = (kind == ClusterRecordKind::Channel).then(|| self.channel_state(&record));
        ClusterRecordItemDto { record, state }
    }

    pub fn channel_state(&self, record: &ClusterRecordDto) -> ClusterChannelStateDto {
        channel_state_dto(self.channel_view(record, false))
    }

    #[must_use]
    pub fn lamps_on(&self, record: &ClusterRecordDto, reachable_only: bool) -> Option<bool> {
        self.channel_view(record, reachable_only).lamps_on
    }

    #[must_use]
    pub fn switch(&self, number: u8) -> Option<ClusterSwitchView> {
        self.state.switch(number)
    }

    #[must_use]
    pub fn channel_kind(&self, number: u8) -> ClusterChannelKind {
        let record = self.record(ClusterRecordKind::Channel, number);
        let is_switch = record.map_or_else(|| self.switch(number).is_some(), |record| record.is_switch());
        if is_switch { ClusterChannelKind::Switch } else { ClusterChannelKind::Lamps }
    }

    fn switch_view(&self, record: &ClusterRecordDto) -> ChannelStateView {
        let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
        let on = self.switch(record.number).filter(|held| held.record.mark == mark).and_then(|held| held.on);
        ChannelStateView { on, lamps_on: on, ..ChannelStateView::default() }
    }

    fn channel_view(&self, record: &ClusterRecordDto, reachable_only: bool) -> ChannelStateView {
        if record.is_switch() {
            return self.switch_view(record);
        }
        let kind = ClusterRecordKind::Channel;
        let held = || self.record_parts(kind, record).filter(|held| held.link != ClusterPartLink::Orphan);
        let reached = move |node: u8| !reachable_only || self.heard_now(node);
        let live = held().filter(move |held| held.link == ClusterPartLink::Live && reached(held.node));
        let nodes = live.fold(0_u32, |mask, held| mask | 1_u32.checked_shl(u32::from(held.node)).unwrap_or(0));
        let counted = held().filter(move |held| !self.behind_wire_owner(held.node, nodes));
        channel_state(counted.filter(move |held| reached(held.node)).map(|held| self.counted_lit(kind, held)))
    }

    fn heard_now(&self, node: u8) -> bool {
        matches!(self.source(node), Some(ClusterInfoSource::Own | ClusterInfoSource::Cached))
    }

    #[must_use]
    pub fn own_group_channel(&self, adapter: u8, group: u8) -> Option<u8> {
        let (own, kind) = (self.state.own_number(), ClusterRecordKind::Channel);
        let part = self.state.part(own, kind, adapter, group)?;
        let link = self.state.link(kind, record_ref(part.record), true);
        (link != ClusterPartLink::Orphan).then_some(part.record.number)
    }

    pub fn own_group_channels(&self) -> impl Iterator<Item = (u8, u8, u8)> + '_ {
        let keys = self.state.part_keys(self.state.own_number(), ClusterRecordKind::Channel);
        keys.iter().filter_map(|(adapter, group)| Some((adapter, group, self.own_group_channel(adapter, group)?)))
    }

    fn counted_lit(&self, kind: ClusterRecordKind, held: ClusterNodePartDto) -> ChannelPartLit {
        let live = held.link == ClusterPartLink::Live;
        live.then(|| self.lit(kind, held).lit).flatten().unwrap_or(ChannelPartLit::UNHEARD)
    }

    fn behind_wire_owner(&self, node: u8, nodes: u32) -> bool {
        let owner_has_part = |wire: u8| nodes & 1_u32.checked_shl(u32::from(wire)).unwrap_or(0) != 0;
        self.wire(node).is_some_and(|wire| wire != node && owner_has_part(wire))
    }
}

pub const fn record_ref(record: ClusterPartRecordDto) -> ClusterRecordRef {
    let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
    ClusterRecordRef { number: record.number, mark }
}

#[must_use]
pub const fn home_node(number: u8) -> u8 {
    number / CLUSTER_NUMBERS_PER_NODE
}

pub fn write_cluster_info(state: &dyn ClusterInfoHttpState, out: &mut dyn Write) -> io::Result<()> {
    out.write_all(br#"{"nodes":["#)?;
    let nodes = (0..CLUSTER_NODE_COUNT).filter_map(|node| state.node_info(node));
    write_json_array_items(out, nodes)?;
    out.write_all(b"]}")
}

pub fn write_object_then<T: Serialize>(out: &mut dyn Write, object: &T, key: &str) -> io::Result<()> {
    let bytes = serde_json::to_vec(object)?;
    let open = bytes.strip_suffix(b"}").ok_or_else(|| io::Error::other("not a JSON object"))?;
    out.write_all(open)?;
    let separator: &[u8] = if open.len() > 1 { b"," } else { b"" };
    out.write_all(separator)?;
    serde_json::to_writer(&mut *out, key)?;
    out.write_all(b":")
}
