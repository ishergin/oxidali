use std::sync::atomic::{AtomicU32, Ordering};

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_contracts::msg::{
    Dali103ScanProgressEvent, DaliInputEventObservedEvent, InputEventKind, PollerSettingsUpdateCommand,
};
use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};

use crate::runtime::registry::RegistryStore;

pub(crate) fn scan_input_device(store: &RegistryStore, short_address: u8) -> bool {
    let progress = Dali103ScanProgressEvent {
        registry_adapter_id: 0,
        short_address,
        presence_unproven: false,
        instance_count: 1,
        device_capabilities: None,
        device_status: None,
        version_number: None,
    };
    store.apply_input_scan_progress(&progress, 0)
}

pub(crate) fn input_event(registry_adapter_id: u8, short_address: u8) -> DaliInputEventObservedEvent {
    DaliInputEventObservedEvent {
        registry_adapter_id,
        scheme: 2,
        short_address: Some(short_address),
        device_group: None,
        instance_group: None,
        instance_number: Some(0),
        instance_type: None,
        event_info: 2,
        typed: InputEventKind::Generic,
        typed_value: 0,
        observed_at_ms: 0,
        observed_at_mono_ms: 0,
        heard_passive: false,
    }
}

pub(crate) fn button_watch_patch(button_watch: bool) -> PollerSettingsUpdateCommand {
    PollerSettingsUpdateCommand {
        patch_mask: PollerSettingsUpdateCommand::PATCH_BUTTON_WATCH,
        enabled: true,
        interval_ms: 0,
        attribute_groups_mask: 0,
        include_dt8_color: false,
        skip_unbound_virtual_lamps: false,
        include_energy: true,
        include_diagnostics: true,
        power_cycle_watch: true,
        button_watch,
    }
}

#[derive(Default)]
pub(crate) struct CountingStore {
    pub(crate) inner: InMemorySliceStore,
    writes: AtomicU32,
    bytes: AtomicU32,
}

impl CountingStore {
    pub(crate) fn write_count(&self) -> u32 {
        self.writes.load(Ordering::Acquire)
    }

    pub(crate) fn bytes_written(&self) -> u32 {
        self.bytes.load(Ordering::Acquire)
    }
}

impl SliceStore for CountingStore {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        self.inner.load(key)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        self.writes.fetch_add(1, Ordering::AcqRel);
        Ok(Box::new(CountingSession {
            inner: self.inner.begin_write(key)?,
            bytes: &self.bytes,
        }))
    }
}

struct CountingSession<'a> {
    inner: Box<dyn SliceWriteSession + 'a>,
    bytes: &'a AtomicU32,
}

impl SliceWriteSession for CountingSession<'_> {
    fn append(&mut self, chunk: &[u8]) -> Result<(), StoreError> {
        self.bytes
            .fetch_add(u32::try_from(chunk.len()).unwrap_or(u32::MAX), Ordering::AcqRel);
        self.inner.append(chunk)
    }

    fn commit(self: Box<Self>) -> Result<(), StoreError> {
        self.inner.commit()
    }

    fn abort(self: Box<Self>) {
        self.inner.abort();
    }
}

#[derive(Default)]
pub(crate) struct ProbeStore {
    pub(crate) inner: InMemorySliceStore,
    refused_write: std::sync::Mutex<Option<SliceKey>>,
    failing_read: std::sync::Mutex<Vec<SliceKey>>,
    legacy_reads: std::sync::atomic::AtomicU32,
    written: std::sync::Mutex<Vec<SliceKey>>,
    loaded: std::sync::Mutex<Vec<SliceKey>>,
}

impl ProbeStore {
    pub(crate) fn refuse_writes_to(&self, key: Option<SliceKey>) {
        *self.refused_write.lock().expect("refusal lock") = key;
    }

    pub(crate) fn fail_reads_of(&self, key: Option<SliceKey>) {
        self.fail_reads_of_each(key.as_slice());
    }

    pub(crate) fn fail_reads_of_each(&self, keys: &[SliceKey]) {
        *self.failing_read.lock().expect("failing read lock") = keys.to_vec();
    }

    pub(crate) fn written(&self) -> Vec<SliceKey> {
        self.written.lock().expect("written lock").clone()
    }

    pub(crate) fn take_loaded(&self) -> Vec<SliceKey> {
        std::mem::take(&mut *self.loaded.lock().expect("loaded lock"))
    }

    pub(crate) fn banks_written(&self) -> Vec<SliceKey> {
        let written = self.written().into_iter();
        written.filter(|key| matches!(key, SliceKey::PhysicalDeviceBank { .. })).collect()
    }

    pub(crate) fn costs(&self) -> (usize, u32) {
        let reads = self.legacy_reads.load(std::sync::atomic::Ordering::Acquire);
        (self.written().len(), reads)
    }
}

impl SliceStore for ProbeStore {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        if matches!(key, SliceKey::PhysicalDevices { .. }) {
            self.legacy_reads.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        self.loaded.lock().expect("loaded lock").push(key);
        if self.failing_read.lock().expect("failing read lock").contains(&key) {
            return Err(StoreError::Backend("read failed".to_string()));
        }
        self.inner.load(key)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        if *self.refused_write.lock().expect("refusal lock") == Some(key) {
            return Err(StoreError::Backend("no space".to_string()));
        }
        self.written.lock().expect("written lock").push(key);
        self.inner.begin_write(key)
    }
}
