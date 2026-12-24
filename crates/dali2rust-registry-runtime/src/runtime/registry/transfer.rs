use std::sync::atomic::Ordering;

use dali2rust_platform::slice_store::{InMemorySlices, SliceKey, SliceStore, StoreError};

use super::import_stage::{CopyRefusal, RefusedCopy, StagedSlice, StoredVersion};
use super::persistence::validate_registry_slice;
use super::store::RegistryStore;
use super::withheld_slices::HeldSlices;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceManifestRow {
    pub key: SliceKey,
    pub name: String,
    pub bytes: Option<usize>,
    pub crc32: u32,
}

#[must_use]
pub fn transferable_slices(adapter_count: u8) -> Vec<SliceKey> {
    let mut keys = vec![
        SliceKey::ControllerSettings,
        SliceKey::HclSchedules,
        SliceKey::PollerSettings,
    ];
    keys.push(SliceKey::Policies);
    keys.push(SliceKey::HomeAssistantSettings);
    keys.push(SliceKey::ClusterSettings);
    keys.push(SliceKey::ClusterChannelParts);
    keys.push(SliceKey::ClusterSceneParts);
    keys.push(SliceKey::ClusterChannelCopies);
    keys.push(SliceKey::ClusterSceneCopies);
    keys.push(SliceKey::ClusterPlacement);
    for bank in 0..SliceKey::INPUT_DEVICE_BANKS {
        keys.push(SliceKey::InputDevices { bank });
    }
    keys.push(SliceKey::Buttons);
    keys.push(SliceKey::KeyActions);
    for bank in 0..SliceKey::RULES_BANKS {
        keys.push(SliceKey::Rules { bank });
    }
    for adapter_id in 0..adapter_count {
        for bank in 0..SliceKey::PHYSICAL_DEVICE_BANKS {
            keys.push(SliceKey::PhysicalDeviceBank { adapter_id, bank });
        }
        keys.push(SliceKey::PhysicalDevices { adapter_id });
        keys.push(SliceKey::Groups { adapter_id });
        keys.push(SliceKey::VirtualLamps { adapter_id });
        for scene_id in 0..16u8 {
            keys.push(SliceKey::Scene {
                adapter_id,
                scene_id,
            });
        }
    }
    keys
}

#[must_use]
pub fn slice_key_from_name(name: &str, adapter_count: u8) -> Option<SliceKey> {
    transferable_slices(adapter_count)
        .into_iter()
        .find(|key| key.label() == name)
}

impl RegistryStore {
    pub fn slice_manifest(&self, slices: &dyn SliceStore, adapter_count: u8) -> Vec<SliceManifestRow> {
        transferable_slices(adapter_count)
            .into_iter()
            .map(|key| {
                let blob = slices.load(key).ok();
                SliceManifestRow {
                    key,
                    name: key.label(),
                    bytes: blob.as_ref().map(Vec::len),
                    crc32: blob
                        .as_deref()
                        .map_or(0, dali2rust_platform::http_fetch::crc32),
                }
            })
            .collect()
    }

    pub fn stored_version(&self, slices: &dyn SliceStore, key: SliceKey) -> Option<StoredVersion> {
        Some(version_of(&slices.load(key).ok()?))
    }

    pub fn export_slice(&self, slices: &dyn SliceStore, key: SliceKey) -> Option<Vec<u8>> {
        slices.load(key).ok()
    }
}

pub trait ForeignSliceOwner: Send + Sync {
    fn validate(&self, key: SliceKey, bytes: &[u8]) -> Result<(), String>;
    fn imported(&self, key: SliceKey);
}

pub struct RegistryOwnedOnly;

impl ForeignSliceOwner for RegistryOwnedOnly {
    fn validate(&self, key: SliceKey, _bytes: &[u8]) -> Result<(), String> {
        Err(format!("no owner reads {}", key.label()))
    }

    fn imported(&self, _key: SliceKey) {}
}

#[derive(Debug)]
pub enum ImportWriteFailure {
    FirmwareWriteOpen,
    Store { written: usize, error: StoreError },
}

impl RegistryStore {
    pub fn keep_decodable(
        &self,
        staged: Vec<StagedSlice>,
        foreign: &dyn ForeignSliceOwner,
    ) -> (Vec<StagedSlice>, u32) {
        let broken: Vec<SliceKey> = staged
            .iter()
            .filter(|slice| !decodes(slice, foreign))
            .map(|slice| slice.key)
            .collect();
        let (refused, decodable): (Vec<_>, Vec<_>) = staged
            .into_iter()
            .partition(|slice| broken.iter().any(|key| key.family() == slice.key.family()));
        let undecodable = u32::try_from(broken.len()).unwrap_or(u32::MAX);
        self.persist_counters.hydrate_error_total.fetch_add(undecodable, Ordering::Relaxed);
        (decodable, u32::try_from(refused.len()).unwrap_or(u32::MAX))
    }

    pub(crate) fn keep_what_fits(
        &self,
        staged: Vec<StagedSlice>,
        foreign: &dyn ForeignSliceOwner,
    ) -> (Vec<StagedSlice>, u32) {
        let offered: Vec<(SliceKey, StoredVersion)> =
            staged.iter().map(|slice| (slice.key, version_of(&slice.bytes))).collect();
        let (readable, _) = self.keep_decodable(staged, foreign);
        let read: Vec<SliceKey> = readable.iter().map(|slice| slice.key).collect();
        let fitting = self.keep_referred(readable);
        let refused = offered.iter().filter(|(key, _)| !fitting.iter().any(|slice| slice.key == *key));
        let refused: Vec<RefusedCopy> = refused
            .map(|(key, version)| RefusedCopy { key: *key, version: *version, why: why_refused(read.contains(key)) })
            .collect();
        let count = u32::try_from(refused.len()).unwrap_or(u32::MAX);
        self.refused_copies.judged(&offered, refused);
        (fitting, count)
    }

    fn keep_referred(&self, mut staged: Vec<StagedSlice>) -> Vec<StagedSlice> {
        if self.stands_by() {
            return staged;
        }
        let dangling = self.copies_that_would_dangle(&staged);
        dangling.iter().for_each(|key| log::warn!("registry: {} from the peer waits: the devices differ", key.label()));
        staged.retain(|slice| !dangling.contains(&slice.key.family()));
        staged
    }

    pub fn write_staged(
        &self,
        slices: &dyn SliceStore,
        staged: &[StagedSlice],
    ) -> Result<(), ImportWriteFailure> {
        if dali2rust_platform::flash_gate::firmware_write_open() {
            return Err(ImportWriteFailure::FirmwareWriteOpen);
        }
        for (written, slice) in staged.iter().enumerate() {
            write_slice_bytes(slices, slice).map_err(|error| {
                log::warn!("registry: writing imported {} failed: {error}", slice.key.label());
                ImportWriteFailure::Store { written, error }
            })?;
        }
        Ok(())
    }

    pub(crate) fn reload_snapshot(
        &self,
        slices: &dyn SliceStore,
        written: &[SliceKey],
        adapter_count: u8,
    ) -> (HeldSlices, InMemorySlices) {
        let reading = HeldSlices::read_after_writing(written).with(self.dirty.held());
        (reading, InMemorySlices::snapshot_of(slices, reading.keys(adapter_count)))
    }

    pub(crate) fn reload_would_drop_unsaved(&self, written: &[SliceKey], adapter_count: u8) -> bool {
        let mut read = HeldSlices::read_after_writing(written).keys(adapter_count);
        read.any(|key| !matches!(key, SliceKey::PhysicalDevices { .. }) && self.dirty.unflushed(key))
    }

    pub fn withhold_until_read(&self, written: &[SliceKey], adapter_count: u8) {
        for key in HeldSlices::read_after_writing(written).keys(adapter_count) {
            match key {
                SliceKey::PhysicalDeviceBank { adapter_id, bank } => {
                    self.dirty.settle_physical_device_banks(adapter_id, 0, 1 << bank);
                }
                other => self.dirty.withheld.settle(other, true),
            }
        }
        self.persist_counters.hydrate_error_total.fetch_add(1, Ordering::Relaxed);
        self.persist_counters
            .unread_slices
            .store(self.unread_slices(adapter_count), Ordering::Relaxed);
    }
}

fn version_of(bytes: &[u8]) -> StoredVersion {
    (bytes.len(), dali2rust_platform::http_fetch::crc32(bytes))
}

fn why_refused(decoded: bool) -> CopyRefusal {
    if decoded {
        CopyRefusal::DevicesDiffer
    } else {
        CopyRefusal::Unreadable
    }
}

fn decodes(slice: &StagedSlice, foreign: &dyn ForeignSliceOwner) -> bool {
    let checked = match validate_registry_slice(slice.key, &slice.bytes) {
        Some(checked) => checked.map_err(|e| e.to_string()),
        None => foreign.validate(slice.key, &slice.bytes),
    };
    if let Err(why) = &checked {
        log::warn!("registry: import of {} refused: {why}", slice.key.label());
    }
    checked.is_ok()
}

fn write_slice_bytes(slices: &dyn SliceStore, slice: &StagedSlice) -> Result<(), StoreError> {
    let mut session = slices.begin_write(slice.key)?;
    if let Err(e) = session.append(&slice.bytes) {
        session.abort();
        return Err(e);
    }
    session.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unsaved_slice_the_reload_reads_refuses_an_import() {
        let store = RegistryStore::with_adapter_count(1);
        store.dirty.mark_physical_device_banks_dirty(0, 1 << 7);
        let bank = |bank| [SliceKey::PhysicalDeviceBank { adapter_id: 0, bank }];
        assert!(!store.reload_would_drop_unsaved(&bank(3), 1), "another bank's unsaved change refused it");
        assert!(store.reload_would_drop_unsaved(&bank(7), 1));
        assert!(store.reload_would_drop_unsaved(&[SliceKey::PhysicalDevices { adapter_id: 0 }], 1));
        store.dirty.mark_virtual_lamps_dirty(0);
        assert!(store.reload_would_drop_unsaved(&bank(3), 1), "the bank's reload re-reads the lamps it binds");
        assert!(!store.reload_would_drop_unsaved(&[SliceKey::PollerSettings], 1));
    }

    #[test]
    fn a_bank_family_is_refused_whole_when_one_of_its_banks_does_not_decode() {
        let store = RegistryStore::with_adapter_count(1);
        let empty_bank = super::super::persistence_slices::encode_persistence_blob(
            &super::super::persistence_slices::PersistenceEnvelope::new(
                super::super::persistence_slices::INPUT_DEVICES_SLICE_VERSION,
                super::super::input_devices::PersistableInputDevicesSlice::default(),
            ),
        )
        .expect("encode bank");
        let staged = vec![
            StagedSlice { key: SliceKey::InputDevices { bank: 0 }, bytes: empty_bank.clone() },
            StagedSlice { key: SliceKey::InputDevices { bank: 1 }, bytes: b"torn".to_vec() },
            StagedSlice { key: SliceKey::InputDevices { bank: 2 }, bytes: empty_bank },
        ];
        let (kept, refused) = store.keep_decodable(staged, &RegistryOwnedOnly);
        assert!(kept.is_empty(), "a bank is a position in one list; half a list is no list");
        assert_eq!(refused, 3);
        assert_eq!(
            store.persist_counters.hydrate_error_total.load(Ordering::Relaxed),
            1,
            "only the bank that did not decode is an error"
        );

        let staged = vec![
            StagedSlice { key: SliceKey::Rules { bank: 0 }, bytes: b"rule".to_vec() },
            StagedSlice { key: SliceKey::Rules { bank: 3 }, bytes: b"torn".to_vec() },
            StagedSlice { key: SliceKey::PollerSettings, bytes: b"x".to_vec() },
        ];
        let (kept, _) = store.keep_decodable(staged, &RulesTextOnly);
        assert!(kept.is_empty(), "rules text without its manifest would read as torn");
    }

    fn lamp_bound_to_an_unknown_device() -> StagedSlice {
        let key = SliceKey::VirtualLamps { adapter_id: 0 };
        let source = RegistryStore::with_adapter_count(1);
        source.write_inner().lamps.entry((0, 1)).or_default().binding_short = Some(20);
        source.dirty.mark_virtual_lamps_dirty(0);
        let slices = dali2rust_bsp::slice_store_files::InMemorySliceStore::new();
        source.flush_dirty_slices(&slices);
        StagedSlice { key, bytes: slices.load(key).expect("lamps") }
    }

    #[test]
    fn what_a_copy_was_refused_for_is_kept_until_the_slice_is_judged_again() {
        let store = RegistryStore::with_adapter_count(1);
        let lamps = lamp_bound_to_an_unknown_device();
        let torn = StagedSlice { key: SliceKey::PollerSettings, bytes: b"torn".to_vec() };
        let refusal = |slice: &StagedSlice, why| RefusedCopy { key: slice.key, version: version_of(&slice.bytes), why };
        let refused = [refusal(&lamps, CopyRefusal::DevicesDiffer), refusal(&torn, CopyRefusal::Unreadable)];
        let (kept, count) = store.keep_what_fits(vec![lamps.clone(), torn], &RegistryOwnedOnly);
        assert_eq!((kept.len(), count, store.refused_copies()), (0, 2, refused.to_vec()));

        store.seed_discovered_dt8(20, None);
        let (kept, count) = store.keep_what_fits(vec![lamps], &RegistryOwnedOnly);
        assert_eq!((kept.len(), count, store.refused_copies()), (1, 0, refused[1..].to_vec()));
    }

    #[test]
    fn a_standby_holds_the_primarys_copy_as_it_is() {
        let store = RegistryStore::with_adapter_count(1);
        store.write_inner().redundancy_settings.standby_role = true;
        store.follow_the_lead();
        let (kept, count) = store.keep_what_fits(vec![lamp_bound_to_an_unknown_device()], &RegistryOwnedOnly);
        assert_eq!((kept.len(), count), (1, 0));
    }

    struct RulesTextOnly;

    impl ForeignSliceOwner for RulesTextOnly {
        fn validate(&self, key: SliceKey, _bytes: &[u8]) -> Result<(), String> {
            match key {
                SliceKey::Rules { bank: 0 } => Ok(()),
                other => Err(other.label()),
            }
        }

        fn imported(&self, _key: SliceKey) {}
    }

    #[test]
    fn a_slice_written_but_not_reloaded_is_held_from_the_flush_until_a_read() {
        let slices = dali2rust_bsp::slice_store_files::InMemorySliceStore::new();
        let store = RegistryStore::with_adapter_count(1);
        let imported = [StagedSlice { key: SliceKey::Policies, bytes: b"imported".to_vec() }];
        store.write_staged(&slices, &imported).expect("write");
        store.withhold_until_read(&[SliceKey::Policies], 1);
        assert_eq!(store.persist_counters.unread_slices.load(Ordering::Relaxed), 1);

        store.dirty.mark_policies_dirty();
        store.flush_dirty_slices(&slices);
        assert_eq!(slices.load(SliceKey::Policies).expect("slice"), b"imported");
    }

    #[test]
    fn an_import_reload_also_reads_a_slice_a_failed_read_withheld() {
        let slices = crate::test_support::ProbeStore::default();
        slices.fail_reads_of(Some(SliceKey::Policies));
        let store = RegistryStore::with_adapter_count(1);
        store.hydrate_from_store(&slices, 1);
        assert_eq!(store.unread_slices(1), 1);
        slices.fail_reads_of(None);
        let source = dali2rust_bsp::slice_store_files::InMemorySliceStore::new();
        store.dirty.mark_poller_settings_dirty();
        store.flush_dirty_slices(&source);
        let bytes = source.load(SliceKey::PollerSettings).expect("poller settings");
        store.write_staged(&slices, &[StagedSlice { key: SliceKey::PollerSettings, bytes }]).expect("written");
        let (reading, snapshot) = store.reload_snapshot(&slices, &[SliceKey::PollerSettings], 1);
        store.hydrate_counts_of(&snapshot, 1, reading);
        assert_eq!(store.unread_slices(1), 0, "the withheld slice was read with the import");
    }

    #[test]
    fn the_per_unit_slices_are_never_transferred() {
        let keys = transferable_slices(1);
        assert!(!keys.contains(&SliceKey::DaliSettings));
        assert!(!keys.contains(&SliceKey::RedundancySettings));
        assert!(!keys.contains(&SliceKey::Adapters));
        assert!(!keys.contains(&SliceKey::DisplaySettings));
        assert_eq!(keys.first(), Some(&SliceKey::ControllerSettings));
        assert!(keys.contains(&SliceKey::HomeAssistantSettings));
    }


    #[test]
    fn physical_devices_come_before_the_bindings_that_depend_on_them() {
        let keys = transferable_slices(1);
        let last_bank = keys
            .iter()
            .rposition(|k| matches!(k, SliceKey::PhysicalDeviceBank { .. }))
            .expect("physical device banks");
        let pd = keys
            .iter()
            .position(|k| matches!(k, SliceKey::PhysicalDevices { .. }))
            .expect("physical devices");
        let vl = keys
            .iter()
            .position(|k| matches!(k, SliceKey::VirtualLamps { .. }))
            .expect("virtual lamps");
        assert!(
            last_bank < pd,
            "the banks arrive before the whole-adapter slot, so its reload finds them loaded"
        );
        assert!(pd < vl, "physical devices must hydrate first");
    }

    #[test]
    fn a_name_round_trips_to_its_key() {
        for key in transferable_slices(2) {
            assert_eq!(slice_key_from_name(&key.label(), 2), Some(key));
        }
    }

    #[test]
    fn a_name_outside_the_transferable_set_resolves_to_nothing() {
        assert_eq!(slice_key_from_name("dali_settings", 1), None);
        assert_eq!(slice_key_from_name("display_settings", 1), None);
        assert_eq!(slice_key_from_name("nonsense", 1), None);
    }

    #[test]
    fn every_adapter_gets_its_own_scene_block() {
        assert_eq!(
            transferable_slices(2).len(),
            transferable_slices(1).len() + 35
        );
    }
}
