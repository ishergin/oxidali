use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_domain::dali::dev105::{FirmwareBlockReadPort, BLOCK_BYTES_MAX};
use dali2rust_platform::firmware::MaintenanceHold;
use dali2rust_platform::slice_store::StoreError;

use crate::package::{PackageId, Serial};
use crate::record::{Journal, UpdateRecord};
use crate::store::PackageStore;
use crate::transfer::Pace;

const NO_REGION: &str = "no flash region for the button firmware";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub record: UpdateRecord,
    pub pace: Pace,
}

impl Progress {
    fn looks_like(&self, other: &Self) -> bool {
        let seen = |progress: &Self| (progress.record.phase, progress.record.percent(), progress.pace.seconds_left().is_some());
        let same_update = self.record.operation_key == other.record.operation_key;
        same_update && seen(self) == seen(other) && self.record.buttons == other.record.buttons
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateOrder {
    pub operation_key: String,
    pub package: PackageId,
    pub buttons: Vec<(u8, Serial)>,
}

pub struct ButtonUpdates {
    pub package: PackageStore,
    order: Mutex<Option<UpdateOrder>>,
    progress: Mutex<Option<Progress>>,
    journal: Mutex<Journal>,
    hold: Arc<MaintenanceHold>,
}

fn lock<T>(cell: &Mutex<T>) -> MutexGuard<'_, T> {
    cell.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ButtonUpdates {
    #[must_use]
    pub fn open(flash: Option<Arc<dyn RawFlash>>) -> Self {
        let flash = flash.unwrap_or_else(|| Arc::new(NoRegion));
        let (journal, found) = Journal::open(Arc::clone(&flash));
        let updates = Self {
            package: PackageStore::open(flash),
            order: Mutex::new(None),
            progress: Mutex::new(None),
            journal: Mutex::new(journal),
            hold: Arc::default(),
        };
        if let Some(record) = found {
            updates.show(Progress { record, pace: Pace::default() });
        }
        updates
    }

    #[must_use]
    pub const fn hold(&self) -> &Arc<MaintenanceHold> {
        &self.hold
    }

    pub fn place_order(&self, order: UpdateOrder) {
        *lock(&self.order) = Some(order);
    }

    pub(crate) fn take_the_order(&self, operation_key: &str) -> Option<UpdateOrder> {
        lock(&self.order).take_if(|order| order.operation_key == operation_key)
    }

    #[must_use]
    pub fn progress(&self) -> Option<Progress> {
        lock(&self.progress).clone()
    }

    #[must_use]
    pub fn unfinished(&self) -> Option<UpdateRecord> {
        self.progress().map(|progress| progress.record).filter(|record| record.phase.is_running())
    }

    pub(crate) fn show(&self, progress: Progress) -> bool {
        if progress.record.holds_the_bus() {
            self.hold.engage();
        } else {
            self.hold.release();
        }
        let mut shown = lock(&self.progress);
        let moved = shown.as_ref().is_none_or(|before| !before.looks_like(&progress));
        *shown = Some(progress);
        moved
    }

    pub(crate) fn close_the_session(&self) {
        if let Some(progress) = lock(&self.progress).as_mut() {
            progress.record.session_open = false;
        }
    }

    pub(crate) fn cancel(&self) {
        let cancelled = lock(&self.progress).as_mut().map(|progress| {
            progress.record.cancelled = true;
            progress.record.clone()
        });
        if let Some(record) = cancelled {
            self.keep(&record);
        }
    }

    pub(crate) fn keep(&self, record: &UpdateRecord) {
        if let Err(error) = lock(&self.journal).write(record) {
            log::warn!("button update: the checkpoint is not kept: {error}");
        }
    }
}

impl FirmwareBlockReadPort for ButtonUpdates {
    fn read_block(&self, registry_adapter_id: u8, block: u32, out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize> {
        self.package.read_block(registry_adapter_id, block, out)
    }
}

struct NoRegion;

impl RawFlash for NoRegion {
    fn read(&self, _offset: u32, _buf: &mut [u8]) -> Result<(), StoreError> {
        Err(StoreError::Backend(NO_REGION.into()))
    }

    fn write(&self, _offset: u32, _bytes: &[u8]) -> Result<(), StoreError> {
        Err(StoreError::Backend(NO_REGION.into()))
    }

    fn erase(&self, _offset: u32, _len: u32) -> Result<(), StoreError> {
        Err(StoreError::Backend(NO_REGION.into()))
    }

    fn crc32(&self, seed: u32, _bytes: &[u8]) -> u32 {
        seed
    }
}
