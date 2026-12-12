use dali2rust_domain::registry::{colour_mode_fits_declared, device_type_fits_declared};

use super::*;
use crate::runtime::registry::scenes::forget_scene_echoes;
use crate::runtime::registry::store::Inner;
use crate::runtime::registry::virtual_lamps::unbind_lamp;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ForgetOutcome {
    pub(crate) unbound_lamps: Vec<u8>,
    pub(crate) groups_changed: bool,
    pub(crate) exceptions_changed: bool,
}

fn lamps_bound_to(inner: &Inner, adapter_id: u8, short_address: u8) -> Vec<u8> {
    let mut ids: Vec<u8> = inner
        .lamps
        .iter()
        .filter(|((aid, _), entry)| {
            *aid == adapter_id && entry.binding_short == Some(short_address)
        })
        .map(|((_, lamp_id), _)| *lamp_id)
        .collect();
    ids.sort_unstable();
    ids
}

fn unbind_lamps_of(
    inner: &mut Inner,
    adapter_id: u8,
    short_address: u8,
    outcome: &mut ForgetOutcome,
) {
    for lamp_id in lamps_bound_to(inner, adapter_id, short_address) {
        outcome.groups_changed |= unbind_lamp(inner, adapter_id, lamp_id);
        outcome.unbound_lamps.push(lamp_id);
    }
}

fn count_scan_misses(
    inner: &mut Inner,
    adapter_id: u8,
    confirmed_mask: u64,
) -> Vec<u8> {
    let mut evicted = Vec::new();
    for ((aid, sa), r) in inner.physical_devices.iter_mut() {
        if *aid != adapter_id {
            continue;
        }
        if confirmed_mask & (1u64 << (sa & 0x3F)) != 0 {
            r.scan_miss_count = 0;
            continue;
        }
        r.scan_miss_count = r.scan_miss_count.saturating_add(1);
        if r.scan_miss_count >= DISCOVERY_EVICT_MISS_THRESHOLD && r.random_address.is_none() {
            evicted.push(*sa);
        }
    }
    evicted
}

fn evict_records(inner: &mut Inner, adapter_id: u8, evicted: &[u8]) -> ForgetOutcome {
    let mut unbound = ForgetOutcome::default();
    for sa in evicted {
        inner.physical_devices.remove(&(adapter_id, *sa));
        unbind_lamps_of(inner, adapter_id, *sa, &mut unbound);
        log::warn!(
            "registry: evicted never-verified physical device a{adapter_id} short {sa} \
             after {DISCOVERY_EVICT_MISS_THRESHOLD} clean-scan misses"
        );
    }
    unbound
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ReplacementOutcome {
    pub(crate) kept_lamps: Vec<u8>,
    pub(crate) moved_lamps: Vec<u8>,
    pub(crate) unbound: ForgetOutcome,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ScanEviction {
    pub(crate) evicted: Vec<u8>,
    pub(crate) unbound: ForgetOutcome,
}

impl RegistryStore {
    pub(crate) fn reconcile_discovery_scan(
        &self,
        adapter_id: u8,
        confirmed_mask: u64,
    ) -> ScanEviction {
        let mut g = self.write_inner();
        let evicted = count_scan_misses(&mut g, adapter_id, confirmed_mask);
        let unbound = evict_records(&mut g, adapter_id, &evicted);
        if !evicted.is_empty() {
            g.physical_devices_revision = g.physical_devices_revision.saturating_add(1);
            drop(g);
            for sa in &evicted {
                self.dirty.mark_physical_device_dirty(adapter_id, *sa);
            }
            self.mark_unbind_dirty(adapter_id, &unbound);
        }
        ScanEviction { evicted, unbound }
    }

    fn mark_unbind_dirty(&self, adapter_id: u8, outcome: &ForgetOutcome) {
        if !outcome.unbound_lamps.is_empty() {
            self.dirty.mark_virtual_lamps_dirty(adapter_id);
        }
        if outcome.groups_changed {
            self.dirty.mark_groups_dirty(adapter_id);
        }
        if outcome.exceptions_changed {
            self.note_exceptions_changed();
        }
    }

    pub(crate) fn apply_physical_device_forget(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<ForgetOutcome> {
        let mut g = self.write_inner();
        g.physical_devices.remove(&(adapter_id, short_address))?;
        g.physical_devices_revision = g.physical_devices_revision.saturating_add(1);
        let mut outcome = ForgetOutcome::default();
        unbind_lamps_of(&mut g, adapter_id, short_address, &mut outcome);
        outcome.exceptions_changed = g.policies.drop_exception(adapter_id, short_address);
        drop(g);
        self.dirty.mark_physical_device_dirty(adapter_id, short_address);
        self.mark_unbind_dirty(adapter_id, &outcome);
        Some(outcome)
    }

    pub(crate) fn apply_address_change(&self, adapter_id: u8, old: u8, new: u8) -> Option<Vec<u8>> {
        let mut g = self.write_inner();
        if old == new || g.physical_devices.contains_key(&(adapter_id, new)) {
            return None;
        }
        let record = g.physical_devices.remove(&(adapter_id, old))?;
        g.physical_devices.insert((adapter_id, new), record);
        let rebound = rebind_lamps(&mut g, adapter_id, old, new);
        let exception_moved = g.policies.move_exception(adapter_id, old, new);
        drop(g);
        self.dirty.mark_physical_device_dirty(adapter_id, old);
        self.dirty.mark_physical_device_dirty(adapter_id, new);
        if !rebound.is_empty() {
            self.dirty.mark_virtual_lamps_dirty(adapter_id);
        }
        if exception_moved {
            self.note_exceptions_changed();
        }
        Some(rebound)
    }

    pub(crate) fn apply_device_replacement(
        &self,
        adapter_id: u8,
        (failed, replacement): (u8, u8),
        restore_metadata_and_overrides: bool,
    ) -> Option<ReplacementOutcome> {
        if failed == replacement {
            return None;
        }
        let mut g = self.write_inner();
        let mut record = g.physical_devices.remove(&(adapter_id, replacement))?;
        let role = g.physical_devices.remove(&(adapter_id, failed));
        if let (Some(role), true) = (role, restore_metadata_and_overrides) {
            take_metadata_and_overrides(&role, &mut record);
        }
        g.physical_devices.insert((adapter_id, failed), record);
        let mut outcome = hand_over_lamps(&mut g, adapter_id, failed, replacement);
        outcome.unbound.exceptions_changed =
            hand_over_exception(&mut g, adapter_id, failed, replacement);
        drop(g);
        self.mark_replacement_dirty(adapter_id, failed, replacement, &outcome);
        Some(outcome)
    }

    fn mark_replacement_dirty(
        &self,
        adapter_id: u8,
        failed_short_address: u8,
        replacement_short_address: u8,
        outcome: &ReplacementOutcome,
    ) {
        self.dirty.mark_physical_device_dirty(adapter_id, failed_short_address);
        self.dirty.mark_physical_device_dirty(adapter_id, replacement_short_address);
        if !outcome.moved_lamps.is_empty() {
            self.dirty.mark_virtual_lamps_dirty(adapter_id);
        }
        self.mark_unbind_dirty(adapter_id, &outcome.unbound);
    }
}

fn take_metadata_and_overrides(role: &PhysicalDeviceRecord, record: &mut PhysicalDeviceRecord) {
    record.name = role.name.clone();
    record.notes = role.notes.clone();
    let declared = record.supported_device_types;
    let fits_types = |dt: &DeviceType| device_type_fits_declared(declared, *dt);
    record.device_type_override =
        role.device_type_override.filter(fits_types).or(record.device_type_override);
    let fits_colours = |mode: &ColorMode| colour_mode_fits_declared(declared, *mode);
    record.color_mode_override =
        role.color_mode_override.filter(fits_colours).or(record.color_mode_override);
}

fn rebind_lamps(inner: &mut Inner, adapter_id: u8, from: u8, to: u8) -> Vec<u8> {
    let moved = lamps_bound_to(inner, adapter_id, from);
    for lamp_id in &moved {
        if let Some(entry) = inner.lamps.get_mut(&(adapter_id, *lamp_id)) {
            entry.binding_short = Some(to);
        }
    }
    moved
}

fn hand_over_exception(
    inner: &mut Inner,
    adapter_id: u8,
    failed: u8,
    replacement: u8,
) -> bool {
    let policies = &mut inner.policies;
    if policies.excepts(adapter_id, failed) {
        return policies.drop_exception(adapter_id, replacement);
    }
    policies.move_exception(adapter_id, replacement, failed)
}

fn hand_over_lamps(
    inner: &mut Inner,
    adapter_id: u8,
    failed: u8,
    replacement: u8,
) -> ReplacementOutcome {
    let kept_lamps = lamps_bound_to(inner, adapter_id, failed);
    if kept_lamps.is_empty() {
        let moved_lamps = rebind_lamps(inner, adapter_id, replacement, failed);
        return ReplacementOutcome { moved_lamps, ..ReplacementOutcome::default() };
    }
    let mut unbound = ForgetOutcome::default();
    unbind_lamps_of(inner, adapter_id, replacement, &mut unbound);
    for lamp_id in &kept_lamps {
        forget_scene_echoes(inner, adapter_id, *lamp_id);
    }
    ReplacementOutcome { kept_lamps, unbound, ..ReplacementOutcome::default() }
}
