use dali2rust_platform::slice_store::StoreError;

use crate::slice_layout::{LAYOUT_BYTES, SECTOR_BYTES};
use crate::slice_store_core::RawFlash;

const TAIL_SECTORS: u32 = 32;

pub const TAIL_BYTES: u32 = TAIL_SECTORS * SECTOR_BYTES;

pub struct PartitionTail<F> {
    flash: F,
    base: u32,
}

fn refused(what: &str) -> StoreError {
    StoreError::Backend(format!("partition tail: {what}"))
}

fn tail_base(partition_bytes: u32) -> Option<u32> {
    partition_bytes.checked_sub(TAIL_BYTES).filter(|base| *base >= LAYOUT_BYTES && base % SECTOR_BYTES == 0)
}

impl<F> PartitionTail<F> {
    pub fn at_the_end_of(flash: F, partition_bytes: u32) -> Result<Self, StoreError> {
        let base = tail_base(partition_bytes).ok_or_else(|| {
            refused(&format!("{partition_bytes} B hold the slices up to {LAYOUT_BYTES} B and no {TAIL_BYTES} B after them"))
        })?;
        Ok(Self { flash, base })
    }

    #[must_use]
    pub const fn base(&self) -> u32 {
        self.base
    }

    fn place(&self, offset: u32, len: usize) -> Result<u32, StoreError> {
        let inside = u32::try_from(len).ok().and_then(|len| offset.checked_add(len)).is_some_and(|end| end <= TAIL_BYTES);
        if inside { Ok(self.base + offset) } else { Err(refused("outside the region")) }
    }
}

impl<F: RawFlash> RawFlash for PartitionTail<F> {
    fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        self.flash.read(self.place(offset, buf.len())?, buf)
    }

    fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
        self.flash.write(self.place(offset, bytes.len())?, bytes)
    }

    fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError> {
        self.flash.erase(self.place(offset, len as usize)?, len)
    }

    fn crc32(&self, seed: u32, bytes: &[u8]) -> u32 {
        self.flash.crc32(seed, bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const PARTITIONS: &str = include_str!("../../../partitions-p4.csv");
    const PARTITIONS_WITH_PHY_INIT: &str = "\
nvs,      data, nvs,     ,        0x10000,
phy_init, data, phy,     ,        0x1000,
otadata,  data, ota,     0x1A000, 0x2000,
ota_0,    app,  ota_0,   0x20000, 6144K,
ota_1,    app,  ota_1,   0x620000, 6144K,
storage,  data, undefined, 0xC20000, 0x400000,
";

    #[derive(Default)]
    struct Touched(Mutex<Vec<(u32, u32)>>);

    impl Touched {
        fn note(&self, offset: u32, len: usize) -> Result<(), StoreError> {
            self.0.lock().unwrap().push((offset, offset + len as u32));
            Ok(())
        }
    }

    impl RawFlash for Touched {
        fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError> {
            self.note(offset, buf.len())
        }

        fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
            self.note(offset, bytes.len())
        }

        fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError> {
            self.note(offset, len as usize)
        }

        fn crc32(&self, seed: u32, _bytes: &[u8]) -> u32 {
            seed
        }
    }

    fn storage(table: &str) -> (u32, u32) {
        let row = table.lines().find(|line| line.starts_with("storage,")).expect("a storage row");
        let number = |at: usize| {
            let text = row.split(',').nth(at).expect("a column").trim().trim_start_matches("0x");
            u32::from_str_radix(text, 16).expect("a hexadecimal number")
        };
        (number(3), number(4))
    }

    #[test]
    fn neither_partition_table_in_use_lets_the_tail_reach_a_slice() {
        for table in [PARTITIONS, PARTITIONS_WITH_PHY_INIT] {
            let (offset, bytes) = storage(table);
            let tail = PartitionTail::at_the_end_of(Touched::default(), bytes).expect("room for the tail");
            assert!(tail.base() >= LAYOUT_BYTES, "the tail at {} is inside the slices", tail.base());
            assert_eq!(tail.base() + TAIL_BYTES, bytes, "the tail is not at the end");
            assert_eq!(offset % SECTOR_BYTES, 0);
        }
        assert_eq!(storage(PARTITIONS), storage(PARTITIONS_WITH_PHY_INIT), "storage moved");
    }

    #[test]
    fn a_partition_whose_slices_reach_the_tail_is_refused_at_start() {
        let tail = |bytes| PartitionTail::at_the_end_of(Touched::default(), bytes);
        assert!(tail(LAYOUT_BYTES + TAIL_BYTES).is_ok());
        for bytes in [0, TAIL_BYTES - 1, LAYOUT_BYTES, LAYOUT_BYTES + TAIL_BYTES - SECTOR_BYTES, u32::MAX] {
            assert!(tail(bytes).is_err(), "{bytes} B were taken");
        }
    }

    #[test]
    fn nothing_outside_the_tail_is_read_written_or_erased() {
        let tail = PartitionTail::at_the_end_of(Touched::default(), LAYOUT_BYTES + TAIL_BYTES).expect("a tail");
        assert!(tail.write(TAIL_BYTES - 4, &[0; 5]).is_err());
        assert!(tail.read(TAIL_BYTES, &mut [0; 1]).is_err());
        assert!(tail.erase(u32::MAX - SECTOR_BYTES + 1, SECTOR_BYTES).is_err());
        assert!(tail.erase(0, TAIL_BYTES + SECTOR_BYTES).is_err());
        tail.write(TAIL_BYTES - 4, &[0; 4]).expect("the last word");
        tail.erase(0, TAIL_BYTES).expect("the whole tail");
        let (first, last) = (LAYOUT_BYTES, LAYOUT_BYTES + TAIL_BYTES);
        assert_eq!(*tail.flash.0.lock().unwrap(), [(last - 4, last), (first, last)]);
    }
}
