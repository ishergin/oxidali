use core::ptr;

use dali2rust_contracts::msg::{fixed_text_64, ClusterChannelKind, ClusterRecordKind, FixedText64};
use dali2rust_domain::registry::{
    block_index, cluster_block, ClusterGroupMapReadPort, ClusterPartKeys, ClusterPartLamps, ClusterPartReadPort,
    ClusterPartView, ClusterRecordNumbers, ClusterRecordReadPort, ClusterRecordView, CLUSTER_PART_LOCALS,
    CLUSTER_RECORD_KINDS,
};

use crate::frame::{
    BirthMark, ChannelPart, GroupMap, InfoElement, LocalName, PartFlags, Record, RecordRef, ScenePart, ADAPTER_COUNT,
    NUMBERS_PER_NODE,
};
use crate::pager::PagedSet;

pub const MAP_SLOTS: usize = ADAPTER_COUNT as usize;

pub const BLOCK_SLOTS: usize = NUMBERS_PER_NODE as usize;

pub const PART_SLOTS: usize = ADAPTER_COUNT as usize * CLUSTER_PART_LOCALS as usize;

const LOCALS: usize = CLUSTER_PART_LOCALS as usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRecord {
    pub mark: BirthMark,
    pub name: FixedText64,
    pub revision: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldPart {
    pub record: RecordRef,
    pub send: bool,
    pub accept: bool,
    pub revision: u32,
    pub lamps: ClusterPartLamps,
}

pub struct OwnPorts<'a> {
    pub records: &'a dyn ClusterRecordReadPort,
    pub parts: &'a dyn ClusterPartReadPort,
    pub groups: &'a dyn ClusterGroupMapReadPort,
    pub scene_select_homes: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    pub skipped: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InfoSet {
    pub(crate) node: u8,
    pub(crate) channels: [Option<HeldRecord>; BLOCK_SLOTS],
    pub(crate) scenes: [Option<HeldRecord>; BLOCK_SLOTS],
    pub(crate) channel_parts: [Option<HeldPart>; PART_SLOTS],
    pub(crate) scene_parts: [Option<HeldPart>; PART_SLOTS],
    pub(crate) own: u8,
    pub(crate) channel_takeback: [Option<HeldRecord>; BLOCK_SLOTS],
    pub(crate) scene_takeback: [Option<HeldRecord>; BLOCK_SLOTS],
    pub(crate) group_maps: [Option<u16>; MAP_SLOTS],
    pub(crate) group_names: [Option<FixedText64>; PART_SLOTS],
    pub(crate) skipped: u16,
    pub(crate) channel_tombstones: [Option<BirthMark>; BLOCK_SLOTS],
    pub(crate) scene_select_homes: u8,
}

impl PagedSet for InfoSet {
    unsafe fn init(set: *mut Self) {
        // SAFETY: the caller hands a place of `InfoSet`; every field is written once here and nothing is read.
        unsafe {
            ptr::addr_of_mut!((*set).node).write(0);
            write_empty(ptr::addr_of_mut!((*set).channels).cast::<Option<HeldRecord>>(), BLOCK_SLOTS);
            write_empty(ptr::addr_of_mut!((*set).scenes).cast::<Option<HeldRecord>>(), BLOCK_SLOTS);
            write_empty(ptr::addr_of_mut!((*set).channel_parts).cast::<Option<HeldPart>>(), PART_SLOTS);
            write_empty(ptr::addr_of_mut!((*set).scene_parts).cast::<Option<HeldPart>>(), PART_SLOTS);
            ptr::addr_of_mut!((*set).own).write(0);
            write_empty(ptr::addr_of_mut!((*set).channel_takeback).cast::<Option<HeldRecord>>(), BLOCK_SLOTS);
            write_empty(ptr::addr_of_mut!((*set).scene_takeback).cast::<Option<HeldRecord>>(), BLOCK_SLOTS);
            write_empty(ptr::addr_of_mut!((*set).group_maps).cast::<Option<u16>>(), MAP_SLOTS);
            write_empty(ptr::addr_of_mut!((*set).group_names).cast::<Option<FixedText64>>(), PART_SLOTS);
            ptr::addr_of_mut!((*set).skipped).write(0);
            write_empty(ptr::addr_of_mut!((*set).channel_tombstones).cast::<Option<BirthMark>>(), BLOCK_SLOTS);
            ptr::addr_of_mut!((*set).scene_select_homes).write(0);
        }
    }
}

impl InfoSet {
    pub(crate) fn clear(&mut self, node: u8) {
        self.clear_for(node, node);
    }

    pub(crate) fn clear_for(&mut self, node: u8, own: u8) {
        self.node = node;
        self.own = own;
        self.channels.iter_mut().chain(self.scenes.iter_mut()).for_each(|slot| *slot = None);
        self.channel_takeback.iter_mut().chain(self.scene_takeback.iter_mut()).for_each(|slot| *slot = None);
        self.channel_parts.iter_mut().chain(self.scene_parts.iter_mut()).for_each(|slot| *slot = None);
        self.group_maps.iter_mut().for_each(|slot| *slot = None);
        self.group_names.iter_mut().for_each(|slot| *slot = None);
        self.skipped = 0;
        self.channel_tombstones.iter_mut().for_each(|slot| *slot = None);
        self.scene_select_homes = 0;
    }

    pub(crate) const fn records(&self, kind: ClusterRecordKind) -> &[Option<HeldRecord>; BLOCK_SLOTS] {
        match kind {
            ClusterRecordKind::Channel => &self.channels,
            ClusterRecordKind::Scene => &self.scenes,
        }
    }

    pub(crate) const fn parts(&self, kind: ClusterRecordKind) -> &[Option<HeldPart>; PART_SLOTS] {
        match kind {
            ClusterRecordKind::Channel => &self.channel_parts,
            ClusterRecordKind::Scene => &self.scene_parts,
        }
    }

    pub(crate) const fn takeback(&self, kind: ClusterRecordKind) -> &[Option<HeldRecord>; BLOCK_SLOTS] {
        match kind {
            ClusterRecordKind::Channel => &self.channel_takeback,
            ClusterRecordKind::Scene => &self.scene_takeback,
        }
    }

    pub(crate) const fn own(&self) -> u8 {
        self.own
    }

    fn takeback_mut(&mut self, kind: ClusterRecordKind) -> &mut [Option<HeldRecord>; BLOCK_SLOTS] {
        match kind {
            ClusterRecordKind::Channel => &mut self.channel_takeback,
            ClusterRecordKind::Scene => &mut self.scene_takeback,
        }
    }

    fn records_mut(&mut self, kind: ClusterRecordKind) -> &mut [Option<HeldRecord>; BLOCK_SLOTS] {
        match kind {
            ClusterRecordKind::Channel => &mut self.channels,
            ClusterRecordKind::Scene => &mut self.scenes,
        }
    }

    fn parts_mut(&mut self, kind: ClusterRecordKind) -> &mut [Option<HeldPart>; PART_SLOTS] {
        match kind {
            ClusterRecordKind::Channel => &mut self.channel_parts,
            ClusterRecordKind::Scene => &mut self.scene_parts,
        }
    }

    pub(crate) fn take(&mut self, element: &InfoElement<'_>) -> Kept {
        let kept = match element {
            InfoElement::ChannelRecord(record) => self.take_record(ClusterRecordKind::Channel, record),
            InfoElement::SceneRecord(record) => self.take_record(ClusterRecordKind::Scene, record),
            InfoElement::ChannelPart(part) => self.take_channel_part(part),
            InfoElement::ScenePart(part) => self.take_scene_part(part),
            InfoElement::GroupMap(map) => {
                put(&mut self.group_maps, usize::from(map.adapter), map.occupied);
                Kept::default()
            }
            InfoElement::GroupName(name) => {
                put(&mut self.group_names, part_slot(name.adapter, name.number), fixed_text_64(name.name));
                Kept::default()
            }
            InfoElement::SceneName(_) => Kept { skipped: true },
            InfoElement::ChannelTombstone(id) => self.take_tombstone(*id),
            InfoElement::SceneSelectHomes(homes) => {
                self.scene_select_homes = *homes;
                Kept::default()
            }
        };
        if kept.skipped {
            self.skipped = self.skipped.saturating_add(1);
        }
        kept
    }

    fn take_record(&mut self, kind: ClusterRecordKind, record: &Record<'_>) -> Kept {
        let held = HeldRecord { mark: record.id.mark, name: fixed_text_64(record.name), revision: record.revision };
        if let Some(index) = block_index(self.node, record.id.number) {
            put(self.records_mut(kind), usize::from(index), held);
            return Kept::default();
        }
        let Some(index) = block_index(self.own, record.id.number).filter(|_| self.own != self.node) else {
            return Kept { skipped: true };
        };
        if let Some(slot) = self.takeback_mut(kind).get_mut(usize::from(index)) {
            let rank = |held: &HeldRecord| (held.mark.generation, held.revision);
            if slot.as_ref().is_none_or(|kept| rank(kept) < rank(&held)) {
                *slot = Some(held);
            }
        }
        Kept::default()
    }

    fn take_tombstone(&mut self, id: RecordRef) -> Kept {
        let Some(index) = block_index(self.node, id.number) else {
            return Kept { skipped: true };
        };
        put(&mut self.channel_tombstones, usize::from(index), id.mark);
        Kept::default()
    }

    fn take_channel_part(&mut self, part: &ChannelPart) -> Kept {
        let held = HeldPart {
            record: part.channel,
            send: part.flags.send,
            accept: part.flags.accept,
            revision: part.revision,
            lamps: ClusterPartLamps { taken: part.taken, desired: part.desired_lamps, written: part.written_lamps },
        };
        put(self.parts_mut(ClusterRecordKind::Channel), part_slot(part.adapter, part.group), held);
        Kept::default()
    }

    fn take_scene_part(&mut self, part: &ScenePart) -> Kept {
        let held = HeldPart {
            record: part.scene,
            send: part.flags.send,
            accept: part.flags.accept,
            revision: part.revision,
            lamps: ClusterPartLamps::default(),
        };
        put(self.parts_mut(ClusterRecordKind::Scene), part_slot(part.adapter, part.node_scene), held);
        Kept::default()
    }

    pub(crate) fn fill(&mut self, node: u8, own: &OwnPorts<'_>) {
        let (records, parts) = (own.records, own.parts);
        self.clear(node);
        self.fill_groups(own.groups);
        self.scene_select_homes = own.scene_select_homes;
        self.fill_tombstones(node, records);
        for kind in CLUSTER_RECORD_KINDS {
            for number in records.cluster_record_numbers(kind).iter() {
                let index = block_index(node, number).map(usize::from);
                if let (Some(index), Some(view)) = (index, records.cluster_record(kind, number)) {
                    put(self.records_mut(kind), index, held_record(&view));
                }
            }
            for (adapter, local) in parts.cluster_part_keys(kind).iter() {
                if let Some(view) = parts.cluster_part(kind, adapter, local) {
                    put(self.parts_mut(kind), part_slot(adapter, local), held_part(&view));
                }
            }
        }
    }

    fn fill_tombstones(&mut self, node: u8, records: &dyn ClusterRecordReadPort) {
        for (number, slot) in cluster_block(node).zip(self.channel_tombstones.iter_mut()) {
            *slot = records.cluster_tombstone(ClusterRecordKind::Channel, number);
        }
    }

    fn fill_groups(&mut self, groups: &dyn ClusterGroupMapReadPort) {
        for adapter in 0..ADAPTER_COUNT {
            let Some(map) = groups.group_occupancy(adapter) else {
                continue;
            };
            put(&mut self.group_maps, usize::from(adapter), map.occupied());
            for group in (0..CLUSTER_PART_LOCALS).filter(|group| map.occupied() & (1 << group) != 0) {
                if let Some(name) = groups.group_name(adapter, group) {
                    put(&mut self.group_names, part_slot(adapter, group), name);
                }
            }
        }
    }

    pub(crate) fn group_map(&self, adapter: u8) -> Option<u16> {
        *self.group_maps.get(usize::from(adapter))?
    }

    pub(crate) fn group_name(&self, adapter: u8, group: u8) -> Option<&FixedText64> {
        let slot = self.group_names.get(part_slot(adapter, group)).filter(|_| group < CLUSTER_PART_LOCALS)?;
        slot.as_ref()
    }

    fn group_elements(&self) -> impl Iterator<Item = InfoElement<'_>> + '_ {
        let maps = self.group_maps.iter().zip(0..ADAPTER_COUNT).filter_map(|(slot, adapter)| {
            slot.map(|occupied| InfoElement::GroupMap(GroupMap { adapter, occupied }))
        });
        let names = self.group_names.iter().enumerate().filter_map(|(slot, name)| {
            let (adapter, number) = slot_key(slot)?;
            name.as_ref().map(|name| InfoElement::GroupName(LocalName { adapter, number, name: name.as_str() }))
        });
        maps.chain(names)
    }

    pub fn elements(&self) -> impl Iterator<Item = InfoElement<'_>> + '_ {
        let first = *cluster_block(self.node).start();
        let records = |kind| {
            self.records(kind).iter().zip(first..).filter_map(move |(slot, number)| {
                slot.as_ref().map(|held| (kind, held_to_record(held, number)))
            })
        };
        let records = records(ClusterRecordKind::Channel).chain(records(ClusterRecordKind::Scene)).map(
            |(kind, record)| match kind {
                ClusterRecordKind::Channel => InfoElement::ChannelRecord(record),
                ClusterRecordKind::Scene => InfoElement::SceneRecord(record),
            },
        );
        let records = records.chain(self.tombstone_elements());
        let homes = (self.scene_select_homes != 0).then_some(InfoElement::SceneSelectHomes(self.scene_select_homes));
        records.chain(self.part_elements()).chain(self.group_elements()).chain(homes)
    }

    fn tombstone_elements(&self) -> impl Iterator<Item = InfoElement<'_>> + '_ {
        let first = *cluster_block(self.node).start();
        let held = self.channel_tombstones.iter().zip(first..);
        held.filter_map(|(slot, number)| slot.map(|mark| InfoElement::ChannelTombstone(RecordRef { number, mark })))
    }

    pub(crate) fn tombstone(&self, number: u8) -> Option<BirthMark> {
        let index = usize::from(block_index(self.node, number)?);
        *self.channel_tombstones.get(index)?
    }

    pub(crate) const fn scene_select_homes(&self) -> u8 {
        self.scene_select_homes
    }

    fn part_elements(&self) -> impl Iterator<Item = InfoElement<'_>> + '_ {
        let channel = self.part_keys(ClusterRecordKind::Channel).map(channel_part_element);
        channel.chain(self.part_keys(ClusterRecordKind::Scene).map(scene_part_element))
    }

    fn part_keys(&self, kind: ClusterRecordKind) -> impl Iterator<Item = (u8, u8, HeldPart)> + '_ {
        self.parts(kind).iter().enumerate().filter_map(|(slot, held)| {
            let (adapter, local) = slot_key(slot)?;
            held.map(|held| (adapter, local, held))
        })
    }

    pub(crate) fn record_view(&self, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordView> {
        let index = usize::from(block_index(self.node, number)?);
        let held = self.records(kind).get(index)?.as_ref()?;
        Some(ClusterRecordView {
            kind,
            number,
            home_node: self.node,
            mark: held.mark,
            name: held.name.as_str().to_owned(),
            revision: held.revision,
            holds: ClusterChannelKind::Lamps,
        })
    }

    pub(crate) fn record_numbers(&self, kind: ClusterRecordKind) -> ClusterRecordNumbers {
        let live = self.records(kind).iter().enumerate().fold(0_u16, |live, (index, slot)| {
            if slot.is_some() {
                live | 1_u16.checked_shl(u32::try_from(index).unwrap_or(u32::MAX)).unwrap_or(0)
            } else {
                live
            }
        });
        ClusterRecordNumbers { first: *cluster_block(self.node).start(), live }
    }

    pub(crate) fn part_view(&self, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartView> {
        if adapter >= ADAPTER_COUNT || local >= CLUSTER_PART_LOCALS {
            return None;
        }
        let held = (*self.parts(kind).get(part_slot(adapter, local))?)?;
        Some(ClusterPartView {
            kind,
            adapter,
            local,
            record: held.record,
            send: held.send,
            accept: held.accept,
            revision: held.revision,
            lamps: held.lamps,
        })
    }

    pub(crate) fn part_key_set(&self, kind: ClusterRecordKind) -> ClusterPartKeys {
        let mut keys = ClusterPartKeys::default();
        for (adapter, local, _) in self.part_keys(kind) {
            keys.insert(adapter, local);
        }
        keys
    }

    pub(crate) fn count(&self, kind: ClusterRecordKind) -> (u8, u8) {
        let records = self.records(kind).iter().flatten().count();
        let parts = self.parts(kind).iter().flatten().count();
        (u8::try_from(records).unwrap_or(u8::MAX), u8::try_from(parts).unwrap_or(u8::MAX))
    }
}

pub(super) unsafe fn write_empty<T>(first: *mut Option<T>, slots: usize) {
    for index in 0..slots {
        // SAFETY: the caller hands the first of `slots` contiguous places of an array field.
        unsafe { first.add(index).write(None) };
    }
}

fn put<T>(slots: &mut [Option<T>], index: usize, value: T) {
    if let Some(slot) = slots.get_mut(index) {
        *slot = Some(value);
    }
}

const fn part_slot(adapter: u8, local: u8) -> usize {
    adapter as usize * LOCALS + local as usize
}

fn slot_key(slot: usize) -> Option<(u8, u8)> {
    let adapter = u8::try_from(slot / LOCALS).ok()?;
    let local = u8::try_from(slot % LOCALS).ok()?;
    Some((adapter, local))
}

pub(super) fn held_record(view: &ClusterRecordView) -> HeldRecord {
    HeldRecord { mark: view.mark, name: fixed_text_64(&view.name), revision: view.revision }
}

const fn held_part(view: &ClusterPartView) -> HeldPart {
    HeldPart { record: view.record, send: view.send, accept: view.accept, revision: view.revision, lamps: view.lamps }
}

pub(super) fn held_to_record(held: &HeldRecord, number: u8) -> Record<'_> {
    Record { id: RecordRef { number, mark: held.mark }, name: held.name.as_str(), revision: held.revision }
}

fn channel_part_element<'a>((adapter, group, held): (u8, u8, HeldPart)) -> InfoElement<'a> {
    InfoElement::ChannelPart(ChannelPart {
        adapter,
        channel: held.record,
        group,
        taken: held.lamps.taken,
        flags: PartFlags { send: held.send, accept: held.accept },
        revision: held.revision,
        desired_lamps: held.lamps.desired,
        written_lamps: held.lamps.written,
    })
}

fn scene_part_element<'a>((adapter, node_scene, held): (u8, u8, HeldPart)) -> InfoElement<'a> {
    let flags = PartFlags { send: held.send, accept: held.accept };
    InfoElement::ScenePart(ScenePart { adapter, scene: held.record, node_scene, flags, revision: held.revision })
}
