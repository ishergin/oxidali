use std::collections::HashSet;
use std::sync::atomic::Ordering;

use dali2rust_contracts::msg::{
    fixed_text_64, PersistenceSliceError, PersistenceSliceErrorList, PersistenceSliceKind,
    PersistenceSliceList,
};
use dali2rust_domain::registry::MemoryBankSummaryView;
use dali2rust_platform::slice_store::{InMemorySlices, SliceKey, SliceStore, StoreError};
use log::{info, warn};

use crate::runtime::registry::input_devices::{
    hydrate_input_devices_bank_inner, rebank_input_devices, PersistableInputDevicesSlice,
};

use super::cluster_copies::{decode_channel_copies, decode_scene_copies};
use super::cluster_placement::{decode_cluster_placement, Carry};
use super::buttons::decode_buttons;
use super::key_actions::decode_key_actions;
use super::ha_delivered::decode_ha_delivered;
use super::cluster_parts::{decode_channel_parts, decode_scene_parts};
use super::cluster_settings::decode_cluster_settings;
use super::dali_settings::decode_dali_settings_slice;
use super::poller_settings::decode_poller_settings;
use super::redundancy_settings::decode_redundancy_settings;
use super::groups::{GroupMembershipRowRecord, GroupRecord};
use super::persistence_slices::{
    PersistableAdapterSlice, PersistableGroupsSlice, PersistableHclSchedulesSlice,
    PersistablePhysicalDevicesSlice,
    PersistableDaliSettingsSlice,
    PersistableDisplaySettingsSlice, PersistablePoliciesSlice,
    PersistableSceneSlice,
    PersistableVirtualLampsSlice,
    PersistenceEnvelope, decode_versioned_slice, ADAPTERS_SLICE_VERSION, GROUPS_SLICE_VERSION,
    HCL_SCHEDULES_SLICE_VERSION, HOME_ASSISTANT_SETTINGS_SLICE_VERSION,
    DALI_SETTINGS_SLICE_VERSION, INPUT_DEVICES_SLICE_VERSION, PHYSICAL_DEVICES_SLICE_VERSION,
    POLLER_SETTINGS_SLICE_VERSION,
    POLICIES_SLICE_VERSION,
    REDUNDANCY_SETTINGS_SLICE_VERSION,
    DISPLAY_SETTINGS_SLICE_VERSION, CLUSTER_SETTINGS_SLICE_VERSION, CLUSTER_CHANNEL_PARTS_SLICE_VERSION,
    CLUSTER_SCENE_PARTS_SLICE_VERSION, CLUSTER_CHANNEL_COPIES_SLICE_VERSION, CLUSTER_SCENE_COPIES_SLICE_VERSION,
    CLUSTER_PLACEMENT_SLICE_VERSION, HA_DELIVERED_SLICE_VERSION, BUTTONS_SLICE_VERSION, KEY_ACTIONS_SLICE_VERSION,
    SCENES_SLICE_VERSION,
    VIRTUAL_LAMPS_SLICE_VERSION,
};
use super::physical_device_banks::{bank_bit, banks_of, short_bit, BankOutcomes, SlotOutcome};
use super::persistence_stream::{
    write_persistence_streaming, AdaptersSliceStream, GroupsSliceStream,
    PhysicalDevicesSliceStream, SceneSliceStream, VirtualLampsSliceStream,
};
use super::scenes::{SceneDesiredRowRecord, SceneRecord, SCENE_COUNT};
use super::physical_devices::{MemoryBankRangeRecord, MemoryBankRecord, PhysicalDeviceRecord};
use super::store::{Inner, RegistryStore};
use super::withheld_slices::{HeldSlices, BUTTONS, EVERY_DEVICE_BANK};

pub struct PersistenceHydrateReport {
    pub loaded_slices: PersistenceSliceList,
    pub default_slices: PersistenceSliceList,
    pub errors: PersistenceSliceErrorList,
}

impl PersistenceHydrateReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

#[derive(Clone, Copy)]
enum Reading {
    Every,
    Held(HeldSlices),
}


impl Reading {
    fn reads(&self, key: SliceKey) -> bool {
        match self {
            Self::Every => true,
            Self::Held(held) => held.reads(key),
        }
    }

    fn is_the_boot(&self) -> bool {
        matches!(self, Self::Every)
    }

    fn device_banks(&self, adapter_id: u8) -> u16 {
        match self {
            Self::Every => EVERY_DEVICE_BANK,
            Self::Held(held) => held.device_banks(adapter_id),
        }
    }
}

struct GlobalSlice<'a> {
    key: SliceKey,
    version: u32,
    name: &'a str,
}

macro_rules! flush_global_wrappers {
    ($(
        $name:ident => $take:ident, $mark:ident, $key:expr, $version:path, $label:literal, $snapshot:path;
    )*) => {$(
        pub(crate) fn $name(&self, slices: &dyn SliceStore) {
            self.flush_global_slice_if_dirty(
                slices,
                self.dirty.$take(),
                || self.dirty.$mark(),
                GlobalSlice { key: $key, version: $version, name: $label },
                $snapshot,
            );
        }
    )*};
}

impl crate::runtime::registry::store::RegistryStore {
    pub fn hydrate_from_store(
        &self,
        slices: &dyn SliceStore,
        adapter_count: u8,
    ) -> PersistenceHydrateReport {
        let mut loaded_slices = PersistenceSliceList::new();
        let mut default_slices = PersistenceSliceList::new();
        let mut errors = PersistenceSliceErrorList::new();
        let mut sink = HydrateSink::Collecting {
            loaded: &mut loaded_slices,
            defaults: &mut default_slices,
            errors: &mut errors,
        };
        self.hydrate_all(slices, adapter_count, Reading::Every, &mut sink);
        PersistenceHydrateReport {
            loaded_slices,
            default_slices,
            errors,
        }
    }

    pub fn hydrate_counts_from_store(
        &self,
        slices: &dyn SliceStore,
        adapter_count: u8,
    ) -> HydrateCounts {
        let mut counts = HydrateCounts::default();
        let mut sink = HydrateSink::Counting(&mut counts);
        self.hydrate_all(slices, adapter_count, Reading::Every, &mut sink);
        counts
    }

    pub(crate) fn held_snapshot(
        &self,
        slices: &dyn SliceStore,
        adapter_count: u8,
    ) -> Option<(HeldSlices, InMemorySlices)> {
        let held = self.dirty.held();
        let keys = held.keys(adapter_count);
        (!held.is_empty()).then(|| (held, InMemorySlices::snapshot_of(slices, keys)))
    }

    pub(crate) fn hydrate_counts_of(
        &self,
        slices: &dyn SliceStore,
        adapter_count: u8,
        which: HeldSlices,
    ) -> HydrateCounts {
        let mut counts = HydrateCounts::default();
        let mut sink = HydrateSink::Counting(&mut counts);
        self.hydrate_all(slices, adapter_count, Reading::Held(which), &mut sink);
        counts
    }

    fn hydrate_physical_devices_of(
        &self,
        slices: &dyn SliceStore,
        adapter_id: u8,
        which: u16,
        sink: &mut HydrateSink<'_>,
    ) {
        let banks = self.hydrate_physical_device_banks(slices, adapter_id, which, sink);
        let old_slot = (banks.open() != 0)
            .then(|| self.fall_back_to_whole_adapter_slot(slices, adapter_id, banks.open(), sink));
        let decision = banks.decide(old_slot);
        self.dirty.mark_physical_device_banks_dirty(adapter_id, decision.rewrite);
        let waited = self.dirty.withheld_physical_device_banks(adapter_id);
        self.dirty
            .settle_physical_device_banks(adapter_id, decision.settled, decision.waiting);
        let released = waited & !self.dirty.withheld_physical_device_banks(adapter_id);
        self.drop_bindings_their_banks_lack(adapter_id, released);
    }

    fn hydrate_physical_device_banks(
        &self,
        slices: &dyn SliceStore,
        adapter_id: u8,
        which: u16,
        sink: &mut HydrateSink<'_>,
    ) -> BankOutcomes {
        let mut banks = BankOutcomes::default();
        for bank in (0..PHYSICAL_DEVICE_BANKS_U8).filter(|bank| which & (1 << bank) != 0) {
            banks.note(bank, hydrate_pd_bank_slice(self, slices, adapter_id, bank, sink));
        }
        banks
    }

    fn drop_bindings_their_banks_lack(&self, adapter_id: u8, settled: u16) {
        if settled == 0 {
            return;
        }
        let mut inner = self.write_inner();
        let present = present_shorts(&inner, adapter_id);
        let lamps = inner.lamps.iter_mut().filter(|((aid, _), _)| *aid == adapter_id);
        for ((_, virtual_lamp_id), lamp) in lamps {
            let Some(short) = lamp.binding_short else {
                continue;
            };
            if settled & bank_bit(short) != 0 && present & short_bit(short) == 0 {
                warn!(
                    "persistence: dropped orphan VL binding a{adapter_id} vl{virtual_lamp_id} \
                     -> short {short}"
                );
                lamp.binding_short = None;
            }
        }
    }

    fn fall_back_to_whole_adapter_slot(
        &self,
        slices: &dyn SliceStore,
        adapter_id: u8,
        open: u16,
        sink: &mut HydrateSink<'_>,
    ) -> SlotOutcome {
        let held = self.shorts_held_in_ram(adapter_id);
        let live = banks_of(held) | self.dirty.pending_physical_device_banks(adapter_id);
        let takeable = open & (self.dirty.withheld_physical_device_banks(adapter_id) | !live);
        let stored = slices.load(SliceKey::PhysicalDevices { adapter_id });
        let outcome = hydrate_pd_slice(self, stored, adapter_id, takeable, held, sink);
        let taken = (self.shorts_held_in_ram(adapter_id) & !held).count_ones();
        if taken > 0 {
            info!(
                "persistence: PD a{adapter_id} took {taken} devices from the whole-adapter \
                 slice for banks {takeable:#06x} that did not load; the next flush writes them"
            );
        }
        outcome
    }

    fn shorts_held_in_ram(&self, adapter_id: u8) -> u64 {
        present_shorts(&self.read_inner(), adapter_id)
    }

    fn hydrate_all(
        &self,
        slices: &dyn SliceStore,
        adapter_count: u8,
        reading: Reading,
        sink: &mut HydrateSink<'_>,
    ) {
        if reading.reads(SliceKey::Adapters) {
            hydrate_adapters_slice(self, slices, sink);
        }
        for adapter_id in 0..adapter_count {
            self.hydrate_adapter(slices, adapter_id, reading, sink);
        }
        self.hydrate_globals(slices, reading, sink);
        let unread = self.unread_slices(adapter_count);
        self.persist_counters.unread_slices.store(unread, Ordering::Relaxed);
        self.join_the_controllers_group();
        if !self.dirty.withheld.global(BUTTONS) {
            self.forget_confirmations_of_other_groups();
        }
        self.publish_bus_unit();
    }

    fn hydrate_globals(
        &self,
        slices: &dyn SliceStore,
        reading: Reading,
        sink: &mut HydrateSink<'_>,
    ) {
        let devices_read = reading.reads(SliceKey::InputDevices { bank: 0 }) && hydrate_input_device_banks(self, slices, sink);
        for (key, hydrate) in LATE_GLOBAL_SLICES {
            if reading.reads(key) {
                hydrate(self, slices, sink);
            }
        }
        if reading.is_the_boot() && devices_read {
            self.settle_stored_buttons();
        }
        if reading.reads(SliceKey::ClusterSettings) && !reading.reads(SliceKey::ClusterPlacement) {
            self.settle_accept_single_lamps();
        }
    }

    fn hydrate_adapter(
        &self,
        slices: &dyn SliceStore,
        adapter_id: u8,
        reading: Reading,
        sink: &mut HydrateSink<'_>,
    ) {
        if reading.reads(SliceKey::Groups { adapter_id }) {
            hydrate_groups_slice(self, slices, adapter_id, sink);
        }
        let banks = reading.device_banks(adapter_id);
        if banks != 0 {
            self.hydrate_physical_devices_of(slices, adapter_id, banks, sink);
        }
        if reading.reads(SliceKey::VirtualLamps { adapter_id }) {
            hydrate_vl_slice(self, slices, adapter_id, sink);
        }
        self.hydrate_scenes(slices, adapter_id, reading, sink);
    }

    fn hydrate_scenes(
        &self,
        slices: &dyn SliceStore,
        adapter_id: u8,
        reading: Reading,
        sink: &mut HydrateSink<'_>,
    ) {
        let scenes = (0..SCENE_COUNT)
            .filter(|scene_id| reading.reads(SliceKey::Scene { adapter_id, scene_id: *scene_id }));
        for scene_id in scenes {
            hydrate_scene_slice(self, slices, adapter_id, scene_id, sink);
        }
    }

    pub(crate) fn unread_slices(&self, adapter_count: u8) -> u32 {
        let banks: u32 = (0..adapter_count)
            .map(|adapter_id| self.dirty.withheld_physical_device_banks(adapter_id).count_ones())
            .sum();
        banks + self.dirty.withheld.count()
    }

    pub fn flush_dirty_slices(&self, slices: &dyn SliceStore) {
        if !self.dirty.any_dirty() {
            return;
        }
        self.note_held_back_slices();
        self.flush_adapters_if_dirty(slices);
        self.flush_masked_slice(
            slices,
            self.dirty.take_groups_dirty(),
            "groups",
            Self::flush_groups,
            |s, id| s.dirty.mark_groups_dirty(id),
        );
        self.flush_masked_slice(
            slices,
            self.dirty.take_virtual_lamps_dirty(),
            "VL",
            Self::flush_virtual_lamps,
            |s, id| s.dirty.mark_virtual_lamps_dirty(id),
        );
        self.flush_physical_device_banks(slices);
        self.flush_scenes_if_dirty(slices);
        self.flush_hcl_schedules_if_dirty(slices);
        self.flush_poller_settings_if_dirty(slices);
        self.flush_dali_settings_if_dirty(slices);
        self.flush_redundancy_settings_if_dirty(slices);
        self.flush_display_settings_if_dirty(slices);
        self.flush_cluster_placement_if_dirty(slices);
        self.flush_ha_delivered_if_dirty(slices);
        self.flush_cluster_settings_if_dirty(slices);
        self.flush_cluster_channel_parts_if_dirty(slices);
        self.flush_cluster_scene_parts_if_dirty(slices);
        self.flush_cluster_channel_copies_if_dirty(slices);
        self.flush_cluster_scene_copies_if_dirty(slices);
        self.flush_policies_if_dirty(slices);
        self.flush_home_assistant_settings_if_dirty(slices);
        self.flush_key_actions_if_dirty(slices);
        self.flush_buttons_if_dirty(slices);
        self.flush_input_devices_if_dirty(slices);
        self.note_the_devices_left_are_saved();
    }

    fn note_flush_failure(&self, what: core::fmt::Arguments<'_>, e: &StoreError) {
        if matches!(e, StoreError::Deferred) {
            return;
        }
        warn!("persistence: {what} flush failed: {e}");
        self.persist_counters
            .flush_error_total
            .fetch_add(1, Ordering::Relaxed);
    }

    fn flush_physical_device_banks(&self, slices: &dyn SliceStore) {
        let g = self.read_inner();
        let adapter_count = g.adapters.len() as u8;
        drop(g);
        for adapter_id in 0..adapter_count {
            self.note_held_back_banks(adapter_id);
            let mask = self.dirty.take_physical_device_banks_dirty(adapter_id);
            if mask == 0 {
                continue;
            }
            for bank in 0..dali2rust_platform::slice_store::SliceKey::PHYSICAL_DEVICE_BANKS {
                if mask & (1u16 << bank) == 0 {
                    continue;
                }
                if let Err(e) = self.flush_physical_device_bank(slices, adapter_id, bank) {
                    self.note_flush_failure(format_args!("PD a{adapter_id}/b{bank}"), &e);
                    self.dirty.mark_physical_device_dirty(
                        adapter_id,
                        bank * dali2rust_platform::slice_store::SliceKey::DEVICES_PER_BANK,
                    );
                } else {
                    self.persist_counters
                        .flush_success_total
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    fn note_held_back_slices(&self) {
        let adapter_count = self.read_inner().adapters.len() as u8;
        for key in self.dirty.held_back(adapter_count) {
            warn!(
                "persistence: {} waits for its stored copy; its changes are not saved, and the \
                 stored copy replaces them once a read succeeds",
                key.label()
            );
        }
    }

    fn note_held_back_banks(&self, adapter_id: u8) {
        let held = self.dirty.pending_physical_device_banks(adapter_id)
            & self.dirty.withheld_physical_device_banks(adapter_id);
        if held != 0 {
            log::warn!(
                "persistence: PD a{adapter_id} banks {held:#06x} wait for their stored copy; \
                 their changes are not saved, and the stored copy replaces them once a read \
                 succeeds"
            );
        }
    }

    fn flush_global_slice_if_dirty<T: serde::Serialize>(
        &self,
        slices: &dyn SliceStore,
        taken: bool,
        remark: impl FnOnce(),
        slice: GlobalSlice<'_>,
        snapshot: impl FnOnce(&Inner) -> T,
    ) -> bool {
        if !taken {
            return false;
        }
        let GlobalSlice { key, version, name } = slice;
        if let Err(e) = self.flush_global_slice(slices, key, version, name, snapshot) {
            self.note_flush_failure(format_args!("{name}"), &e);
            remark();
            return false;
        }
        self.persist_counters
            .flush_success_total
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }

    fn flush_cluster_placement_if_dirty(&self, slices: &dyn SliceStore) {
        let slice = GlobalSlice {
            key: SliceKey::ClusterPlacement,
            version: CLUSTER_PLACEMENT_SLICE_VERSION,
            name: "cluster_placement",
        };
        let written = self.flush_global_slice_if_dirty(
            slices,
            self.dirty.take_cluster_placement_dirty(),
            || self.dirty.mark_cluster_placement_dirty(),
            slice,
            crate::runtime::registry::cluster_placement::persistable_snapshot,
        );
        if written {
            self.spend_accept_single_lamps();
        }
    }

    fn flush_global_slice<T: serde::Serialize>(
        &self,
        slices: &dyn SliceStore,
        key: SliceKey,
        version: u32,
        name: &str,
        snapshot: impl FnOnce(&Inner) -> T,
    ) -> Result<(), StoreError> {
        let snapshot = snapshot(&self.read_inner());
        self.write_slice(slices, key, version, snapshot, name)
    }

    fn write_slice<T: serde::Serialize>(
        &self,
        slices: &dyn SliceStore,
        key: SliceKey,
        version: u32,
        data: T,
        name: &str,
    ) -> Result<(), StoreError> {
        let mut buf = self.flush_buf.lock().expect("flush buf lock");
        write_persistence_streaming(slices, key, &mut buf, &PersistenceEnvelope::new(version, data), name)
    }

    fn flush_hcl_schedules_if_dirty(&self, slices: &dyn SliceStore) {
        let taken = self.dirty.take_hcl_schedules_dirty();
        if taken {
            self.dirty.take_hcl_switches_waiting();
        }
        let slice = GlobalSlice {
            key: SliceKey::HclSchedules,
            version: HCL_SCHEDULES_SLICE_VERSION,
            name: "hcl_schedules",
        };
        self.flush_global_slice_if_dirty(
            slices,
            taken,
            || self.dirty.mark_hcl_schedules_dirty(),
            slice,
            crate::runtime::registry::hcl_schedules::persistable_snapshot,
        );
    }

    fn flush_input_devices_if_dirty(&self, slices: &dyn SliceStore) {
        if !self.dirty.take_input_devices_dirty() {
            return;
        }
        for bank in 0..INPUT_DEVICE_BANKS_U8 {
            let name = format!("input_devices_b{bank}");
            if let Err(e) = self.flush_global_slice(
                slices,
                SliceKey::InputDevices { bank },
                INPUT_DEVICES_SLICE_VERSION,
                &name,
                |inner| {
                    crate::runtime::registry::input_devices::persistable_snapshot_bank(inner, bank)
                },
            ) {
                self.note_flush_failure(format_args!("{name}"), &e);
                self.dirty.mark_input_devices_dirty();
                return;
            }
            self.persist_counters
                .flush_success_total
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    flush_global_wrappers! {
        flush_poller_settings_if_dirty =>
            take_poller_settings_dirty,
            mark_poller_settings_dirty,
            SliceKey::PollerSettings,
            POLLER_SETTINGS_SLICE_VERSION,
            "poller_settings",
            crate::runtime::registry::poller_settings::persistable_snapshot;
        flush_dali_settings_if_dirty =>
            take_dali_settings_dirty,
            mark_dali_settings_dirty,
            SliceKey::DaliSettings,
            DALI_SETTINGS_SLICE_VERSION,
            "dali_settings",
            crate::runtime::registry::dali_settings::persistable_snapshot;
        flush_redundancy_settings_if_dirty =>
            take_redundancy_settings_dirty,
            mark_redundancy_settings_dirty,
            SliceKey::RedundancySettings,
            REDUNDANCY_SETTINGS_SLICE_VERSION,
            "redundancy_settings",
            crate::runtime::registry::redundancy_settings::persistable_snapshot;
        flush_display_settings_if_dirty =>
            take_display_settings_dirty,
            mark_display_settings_dirty,
            SliceKey::DisplaySettings,
            DISPLAY_SETTINGS_SLICE_VERSION,
            "display_settings",
            crate::runtime::registry::display_settings::persistable_snapshot;
        flush_cluster_settings_if_dirty =>
            take_cluster_settings_dirty,
            mark_cluster_settings_dirty,
            SliceKey::ClusterSettings,
            CLUSTER_SETTINGS_SLICE_VERSION,
            "cluster_settings",
            crate::runtime::registry::cluster_settings::stored_snapshot;
        flush_cluster_channel_parts_if_dirty =>
            take_cluster_channel_parts_dirty,
            mark_cluster_channel_parts_dirty,
            SliceKey::ClusterChannelParts,
            CLUSTER_CHANNEL_PARTS_SLICE_VERSION,
            "cluster_channel_parts",
            crate::runtime::registry::cluster_parts::persistable_channel_parts;
        flush_cluster_scene_parts_if_dirty =>
            take_cluster_scene_parts_dirty,
            mark_cluster_scene_parts_dirty,
            SliceKey::ClusterSceneParts,
            CLUSTER_SCENE_PARTS_SLICE_VERSION,
            "cluster_scene_parts",
            crate::runtime::registry::cluster_parts::persistable_scene_parts;
        flush_cluster_channel_copies_if_dirty =>
            take_cluster_channel_copies_dirty,
            mark_cluster_channel_copies_dirty,
            SliceKey::ClusterChannelCopies,
            CLUSTER_CHANNEL_COPIES_SLICE_VERSION,
            "cluster_channel_copies",
            crate::runtime::registry::cluster_copies::persistable_channel_copies;
        flush_cluster_scene_copies_if_dirty =>
            take_cluster_scene_copies_dirty,
            mark_cluster_scene_copies_dirty,
            SliceKey::ClusterSceneCopies,
            CLUSTER_SCENE_COPIES_SLICE_VERSION,
            "cluster_scene_copies",
            crate::runtime::registry::cluster_copies::persistable_scene_copies;
        flush_ha_delivered_if_dirty =>
            take_ha_delivered_dirty,
            mark_ha_delivered_dirty,
            SliceKey::HaDelivered,
            HA_DELIVERED_SLICE_VERSION,
            "ha_delivered",
            crate::runtime::registry::ha_delivered::persistable_snapshot;
        flush_buttons_if_dirty =>
            take_buttons_dirty,
            mark_buttons_dirty,
            SliceKey::Buttons,
            BUTTONS_SLICE_VERSION,
            "buttons",
            crate::runtime::registry::buttons::persistable_snapshot;
        flush_key_actions_if_dirty =>
            take_key_actions_dirty,
            mark_key_actions_dirty,
            SliceKey::KeyActions,
            KEY_ACTIONS_SLICE_VERSION,
            "key_actions",
            crate::runtime::registry::key_actions::persistable_snapshot;
        flush_policies_if_dirty =>
            take_policies_dirty,
            mark_policies_dirty,
            SliceKey::Policies,
            POLICIES_SLICE_VERSION,
            "policies",
            crate::runtime::registry::policies::persistable_snapshot;
        flush_home_assistant_settings_if_dirty =>
            take_home_assistant_settings_dirty,
            mark_home_assistant_settings_dirty,
            SliceKey::HomeAssistantSettings,
            HOME_ASSISTANT_SETTINGS_SLICE_VERSION,
            "home_assistant_settings",
            crate::runtime::registry::home_assistant_settings::persistable_snapshot;
    }

    fn flush_scenes_if_dirty(&self, slices: &dyn SliceStore) {
        let g = self.read_inner();
        let adapter_count = g.adapters.len() as u8;
        drop(g);
        for adapter_id in 0..adapter_count {
            let dirty_mask = self.dirty.take_scenes_dirty(adapter_id);
            for scene_id in 0..SCENE_COUNT {
                if dirty_mask & (1u16 << scene_id) == 0 {
                    continue;
                }
                if let Err(e) = self.flush_scene(slices, adapter_id, scene_id) {
                    self.note_flush_failure(format_args!("scene a{adapter_id}/s{scene_id}"), &e);
                    self.dirty.mark_scene_dirty(adapter_id, scene_id);
                } else {
                    self.persist_counters
                        .flush_success_total
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    fn flush_adapters_if_dirty(&self, slices: &dyn SliceStore) {
        if !self.dirty.adapters_writable() {
            return;
        }
        if let Err(e) = self.flush_adapters(slices) {
            self.note_flush_failure(format_args!("adapters"), &e);
        } else {
            self.dirty.adapters.store(false, Ordering::Release);
            self.persist_counters
                .flush_success_total
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush_masked_slice(
        &self,
        slices: &dyn SliceStore,
        dirty_mask: u32,
        label: &str,
        flush_one: fn(&Self, &dyn SliceStore, u8) -> Result<(), StoreError>,
        remark_dirty: fn(&Self, u8),
    ) {
        if dirty_mask == 0 {
            return;
        }
        let g = self.read_inner();
        let adapter_count = g.adapters.len() as u8;
        drop(g);
        for adapter_id in 0..adapter_count {
            if dirty_mask & (1u32 << adapter_id) == 0 {
                continue;
            }
            if let Err(e) = flush_one(self, slices, adapter_id) {
                self.note_flush_failure(format_args!("{label} a{adapter_id}"), &e);
                remark_dirty(self, adapter_id);
            } else {
                self.persist_counters
                    .flush_success_total
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn flush_adapters(&self, slices: &dyn SliceStore) -> Result<(), StoreError> {
        let g = self.read_inner();
        let stream = AdaptersSliceStream { inner: &g };
        self.write_slice(slices, SliceKey::Adapters, ADAPTERS_SLICE_VERSION, stream, "adapters")
    }

    fn flush_virtual_lamps(&self, slices: &dyn SliceStore, adapter_id: u8) -> Result<(), StoreError> {
        let g = self.read_inner();
        let stream = VirtualLampsSliceStream { inner: &g, adapter_id };
        let key = SliceKey::VirtualLamps { adapter_id };
        self.write_slice(slices, key, VIRTUAL_LAMPS_SLICE_VERSION, stream, "virtual_lamps")
    }

    fn flush_groups(&self, slices: &dyn SliceStore, adapter_id: u8) -> Result<(), StoreError> {
        let g = self.read_inner();
        let stream = GroupsSliceStream { inner: &g, adapter_id };
        self.write_slice(slices, SliceKey::Groups { adapter_id }, GROUPS_SLICE_VERSION, stream, "groups")
    }

    fn flush_scene(&self, slices: &dyn SliceStore, adapter_id: u8, scene_id: u8) -> Result<(), StoreError> {
        let g = self.read_inner();
        let stream = SceneSliceStream { inner: &g, adapter_id, scene_id };
        let key = SliceKey::Scene { adapter_id, scene_id };
        self.write_slice(slices, key, SCENES_SLICE_VERSION, stream, "scene")
    }

    fn flush_physical_device_bank(
        &self,
        slices: &dyn SliceStore,
        adapter_id: u8,
        bank: u8,
    ) -> Result<(), StoreError> {
        let g = self.read_inner();
        let stream = PhysicalDevicesSliceStream { inner: &g, adapter_id, bank: Some(bank) };
        let key = SliceKey::PhysicalDeviceBank { adapter_id, bank };
        self.write_slice(slices, key, PHYSICAL_DEVICES_SLICE_VERSION, stream, "physical_device_bank")
    }

    fn decode_physical_devices(
        bytes: &[u8],
    ) -> Result<PersistablePhysicalDevicesSlice, StoreError> {
        decode_versioned_slice::<PersistablePhysicalDevicesSlice>(bytes, PHYSICAL_DEVICES_SLICE_VERSION)
            .map_err(|e| StoreError::Backend(e.to_string()))
    }

    fn decode_physical_device_bank(
        bytes: &[u8],
        adapter_id: u8,
        bank: u8,
    ) -> Result<PersistablePhysicalDevicesSlice, StoreError> {
        let slice = Self::decode_physical_devices(bytes)?;
        if let Some(stray) = slice
            .devices
            .iter()
            .find(|d| d.short_address / SliceKey::DEVICES_PER_BANK != bank)
        {
            return Err(StoreError::Backend(format!(
                "a{adapter_id}/b{bank} holds short {} - bank geometry moved under \
                 the stored bytes; the bank is not loaded",
                stray.short_address
            )));
        }
        Ok(slice)
    }
}

pub(crate) fn validate_registry_slice(key: SliceKey, bytes: &[u8]) -> Option<Result<(), StoreError>> {
    registry_kind(key).map(|kind| validate_kind(&kind, bytes))
}

fn registry_kind(key: SliceKey) -> Option<PersistenceSliceKind> {
    Some(match key {
        SliceKey::Adapters => PersistenceSliceKind::Adapters,
        SliceKey::Groups { adapter_id } => PersistenceSliceKind::Groups { adapter_id },
        SliceKey::VirtualLamps { adapter_id } => PersistenceSliceKind::VirtualLamps { adapter_id },
        SliceKey::PhysicalDevices { adapter_id } => PersistenceSliceKind::PhysicalDevices { adapter_id },
        SliceKey::PhysicalDeviceBank { adapter_id, bank } => {
            PersistenceSliceKind::PhysicalDeviceBank { adapter_id, bank }
        }
        SliceKey::Scene { adapter_id, scene_id } => PersistenceSliceKind::Scenes { adapter_id, scene_id },
        SliceKey::HclSchedules => PersistenceSliceKind::HclSchedules,
        SliceKey::PollerSettings => PersistenceSliceKind::PollerSettings,
        SliceKey::HomeAssistantSettings => PersistenceSliceKind::HomeAssistantSettings,
        SliceKey::DaliSettings => PersistenceSliceKind::DaliSettings,
        SliceKey::RedundancySettings => PersistenceSliceKind::RedundancySettings,
        SliceKey::Policies => PersistenceSliceKind::Policies,
        SliceKey::DisplaySettings => PersistenceSliceKind::DisplaySettings,
        SliceKey::ClusterSettings => PersistenceSliceKind::ClusterSettings,
        SliceKey::ClusterChannelParts => PersistenceSliceKind::ClusterChannelParts,
        SliceKey::ClusterSceneParts => PersistenceSliceKind::ClusterSceneParts,
        SliceKey::ClusterChannelCopies => PersistenceSliceKind::ClusterChannelCopies,
        SliceKey::ClusterSceneCopies => PersistenceSliceKind::ClusterSceneCopies,
        SliceKey::ClusterPlacement => PersistenceSliceKind::ClusterPlacement,
        SliceKey::HaDelivered => PersistenceSliceKind::HaDelivered,
        SliceKey::Buttons => PersistenceSliceKind::Buttons,
        SliceKey::KeyActions => PersistenceSliceKind::KeyActions,
        SliceKey::InputDevices { bank } => PersistenceSliceKind::InputDevices { bank },
        SliceKey::ControllerSettings | SliceKey::PairEdits | SliceKey::Rooms | SliceKey::Rules { .. } => return None,
    })
}

fn validate_kind(kind: &PersistenceSliceKind, bytes: &[u8]) -> Result<(), StoreError> {
    match *kind {
        PersistenceSliceKind::Adapters => decodes::<PersistableAdapterSlice>(bytes, ADAPTERS_SLICE_VERSION),
        PersistenceSliceKind::Groups { .. } => decodes::<PersistableGroupsSlice>(bytes, GROUPS_SLICE_VERSION),
        PersistenceSliceKind::VirtualLamps { .. } => {
            decodes::<PersistableVirtualLampsSlice>(bytes, VIRTUAL_LAMPS_SLICE_VERSION)
        }
        PersistenceSliceKind::PhysicalDevices { .. } => RegistryStore::decode_physical_devices(bytes).map(drop),
        PersistenceSliceKind::PhysicalDeviceBank { adapter_id, bank } => {
            RegistryStore::decode_physical_device_bank(bytes, adapter_id, bank).map(drop)
        }
        PersistenceSliceKind::Scenes { .. } => decodes::<PersistableSceneSlice>(bytes, SCENES_SLICE_VERSION),
        PersistenceSliceKind::HclSchedules => decodes::<PersistableHclSchedulesSlice>(bytes, HCL_SCHEDULES_SLICE_VERSION),
        PersistenceSliceKind::PollerSettings => {
            decode_poller_settings(bytes).map(drop)
        }
        PersistenceSliceKind::HomeAssistantSettings => {
            crate::runtime::registry::home_assistant_settings::decode_home_assistant_settings_slice(bytes)
                .map(drop)
                .map_err(|e| StoreError::Backend(e.to_string()))
        }
        PersistenceSliceKind::DaliSettings => decode_dali_settings(bytes).map(drop),
        PersistenceSliceKind::RedundancySettings => decode_redundancy_settings(bytes).map(drop),
        PersistenceSliceKind::Policies => decodes::<PersistablePoliciesSlice>(bytes, POLICIES_SLICE_VERSION),
        PersistenceSliceKind::DisplaySettings => {
            decodes::<PersistableDisplaySettingsSlice>(bytes, DISPLAY_SETTINGS_SLICE_VERSION)
        }
        PersistenceSliceKind::ClusterSettings => decode_cluster_settings(bytes).map(drop),
        PersistenceSliceKind::ClusterChannelParts => decode_channel_parts(bytes).map(drop),
        PersistenceSliceKind::ClusterSceneParts => decode_scene_parts(bytes).map(drop),
        PersistenceSliceKind::ClusterChannelCopies => decode_channel_copies(bytes).map(drop),
        PersistenceSliceKind::ClusterSceneCopies => decode_scene_copies(bytes).map(drop),
        PersistenceSliceKind::ClusterPlacement => decode_cluster_placement(bytes).map(drop),
        PersistenceSliceKind::HaDelivered => decode_ha_delivered(bytes).map(drop),
        PersistenceSliceKind::Buttons => decode_buttons(bytes).map(drop),
        PersistenceSliceKind::KeyActions => decode_key_actions(bytes).map(drop),
        PersistenceSliceKind::InputDevices { .. } => {
            decodes::<PersistableInputDevicesSlice>(bytes, INPUT_DEVICES_SLICE_VERSION)
        }
    }
}

fn decodes<T: serde::de::DeserializeOwned>(bytes: &[u8], version: u32) -> Result<(), StoreError> {
    decode_slice::<T>(bytes, version).map(drop)
}

fn decode_dali_settings(bytes: &[u8]) -> Result<PersistableDaliSettingsSlice, StoreError> {
    decode_dali_settings_slice(bytes).map_err(|e| StoreError::Backend(e.to_string()))
}

enum HydrateSink<'a> {
    Collecting {
        loaded: &'a mut PersistenceSliceList,
        defaults: &'a mut PersistenceSliceList,
        errors: &'a mut PersistenceSliceErrorList,
    },
    Counting(&'a mut HydrateCounts),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HydrateCounts {
    pub loaded: u16,
    pub defaulted: u16,
    pub errors: u16,
}

impl HydrateSink<'_> {
    fn note_loaded(&mut self, kind: PersistenceSliceKind) {
        match self {
            Self::Collecting { loaded, .. } => push_slice(loaded, kind),
            Self::Counting(counts) => counts.loaded = counts.loaded.saturating_add(1),
        }
    }

    fn note_defaulted(&mut self, kind: PersistenceSliceKind) {
        match self {
            Self::Collecting { defaults, .. } => push_slice(defaults, kind),
            Self::Counting(counts) => counts.defaulted = counts.defaulted.saturating_add(1),
        }
    }

    fn note_failed(&mut self, kind: &PersistenceSliceKind, error: impl FnOnce() -> String) {
        match self {
            Self::Collecting { errors, .. } => push_error(errors, kind, &error()),
            Self::Counting(counts) => counts.errors = counts.errors.saturating_add(1),
        }
    }
}

enum HydrateOutcome {
    Loaded,
    Defaulted,
    Failed,
}

fn hydrate_stored_slice<S>(
    store: &RegistryStore,
    slices: &dyn SliceStore,
    kind: PersistenceSliceKind,
    sink: &mut HydrateSink<'_>,
    decode: impl FnOnce(&[u8]) -> Result<S, StoreError>,
    apply: impl FnOnce(&mut Inner, &S),
) -> SlotOutcome {
    let key = key_of(&kind);
    let stored = slices.load(key);
    let outcome = hydrate_read_slot(store, kind.clone(), &key.label(), sink, stored, decode, apply);
    if outcome == SlotOutcome::Rejected {
        mark_slice_dirty(store, &kind);
    }
    store.dirty.withheld.settle(key, outcome == SlotOutcome::Unread);
    outcome
}

fn decode_slice<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    version: u32,
) -> Result<T, StoreError> {
    decode_versioned_slice::<T>(bytes, version).map_err(|e| StoreError::Backend(e.to_string()))
}

fn key_of(kind: &PersistenceSliceKind) -> SliceKey {
    match *kind {
        PersistenceSliceKind::Adapters => SliceKey::Adapters,
        PersistenceSliceKind::Groups { adapter_id } => SliceKey::Groups { adapter_id },
        PersistenceSliceKind::VirtualLamps { adapter_id } => SliceKey::VirtualLamps { adapter_id },
        PersistenceSliceKind::PhysicalDevices { adapter_id } => {
            SliceKey::PhysicalDevices { adapter_id }
        }
        PersistenceSliceKind::PhysicalDeviceBank { adapter_id, bank } => {
            SliceKey::PhysicalDeviceBank { adapter_id, bank }
        }
        PersistenceSliceKind::Scenes { adapter_id, scene_id } => {
            SliceKey::Scene { adapter_id, scene_id }
        }
        PersistenceSliceKind::HclSchedules => SliceKey::HclSchedules,
        PersistenceSliceKind::PollerSettings => SliceKey::PollerSettings,
        PersistenceSliceKind::HomeAssistantSettings => SliceKey::HomeAssistantSettings,
        PersistenceSliceKind::DaliSettings => SliceKey::DaliSettings,
        PersistenceSliceKind::RedundancySettings => SliceKey::RedundancySettings,
        PersistenceSliceKind::Policies => SliceKey::Policies,
        PersistenceSliceKind::DisplaySettings => SliceKey::DisplaySettings,
        PersistenceSliceKind::ClusterSettings => SliceKey::ClusterSettings,
        PersistenceSliceKind::ClusterChannelParts => SliceKey::ClusterChannelParts,
        PersistenceSliceKind::ClusterSceneParts => SliceKey::ClusterSceneParts,
        PersistenceSliceKind::ClusterChannelCopies => SliceKey::ClusterChannelCopies,
        PersistenceSliceKind::ClusterSceneCopies => SliceKey::ClusterSceneCopies,
        PersistenceSliceKind::ClusterPlacement => SliceKey::ClusterPlacement,
        PersistenceSliceKind::HaDelivered => SliceKey::HaDelivered,
        PersistenceSliceKind::Buttons => SliceKey::Buttons,
        PersistenceSliceKind::KeyActions => SliceKey::KeyActions,
        PersistenceSliceKind::InputDevices { bank } => SliceKey::InputDevices { bank },
    }
}

fn hydrate_slice_unmarked<S>(
    store: &RegistryStore,
    kind: PersistenceSliceKind,
    label: &str,
    sink: &mut HydrateSink<'_>,
    load: impl FnOnce() -> Result<S, StoreError>,
    apply: impl FnOnce(&mut Inner, &S),
) -> HydrateOutcome {
    match load() {
        Ok(slice) => apply_loaded_slice(store, kind, sink, |inner| apply(inner, &slice)),
        Err(StoreError::Missing) => {
            note_missing_slice(store, kind, sink);
            HydrateOutcome::Defaulted
        }
        Err(e) => {
            warn!("persistence: failed to load {label}: {e}");
            bump(&store.persist_counters.hydrate_error_total);
            note_unread_slice(kind, sink, &e);
            HydrateOutcome::Failed
        }
    }
}

fn hydrate_read_slot<S>(
    store: &RegistryStore,
    kind: PersistenceSliceKind,
    label: &str,
    sink: &mut HydrateSink<'_>,
    stored: Result<Vec<u8>, StoreError>,
    decode: impl FnOnce(&[u8]) -> Result<S, StoreError>,
    apply: impl FnOnce(&mut Inner, &S),
) -> SlotOutcome {
    let bytes = match stored {
        Ok(bytes) => bytes,
        Err(e) => return note_unloaded_slot(store, kind, label, sink, &e),
    };
    match hydrate_slice_unmarked(store, kind, label, sink, || decode(&bytes), apply) {
        HydrateOutcome::Loaded => SlotOutcome::Loaded,
        HydrateOutcome::Defaulted | HydrateOutcome::Failed => SlotOutcome::Rejected,
    }
}

fn note_unloaded_slot(
    store: &RegistryStore,
    kind: PersistenceSliceKind,
    label: &str,
    sink: &mut HydrateSink<'_>,
    e: &StoreError,
) -> SlotOutcome {
    if let StoreError::Missing = e {
        note_missing_slice(store, kind, sink);
        return SlotOutcome::Missing;
    }
    if !store.dirty.held().holds(key_of(&kind)) {
        warn!("persistence: failed to load {label}: {e}");
        bump(&store.persist_counters.hydrate_error_total);
    }
    note_unread_slice(kind, sink, e);
    SlotOutcome::Unread
}

fn apply_loaded_slice(
    store: &RegistryStore,
    kind: PersistenceSliceKind,
    sink: &mut HydrateSink<'_>,
    apply: impl FnOnce(&mut Inner),
) -> HydrateOutcome {
    apply(&mut store.write_inner());
    sink.note_loaded(kind);
    bump(&store.persist_counters.hydrate_loaded_total);
    HydrateOutcome::Loaded
}

fn note_missing_slice(store: &RegistryStore, kind: PersistenceSliceKind, sink: &mut HydrateSink<'_>) {
    sink.note_defaulted(kind);
    bump(&store.persist_counters.hydrate_default_total);
}

fn note_unread_slice(kind: PersistenceSliceKind, sink: &mut HydrateSink<'_>, e: &StoreError) {
    sink.note_failed(&kind, || e.to_string());
    sink.note_defaulted(kind);
}

fn present_shorts(inner: &Inner, adapter_id: u8) -> u64 {
    inner
        .physical_devices
        .keys()
        .filter(|(aid, _)| *aid == adapter_id)
        .fold(0, |shorts, (_, short_address)| shorts | short_bit(*short_address))
}

const PHYSICAL_DEVICE_BANKS_U8: u8 =
    dali2rust_platform::slice_store::SliceKey::PHYSICAL_DEVICE_BANKS;

const INPUT_DEVICE_BANKS_U8: u8 = SliceKey::INPUT_DEVICE_BANKS;

fn mark_slice_dirty(store: &RegistryStore, kind: &PersistenceSliceKind) {
    match *kind {
        PersistenceSliceKind::Adapters => store.dirty.mark_adapters_dirty(),
        PersistenceSliceKind::Groups { adapter_id } => store.dirty.mark_groups_dirty(adapter_id),
        PersistenceSliceKind::VirtualLamps { adapter_id } => {
            store.dirty.mark_virtual_lamps_dirty(adapter_id)
        }
        PersistenceSliceKind::PhysicalDevices { .. }
        | PersistenceSliceKind::PhysicalDeviceBank { .. } => {}
        PersistenceSliceKind::Scenes {
            adapter_id,
            scene_id,
        } => store.dirty.mark_scene_dirty(adapter_id, scene_id),
        PersistenceSliceKind::HclSchedules => store.dirty.mark_hcl_schedules_dirty(),
        PersistenceSliceKind::PollerSettings => store.dirty.mark_poller_settings_dirty(),
        PersistenceSliceKind::HomeAssistantSettings => {
            store.dirty.mark_home_assistant_settings_dirty()
        }
        PersistenceSliceKind::DaliSettings => store.dirty.mark_dali_settings_dirty(),
        PersistenceSliceKind::RedundancySettings => store.dirty.mark_redundancy_settings_dirty(),
        PersistenceSliceKind::Policies => store.dirty.mark_policies_dirty(),
        PersistenceSliceKind::DisplaySettings => store.dirty.mark_display_settings_dirty(),
        PersistenceSliceKind::ClusterSettings => store.dirty.mark_cluster_settings_dirty(),
        PersistenceSliceKind::ClusterChannelParts => store.dirty.mark_cluster_channel_parts_dirty(),
        PersistenceSliceKind::ClusterSceneParts => store.dirty.mark_cluster_scene_parts_dirty(),
        PersistenceSliceKind::ClusterChannelCopies => store.dirty.mark_cluster_channel_copies_dirty(),
        PersistenceSliceKind::ClusterSceneCopies => store.dirty.mark_cluster_scene_copies_dirty(),
        PersistenceSliceKind::ClusterPlacement => store.dirty.mark_cluster_placement_dirty(),
        PersistenceSliceKind::HaDelivered => store.dirty.mark_ha_delivered_dirty(),
        PersistenceSliceKind::Buttons => store.dirty.mark_buttons_dirty(),
        PersistenceSliceKind::KeyActions => store.dirty.mark_key_actions_dirty(),
        PersistenceSliceKind::InputDevices { .. } => store.dirty.mark_input_devices_dirty(),
    }
}

fn bump(counter: &std::sync::atomic::AtomicU32) {
    counter.fetch_add(1, Ordering::Relaxed);
}

macro_rules! hydrate_wrappers {
    (per_adapter: $(
        $name:ident($($id:ident),*) => $kind:expr, $slice:ty, $version:path, $apply:path;
    )*) => {$(
        fn $name(
            store: &RegistryStore,
            slices: &dyn SliceStore,
            $($id: u8,)*
            sink: &mut HydrateSink<'_>,
        ) -> SlotOutcome {
            hydrate_stored_slice(
                store,
                slices,
                $kind,
                sink,
                |bytes| decode_slice::<$slice>(bytes, $version),
                |inner, slice| $apply(inner, $($id,)* slice),
            )
        }
    )*};
    (global: $(
        $name:ident => $kind:expr, $label:literal, $default_log:literal, $slice:ty, $version:path,
            $apply:path;
    )*) => {
        hydrate_wrappers! { decoded: $(
            $name => $kind, $label, $default_log,
                |bytes: &[u8]| decode_slice::<$slice>(bytes, $version), $apply;
        )* }
    };
    (decoded: $(
        $name:ident => $kind:expr, $label:literal, $default_log:literal, $decode:expr, $apply:path;
    )*) => {$(
        fn $name(store: &RegistryStore, slices: &dyn SliceStore, sink: &mut HydrateSink<'_>) {
            let decode = $decode;
            match hydrate_stored_slice(store, slices, $kind, sink, decode, $apply) {
                SlotOutcome::Loaded => info!("persistence: loaded {}", $label),
                SlotOutcome::Missing => info!("persistence: {}", $default_log),
                SlotOutcome::Rejected | SlotOutcome::Unread => {}
            }
        }
    )*};
}

hydrate_wrappers! { global:
    hydrate_adapters_slice =>
        PersistenceSliceKind::Adapters,
        "adapters",
        "adapters file not found, using defaults",
        PersistableAdapterSlice,
        ADAPTERS_SLICE_VERSION,
        hydrate_adapters_inner;
    hydrate_hcl_schedules_slice =>
        PersistenceSliceKind::HclSchedules,
        "hcl schedules",
        "no hcl schedules stored",
        PersistableHclSchedulesSlice,
        HCL_SCHEDULES_SLICE_VERSION,
        crate::runtime::registry::hcl_schedules::hydrate_hcl_schedules_inner;
    hydrate_policies_slice =>
        PersistenceSliceKind::Policies,
        "policies",
        "no policies stored",
        PersistablePoliciesSlice,
        POLICIES_SLICE_VERSION,
        crate::runtime::registry::policies::hydrate_policies_inner;
    hydrate_display_settings_slice =>
        PersistenceSliceKind::DisplaySettings,
        "display settings",
        "no display settings stored",
        PersistableDisplaySettingsSlice,
        DISPLAY_SETTINGS_SLICE_VERSION,
        crate::runtime::registry::display_settings::hydrate_display_settings_inner;
}

hydrate_wrappers! { decoded:
    hydrate_ha_delivered_slice =>
        PersistenceSliceKind::HaDelivered,
        "ha delivered",
        "no ha delivered stored",
        decode_ha_delivered,
        crate::runtime::registry::ha_delivered::hydrate_ha_delivered_inner;
    hydrate_buttons_slice =>
        PersistenceSliceKind::Buttons,
        "buttons",
        "no buttons stored",
        decode_buttons,
        crate::runtime::registry::buttons::hydrate_buttons_inner;
    hydrate_key_actions_slice =>
        PersistenceSliceKind::KeyActions,
        "key actions",
        "no key actions stored",
        decode_key_actions,
        crate::runtime::registry::key_actions::hydrate_key_actions_inner;
    hydrate_redundancy_settings_slice =>
        PersistenceSliceKind::RedundancySettings,
        "redundancy settings",
        "no redundancy settings stored",
        decode_redundancy_settings,
        crate::runtime::registry::redundancy_settings::hydrate_redundancy_settings_inner;
    hydrate_poller_settings_slice =>
        PersistenceSliceKind::PollerSettings,
        "poller settings",
        "no poller settings stored",
        decode_poller_settings,
        crate::runtime::registry::poller_settings::hydrate_poller_settings_inner;
    hydrate_dali_settings_slice =>
        PersistenceSliceKind::DaliSettings,
        "dali settings",
        "no dali settings stored",
        decode_dali_settings,
        crate::runtime::registry::dali_settings::hydrate_dali_settings_inner;
    hydrate_cluster_settings_slice =>
        PersistenceSliceKind::ClusterSettings,
        "cluster settings",
        "no cluster settings stored",
        decode_cluster_settings,
        crate::runtime::registry::cluster_settings::hydrate_cluster_settings_inner;
    hydrate_cluster_channel_parts_slice =>
        PersistenceSliceKind::ClusterChannelParts,
        "cluster channel parts",
        "no cluster channel parts stored",
        decode_channel_parts,
        crate::runtime::registry::cluster_parts::hydrate_channel_parts_inner;
    hydrate_cluster_scene_parts_slice =>
        PersistenceSliceKind::ClusterSceneParts,
        "cluster scene parts",
        "no cluster scene parts stored",
        decode_scene_parts,
        crate::runtime::registry::cluster_parts::hydrate_scene_parts_inner;
    hydrate_cluster_channel_copies_slice =>
        PersistenceSliceKind::ClusterChannelCopies,
        "cluster channel copies",
        "no cluster channel copies stored",
        decode_channel_copies,
        crate::runtime::registry::cluster_copies::hydrate_channel_copies_inner;
    hydrate_cluster_scene_copies_slice =>
        PersistenceSliceKind::ClusterSceneCopies,
        "cluster scene copies",
        "no cluster scene copies stored",
        decode_scene_copies,
        crate::runtime::registry::cluster_copies::hydrate_scene_copies_inner;
}

fn hydrate_cluster_placement_slice(store: &RegistryStore, slices: &dyn SliceStore, sink: &mut HydrateSink<'_>) {
    let outcome = hydrate_stored_slice(
        store,
        slices,
        PersistenceSliceKind::ClusterPlacement,
        sink,
        decode_cluster_placement,
        crate::runtime::registry::cluster_placement::hydrate_cluster_placement_inner,
    );
    match outcome {
        SlotOutcome::Loaded => {
            info!("persistence: loaded cluster placement");
            store.settle_accept_single_lamps();
        }
        SlotOutcome::Missing | SlotOutcome::Rejected => carry_accept_single_lamps(store),
        SlotOutcome::Unread => {}
    }
}

fn carry_accept_single_lamps(store: &RegistryStore) {
    match store.carry_accept_single_lamps() {
        Carry::Carried => {
            info!("persistence: no cluster placement stored; accept_single_lamps made every lamp a cluster lamp");
        }
        Carry::Waiting => {
            info!("persistence: no cluster placement stored; accept_single_lamps waits for unread slices");
        }
        Carry::Nothing => info!("persistence: no cluster placement stored"),
    }
}

type GlobalHydrate = fn(&RegistryStore, &dyn SliceStore, &mut HydrateSink<'_>);

const LATE_GLOBAL_SLICES: [(SliceKey, GlobalHydrate); 16] = [
    (SliceKey::HclSchedules, hydrate_hcl_schedules_slice),
    (SliceKey::PollerSettings, hydrate_poller_settings_slice),
    (SliceKey::DaliSettings, hydrate_dali_settings_slice),
    (SliceKey::RedundancySettings, hydrate_redundancy_settings_slice),
    (SliceKey::Policies, hydrate_policies_slice),
    (SliceKey::HomeAssistantSettings, hydrate_home_assistant_settings_slice),
    (SliceKey::DisplaySettings, hydrate_display_settings_slice),
    (SliceKey::ClusterSettings, hydrate_cluster_settings_slice),
    (SliceKey::ClusterChannelParts, hydrate_cluster_channel_parts_slice),
    (SliceKey::ClusterSceneParts, hydrate_cluster_scene_parts_slice),
    (SliceKey::ClusterChannelCopies, hydrate_cluster_channel_copies_slice),
    (SliceKey::ClusterSceneCopies, hydrate_cluster_scene_copies_slice),
    (SliceKey::ClusterPlacement, hydrate_cluster_placement_slice),
    (SliceKey::HaDelivered, hydrate_ha_delivered_slice),
    (SliceKey::Buttons, hydrate_buttons_slice),
    (SliceKey::KeyActions, hydrate_key_actions_slice),
];

hydrate_wrappers! { per_adapter:
    hydrate_groups_slice(adapter_id) =>
        PersistenceSliceKind::Groups { adapter_id },
        PersistableGroupsSlice,
        GROUPS_SLICE_VERSION,
        hydrate_groups_inner;
    hydrate_scene_slice(adapter_id, scene_id) =>
        PersistenceSliceKind::Scenes { adapter_id, scene_id },
        PersistableSceneSlice,
        SCENES_SLICE_VERSION,
        hydrate_scene_inner;
}

fn hydrate_input_device_banks(store: &RegistryStore, slices: &dyn SliceStore, sink: &mut HydrateSink<'_>) -> bool {
    let mut stored = HashSet::new();
    let (mut whole, mut loaded, mut held_twice) = (true, false, false);
    for bank in 0..INPUT_DEVICE_BANKS_U8 {
        let outcome = hydrate_stored_slice(
            store,
            slices,
            PersistenceSliceKind::InputDevices { bank },
            sink,
            |bytes| decode_slice::<PersistableInputDevicesSlice>(bytes, INPUT_DEVICES_SLICE_VERSION),
            |inner, slice| held_twice |= hydrate_input_devices_bank_inner(inner, bank, slice, &mut stored),
        );
        whole &= matches!(outcome, SlotOutcome::Loaded | SlotOutcome::Missing);
        loaded |= outcome == SlotOutcome::Loaded;
    }
    settle_input_device_banks(store, &stored, whole && loaded, held_twice);
    whole && loaded
}

fn settle_input_device_banks(
    store: &RegistryStore,
    stored: &HashSet<(u8, u8)>,
    replaced: bool,
    held_twice: bool,
) {
    let mut inner = store.write_inner();
    if replaced {
        inner.input_devices.retain(|key, _| stored.contains(key));
    }
    let rebanked = rebank_input_devices(&mut inner, stored);
    drop(inner);
    if rebanked || held_twice {
        store.dirty.mark_input_devices_dirty();
    }
}

fn hydrate_pd_bank_slice(
    store: &RegistryStore,
    slices: &dyn SliceStore,
    adapter_id: u8,
    bank: u8,
    sink: &mut HydrateSink<'_>,
) -> SlotOutcome {
    hydrate_read_slot(
        store,
        PersistenceSliceKind::PhysicalDeviceBank { adapter_id, bank },
        &format!("PD a{adapter_id}/b{bank}"),
        sink,
        slices.load(SliceKey::PhysicalDeviceBank { adapter_id, bank }),
        |bytes| RegistryStore::decode_physical_device_bank(bytes, adapter_id, bank),
        |inner, slice| hydrate_physical_device_bank_inner(inner, adapter_id, bank, slice),
    )
}

fn hydrate_pd_slice(
    store: &RegistryStore,
    stored: Result<Vec<u8>, StoreError>,
    adapter_id: u8,
    banks: u16,
    held: u64,
    sink: &mut HydrateSink<'_>,
) -> SlotOutcome {
    hydrate_read_slot(
        store,
        PersistenceSliceKind::PhysicalDevices { adapter_id },
        &format!("PD a{adapter_id}"),
        sink,
        stored,
        |bytes| devices_of_banks(bytes, banks, held),
        |inner, slice| hydrate_physical_devices_inner(inner, adapter_id, slice),
    )
}

fn devices_of_banks(
    bytes: &[u8],
    banks: u16,
    held: u64,
) -> Result<PersistablePhysicalDevicesSlice, StoreError> {
    let mut slice = RegistryStore::decode_physical_devices(bytes)?;
    slice.devices.retain(|dev| {
        banks & bank_bit(dev.short_address) != 0 && held & short_bit(dev.short_address) == 0
    });
    Ok(slice)
}

fn hydrate_vl_slice(
    store: &RegistryStore,
    slices: &dyn SliceStore,
    adapter_id: u8,
    sink: &mut HydrateSink<'_>,
) -> SlotOutcome {
    let waiting = store.dirty.withheld_physical_device_banks(adapter_id);
    hydrate_stored_slice(
        store,
        slices,
        PersistenceSliceKind::VirtualLamps { adapter_id },
        sink,
        |bytes| decode_slice::<PersistableVirtualLampsSlice>(bytes, VIRTUAL_LAMPS_SLICE_VERSION),
        |inner, slice| hydrate_virtual_lamps_inner(inner, adapter_id, waiting, slice),
    )
}

fn hydrate_home_assistant_settings_slice(
    store: &RegistryStore,
    slices: &dyn SliceStore,
    sink: &mut HydrateSink<'_>,
) {
    let outcome = hydrate_stored_slice(
        store,
        slices,
        PersistenceSliceKind::HomeAssistantSettings,
        sink,
        |bytes| {
            crate::runtime::registry::home_assistant_settings::decode_home_assistant_settings_slice(bytes)
                .map_err(|e| StoreError::Backend(e.to_string()))
        },
        crate::runtime::registry::home_assistant_settings::hydrate_home_assistant_settings_inner,
    );
    match outcome {
        SlotOutcome::Loaded => info!("persistence: loaded home assistant settings"),
        SlotOutcome::Missing => {
            info!("persistence: no home assistant settings stored, persisting derived defaults");
            store.dirty.mark_home_assistant_settings_dirty();
        }
        SlotOutcome::Rejected | SlotOutcome::Unread => {}
    }
}

fn push_slice(list: &mut PersistenceSliceList, kind: PersistenceSliceKind) {
    list.push(kind)
        .expect("persistence slice list capacity must cover all configured adapters");
}

fn push_error(errors: &mut PersistenceSliceErrorList, kind: &PersistenceSliceKind, error: &str) {
    errors
        .push(PersistenceSliceError {
            kind: kind.clone(),
            error: fixed_text_64(error),
        })
        .expect("persistence error list capacity must cover all hydrate failures");
}

fn hydrate_adapters_inner(inner: &mut super::store::Inner, slice: &PersistableAdapterSlice) {
    for row in &slice.adapters {
        if let Some(existing) = inner.adapters.get_mut(row.adapter_id as usize) {
            existing.name = fixed_text_64(&row.name);
            existing.enabled = row.enabled;
        }
    }
}

fn binding_short_to_keep(
    inner: &super::store::Inner,
    adapter_id: u8,
    waiting_banks: u16,
    binding_short: Option<u8>,
) -> Option<u8> {
    let sa = binding_short?;
    let waiting = waiting_banks & bank_bit(sa) != 0;
    (waiting || inner.physical_devices.contains_key(&(adapter_id, sa))).then_some(sa)
}

fn hydrate_virtual_lamps_inner(
    inner: &mut super::store::Inner,
    adapter_id: u8,
    waiting_banks: u16,
    slice: &PersistableVirtualLampsSlice,
) {
    inner.lamps.retain(|&(aid, id), _| {
        aid != adapter_id || slice.lamps.iter().any(|lamp| lamp.virtual_lamp_id == id)
    });
    for lamp in &slice.lamps {
        let validated =
            binding_short_to_keep(inner, adapter_id, waiting_banks, lamp.binding_short);
        if lamp.binding_short.is_some() && validated.is_none() {
            warn!(
                "persistence: dropped orphan VL binding a{adapter_id} vl{} -> short {:?}",
                lamp.virtual_lamp_id, lamp.binding_short
            );
        }
        let entry = inner
            .lamps
            .entry((adapter_id, lamp.virtual_lamp_id))
            .or_default();
        entry.name = fixed_text_64(&lamp.name);
        entry.ha_entity_enabled = lamp.ha_entity_enabled;
        entry.binding_short = validated;
    }
}

fn hydrate_groups_inner(
    inner: &mut super::store::Inner,
    adapter_id: u8,
    slice: &PersistableGroupsSlice,
) {
    for group in &slice.groups {
        inner.groups.insert(
            (adapter_id, group.group_id),
            GroupRecord {
                name: fixed_text_64(&group.name),
                ha_entity_enabled: group.ha_entity_enabled,
            },
        );
    }
    for row in &slice.rows {
        inner.group_matrix.insert(
            (adapter_id, row.virtual_lamp_id),
            GroupMembershipRowRecord {
                desired_groups_mask: row.desired_groups_mask,
                desired_seeded: row.desired_seeded,
                desired_from_operator: row.desired_from_operator,
            },
        );
    }
}

fn hydrate_scene_inner(
    inner: &mut super::store::Inner,
    adapter_id: u8,
    scene_id: u8,
    slice: &PersistableSceneSlice,
) {
    inner.scene_matrix.retain(|&(aid, sid, _), _| aid != adapter_id || sid != scene_id);
    inner.scenes.insert(
        (adapter_id, scene_id),
        SceneRecord {
            name: fixed_text_64(&slice.name),
            ha_select_enabled: slice.ha_select_enabled,
        },
    );
    for row in &slice.rows {
        let target = row.included.then_some(dali2rust_contracts::msg::DaliSceneTargetState {
            power: row.power,
            level: row.level,
            color: row.color,
        });
        let record = SceneDesiredRowRecord {
            included: row.included,
            target,
            desired_seeded: row.desired_seeded,
            desired_from_operator: row.desired_from_operator,
        };
        if row.included || row.desired_seeded {
            inner
                .scene_matrix
                .insert((adapter_id, scene_id, row.virtual_lamp_id), record);
        }
    }
}

fn hydrate_physical_device_bank_inner(
    inner: &mut super::store::Inner,
    adapter_id: u8,
    bank: u8,
    slice: &PersistablePhysicalDevicesSlice,
) {
    inner.physical_devices.retain(|&(aid, short), _| {
        aid != adapter_id
            || short / SliceKey::DEVICES_PER_BANK != bank
            || slice.devices.iter().any(|dev| dev.short_address == short)
    });
    hydrate_physical_devices_inner(inner, adapter_id, slice);
}

fn hydrate_physical_devices_inner(
    inner: &mut super::store::Inner,
    adapter_id: u8,
    slice: &PersistablePhysicalDevicesSlice,
) {
    for dev in &slice.devices {
        let entry = inner
            .physical_devices
            .entry((adapter_id, dev.short_address))
            .or_insert_with(PhysicalDeviceRecord::new_boxed);
        entry.random_address = dev.random_address;
        entry.name = fixed_text_64(&dev.name);
        entry.notes = dev.notes.as_ref().map(|n| fixed_text_64(n));
        entry.device_type_override = dev.device_type_override;
        entry.color_mode_override = dev.color_mode_override;
        entry.device_type_discovered = dev.device_type_discovered;
        entry.color_mode_discovered = dev.color_mode_discovered;
        entry.cap_cct = dev.cap_cct;
        entry.cap_xy = dev.cap_xy;
        entry.cap_rgb = dev.cap_rgb;
        entry.tc_coolest_mirek = dev.tc_coolest_mirek;
        entry.tc_warmest_mirek = dev.tc_warmest_mirek;
        entry.dt8_auto_activation_repair = dev.dt8_auto_activation_repair;
        entry.dt8_rgbwaf_control_assert = dev.dt8_rgbwaf_control_assert;
        entry.cap_rgbwaf = dev.cap_rgbwaf;
        entry.supported_device_types = dev.supported_device_types;
        entry.attributes = dev.attributes.clone();
        entry.memory_banks = hydrate_memory_bank_records(&dev.memory_banks);
    }
}

fn hydrate_memory_bank_records(banks: &[MemoryBankSummaryView]) -> Vec<MemoryBankRecord> {
    banks
        .iter()
        .map(|bank| MemoryBankRecord {
            bank: bank.bank,
            total_bytes_read: bank.total_bytes_read,
            last_read_ms: bank.last_read_ms,
            ranges: bank
                .ranges
                .iter()
                .map(|range| MemoryBankRangeRecord {
                    start: range.start,
                    length: range.length,
                })
                .collect(),
            bytes: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use dali2rust_platform::slice_store::{SliceKey, SliceStore};

    use crate::test_support::{scan_input_device, CountingStore, ProbeStore};
    use super::{key_of, mark_slice_dirty, registry_kind, validate_registry_slice, LATE_GLOBAL_SLICES};
    use super::super::slice_table::{facts, keys_where, labels, Owner, Shape};
    use super::super::input_devices::{InputDeviceRecord, INPUT_DEVICES_PER_BANK};
    use super::super::physical_devices::PhysicalDeviceRecord;
    use super::super::scenes::SceneDesiredRowRecord;
    use super::super::store::RegistryStore;
    use super::super::virtual_lamps::VlRecord;
    use dali2rust_bsp::psram::PsramBox;

    const ADAPTER_COUNT: u8 = 2;

    fn is_device_slice(key: SliceKey) -> bool {
        matches!(key, SliceKey::PhysicalDevices { .. } | SliceKey::PhysicalDeviceBank { .. })
    }

    fn registry_slices() -> Vec<SliceKey> {
        SliceKey::every(ADAPTER_COUNT)
            .filter(|key| registry_kind(*key).is_some() && !is_device_slice(*key))
            .collect()
    }

    fn held_together(key: SliceKey, unread: SliceKey) -> bool {
        key == unread
            || matches!((key, unread), (SliceKey::InputDevices { .. }, SliceKey::InputDevices { .. }))
    }

    fn mark_every_slice_dirty(store: &RegistryStore) {
        for kind in registry_slices().into_iter().filter_map(registry_kind) {
            mark_slice_dirty(store, &kind);
        }
    }

    fn installed() -> ProbeStore {
        let slices = ProbeStore::default();
        let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        mark_every_slice_dirty(&store);
        store.flush_dirty_slices(&slices);
        for key in registry_slices() {
            assert!(slices.inner.load(key).is_ok(), "{} was not installed", key.label());
        }
        slices
    }

    fn boot_with_unread(slices: &ProbeStore, unread: SliceKey) -> RegistryStore {
        slices.fail_reads_of(Some(unread));
        let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        store.hydrate_from_store(slices, ADAPTER_COUNT);
        store
    }

    fn flush_everything(store: &RegistryStore, slices: &ProbeStore) -> Vec<SliceKey> {
        let before = slices.written().len();
        mark_every_slice_dirty(store);
        store.flush_dirty_slices(slices);
        slices.written().split_off(before)
    }

    fn unread_slices(store: &RegistryStore) -> u32 {
        store.persist_counters.unread_slices.load(Ordering::Acquire)
    }

    #[test]
    fn a_slice_whose_read_fails_is_never_written_over() {
        for unread in registry_slices() {
            let slices = installed();
            let store = boot_with_unread(&slices, unread);
            let label = unread.label();
            assert!(store.dirty.held_back(ADAPTER_COUNT).is_empty(), "{label} marked for rewrite");
            assert_eq!(unread_slices(&store), 1, "{label}");

            let written = flush_everything(&store, &slices);
            assert!(!store.dirty.any_dirty(), "{label} still counts as work");
            for key in registry_slices() {
                let expected = !held_together(key, unread);
                assert_eq!(written.contains(&key), expected, "{} with {label} unread", key.label());
            }
        }
    }

    #[test]
    fn the_registry_persists_exactly_the_slices_the_table_gives_it() {
        for key in SliceKey::every(ADAPTER_COUNT) {
            let owned = facts(key).owner == Owner::Registry;
            assert_eq!(registry_kind(key).is_some(), owned, "{}", key.label());
        }
    }

    #[test]
    fn every_single_registry_slice_but_the_adapters_hydrates_late() {
        let mut expected = keys_where(ADAPTER_COUNT, |facts| facts.owner == Owner::Registry && facts.shape == Shape::Single);
        expected.remove(&SliceKey::Adapters.label());
        assert_eq!(labels(LATE_GLOBAL_SLICES.map(|(key, _)| key)), expected);
    }

    #[test]
    fn every_registry_slice_maps_to_its_own_kind_and_back() {
        for key in SliceKey::every(ADAPTER_COUNT) {
            if let Some(kind) = registry_kind(key) {
                assert_eq!(key_of(&kind), key, "{kind:?}");
            }
        }
    }

    #[test]
    fn a_slice_that_does_not_decode_is_refused_unless_another_runtime_owns_it() {
        for key in SliceKey::every(ADAPTER_COUNT) {
            let foreign = matches!(
                key,
                SliceKey::ControllerSettings | SliceKey::PairEdits | SliceKey::Rooms | SliceKey::Rules { .. }
            );
            match validate_registry_slice(key, b"torn") {
                None => assert!(foreign, "{} has no validator", key.label()),
                Some(checked) => assert!(!foreign && checked.is_err(), "{}", key.label()),
            }
        }
    }

    fn assert_import_accepts(slices: &ProbeStore, keys: impl Iterator<Item = SliceKey>) {
        for key in keys {
            let bytes = slices.inner.load(key).expect("a written slice");
            let checked = validate_registry_slice(key, &bytes);
            assert!(matches!(checked, Some(Ok(()))), "{}: {checked:?}", key.label());
        }
    }

    #[test]
    fn a_slice_dirty_on_its_own_is_written_by_the_next_flush() {
        for key in registry_slices() {
            let kind = registry_kind(key).expect("a registry slice");
            let slices = ProbeStore::default();
            let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
            mark_slice_dirty(&store, &kind);
            assert!(store.dirty.any_dirty(), "{} dirty alone is no work", key.label());
            store.flush_dirty_slices(&slices);
            assert!(slices.written().contains(&key), "{} was not written", key.label());
        }
    }

    #[test]
    fn every_slice_a_flush_writes_passes_the_import_check() {
        assert_import_accepts(&installed(), registry_slices().into_iter());
    }

    #[test]
    fn every_device_bank_a_flush_writes_passes_the_import_check() {
        let slices = ProbeStore::default();
        let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        for adapter_id in 0..ADAPTER_COUNT {
            let record = PsramBox::new(PhysicalDeviceRecord::empty(STRAY_ID));
            store.write_inner().physical_devices.insert((adapter_id, STRAY_ID), record);
            store.dirty.mark_all_physical_devices_dirty(adapter_id);
        }
        store.flush_dirty_slices(&slices);
        let banks = SliceKey::every(ADAPTER_COUNT)
            .filter(|key| matches!(key, SliceKey::PhysicalDeviceBank { .. }));
        assert_import_accepts(&slices, banks);
    }

    #[test]
    fn input_device_banks_wait_together_because_a_bank_is_a_position_in_the_whole_list() {
        let installed_devices = u8::try_from(INPUT_DEVICES_PER_BANK + INPUT_DEVICES_PER_BANK / 2)
            .expect("a short address");
        let slices = ProbeStore::default();
        let seeded = RegistryStore::with_adapter_count(1);
        for short in 0..installed_devices {
            assert!(scan_input_device(&seeded, short), "short {short} admitted");
        }
        seeded.flush_dirty_slices(&slices);

        let store = boot_with_unread(&slices, SliceKey::InputDevices { bank: 0 });
        flush_everything(&store, &slices);

        slices.fail_reads_of(None);
        let rebooted = RegistryStore::with_adapter_count(1);
        rebooted.hydrate_from_store(&slices, 1);
        assert_eq!(rebooted.read_inner().input_devices.len(), usize::from(installed_devices));
    }

    #[test]
    fn a_new_input_device_leaves_the_persisted_ones_whole_when_a_bank_write_fails() {
        let slices = ProbeStore::default();
        let store = RegistryStore::with_adapter_count(1);
        let persisted = 1..=u8::try_from(INPUT_DEVICES_PER_BANK + 1).expect("a short address");
        for short in persisted.clone() {
            assert!(scan_input_device(&store, short), "short {short} admitted");
        }
        store.flush_dirty_slices(&slices);

        assert!(scan_input_device(&store, 0), "short 0 admitted");
        slices.refuse_writes_to(Some(SliceKey::InputDevices { bank: 1 }));
        store.flush_dirty_slices(&slices);

        let rebooted = RegistryStore::with_adapter_count(1);
        rebooted.hydrate_from_store(&slices, 1);
        let inner = rebooted.read_inner();
        let lost: Vec<u8> =
            persisted.filter(|short| !inner.input_devices.contains_key(&(0, *short))).collect();
        assert!(lost.is_empty(), "persisted devices lost after the failed flush: {lost:?}");
    }

    #[test]
    fn a_withheld_settings_slice_keeps_the_flush_debounce() {
        let slices = installed();
        let store = boot_with_unread(&slices, SliceKey::PollerSettings);
        store.dirty.mark_poller_settings_dirty();
        assert!(!store.dirty.deliberate_config_write(), "nothing deliberate can be written");
        store.dirty.mark_hcl_schedules_dirty();
        assert!(store.dirty.deliberate_config_write());
    }

    #[test]
    fn a_reload_that_reads_the_slice_lets_the_next_flush_write_it() {
        let unread = SliceKey::VirtualLamps { adapter_id: 0 };
        let slices = installed();
        let store = boot_with_unread(&slices, unread);

        slices.fail_reads_of(None);
        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        assert_eq!(unread_slices(&store), 0);
        assert!(flush_everything(&store, &slices).contains(&unread));
    }

    fn read_held_again(store: &RegistryStore, slices: &ProbeStore) -> Vec<SliceKey> {
        slices.take_loaded();
        let (held, snapshot) = store.held_snapshot(slices, ADAPTER_COUNT).expect("a held slice");
        store.hydrate_counts_of(&snapshot, ADAPTER_COUNT, held);
        slices.take_loaded()
    }

    #[test]
    fn a_slice_whose_read_failed_is_read_again_alone_and_the_next_flush_writes_it() {
        for unread in registry_slices() {
            let slices = installed();
            let store = boot_with_unread(&slices, unread);
            let label = unread.label();
            let errors = hydrate_errors(&store);
            read_held_again(&store, &slices);
            assert_eq!(unread_slices(&store), 1, "{label} settled while its read still fails");
            assert_eq!(hydrate_errors(&store), errors, "a retry of {label} counted a new error");

            slices.fail_reads_of(None);
            let family: Vec<SliceKey> =
                registry_slices().into_iter().filter(|key| held_together(*key, unread)).collect();
            assert_eq!(read_held_again(&store, &slices), family, "{label} read beside others");
            assert_eq!(unread_slices(&store), 0, "{label}");
            assert!(!store.dirty.any_dirty(), "reading {label} again marked another slice");
            assert!(flush_everything(&store, &slices).contains(&unread), "{label} was not written");
        }
    }

    fn hydrate_errors(store: &RegistryStore) -> u32 {
        store.persist_counters.hydrate_error_total.load(Ordering::Acquire)
    }

    fn adapter_name(store: &RegistryStore) -> String {
        let row = store.adapter_row_name_enabled(0);
        row.map(|(name, _)| name.as_str().to_string()).unwrap_or_default()
    }

    fn rename_adapter(store: &RegistryStore, slices: &ProbeStore, name: &str) {
        assert!(store.apply_adapter_settings_from_command(0, PATCH_NAME, Some(name), true));
        store.flush_dirty_slices(slices);
    }

    const PATCH_NAME: u8 = dali2rust_contracts::msg::AdapterSettingsUpdateCommand::PATCH_NAME;

    #[test]
    fn the_stored_copy_replaces_a_change_made_while_its_slice_was_unread() {
        let slices = installed();
        rename_adapter(&RegistryStore::with_adapter_count(ADAPTER_COUNT), &slices, "Stored Name");
        let store = boot_with_unread(&slices, SliceKey::Adapters);
        rename_adapter(&store, &slices, "Unsaved Name");

        slices.fail_reads_of(None);
        read_held_again(&store, &slices);
        assert_eq!(adapter_name(&store), "Stored Name", "the change made against defaults won");
        rename_adapter(&store, &slices, "Saved Name");
        let rebooted = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        rebooted.hydrate_from_store(&slices, ADAPTER_COUNT);
        assert_eq!(adapter_name(&rebooted), "Saved Name");
    }

    const BOUND_SHORT: u8 = 4;
    const ORPHAN_SHORT: u8 = 6;
    const WAITING_BANK: SliceKey = SliceKey::PhysicalDeviceBank { adapter_id: 0, bank: 1 };

    fn bindings(store: &RegistryStore) -> [Option<u8>; 2] {
        let inner = store.read_inner();
        let binding = |id| inner.lamps.get(&(0, id)).and_then(|lamp: &VlRecord| lamp.binding_short);
        [binding(BOUND_SHORT), binding(ORPHAN_SHORT)]
    }

    fn installed_with_bindings() -> ProbeStore {
        let slices = ProbeStore::default();
        let source = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        let mut inner = source.write_inner();
        let device = PsramBox::new(PhysicalDeviceRecord::empty(BOUND_SHORT));
        inner.physical_devices.insert((0, BOUND_SHORT), device);
        for short in [BOUND_SHORT, ORPHAN_SHORT] {
            let lamp = VlRecord { binding_short: Some(short), ..VlRecord::default() };
            inner.lamps.insert((0, short), lamp);
        }
        drop(inner);
        source.dirty.mark_all_physical_devices_dirty(0);
        source.dirty.mark_virtual_lamps_dirty(0);
        source.flush_dirty_slices(&slices);
        slices
    }

    #[test]
    fn a_device_bank_read_again_drops_only_the_bindings_its_devices_do_not_back() {
        let slices = installed_with_bindings();
        let store = boot_with_unread(&slices, WAITING_BANK);
        let bound = [Some(BOUND_SHORT), Some(ORPHAN_SHORT)];
        assert_eq!(bindings(&store), bound, "a waiting bank keeps its bindings");

        slices.fail_reads_of(None);
        read_held_again(&store, &slices);
        assert_eq!(unread_slices(&store), 0);
        assert_eq!(bindings(&store), [Some(BOUND_SHORT), None], "the bank settled");
    }

    fn replaced_by_reading_again(
        store: &RegistryStore,
        slices: &ProbeStore,
    ) -> super::super::replaced_slices::ReplacedEntities {
        let watch = store.watch_reload(&[], ADAPTER_COUNT);
        read_held_again(store, slices);
        store.replaced_entities(watch)
    }

    const MADE_WHILE_HELD: u8 = 11;

    fn ids(ids: &[u8]) -> u64 {
        ids.iter().fold(0, |mask, id| mask | (1u64 << id))
    }

    #[test]
    fn a_settled_bank_names_its_device_and_the_lamp_whose_binding_it_dropped() {
        let slices = installed_with_bindings();
        let store = boot_with_unread(&slices, WAITING_BANK);
        slices.fail_reads_of(None);
        let replaced = replaced_by_reading_again(&store, &slices);
        assert_eq!(replaced.devices_of(0), ids(&[BOUND_SHORT]));
        assert_eq!(replaced.lamps_of(0), ids(&[BOUND_SHORT, ORPHAN_SHORT]));
    }

    #[test]
    fn a_settled_lamp_slice_names_the_lamp_it_dropped_as_well_as_the_ones_it_holds() {
        let slices = installed_with_bindings();
        let store = boot_with_unread(&slices, SliceKey::VirtualLamps { adapter_id: 0 });
        store.write_inner().lamps.insert((0, MADE_WHILE_HELD), VlRecord::default());
        slices.fail_reads_of(None);
        let replaced = replaced_by_reading_again(&store, &slices);
        assert_eq!(replaced.lamps_of(0), ids(&[BOUND_SHORT, ORPHAN_SHORT, MADE_WHILE_HELD]));
    }

    #[test]
    fn a_waiting_device_bank_counts_one_error_however_often_it_is_retried() {
        let slices = installed_with_bindings();
        let store = boot_with_unread(&slices, WAITING_BANK);
        let errors = hydrate_errors(&store);
        read_held_again(&store, &slices);
        assert_eq!(unread_slices(&store), 1, "the bank settled while its read still fails");
        assert_eq!(hydrate_errors(&store), errors, "a retry of the bank counted a new error");
    }

    #[test]
    fn each_input_device_bank_that_fails_at_boot_counts_its_own_error() {
        let slices = installed();
        let failing = [SliceKey::InputDevices { bank: 0 }, SliceKey::InputDevices { bank: 2 }];
        slices.fail_reads_of_each(&failing);
        let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        assert_eq!(hydrate_errors(&store), 2, "a second bank failing at boot was not counted");
        read_held_again(&store, &slices);
        assert_eq!(hydrate_errors(&store), 2, "a retry of the banks counted a new error");
    }

    #[test]
    fn a_slice_that_still_cannot_be_read_names_nothing() {
        let slices = installed_with_bindings();
        let store = boot_with_unread(&slices, SliceKey::VirtualLamps { adapter_id: 0 });
        let replaced = replaced_by_reading_again(&store, &slices);
        assert_eq!(replaced, Default::default(), "a slice still waiting replaced nothing");
    }

    fn hold_records_the_store_lacks(store: &RegistryStore) {
        let mut inner = store.write_inner();
        inner.lamps.insert((0, STRAY_ID), VlRecord::default());
        inner.scene_matrix.insert((0, 0, STRAY_ID), SceneDesiredRowRecord::default());
        inner.input_devices.insert((0, STRAY_ID), InputDeviceRecord::empty(0, STRAY_ID));
    }

    fn stray_records(store: &RegistryStore) -> [bool; 3] {
        let inner = store.read_inner();
        [
            inner.lamps.contains_key(&(0, STRAY_ID)),
            inner.scene_matrix.contains_key(&(0, 0, STRAY_ID)),
            inner.input_devices.contains_key(&(0, STRAY_ID)),
        ]
    }

    const STRAY_ID: u8 = 9;

    #[test]
    fn a_reload_leaves_only_the_records_each_loaded_slice_holds() {
        let slices = installed();
        let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        hold_records_the_store_lacks(&store);

        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        assert_eq!(stray_records(&store), [false; 3], "lamp, scene row, input device");
    }

    #[test]
    fn a_reload_keeps_the_records_of_a_slice_it_could_not_read() {
        let slices = installed();
        let store = RegistryStore::with_adapter_count(ADAPTER_COUNT);
        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        hold_records_the_store_lacks(&store);

        slices.fail_reads_of(Some(SliceKey::VirtualLamps { adapter_id: 0 }));
        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        assert_eq!(stray_records(&store), [true, false, false]);
        slices.fail_reads_of(Some(SliceKey::InputDevices { bank: 2 }));
        hold_records_the_store_lacks(&store);
        store.hydrate_from_store(&slices, ADAPTER_COUNT);
        assert!(stray_records(&store)[2], "one unread bank holds the whole list");
    }

    #[test]
    fn a_flush_writes_only_the_dirty_slices() {
        let slices = CountingStore::default();
        let store = RegistryStore::with_adapter_count(1);

        store.dirty.mark_physical_device_dirty(0, 3);
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.write_count(), 1);
        assert_eq!(slices.inner.labels(), vec!["a0/physical_devices_b0"]);

        store.dirty.mark_physical_device_dirty(0, 40);
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.write_count(), 2);
        assert!(slices.inner.labels().contains(&"a0/physical_devices_b10".to_string()));

        store.dirty.mark_all_physical_devices_dirty(0);
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.write_count(), 18);

        store.dirty.mark_virtual_lamps_dirty(0);
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.write_count(), 19);

        store.flush_dirty_slices(&slices);
        assert_eq!(slices.write_count(), 19);
    }
}
