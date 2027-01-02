use std::slice;

use crate::runtime::registry::physical_devices::{
    write_groups_membership_read, write_groups_membership_written, PhysicalDeviceRecord,
};
use crate::runtime::registry::cluster_channel_lamps::{channel_groups, taken_groups};
use crate::runtime::registry::store::{Inner, RegistryStore};
use dali2rust_contracts::msg::{
    fixed_text_64, ClusterPlacementEntity, DaliTargetScope, FixedText64, GroupMatrixDesiredRow,
    GroupMetadataUpdateCommand,
};
use dali2rust_domain::registry::{
    CapabilityFlagsView, GroupApplyRowView, GroupApplySnapshot, GroupMatrixGroupView,
    GroupMembershipMatrixRowView, GroupMembershipMatrixView, GroupReadPort, GroupView,
};

pub(crate) use dali2rust_domain::registry::{GROUP_COUNT, VIRTUAL_LAMP_COUNT};

#[derive(Clone, Debug)]
pub(crate) struct GroupRecord {
    pub name: FixedText64,
    pub ha_entity_enabled: bool,
}

impl Default for GroupRecord {
    fn default() -> Self {
        Self {
            name: FixedText64::new(),
            ha_entity_enabled: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GroupMembershipRowRecord {
    pub desired_groups_mask: u16,
    pub desired_seeded: bool,
    pub desired_from_operator: bool,
}

pub(super) const fn group_bit(group_id: u8) -> u16 {
    1u16 << group_id
}

pub(super) fn mask_has_group(mask: u16, group_id: u8) -> bool {
    mask & group_bit(group_id) != 0
}

fn mask_to_bools(mask: u16) -> [bool; 16] {
    std::array::from_fn(|idx| mask & (1u16 << idx) != 0)
}

fn union_capabilities(out: &mut CapabilityFlagsView, caps: &CapabilityFlagsView) {
    out.brightness |= caps.brightness;
    out.cct |= caps.cct;
    out.xy |= caps.xy;
    out.rgb |= caps.rgb;
    out.rgbwaf |= caps.rgbwaf;
    out.scenes |= caps.scenes;
    out.groups |= caps.groups;
}

pub(super) fn group_row(inner: &Inner, adapter_id: u8, virtual_lamp_id: u8) -> GroupMembershipRowRecord {
    inner
        .group_matrix
        .get(&(adapter_id, virtual_lamp_id))
        .copied()
        .unwrap_or_default()
}

fn binding(inner: &Inner, adapter_id: u8, lamp: u8) -> Option<u8> {
    inner.lamps.get(&(adapter_id, lamp)).and_then(|vl| vl.binding_short)
}

pub(super) fn membership(device: &PhysicalDeviceRecord) -> u16 {
    device.attributes.groups.membership.as_ref().map_or(0, |obs| obs.value)
}

pub(super) fn membership_rows(inner: &Inner, adapter_id: u8) -> impl Iterator<Item = GroupApplyRowView> + '_ {
    (0..VIRTUAL_LAMP_COUNT).map(move |virtual_lamp_id| {
        let binding_short = binding(inner, adapter_id, virtual_lamp_id);
        let device = binding_short.and_then(|short| inner.physical_devices.get(&(adapter_id, short)));
        GroupApplyRowView {
            virtual_lamp_id,
            desired_groups_mask: group_row(inner, adapter_id, virtual_lamp_id).desired_groups_mask,
            applied_groups_mask: device.map_or(0, |pd| membership(pd)),
            binding_short,
        }
    })
}

pub(crate) fn group_record(inner: &Inner, adapter_id: u8, group_id: u8) -> GroupRecord {
    inner
        .groups
        .get(&(adapter_id, group_id))
        .cloned()
        .unwrap_or_default()
}

pub(super) fn applied_member_devices(
    inner: &Inner,
    adapter_id: u8,
    group_id: u8,
) -> impl Iterator<Item = (u8, &PhysicalDeviceRecord)> {
    (0..VIRTUAL_LAMP_COUNT).filter_map(move |lamp| {
        let short = binding(inner, adapter_id, lamp)?;
        let device = inner.physical_devices.get(&(adapter_id, short))?;
        mask_has_group(membership(device), group_id).then_some((lamp, device.as_ref()))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ForeignReach {
    pub scope: DaliTargetScope,
    pub short_address: Option<u8>,
    pub group_id: Option<u8>,
}

impl ForeignReach {
    fn certain_of(self, short: u8, membership: Option<u16>) -> Option<bool> {
        match self.scope {
            DaliTargetScope::Short => (self.short_address == Some(short)).then_some(true),
            DaliTargetScope::Group => {
                let bit = 1u16.checked_shl(u32::from(self.group_id?))?;
                match membership {
                    Some(mask) => (mask & bit != 0).then_some(true),
                    None => Some(false),
                }
            }
            DaliTargetScope::Broadcast => Some(true),
            DaliTargetScope::VirtualLamp | DaliTargetScope::AddressRange => None,
        }
    }
}

pub(super) fn foreign_write_targets(inner: &Inner, adapter_id: u8, reach: ForeignReach) -> Vec<(u8, bool)> {
    let mut targets: Vec<(u8, bool)> = inner
        .physical_devices
        .iter()
        .filter(|((aid, _), _)| *aid == adapter_id)
        .filter_map(|((_, short), record)| {
            let membership = record.attributes.groups.membership.as_ref().map(|m| m.value);
            reach.certain_of(*short, membership).map(|certain| (*short, certain))
        })
        .collect();
    targets.sort_unstable();
    targets
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ForeignGroupWrite {
    pub reach: ForeignReach,
    pub group_id: u8,
    pub removal: bool,
}

impl ForeignGroupWrite {
    // IEC 62386-102 §11.4.17, §11.4.18
    const fn applied_to(&self, membership: u16) -> u16 {
        let bit = group_bit(self.group_id);
        if self.removal { membership & !bit } else { membership | bit }
    }
}

impl RegistryStore {
    pub(crate) fn apply_foreign_group_write(&self, adapter_id: u8, write: ForeignGroupWrite) -> Vec<u8> {
        let mut inner = self.write_inner();
        if !inner.adapter_exists(adapter_id) || write.group_id >= GROUP_COUNT {
            return Vec::new();
        }
        let now = crate::runtime::registry::store::registry_unix_ms();
        let mut changed = Vec::new();
        for (short, _) in foreign_write_targets(&inner, adapter_id, write.reach) {
            let device = inner.physical_devices.get_mut(&(adapter_id, short));
            if device.is_some_and(|record| {
                write_groups_membership_written(&mut record.attributes, |mask| write.applied_to(mask), now)
            }) {
                changed.push(short);
            }
        }
        if !changed.is_empty() {
            inner.group_matrix_revision = inner.group_matrix_revision.wrapping_add(1);
            inner.physical_devices_revision = inner.physical_devices_revision.saturating_add(1);
        }
        drop(inner);
        for &short in &changed {
            self.dirty.mark_physical_device_dirty(adapter_id, short);
        }
        changed
    }

    pub(crate) fn note_group_commanded(&self, adapter_id: u8, group_id: u8, on: bool) {
        let mut inner = self.write_inner();
        if on {
            inner.group_commanded.insert((adapter_id, group_id));
        } else {
            inner.group_commanded.remove(&(adapter_id, group_id));
        }
    }

    pub(crate) fn note_broadcast_commanded(&self, adapter_id: u8, on: bool) {
        let mut inner = self.write_inner();
        for group_id in 0..GROUP_COUNT {
            if on {
                inner.group_commanded.insert((adapter_id, group_id));
            } else {
                inner.group_commanded.remove(&(adapter_id, group_id));
            }
        }
    }
}

pub(super) fn group_capabilities(inner: &Inner, adapter_id: u8, group_id: u8) -> Option<CapabilityFlagsView> {
    let mut caps = None;
    for lamp in 0..VIRTUAL_LAMP_COUNT {
        if mask_has_group(group_row(inner, adapter_id, lamp).desired_groups_mask, group_id) {
            let flags = caps.get_or_insert_with(CapabilityFlagsView::default);
            union_capabilities(flags, &inner.vl_capabilities(adapter_id, lamp));
        }
    }
    caps
}

fn group_metadata(inner: &Inner, adapter_id: u8, group_id: u8) -> GroupView {
    let record = group_record(inner, adapter_id, group_id);
    GroupView {
        adapter_id,
        group_id,
        name: record.name.as_str().to_string(),
        ha_entity_enabled: record.ha_entity_enabled,
        ha_on_cluster: inner.cluster_placement.ha_on_cluster(adapter_id, ClusterPlacementEntity::Group(group_id)),
        ..GroupView::default()
    }
}

fn summarize_groups(inner: &Inner, adapter_id: u8, groups: &mut [GroupView]) {
    for row in membership_rows(inner, adapter_id) {
        let mut caps = None;
        for group in groups.iter_mut() {
            let desired = mask_has_group(row.desired_groups_mask, group.group_id);
            let applied = mask_has_group(row.applied_groups_mask, group.group_id);
            group.member_count_desired += u8::from(desired);
            group.member_count_applied += u8::from(applied);
            group.dirty |= desired != applied;
            if desired {
                let flags = caps.get_or_insert_with(|| inner.vl_capabilities(adapter_id, row.virtual_lamp_id));
                union_capabilities(&mut group.capabilities_summary, flags);
            }
        }
    }
}

fn seed_desired(inner: &mut Inner, adapter_id: u8, lamp: u8, membership: u16) -> bool {
    let owned = taken_groups(inner, adapter_id);
    let entry = inner.group_matrix.entry((adapter_id, lamp)).or_default();
    if entry.desired_seeded {
        return false;
    }
    entry.desired_groups_mask = (membership & !owned) | (entry.desired_groups_mask & owned);
    entry.desired_seeded = true;
    entry.desired_from_operator = false;
    true
}

fn seed_desired_for_short(inner: &mut Inner, adapter_id: u8, short_address: u8, membership: u16) -> bool {
    let mut changed = false;
    for lamp in 0..VIRTUAL_LAMP_COUNT {
        if binding(inner, adapter_id, lamp) == Some(short_address) {
            changed |= seed_desired(inner, adapter_id, lamp, membership);
        }
    }
    changed
}

pub(super) fn seed_desired_for_new_binding(
    inner: &mut Inner,
    adapter_id: u8,
    virtual_lamp_id: u8,
    short_address: u8,
) -> bool {
    let Some(membership) = inner
        .physical_devices
        .get(&(adapter_id, short_address))
        .and_then(|pd| pd.attributes.groups.membership.as_ref())
        .map(|obs| obs.value)
    else {
        return false;
    };
    seed_desired(inner, adapter_id, virtual_lamp_id, membership)
}

pub(super) fn forget_adopted_desired_on_binding_change(
    inner: &mut Inner,
    adapter_id: u8,
    virtual_lamp_id: u8,
) -> bool {
    let owned = taken_groups(inner, adapter_id);
    let Some(entry) = inner.group_matrix.get_mut(&(adapter_id, virtual_lamp_id)) else {
        return false;
    };
    if !entry.desired_seeded || entry.desired_from_operator {
        return false;
    }
    entry.desired_seeded = false;
    entry.desired_groups_mask &= owned;
    true
}

fn apply_group_rows(inner: &mut Inner, adapter_id: u8, rows: &[GroupMatrixDesiredRow]) -> bool {
    let mut changed = false;
    for row in rows {
        let entry = inner
            .group_matrix
            .entry((adapter_id, row.virtual_lamp_id))
            .or_default();
        if entry.desired_groups_mask != row.desired_groups_mask {
            entry.desired_groups_mask = row.desired_groups_mask;
            changed = true;
        }
        if !entry.desired_seeded {
            entry.desired_seeded = true;
            changed = true;
        }
        if !entry.desired_from_operator {
            entry.desired_from_operator = true;
            changed = true;
        }
    }
    changed
}

impl RegistryStore {
    pub(crate) fn apply_group_metadata_patch(
        &self,
        adapter_id: u8,
        group_id: u8,
        patch_mask: u8,
        name: Option<&str>,
        ha_entity_enabled: bool,
    ) -> bool {
        let mut inner = self.write_inner();
        if !inner.adapter_exists(adapter_id) || group_id >= GROUP_COUNT {
            return false;
        }
        let entry = inner.groups.entry((adapter_id, group_id)).or_default();
        let mut changed = false;
        if patch_mask & GroupMetadataUpdateCommand::PATCH_NAME != 0 {
            let next = fixed_text_64(name.unwrap_or(""));
            if entry.name != next {
                entry.name = next;
                changed = true;
            }
        }
        if patch_mask & GroupMetadataUpdateCommand::PATCH_HA_ENTITY_ENABLED != 0 && entry.ha_entity_enabled != ha_entity_enabled
        {
            entry.ha_entity_enabled = ha_entity_enabled;
            changed = true;
        }
        if changed {
            inner.groups_metadata_revision = inner.groups_metadata_revision.wrapping_add(1);
        }
        drop(inner);
        if changed {
            self.dirty.mark_groups_dirty(adapter_id);
        }
        changed
    }

    pub(crate) fn apply_group_matrix_rows(&self, adapter_id: u8, rows: &[GroupMatrixDesiredRow]) -> bool {
        let mut inner = self.write_inner();
        if !inner.adapter_exists(adapter_id) {
            return false;
        }
        let changed = apply_group_rows(&mut inner, adapter_id, rows);
        if changed {
            inner.group_matrix_revision = inner.group_matrix_revision.wrapping_add(1);
        }
        drop(inner);
        if changed {
            self.dirty.mark_groups_dirty(adapter_id);
        }
        changed
    }

    pub(crate) fn apply_group_membership_readback(
        &self,
        adapter_id: u8,
        short_address: u8,
        membership: u16,
    ) -> bool {
        let mut inner = self.write_inner();
        if !inner.adapter_exists(adapter_id) {
            return false;
        }
        let Some(record) = inner.physical_devices.get_mut(&(adapter_id, short_address)) else {
            return false;
        };
        let now = crate::runtime::registry::store::registry_unix_ms();
        let membership_changed = write_groups_membership_read(&mut record.attributes, membership, now);
        let seeded = seed_desired_for_short(&mut inner, adapter_id, short_address, membership);
        let changed = membership_changed || seeded;
        if changed {
            inner.group_matrix_revision = inner.group_matrix_revision.wrapping_add(1);
            inner.physical_devices_revision = inner.physical_devices_revision.saturating_add(1);
        }
        drop(inner);
        if seeded {
            self.dirty.mark_groups_dirty(adapter_id);
        }
        if membership_changed {
            self.dirty.mark_physical_device_dirty(adapter_id, short_address);
        }
        changed
    }

    pub(crate) fn seed_group_matrix_from_membership_read(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> bool {
        let mut inner = self.write_inner();
        if !inner.adapter_exists(adapter_id) {
            return false;
        }
        let membership = inner
            .physical_devices
            .get(&(adapter_id, short_address))
            .and_then(|pd| pd.attributes.groups.membership.as_ref())
            .map(|obs| obs.value)
            .unwrap_or(0);
        let changed = seed_desired_for_short(&mut inner, adapter_id, short_address, membership);
        if changed {
            inner.group_matrix_revision = inner.group_matrix_revision.wrapping_add(1);
        }
        drop(inner);
        if changed {
            self.dirty.mark_groups_dirty(adapter_id);
        }
        changed
    }
}

fn matrix_rows(inner: &Inner, adapter_id: u8) -> (Vec<GroupMembershipMatrixRowView>, u16) {
    let mut rows = Vec::with_capacity(usize::from(VIRTUAL_LAMP_COUNT));
    let mut pending = 0;
    for row in membership_rows(inner, adapter_id) {
        pending |= row.desired_groups_mask ^ row.applied_groups_mask;
        let virtual_lamp_id = row.virtual_lamp_id;
        let lamp = inner.lamps.get(&(adapter_id, virtual_lamp_id));
        rows.push(GroupMembershipMatrixRowView {
            virtual_lamp_id,
            name: lamp.map(|vl| vl.name.as_str().to_string()).unwrap_or_default(),
            desired: mask_to_bools(row.desired_groups_mask),
            applied: mask_to_bools(row.applied_groups_mask),
        });
    }
    (rows, pending)
}

fn apply_snapshot(inner: &Inner, adapter_id: u8, linked: u16) -> Option<GroupApplySnapshot> {
    if !inner.adapter_exists(adapter_id) {
        return None;
    }
    let rows = membership_rows(inner, adapter_id).map(|mut row| {
        row.desired_groups_mask = (row.desired_groups_mask & !linked) | (row.applied_groups_mask & linked);
        row
    }).collect();
    Some(GroupApplySnapshot { adapter_id, rows })
}

impl GroupReadPort for RegistryStore {
    fn group_view(&self, adapter_id: u8, group_id: u8) -> Option<GroupView> {
        let inner = self.read_inner();
        if !inner.adapter_exists(adapter_id) || group_id >= GROUP_COUNT {
            return None;
        }
        let mut group = group_metadata(&inner, adapter_id, group_id);
        summarize_groups(&inner, adapter_id, slice::from_mut(&mut group));
        Some(group)
    }

    fn list_group_views(&self, adapter_id: u8) -> Vec<GroupView> {
        let inner = self.read_inner();
        if !inner.adapter_exists(adapter_id) {
            return Vec::new();
        }
        let mut groups: Vec<_> = (0..GROUP_COUNT)
            .map(|group_id| group_metadata(&inner, adapter_id, group_id))
            .collect();
        summarize_groups(&inner, adapter_id, &mut groups);
        groups
    }

    fn group_membership_matrix_view(&self, adapter_id: u8) -> Option<GroupMembershipMatrixView> {
        let inner = self.read_inner();
        if !inner.adapter_exists(adapter_id) {
            return None;
        }
        let (rows, pending) = matrix_rows(&inner, adapter_id);
        let groups = (0..GROUP_COUNT).map(|group_id| GroupMatrixGroupView {
            group_id,
            name: group_record(&inner, adapter_id, group_id).name.as_str().to_string(),
            dirty: mask_has_group(pending, group_id),
        }).collect();
        let dirty = pending & !channel_groups(&inner, adapter_id) != 0;
        Some(GroupMembershipMatrixView { adapter_id, groups, rows, dirty })
    }

    fn applied_group_member_mask(&self, adapter_id: u8, group_id: u8) -> Option<u64> {
        if group_id >= GROUP_COUNT {
            return None;
        }
        let inner = self.read_inner();
        if !inner.adapter_exists(adapter_id) {
            return None;
        }
        let members = applied_member_devices(&inner, adapter_id, group_id);
        let mask = members.fold(0u64, |mask, (lamp, _)| mask | (1u64 << lamp));
        Some(mask)
    }

    fn group_apply_snapshot(&self, adapter_id: u8) -> Option<GroupApplySnapshot> {
        let inner = self.read_inner();
        apply_snapshot(&inner, adapter_id, channel_groups(&inner, adapter_id))
    }

    fn channel_apply_snapshot(&self, adapter_id: u8) -> Option<GroupApplySnapshot> {
        apply_snapshot(&self.read_inner(), adapter_id, 0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    use dali2rust_bsp::psram::PsramBox;
    use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId};
    use dali2rust_contracts::msg::{
        BusEventPayload, ColorFamily, DaliObservedFrameEvent, DaliTargetScope, DecodeStatus, GroupMatrixDesiredRow,
        ObservedFrameWidth, ObservedKind, PowerState, EVENT_VARIANT_NAMES,
    };
    use dali2rust_contracts::CORRELATION_NONE;
    use dali2rust_domain::registry::{
        AttributeSource, CapabilityFlagsView, GroupReadPort, ObservedValue, GROUP_COUNT, VIRTUAL_LAMP_COUNT,
    };
    use dali2rust_platform::slice_store::SliceKey;
    use dali2rust_test_support::{hold_the_events_ingress_full, wait_until};

    use super::{ForeignGroupWrite, ForeignReach};
    use crate::runtime::registry::physical_devices::PhysicalDeviceRecord;
    use crate::runtime::registry::publish::registry_event_frame;
    use crate::runtime::registry::replaced_slices::AnnouncementPacing;
    use crate::runtime::registry::store::RegistryStore;
    use crate::runtime::registry_events_worker::apply_event_frame;
    use crate::runtime::registry_worker::{RegistryEventsCounters, ANNOUNCEMENT_PACING};
    use crate::test_support::ProbeStore;

    const ADAPTER: u8 = 0;
    const SHORT_ADDRESSES: u8 = 64;
    const INBOX: usize = 256;
    const WAIT: Duration = Duration::from_secs(5);
    const SETTLED: Duration = Duration::from_millis(200);
    const EVERY_CALL: AnnouncementPacing = AnnouncementPacing { window: Duration::ZERO, ..ANNOUNCEMENT_PACING };
    const SHORT: u8 = 5;
    const VL: u8 = 1;
    const MEMBERSHIP: u16 = 0b1010;
    const SHORT_BANK: u16 = 1 << (SHORT / SliceKey::DEVICES_PER_BANK);

    fn store_with_bound_lamp(known_membership: Option<u16>) -> RegistryStore {
        let store = RegistryStore::with_adapter_count(1);
        let mut record = PhysicalDeviceRecord::empty(SHORT);
        record.attributes.groups.membership = known_membership.map(|value| ObservedValue {
            value,
            source: AttributeSource::Readback,
            last_read_ms: Some(1),
            last_write_confirmed_ms: None,
        });
        let mut g = store.write_inner();
        g.physical_devices.insert((ADAPTER, SHORT), PsramBox::new(record));
        g.lamps.entry((ADAPTER, VL)).or_default().binding_short = Some(SHORT);
        drop(g);
        store
    }

    #[test]
    fn the_rules_are_told_a_lamp_and_its_group_nobody_heard_from_from_a_dark_one() {
        let store = store_with_bound_lamp(Some(1));
        let seen = |power| {
            store.write_inner().physical_devices.get_mut(&(ADAPTER, SHORT)).expect("the device").runtime.power = power;
            let (lamp, group) = (store.rules_lamp_rows()[0], store.rules_group_rows()[0]);
            [(lamp.is_on, lamp.power_known), (group.any_on, group.power_known)]
        };
        assert_eq!(seen(PowerState::Unknown), [(false, false); 2]);
        assert_eq!(seen(PowerState::Off), [(false, true); 2]);
        assert_eq!(seen(PowerState::On), [(true, true); 2]);
        assert!(!store.rules_group_rows()[1].power_known, "a group without lamps is neither");
    }

    #[test]
    fn a_lamp_is_colourless_only_when_its_gear_declared_its_parts_without_dt8() {
        let store = store_with_bound_lamp(None);
        let colourless = |parts: Option<&[u8]>, cct| {
            let mut inner = store.write_inner();
            let device = inner.physical_devices.get_mut(&(ADAPTER, SHORT)).expect("the device");
            device.supported_device_types = parts.map(|parts| parts.iter().copied().collect());
            device.set_capability_flags(CapabilityFlagsView { cct, ..CapabilityFlagsView::default() });
            inner.vl_capability_view(ADAPTER, VL).colourless
        };
        assert!(!colourless(None, false), "nobody read its parts yet");
        assert!(colourless(Some(&[6]), false));
        assert!(colourless(Some(&[]), false));
        assert!(!colourless(Some(&[6, 8]), false));
        assert!(!colourless(Some(&[6]), true), "a colour mode it was seen in outweighs its list");
    }

    #[test]
    fn a_membership_readback_of_one_device_marks_only_its_bank() {
        let store = store_with_bound_lamp(None);
        assert!(store.apply_group_membership_readback(ADAPTER, SHORT, MEMBERSHIP));
        assert_eq!(store.dirty.pending_physical_device_banks(ADAPTER), SHORT_BANK);
    }

    #[test]
    fn a_readback_that_only_seeds_the_desired_row_marks_no_device_bank() {
        let store = store_with_bound_lamp(Some(MEMBERSHIP));
        assert!(store.apply_group_membership_readback(ADAPTER, SHORT, MEMBERSHIP));
        assert_eq!(store.dirty.pending_physical_device_banks(ADAPTER), 0, "the record did not change");
        assert_eq!(store.dirty.take_groups_dirty(), 1 << ADAPTER, "the seeded row is the groups slice's");
    }

    #[test]
    fn a_changed_readback_retries_only_the_device_bank_when_the_desired_row_is_already_saved() {
        let store = store_with_bound_lamp(Some(0));
        let slices = ProbeStore::default();
        let row = GroupMatrixDesiredRow { virtual_lamp_id: VL, desired_groups_mask: MEMBERSHIP };
        let groups = SliceKey::Groups { adapter_id: ADAPTER };
        let bank = SliceKey::PhysicalDeviceBank { adapter_id: ADAPTER, bank: SHORT / SliceKey::DEVICES_PER_BANK };
        assert!(store.apply_group_matrix_rows(ADAPTER, &[row]));
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.written(), [groups]);
        slices.refuse_writes_to(Some(bank));
        assert!(store.apply_group_membership_readback(ADAPTER, SHORT, MEMBERSHIP));
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.written(), [groups], "the desired row did not change");
        assert!(!store.apply_group_membership_readback(ADAPTER, SHORT, MEMBERSHIP));
        slices.refuse_writes_to(None);
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.written(), [groups, bank]);
        assert!(!store.dirty.any_dirty());
    }

    #[test]
    fn equal_member_counts_on_different_lamps_still_leave_edits_pending() {
        let store = store_with_bound_lamp(Some(MEMBERSHIP));
        let other = VIRTUAL_LAMP_COUNT - 1;
        let row = GroupMatrixDesiredRow { virtual_lamp_id: other, desired_groups_mask: MEMBERSHIP };
        assert!(store.apply_group_matrix_rows(ADAPTER, &[row]));
        let matrix = store.group_membership_matrix_view(ADAPTER).unwrap();
        assert!(matrix.dirty);
        let views = store.list_group_views(ADAPTER);
        assert_eq!(views.len(), usize::from(GROUP_COUNT));
        for (group, view) in matrix.groups.iter().zip(&views) {
            assert_eq!(&store.group_view(ADAPTER, group.group_id).unwrap(), view);
            let member = MEMBERSHIP & (1 << group.group_id) != 0;
            assert_eq!(view.member_count_desired, u8::from(member));
            assert_eq!(view.member_count_applied, u8::from(member));
            assert_eq!((group.dirty, view.dirty), (member, member));
        }
    }

    fn store_with_members(members: &[(u8, Option<u16>)]) -> RegistryStore {
        let store = RegistryStore::with_adapter_count(1);
        let mut inner = store.write_inner();
        for &(short, known) in members {
            let mut record = PhysicalDeviceRecord::empty(short);
            record.attributes.groups.membership = known.map(|value| ObservedValue {
                value,
                source: AttributeSource::Readback,
                last_read_ms: Some(1),
                last_write_confirmed_ms: None,
            });
            inner.physical_devices.insert((ADAPTER, short), PsramBox::new(record));
        }
        drop(inner);
        store
    }

    fn known(store: &RegistryStore, short: u8) -> Option<(u16, AttributeSource)> {
        let inner = store.read_inner();
        let record = inner.physical_devices.get(&(ADAPTER, short)).expect("the device");
        record.attributes.groups.membership.as_ref().map(|seen| (seen.value, seen.source))
    }

    fn foreign(scope: DaliTargetScope, target: Option<u8>, group_id: u8, removal: bool) -> ForeignGroupWrite {
        let reach = ForeignReach {
            scope,
            short_address: target.filter(|_| scope == DaliTargetScope::Short),
            group_id: target.filter(|_| scope == DaliTargetScope::Group),
        };
        ForeignGroupWrite { reach, group_id, removal }
    }

    #[test]
    fn a_foreign_add_and_remove_move_the_membership_we_hold() {
        let store = store_with_members(&[(SHORT, Some(MEMBERSHIP)), (9, Some(MEMBERSHIP))]);
        let add = foreign(DaliTargetScope::Short, Some(SHORT), 2, false);
        assert_eq!(store.apply_foreign_group_write(ADAPTER, add), vec![SHORT]);
        assert_eq!(known(&store, SHORT), Some((0b1110, AttributeSource::WriteConfirmed)));
        assert_eq!(known(&store, 9), Some((MEMBERSHIP, AttributeSource::Readback)), "the other gear was not addressed");
        assert_eq!(store.dirty.pending_physical_device_banks(ADAPTER), SHORT_BANK);

        let remove = foreign(DaliTargetScope::Short, Some(SHORT), 1, true);
        assert_eq!(store.apply_foreign_group_write(ADAPTER, remove), vec![SHORT]);
        assert_eq!(known(&store, SHORT).map(|(mask, _)| mask), Some(0b1100));
    }

    #[test]
    fn a_foreign_write_to_a_group_moves_its_known_members_only() {
        let store = store_with_members(&[(1, Some(1 << 7)), (2, Some(1 << 3)), (3, None)]);
        let through_a_group = foreign(DaliTargetScope::Group, Some(7), 5, false);
        assert_eq!(store.apply_foreign_group_write(ADAPTER, through_a_group), vec![1]);
        assert_eq!(known(&store, 1).map(|(mask, _)| mask), Some((1 << 7) | (1 << 5)));
        assert_eq!(known(&store, 2).map(|(mask, _)| mask), Some(1 << 3));
        assert_eq!(known(&store, 3), None, "one bit of an unread mask is no mask");
        let everyone = foreign(DaliTargetScope::Broadcast, None, 5, true);
        assert_eq!(store.apply_foreign_group_write(ADAPTER, everyone), vec![1], "gear 2 was not in group 5");
    }

    fn foreign_add_for_everyone(group_id: u8) -> BusFrame {
        let observed = DaliObservedFrameEvent {
            registry_adapter_id: ADAPTER,
            observed_kind: ObservedKind::GroupAddObserved,
            scope: DaliTargetScope::Broadcast,
            short_address: None,
            group_id: None,
            scene_id: None,
            setpoint: None,
            dapc_observed: false,
            level_transition: None,
            raw_frame: [0; 3],
            raw_width: ObservedFrameWidth::Forward16,
            decode_status: DecodeStatus::Decoded,
            observed_at_ms: 0,
            observed_at_mono_ms: 0,
            unknown_color_family: ColorFamily::None,
            written_group: Some(group_id),
        };
        registry_event_frame(CORRELATION_NONE, BusId::default().0, observed)
    }

    fn heard_of_a_matrix(events: &Receiver<BusFrame>) -> (BTreeSet<u8>, usize) {
        let (mut rows, mut matrices) = (BTreeSet::new(), 0);
        while let Ok(frame) = events.recv_timeout(SETTLED) {
            match frame {
                BusFrame::Event(event) => match &event.payload {
                    BusEventPayload::PhysicalDeviceChangedEvent(ev) => assert!(rows.insert(ev.short_address)),
                    BusEventPayload::GroupMatrixChangedEvent(_) => matrices += 1,
                    _ => {}
                },
                _ => {}
            }
        }
        (rows, matrices)
    }

    #[test]
    fn a_foreign_write_to_a_full_segment_loses_no_announcement_to_a_full_ingress() {
        let everyone: Vec<(u8, Option<u16>)> = (0..SHORT_ADDRESSES).map(|short| (short, Some(0))).collect();
        let store = store_with_members(&everyone);
        let (_host, publisher, events) =
            BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_events(INBOX, EVENT_VARIANT_NAMES));
        let held = hold_the_events_ingress_full(&publisher);
        let counters = RegistryEventsCounters::default();
        apply_event_frame(foreign_add_for_everyone(2), &publisher, BusId::default(), &store, &counters);
        held.release();
        let announce = || store.announce_queued(&publisher, BusId::default().0, EVERY_CALL);
        wait_until(|| { announce(); store.announcements_queued() == 0 }, WAIT);
        let (rows, matrices) = heard_of_a_matrix(&events);
        assert_eq!((rows.len(), matrices), (everyone.len(), 1));
    }

    #[test]
    fn a_foreign_write_that_changes_nothing_or_names_no_group_is_not_announced() {
        let store = store_with_members(&[(SHORT, Some(MEMBERSHIP))]);
        for (aid, write) in [
            (ADAPTER, foreign(DaliTargetScope::Short, Some(SHORT), 1, false)),
            (ADAPTER, foreign(DaliTargetScope::Short, Some(SHORT), 2, true)),
            (ADAPTER, foreign(DaliTargetScope::Short, Some(SHORT), GROUP_COUNT, false)),
            (ADAPTER + 1, foreign(DaliTargetScope::Short, Some(SHORT), 2, false)),
        ] {
            assert!(store.apply_foreign_group_write(aid, write).is_empty(), "{write:?}");
        }
        assert_eq!(known(&store, SHORT), Some((MEMBERSHIP, AttributeSource::Readback)));
        assert_eq!(store.dirty.pending_physical_device_banks(ADAPTER), 0);
    }
}
