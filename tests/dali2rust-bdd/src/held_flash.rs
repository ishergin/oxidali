use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use dali2rust_adapters::ButtonFirmwareOptions;
use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_domain::dali::dev105::BLOCK_BYTES_MAX;
use dali2rust_platform::slice_store::StoreError;
use dali2rust_test_support::{NorFlash, SkippingClock};

const CUT: &str = "the controller is gone";
const SOMEWHERE_IN_THE_PACKAGE: u32 = 5_000;

#[derive(Default)]
struct Gate {
    pages_left: Option<u32>,
    waits: bool,
    cut: bool,
}

#[derive(Default)]
struct HeldFlash {
    cells: Arc<NorFlash>,
    gate: Mutex<Gate>,
    moved: Condvar,
}

impl HeldFlash {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Gate)) {
        change(&mut self.gate());
        self.moved.notify_all();
    }

    fn pass_a_page(&self) -> Result<(), StoreError> {
        let mut gate = self.gate();
        while gate.pages_left == Some(0) && !gate.cut {
            gate.waits = true;
            gate = self.moved.wait(gate).unwrap_or_else(PoisonError::into_inner);
        }
        gate.waits = false;
        gate.pages_left = gate.pages_left.map(|left| left.saturating_sub(1));
        if gate.cut { Err(StoreError::Backend(CUT.into())) } else { Ok(()) }
    }
}

impl RawFlash for HeldFlash {
    fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        if buf.len() == BLOCK_BYTES_MAX {
            self.pass_a_page()?;
        }
        self.cells.read(offset, buf)
    }

    fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
        self.cells.write(offset, bytes)
    }

    fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError> {
        self.cells.erase(offset, len)
    }

    fn crc32(&self, seed: u32, bytes: &[u8]) -> u32 {
        self.cells.crc32(seed, bytes)
    }
}

#[derive(Default)]
pub struct ButtonStorage {
    held: Arc<HeldFlash>,
    pub clock: Arc<SkippingClock>,
}

impl std::fmt::Debug for ButtonStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ButtonStorage").finish_non_exhaustive()
    }
}

impl ButtonStorage {
    pub fn options(&self) -> ButtonFirmwareOptions {
        ButtonFirmwareOptions { flash: Some(Arc::clone(&self.held) as _), clock: Some(Arc::clone(&self.clock) as _) }
    }

    pub fn hold_at_page(&self, page: u32) {
        self.held.change(|gate| gate.pages_left = Some(page - 1));
    }

    pub fn holds(&self) -> bool {
        self.held.gate().waits
    }

    pub fn release(&self) {
        self.held.change(|gate| gate.pages_left = None);
    }

    pub fn decay(&self) {
        self.held.cells.flip_a_bit(SOMEWHERE_IN_THE_PACKAGE);
    }

    pub fn leave_the_controller(&mut self) {
        self.held.change(|gate| gate.cut = true);
        self.held = Arc::new(HeldFlash { cells: Arc::clone(&self.held.cells), ..HeldFlash::default() });
    }
}
