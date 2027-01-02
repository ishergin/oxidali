use std::sync::{Mutex, PoisonError};

use dali2rust_bsp::package_region::REGION_BYTES;
use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_platform::slice_store::StoreError;

const ERASED: u8 = 0xFF;
const CRC32_POLYNOMIAL: u32 = 0xEDB8_8320;

struct Cells {
    bytes: Vec<u8>,
    power_left: Option<usize>,
    fatal_erase: Option<FatalErase>,
}

struct FatalErase {
    whole_before: usize,
    erased_bytes: usize,
}

pub struct NorFlash(Mutex<Cells>);

impl Default for NorFlash {
    fn default() -> Self {
        Self::of_bytes(REGION_BYTES)
    }
}

impl Cells {
    fn range(&self, offset: u32, len: usize) -> Result<core::ops::Range<usize>, StoreError> {
        let range = offset as usize..offset as usize + len;
        if range.end <= self.bytes.len() { Ok(range) } else { Err(StoreError::Backend("past the device".into())) }
    }

    fn erased_of(&mut self, wanted: usize) -> usize {
        if self.power_left == Some(0) {
            return 0;
        }
        match self.fatal_erase.as_mut() {
            Some(FatalErase { whole_before: 0, erased_bytes }) => {
                let erased = (*erased_bytes).min(wanted - 1);
                self.power_left = Some(0);
                erased
            }
            Some(erase) => {
                erase.whole_before -= 1;
                wanted
            }
            None => wanted,
        }
    }

    fn spend(&mut self, wanted: usize) -> usize {
        let Some(left) = self.power_left.as_mut() else { return wanted };
        let spent = wanted.min(*left);
        *left -= spent;
        spent
    }
}

fn power_verdict(spent: usize, wanted: usize) -> Result<(), StoreError> {
    if spent == wanted { Ok(()) } else { Err(StoreError::Backend("the power went away".into())) }
}

impl NorFlash {
    pub fn of_bytes(bytes: u32) -> Self {
        Self(Mutex::new(Cells { bytes: vec![ERASED; bytes as usize], power_left: None, fatal_erase: None }))
    }

    fn cells(&self) -> std::sync::MutexGuard<'_, Cells> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn cut_the_power_after(&self, written_bytes: usize) {
        self.cells().power_left = Some(written_bytes);
    }

    pub fn cut_the_power_inside_an_erase(&self, whole_before: usize, erased_bytes: usize) {
        self.cells().fatal_erase = Some(FatalErase { whole_before, erased_bytes });
    }

    pub fn restore_the_power(&self) {
        let mut cells = self.cells();
        (cells.power_left, cells.fatal_erase) = (None, None);
    }

    pub fn flip_a_bit(&self, offset: u32) {
        self.cells().bytes[offset as usize] ^= 1;
    }
}

impl RawFlash for NorFlash {
    fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        let cells = self.cells();
        let range = cells.range(offset, buf.len())?;
        buf.copy_from_slice(&cells.bytes[range]);
        Ok(())
    }

    fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
        let mut cells = self.cells();
        let range = cells.range(offset, bytes.len())?;
        let spent = cells.spend(bytes.len());
        for (cell, byte) in cells.bytes[range].iter_mut().zip(&bytes[..spent]) {
            *cell &= byte;
        }
        power_verdict(spent, bytes.len())
    }

    fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError> {
        let mut cells = self.cells();
        let range = cells.range(offset, len as usize)?;
        let wanted = range.len();
        let erased = cells.erased_of(wanted);
        cells.bytes[range].iter_mut().take(erased).for_each(|cell| *cell = ERASED);
        power_verdict(erased, wanted)
    }

    fn crc32(&self, seed: u32, bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!seed, |crc, byte| {
            (0..u8::BITS).fold(crc ^ u32::from(*byte), |crc, _| (crc >> 1) ^ (CRC32_POLYNOMIAL * (crc & 1)))
        })
    }
}
