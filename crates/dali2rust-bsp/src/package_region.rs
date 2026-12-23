use dali2rust_platform::slice_store::StoreError;

use crate::slice_layout::{LAYOUT_BYTES, SECTOR_BYTES};
use crate::slice_store_core::RawFlash;

const REGION_SECTORS: u32 = 32;

pub const REGION_BYTES: u32 = REGION_SECTORS * SECTOR_BYTES;

// An address cut to 24 bits stays the same below this line
pub const THREE_BYTE_ADDRESS_END: u32 = 0x0100_0000;

const REGION_START: u32 = THREE_BYTE_ADDRESS_END - REGION_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    pub address: u32,
    pub bytes: u32,
}

pub struct PackageRegion<F> {
    flash: F,
    base: u32,
}

fn refused(what: &str) -> StoreError {
    StoreError::Backend(format!("package region: {what}"))
}

fn region_base(partition: Partition) -> Option<u32> {
    let base = REGION_START.checked_sub(partition.address)?;
    let inside = base.checked_add(REGION_BYTES).is_some_and(|end| end <= partition.bytes);
    (inside && base >= LAYOUT_BYTES && base % SECTOR_BYTES == 0).then_some(base)
}

impl<F> PackageRegion<F> {
    pub fn on(flash: F, partition: Partition) -> Result<Self, StoreError> {
        let base = region_base(partition).ok_or_else(|| {
            refused(&format!("{partition:x?} has no {REGION_BYTES} B between its slices and {THREE_BYTE_ADDRESS_END:#x}"))
        })?;
        Ok(Self { flash, base })
    }

    #[must_use]
    pub const fn base(&self) -> u32 {
        self.base
    }

    fn place(&self, offset: u32, len: usize) -> Result<u32, StoreError> {
        let inside = u32::try_from(len).ok().and_then(|len| offset.checked_add(len)).is_some_and(|end| end <= REGION_BYTES);
        if inside { Ok(self.base + offset) } else { Err(refused("outside the region")) }
    }
}

impl<F: RawFlash> RawFlash for PackageRegion<F> {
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

    fn storage(table: &str) -> Partition {
        let row = table.lines().find(|line| line.starts_with("storage,")).expect("a storage row");
        let number = |at: usize| {
            let text = row.split(',').nth(at).expect("a column").trim().trim_start_matches("0x");
            u32::from_str_radix(text, 16).expect("a hexadecimal number")
        };
        Partition { address: number(3), bytes: number(4) }
    }

    fn region(partition: Partition) -> Result<PackageRegion<Touched>, StoreError> {
        PackageRegion::on(Touched::default(), partition)
    }

    #[test]
    fn in_both_tables_in_use_the_region_ends_at_the_line_and_begins_after_the_slices() {
        for table in [PARTITIONS, PARTITIONS_WITH_PHY_INIT] {
            let storage = storage(table);
            let base = region(storage).expect("room for the region").base();
            assert_eq!((storage.address + base, storage.address + base + REGION_BYTES), (0x00FE_0000, 0x0100_0000));
            assert!(base >= LAYOUT_BYTES, "the region at {base} is inside the slices");
            assert!(base + REGION_BYTES <= storage.bytes, "the region leaves the partition");
        }
        assert_eq!(storage(PARTITIONS), storage(PARTITIONS_WITH_PHY_INIT), "storage moved");
    }

    #[test]
    fn a_partition_with_no_room_below_the_line_is_refused() {
        let address = THREE_BYTE_ADDRESS_END - REGION_BYTES - LAYOUT_BYTES;
        let bytes = LAYOUT_BYTES + REGION_BYTES;
        assert!(region(Partition { address, bytes }).is_ok());
        let into_the_slices = Partition { address: address + SECTOR_BYTES, bytes };
        let shorter = Partition { address, bytes: bytes - 1 };
        let above_the_line = Partition { address: THREE_BYTE_ADDRESS_END, bytes: 2 * bytes };
        let off_the_sector = Partition { address: address - 1, bytes: 2 * bytes };
        for partition in [into_the_slices, shorter, above_the_line, off_the_sector] {
            assert!(region(partition).is_err(), "{partition:x?} was taken");
        }
    }

    #[test]
    fn nothing_outside_the_region_is_read_written_or_erased() {
        let storage = storage(PARTITIONS);
        let region = region(storage).expect("a region");
        assert!(region.write(REGION_BYTES - 4, &[0; 5]).is_err());
        assert!(region.read(REGION_BYTES, &mut [0; 1]).is_err());
        assert!(region.erase(u32::MAX - SECTOR_BYTES + 1, SECTOR_BYTES).is_err());
        assert!(region.erase(0, REGION_BYTES + SECTOR_BYTES).is_err());
        region.write(REGION_BYTES - 4, &[0; 4]).expect("the last word");
        region.erase(0, REGION_BYTES).expect("the whole region");
        let last = THREE_BYTE_ADDRESS_END - storage.address;
        assert_eq!(*region.flash.0.lock().unwrap(), [(last - 4, last), (last - REGION_BYTES, last)]);
    }
}
