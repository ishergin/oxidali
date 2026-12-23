use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_domain::dali::dev105::{FirmwareBlockReadPort, BLOCK_BYTES_MAX};
use dali2rust_platform::firmware::MaintenanceHold;
use dali2rust_platform::slice_store::StoreError;

use crate::record::{Journal, Phase, UpdateRecord};
use crate::store::PackageStore;
use crate::transfer::Pace;

const NO_REGION: &str = "no flash region for the button firmware";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub record: UpdateRecord,
    pub pace: Pace,
}

impl Progress {
    #[must_use]
    pub fn percent(&self) -> u32 {
        let pages = self.record.pages.max(1);
        (pages - self.pace.blocks_left.min(pages)) * 100 / pages
    }

    fn looks_like(&self, other: &Self) -> bool {
        let seen = |progress: &Self| (progress.record.phase, progress.percent());
        seen(self) == seen(other) && self.record.buttons == other.record.buttons
    }
}

pub struct ButtonUpdates {
    pub package: PackageStore,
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
            progress: Mutex::new(None),
            journal: Mutex::new(journal),
            hold: Arc::default(),
        };
        if let Some(record) = found {
            let blocks_left = (record.pages + 1).saturating_sub(record.next_block);
            updates.show(Progress { record, pace: Pace { blocks_left, block_ms: 0 } });
        }
        updates
    }

    #[must_use]
    pub const fn hold(&self) -> &Arc<MaintenanceHold> {
        &self.hold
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
        if progress.record.phase == Phase::Sending {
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
            progress.record.session_left_open = false;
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
