use std::sync::Arc;

use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};
use dali2rust_registry_runtime::{
    CopyRefusal, ForeignSliceOwner, ImportStageRefusal, RefusedCopy, RegistryStore, StagedSlice,
};
use dali2rust_views::http::redundancy_state as rs;
use dali2rust_views::http::config_transfer::{ExportRefusal, ImportRefusal, SliceManifestEntry, SliceVersion};

#[derive(Clone)]
pub(crate) struct TransferSeams {
    pub slices: Option<Arc<dyn dali2rust_platform::slice_store::SliceStore>>,
    pub adapter_count: u8,
    pub persisted: Arc<dali2rust_redundancy_runtime::PersistedConfigMark>,
}

pub(crate) struct ForeignSliceBridge {
    slices: Arc<dyn SliceStore>,
    wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
}

impl ForeignSliceBridge {
    pub(crate) fn new(
        slices: Arc<dyn SliceStore>,
        wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    ) -> Self {
        Self { slices, wall_clock }
    }
}

impl ForeignSliceOwner for ForeignSliceBridge {
    fn validate(&self, key: SliceKey, bytes: &[u8]) -> Result<(), String> {
        match key {
            SliceKey::ControllerSettings => dali2rust_registry_runtime::validate_settings_slice(bytes),
            SliceKey::Rules { bank } => dali2rust_rules_runtime::runtime::persistence::validate_bank(bank, bytes)
                .map_err(str::to_string),
            SliceKey::Rooms => dali2rust_rooms_runtime::validate_rooms_slice(bytes),
            other => Err(format!("no owner reads {}", other.label())),
        }
    }

    fn imported(&self, key: SliceKey) {
        if key == SliceKey::ControllerSettings {
            dali2rust_registry_runtime::hydrate_timezone(self.wall_clock.as_ref(), self.slices.as_ref());
        }
    }
}

fn manifest_entries(
    store: &RegistryStore,
    transfer: &TransferSeams,
) -> Vec<SliceManifestEntry> {
    let edits = &transfer.persisted.edits;
    let Some(slices) = transfer.slices.as_ref() else {
        return Vec::new();
    };
    store
        .slice_manifest(slices.as_ref(), transfer.adapter_count)
        .into_iter()
        .map(|row| edits.manifest_row(row.name, (row.bytes, row.crc32)))
        .collect()
}

pub(crate) struct SliceTransferBridge {
    store: Arc<RegistryStore>,
    transfer: TransferSeams,
}

impl SliceTransferBridge {
    pub(crate) fn new(store: Arc<RegistryStore>, transfer: TransferSeams) -> Self {
        Self { store, transfer }
    }

    fn key(&self, name: &str) -> Option<SliceKey> {
        dali2rust_registry_runtime::slice_key_from_name(name, self.transfer.adapter_count)
    }

    fn accepted_key(&self, name: &str) -> Option<SliceKey> {
        self.transfer.slices.as_ref()?;
        self.key(name)
    }

    fn staged(&self, slice: dali2rust_redundancy_runtime::PulledSlice) -> Option<StagedSlice> {
        let key = self.accepted_key(&slice.name)?;
        Some(StagedSlice { key, bytes: slice.bytes })
    }
}

impl dali2rust_views::http::config_transfer::ConfigTransferPort for SliceTransferBridge {
    fn slice_manifest(&self) -> Vec<SliceManifestEntry> {
        manifest_entries(&self.store, &self.transfer)
    }

    fn export_slice(&self, name: &str) -> Result<Vec<u8>, ExportRefusal> {
        let stored = self.transfer.slices.as_ref().zip(self.key(name));
        let (slices, key) = stored.ok_or(ExportRefusal::NoSuchSlice)?;
        let bytes = self.store.export_slice(slices.as_ref(), key).map_err(|error| match error {
            StoreError::Missing => ExportRefusal::NoSuchSlice,
            _ => ExportRefusal::Unreadable,
        })?;
        self.transfer.persisted.edits.note_served(name, &bytes);
        Ok(bytes)
    }

    fn stage_import(
        &self,
        workflow: u64,
        name: &str,
        bytes: &[u8],
    ) -> Result<(), ImportRefusal> {
        if self.transfer.slices.is_none() {
            return Err(ImportRefusal::PersistenceDisabled);
        }
        let key = self.key(name).ok_or(ImportRefusal::UnknownSlice)?;
        let staged = vec![StagedSlice { key, bytes: bytes.to_vec() }];
        self.store
            .stage_import(workflow, staged)
            .map_err(|ImportStageRefusal::Busy| ImportRefusal::ImportBusy)
    }

    fn discard_import(&self, workflow: u64) {
        self.store.discard_import(workflow);
    }
}

impl dali2rust_redundancy_runtime::ReplicationSink for SliceTransferBridge {
    fn local_digests(&self) -> Vec<dali2rust_redundancy_runtime::SliceDigest> {
        manifest_entries(&self.store, &self.transfer)
            .into_iter()
            .map(dali2rust_redundancy_runtime::SliceDigest::from)
            .collect()
    }

    fn accepts(&self, name: &str) -> bool {
        self.accepted_key(name).is_some()
    }

    fn family(&self, name: &str) -> String {
        self.key(name).map_or_else(|| name.to_string(), |key| key.family().label())
    }

    fn stage(&self, pulled: Vec<dali2rust_redundancy_runtime::PulledSlice>) -> bool {
        let stored = |over: SliceVersion| (over.bytes, over.crc32);
        let over = pulled.iter().map(|slice| Some((self.accepted_key(&slice.name)?, slice.over.map(stored)))).collect();
        let staged: Option<Vec<StagedSlice>> =
            pulled.into_iter().map(|slice| self.staged(slice)).collect();
        staged.zip(over).is_some_and(|(staged, over)| {
            self.store
                .stage_import_over(dali2rust_contracts::CORRELATION_NONE, staged, over)
                .is_ok()
        })
    }

    fn discard_staged(&self) {
        self.store.discard_import(dali2rust_contracts::CORRELATION_NONE);
    }

    fn refused(&self) -> Vec<rs::RefusedSliceDto> {
        refused_copies(&self.store)
    }

    fn keep_refused_among(&self, offered: &[dali2rust_redundancy_runtime::SliceDigest]) {
        let named = |copy: &RefusedCopy, row: &dali2rust_redundancy_runtime::SliceDigest| {
            row.name == copy.key.label() && (row.bytes, row.crc32) == (Some(copy.version.0), copy.version.1)
        };
        self.store.keep_refused_copies(|copy| offered.iter().any(|row| named(copy, row)));
    }
}

pub(super) fn refused_copies(store: &RegistryStore) -> Vec<rs::RefusedSliceDto> {
    let row = |copy: RefusedCopy| rs::RefusedSliceDto {
        slice: copy.key.label(),
        version: SliceVersion { bytes: copy.version.0, crc32: copy.version.1 },
        why: match copy.why {
            CopyRefusal::Unreadable => rs::RefusalReason::Unreadable,
            CopyRefusal::DeviceUnknown => rs::RefusalReason::DeviceUnknown,
            CopyRefusal::DeviceInUse => rs::RefusalReason::DeviceInUse,
        },
    };
    store.refused_copies().into_iter().map(row).collect()
}

pub(crate) struct OwnWritesBridge(pub Arc<RegistryStore>);

impl dali2rust_redundancy_runtime::OwnWritesPort for OwnWritesBridge {
    fn stands_by(&self) -> bool {
        self.0.stands_by()
    }

    fn writes_in_the_lead(&self) -> bool {
        self.0.writes_in_the_lead()
    }

    fn a_user_changed(&self, key: SliceKey) -> bool {
        self.0.a_user_changed(key)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dali2rust_bsp::slice_store_files::InMemorySliceStore;
    use dali2rust_platform::slice_store::{SliceKey, SliceStore};
    use dali2rust_redundancy_runtime::{PulledSlice, ReplicationSink};
    use dali2rust_registry_runtime::{RegistryStore, StagedSlice};
    use dali2rust_test_support::write_slice;
    use dali2rust_views::http::config_transfer::ConfigTransferPort;

    use super::{SliceTransferBridge, TransferSeams};

    const ADAPTERS: u8 = 1;
    const KNOWN_SLICE: &str = "poller_settings";
    const OTHER_KNOWN_SLICE: &str = "hcl_schedules";
    const SLICE_BYTES: [u8; 3] = [1, 2, 3];
    const SLICE_BYTES_CRC32: u32 = 0x55BC_801D;
    const UNKNOWN_SLICE: &str = "no_such_slice";
    const OTHER_WORKFLOW: u64 = 77;

    fn seams(slices: Option<Arc<dyn SliceStore>>) -> TransferSeams {
        TransferSeams { slices, adapter_count: ADAPTERS, persisted: Arc::default() }
    }

    fn sink_over(slices: Option<Arc<dyn SliceStore>>) -> (SliceTransferBridge, Arc<RegistryStore>) {
        let store = Arc::new(RegistryStore::with_adapter_count(ADAPTERS));
        (SliceTransferBridge::new(Arc::clone(&store), seams(slices)), store)
    }

    fn pulled(name: &str) -> PulledSlice {
        PulledSlice { name: name.to_string(), bytes: SLICE_BYTES.to_vec(), over: None }
    }

    fn store_is_free_for_a_stage(store: &RegistryStore) -> bool {
        let probe = StagedSlice { key: SliceKey::PollerSettings, bytes: Vec::new() };
        let free = store.stage_import(OTHER_WORKFLOW, vec![probe]).is_ok();
        store.discard_import(OTHER_WORKFLOW);
        free
    }

    #[test]
    fn a_pulled_set_holding_a_name_accepts_would_refuse_stages_nothing() {
        let slices: Arc<dyn SliceStore> = Arc::new(InMemorySliceStore::new());
        let (sink, store) = sink_over(Some(slices));
        assert!(sink.accepts(KNOWN_SLICE));
        assert!(!sink.accepts(UNKNOWN_SLICE));

        assert!(!sink.stage(vec![pulled(KNOWN_SLICE), pulled(UNKNOWN_SLICE)]));

        assert!(store_is_free_for_a_stage(&store), "the known slice was not staged beside the unknown one");
    }

    #[test]
    fn what_accepts_approves_is_staged_and_holds_the_stage_until_discarded() {
        let slices: Arc<dyn SliceStore> = Arc::new(InMemorySliceStore::new());
        let (sink, store) = sink_over(Some(slices));

        assert!(sink.stage(vec![pulled(KNOWN_SLICE), pulled(OTHER_KNOWN_SLICE)]));
        assert!(!store_is_free_for_a_stage(&store));
        sink.discard_staged();
        assert!(store_is_free_for_a_stage(&store));
    }

    #[test]
    fn a_sink_without_slice_storage_accepts_and_stages_nothing() {
        let (sink, store) = sink_over(None);
        assert!(!sink.accepts(KNOWN_SLICE));
        assert!(sink.local_digests().is_empty());

        assert!(!sink.stage(vec![pulled(KNOWN_SLICE)]));

        assert!(store_is_free_for_a_stage(&store));
    }

    #[test]
    fn the_replication_digests_are_the_manifest_the_transfer_port_serves() {
        let backing = Arc::new(InMemorySliceStore::new());
        write_slice(&*backing, SliceKey::PollerSettings, &SLICE_BYTES);
        let slices: Arc<dyn SliceStore> = backing;
        let (sink, store) = sink_over(Some(Arc::clone(&slices)));
        let transfer = SliceTransferBridge::new(store, seams(Some(slices)));

        let digests = sink.local_digests();
        let served = transfer.slice_manifest();
        let digest_of = |name: &str| digests.iter().find(|d| d.name == name).map(|d| (d.bytes, d.crc32));
        let served_of = |name: &str| served.iter().find(|row| row.name == name).map(|row| (row.bytes, row.crc32));

        let written = Some((Some(SLICE_BYTES.len()), SLICE_BYTES_CRC32));
        assert_eq!(served_of(KNOWN_SLICE), written, "the port serves the written length and its CRC-32");
        assert_eq!(digest_of(KNOWN_SLICE), written, "the digest names the same written slice");
        let never_written = Some((None, 0));
        assert_eq!(served_of(OTHER_KNOWN_SLICE), never_written, "a slice never written has no bytes");
        assert_eq!(digest_of(OTHER_KNOWN_SLICE), never_written, "and no digest of bytes");
        assert_eq!((served_of(UNKNOWN_SLICE), digest_of(UNKNOWN_SLICE)), (None, None));
    }
}
