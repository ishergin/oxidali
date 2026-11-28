use std::collections::HashSet;

use dali2rust_contracts::msg::{
    ClusterLampsAction, ClusterLampsEntry, ClusterLampsUpdateCommand, ClusterPartLink, ClusterRecordKind,
    FixedText64,
};
use dali2rust_domain::registry::{
    ClusterGroupMapReadPort, ClusterPartLamps, ClusterRecordConflict, GroupApplyRowView, GroupApplySnapshot,
    GroupOccupancy, CLUSTER_PART_LOCALS, GROUP_COUNT, VIRTUAL_LAMP_COUNT,
};

use super::cluster_parts::{check_link, ClusterPartEntry, PartEdit};
use super::cluster_settings::ClusterRefusal;
use super::groups::{derived_applied_mask, group_dirty, group_row};
use super::store::{registry_unix_ms, Inner, RegistryStore};

pub(crate) const MAX_CLUSTER_LAMPS_ENTRIES: usize = dali2rust_domain::registry::CLUSTER_LAMPS_ENTRIES;

pub(crate) struct LampsStage {
    series: u64,
    entries: Vec<ClusterLampsEntry>,
    staged_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LampsRefusal {
    pub refusal: ClusterRefusal,
    pub subject: Option<u8>,
}

impl LampsRefusal {
    const fn of(conflict: ClusterRecordConflict, subject: Option<u8>) -> Self {
        Self { refusal: ClusterRefusal::Record(conflict), subject }
    }

    const fn bare(refusal: ClusterRefusal) -> Self {
        Self { refusal, subject: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LampsCommitted {
    pub adapters: u8,
    pub groups: [u16; dali2rust_domain::registry::MAX_ADAPTERS as usize],
}

const fn bit(group: u8) -> u16 {
    1_u16 << group
}

const fn lamp_bit(lamp: u8) -> u64 {
    1_u64 << lamp
}

pub(crate) fn channel_groups(inner: &Inner, adapter: u8) -> u16 {
    let on_adapter = |entry: &&ClusterPartEntry| entry.adapter == adapter;
    inner.cluster_parts.channels.entries.iter().filter(on_adapter).fold(0, |mask, entry| mask | bit(entry.local))
}

pub(crate) fn taken_groups(inner: &Inner, adapter: u8) -> u16 {
    let taken = |entry: &&ClusterPartEntry| entry.adapter == adapter && entry.taken;
    inner.cluster_parts.channels.entries.iter().filter(taken).fold(0, |mask, entry| mask | bit(entry.local))
}

fn group_lamps(inner: &Inner, adapter: u8, group: u8, mask_of: impl Fn(&Inner, u8, u8) -> u16) -> u64 {
    (0..VIRTUAL_LAMP_COUNT)
        .filter(|lamp| mask_of(inner, adapter, *lamp) & bit(group) != 0)
        .fold(0, |lamps, lamp| lamps | lamp_bit(lamp))
}

pub(crate) fn part_lamps(inner: &Inner, kind: ClusterRecordKind, entry: &ClusterPartEntry) -> ClusterPartLamps {
    if kind != ClusterRecordKind::Channel {
        return ClusterPartLamps::default();
    }
    let desired_of = |inner: &Inner, adapter, lamp| group_row(inner, adapter, lamp).desired_groups_mask;
    ClusterPartLamps {
        taken: entry.taken,
        desired: group_lamps(inner, entry.adapter, entry.local, desired_of),
        written: group_lamps(inner, entry.adapter, entry.local, derived_applied_mask),
    }
}

fn occupancy(inner: &Inner, adapter: u8) -> GroupOccupancy {
    let on_adapter = |key: &&(u8, u8)| key.0 == adapter;
    let gear = inner.physical_devices.iter().filter(|(key, _)| on_adapter(key)).fold(0, |mask, (_, record)| {
        mask | record.attributes.groups.membership.as_ref().map_or(0, |observed| observed.value)
    });
    let desired = (0..VIRTUAL_LAMP_COUNT).fold(0, |mask, lamp| mask | group_row(inner, adapter, lamp).desired_groups_mask);
    let named = inner.groups.iter().filter(|(key, record)| on_adapter(key) && !record.name.is_empty());
    let named = named.fold(0, |mask, ((_, group), _)| mask | bit(*group));
    GroupOccupancy { gear, desired, named, parts: channel_groups(inner, adapter) }
}

fn unapplied(inner: &Inner, adapter: u8) -> u16 {
    (0..GROUP_COUNT).filter(|group| group_dirty(inner, adapter, *group)).fold(0, |mask, group| mask | bit(group))
}

fn bound(inner: &Inner, adapter: u8) -> u64 {
    let bound = |lamp: &u8| inner.lamps.get(&(adapter, *lamp)).is_some_and(|vl| vl.binding_short.is_some());
    (0..VIRTUAL_LAMP_COUNT).filter(bound).fold(0, |lamps, lamp| lamps | lamp_bit(lamp))
}

#[derive(Default)]
struct Claims {
    groups: HashSet<(u8, u8)>,
    records: HashSet<(u8, u8)>,
}

fn check_lamps(inner: &Inner, entry: &ClusterLampsEntry) -> Result<(), LampsRefusal> {
    let unbound = entry.lamps & !bound(inner, entry.adapter);
    if unbound != 0 {
        let lamp = u8::try_from(unbound.trailing_zeros()).ok();
        return Err(LampsRefusal::of(ClusterRecordConflict::LampUnbound, lamp));
    }
    let pending = unapplied(inner, entry.adapter) & !channel_groups(inner, entry.adapter);
    if pending != 0 {
        let group = u8::try_from(pending.trailing_zeros()).ok();
        return Err(LampsRefusal::of(ClusterRecordConflict::EditsPending, group));
    }
    Ok(())
}

fn check_take(inner: &Inner, entry: &ClusterLampsEntry, probed: bool, claims: &Claims) -> Result<(), LampsRefusal> {
    let (adapter, group) = (entry.adapter, entry.group);
    check_link(inner, ClusterRecordKind::Channel, &link_of(entry)).map_err(LampsRefusal::bare)?;
    if entry.lamps == 0 {
        return Err(LampsRefusal::of(ClusterRecordConflict::PartEmpty, Some(group)));
    }
    let parts = &inner.cluster_parts.channels.entries;
    let same_record = |held: &&ClusterPartEntry| held.adapter == adapter && held.link.record.number == entry.record.number;
    if parts.iter().any(|held| same_record(&held)) || claims.records.contains(&(adapter, entry.record.number)) {
        return Err(LampsRefusal::of(ClusterRecordConflict::RecordLinked, Some(group)));
    }
    let map = occupancy(inner, adapter);
    let held = if probed { map.occupied() } else { map.held_here() };
    if held & bit(group) != 0 || claims.groups.contains(&(adapter, group)) {
        return Err(LampsRefusal::of(ClusterRecordConflict::GroupOccupied, Some(group)));
    }
    Ok(())
}

fn held_part<'a>(inner: &'a Inner, entry: &ClusterLampsEntry) -> Result<&'a ClusterPartEntry, LampsRefusal> {
    let held = inner.cluster_parts.channels.entries.iter().find(|held| (held.adapter, held.local) == (entry.adapter, entry.group));
    held.filter(|held| held.link.record == entry.record).ok_or(LampsRefusal::bare(ClusterRefusal::PartNotFound))
}

fn check_entry(inner: &Inner, entry: &ClusterLampsEntry, claims: &Claims) -> Result<(), LampsRefusal> {
    if !inner.adapter_exists(entry.adapter) || entry.group >= CLUSTER_PART_LOCALS {
        return Err(LampsRefusal::bare(ClusterRefusal::PartNotFound));
    }
    if claims.groups.contains(&(entry.adapter, entry.group)) {
        return Err(LampsRefusal::bare(ClusterRefusal::OutOfRange));
    }
    if entry.action != ClusterLampsAction::Release {
        check_lamps(inner, entry)?;
    }
    match entry.action {
        ClusterLampsAction::Take { probed } => check_take(inner, entry, probed, claims),
        ClusterLampsAction::Compose => {
            let held = held_part(inner, entry)?;
            if !held.taken {
                return Err(LampsRefusal::of(ClusterRecordConflict::GroupLinked, Some(entry.group)));
            }
            if entry.lamps == 0 {
                return Err(LampsRefusal::of(ClusterRecordConflict::PartEmpty, Some(entry.group)));
            }
            Ok(())
        }
        ClusterLampsAction::Release => match held_part(inner, entry)? {
            held if held.taken => Ok(()),
            _ => Err(LampsRefusal::bare(ClusterRefusal::PartNotFound)),
        },
    }
}

fn check_batch(inner: &Inner, entries: &[ClusterLampsEntry]) -> Result<(), LampsRefusal> {
    if !inner.dali_settings.application_active {
        return Err(LampsRefusal::bare(ClusterRefusal::Standby));
    }
    let mut claims = Claims::default();
    for entry in entries {
        check_entry(inner, entry, &claims)?;
        claims.groups.insert((entry.adapter, entry.group));
        claims.records.insert((entry.adapter, entry.record.number));
    }
    Ok(())
}

const fn link_of(entry: &ClusterLampsEntry) -> ClusterPartLink {
    ClusterPartLink { record: entry.record, send: true, accept: true }
}

fn write_lamps(inner: &mut Inner, adapter: u8, group: u8, lamps: u64) -> bool {
    let mut changed = false;
    for lamp in 0..VIRTUAL_LAMP_COUNT {
        let wanted = lamps & lamp_bit(lamp) != 0;
        let held = group_row(inner, adapter, lamp).desired_groups_mask & bit(group) != 0;
        if wanted == held {
            continue;
        }
        let row = inner.group_matrix.entry((adapter, lamp)).or_default();
        row.desired_groups_mask ^= bit(group);
        changed = true;
    }
    changed
}

fn apply_entry(inner: &mut Inner, entry: &ClusterLampsEntry) -> bool {
    let (adapter, group) = (entry.adapter, entry.group);
    let kind = ClusterRecordKind::Channel;
    let edit = match entry.action {
        ClusterLampsAction::Take { .. } => {
            if let Some(record) = inner.groups.get_mut(&(adapter, group)) {
                record.name = FixedText64::new();
            }
            let part = ClusterPartEntry { adapter, local: group, link: link_of(entry), revision: 1, taken: true };
            write_lamps(inner, adapter, group, entry.lamps);
            PartEdit::Put { kind, entry: part }
        }
        ClusterLampsAction::Compose => {
            let changed = write_lamps(inner, adapter, group, entry.lamps);
            match inner.cluster_parts.channels.entries.iter().find(|held| (held.adapter, held.local) == (adapter, group)) {
                Some(held) if changed => PartEdit::Put { kind, entry: ClusterPartEntry { revision: held.revision.wrapping_add(1).max(1), ..*held } },
                _ => PartEdit::Unchanged,
            }
        }
        ClusterLampsAction::Release => {
            write_lamps(inner, adapter, group, 0);
            PartEdit::Remove { kind, adapter, local: group }
        }
    };
    let touched = edit != PartEdit::Unchanged;
    inner.cluster_parts.apply(edit);
    touched
}

impl RegistryStore {
    pub(crate) fn stage_cluster_lamps(&self, command: &ClusterLampsUpdateCommand) -> Result<(), LampsRefusal> {
        let mut g = self.write_inner();
        let slot = &mut g.cluster_lamps_stage;
        slot.take_if(|stage| stage.series != command.series || usize::from(command.index) != stage.entries.len());
        let stage = slot.get_or_insert_with(|| LampsStage {
            series: command.series,
            entries: Vec::with_capacity(usize::from(command.frames).min(MAX_CLUSTER_LAMPS_ENTRIES)),
            staged_at_ms: registry_unix_ms(),
        });
        if usize::from(command.index) != stage.entries.len() || stage.entries.len() >= MAX_CLUSTER_LAMPS_ENTRIES {
            *slot = None;
            return Err(LampsRefusal::bare(ClusterRefusal::TooManyFrames));
        }
        stage.entries.push(command.entry);
        Ok(())
    }

    pub(crate) fn commit_cluster_lamps(&self, series: u64, frames: u8) -> Result<LampsCommitted, LampsRefusal> {
        let mut g = self.write_inner();
        let stage = g.cluster_lamps_stage.take_if(|stage| stage.series == series);
        let stage = stage.ok_or(LampsRefusal::bare(ClusterRefusal::NoStage))?;
        if stage.entries.len() != usize::from(frames) {
            return Err(LampsRefusal::bare(ClusterRefusal::FrameCountMismatch));
        }
        check_batch(&g, &stage.entries)?;
        let mut committed = LampsCommitted::default();
        let mut parts_touched = false;
        for entry in &stage.entries {
            parts_touched |= apply_entry(&mut g, entry);
            committed.adapters |= 1 << entry.adapter;
            committed.groups[usize::from(entry.adapter)] |= bit(entry.group);
        }
        g.group_matrix_revision = g.group_matrix_revision.wrapping_add(1);
        g.groups_metadata_revision = g.groups_metadata_revision.wrapping_add(1);
        drop(g);
        (0..dali2rust_domain::registry::MAX_ADAPTERS)
            .filter(|adapter| committed.adapters & (1 << adapter) != 0)
            .for_each(|adapter| self.dirty.mark_groups_dirty(adapter));
        if parts_touched {
            self.dirty.mark_cluster_channel_parts_dirty();
        }
        Ok(committed)
    }

    pub(crate) fn is_channel_group(&self, adapter: u8, group: u8) -> bool {
        group < GROUP_COUNT && channel_groups(&self.read_inner(), adapter) & bit(group) != 0
    }

    pub(crate) fn evict_stale_cluster_lamps_stage(&self, max_age_ms: u64) {
        let now = registry_unix_ms();
        self.write_inner().cluster_lamps_stage.take_if(|stage| now.saturating_sub(stage.staged_at_ms) > max_age_ms);
    }

    pub(crate) fn channel_apply_snapshot_internal(&self, adapter: u8) -> Option<GroupApplySnapshot> {
        let inner = self.read_inner();
        if !inner.adapter_exists(adapter) {
            return None;
        }
        let row = |virtual_lamp_id: u8| GroupApplyRowView {
            virtual_lamp_id,
            desired_groups_mask: group_row(&inner, adapter, virtual_lamp_id).desired_groups_mask,
            applied_groups_mask: derived_applied_mask(&inner, adapter, virtual_lamp_id),
            binding_short: inner.lamps.get(&(adapter, virtual_lamp_id)).and_then(|lamp| lamp.binding_short),
        };
        Some(GroupApplySnapshot { adapter_id: adapter, rows: (0..VIRTUAL_LAMP_COUNT).map(row).collect() })
    }
}

impl ClusterGroupMapReadPort for RegistryStore {
    fn group_occupancy(&self, adapter: u8) -> Option<GroupOccupancy> {
        let inner = self.read_inner();
        inner.adapter_exists(adapter).then(|| occupancy(&inner, adapter))
    }

    fn group_name(&self, adapter: u8, group: u8) -> Option<FixedText64> {
        let inner = self.read_inner();
        inner.groups.get(&(adapter, group)).map(|record| record.name.clone()).filter(|name| !name.is_empty())
    }

    fn unapplied_groups(&self, adapter: u8) -> u16 {
        unapplied(&self.read_inner(), adapter)
    }

    fn bound_lamps(&self, adapter: u8) -> u64 {
        bound(&self.read_inner(), adapter)
    }
}

#[cfg(test)]
#[path = "cluster_channel_lamps_tests.rs"]
mod tests;
