use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use dali2rust_bsp::package_region::REGION_BYTES;
use dali2rust_bsp::slice_layout::SECTOR_BYTES;
use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_domain::dali::dev105::{FirmwareBlockReadPort, BLOCK_BYTES_MAX};
use dali2rust_platform::slice_store::StoreError;

use crate::package::{block_range, inspect, PackageFault, PackageInfo, PACKAGE_BYTES_MAX};

pub const PACKAGE_PART_BYTES: usize = 16 * 1024;
const PARTS_MAX: usize = PACKAGE_BYTES_MAX.div_ceil(PACKAGE_PART_BYTES);

const HEADER_OFFSET: u32 = 0;
const DATA_OFFSET: u32 = SECTOR_BYTES;
const DATA_BYTES: u32 = (PACKAGE_BYTES_MAX as u32).next_multiple_of(SECTOR_BYTES);
pub(crate) const JOURNAL_OFFSET: u32 = DATA_OFFSET + DATA_BYTES;
pub(crate) const JOURNAL_BYTES: u32 = 2 * SECTOR_BYTES;
const _: () = assert!(JOURNAL_OFFSET + JOURNAL_BYTES <= REGION_BYTES);

const HEADER_WORDS: usize = 3;
const HEADER_BYTES: usize = HEADER_WORDS * size_of::<u32>();
const HEADER_MAGIC: u32 = u32::from_le_bytes(*b"DBP1");

const PACKAGE_UNREADABLE: &str = "the stored package reads back damaged";
const NOTHING_SEALED: &str = "no checked upload waits";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadFault {
    PartNumber,
    PartLength,
    PartsMissing,
    Checksum,
    Package(PackageFault),
}

impl UploadFault {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PartNumber => "no_such_part",
            Self::PartLength => "part_length",
            Self::PartsMissing => "parts_missing",
            Self::Checksum => "package_checksum",
            Self::Package(fault) => fault.as_str(),
        }
    }
}

#[derive(Default)]
struct Upload {
    bytes: Vec<u8>,
    lengths: [usize; PARTS_MAX],
    sealed: Option<PackageInfo>,
}

impl Upload {
    fn holds(&self, size: usize) -> bool {
        let wanted = |part: usize| (size - part * PACKAGE_PART_BYTES).min(PACKAGE_PART_BYTES);
        let parts = size.div_ceil(PACKAGE_PART_BYTES);
        (1..=PARTS_MAX).contains(&parts) && (0..parts).all(|part| self.lengths[part] == wanted(part))
    }
}

pub struct PackageStore {
    flash: Arc<dyn RawFlash>,
    stored: RwLock<Option<PackageInfo>>,
    upload: Mutex<Upload>,
}

fn encode_header(size: u32) -> [u8; HEADER_BYTES] {
    let mut header = [0; HEADER_BYTES];
    let words = [size, !size, HEADER_MAGIC];
    for (place, word) in header.chunks_exact_mut(size_of::<u32>()).zip(words) {
        place.copy_from_slice(&word.to_le_bytes());
    }
    header
}

fn decode_header(header: [u8; HEADER_BYTES]) -> Option<u32> {
    let size = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let whole = encode_header(size) == header && size as usize <= PACKAGE_BYTES_MAX;
    whole.then_some(size)
}

impl PackageStore {
    #[must_use]
    pub fn open(flash: Arc<dyn RawFlash>) -> Self {
        let store = Self { flash, stored: RwLock::new(None), upload: Mutex::new(Upload::default()) };
        let found = store.read_back().unwrap_or_else(|error| {
            log::warn!("button update: the stored package is not offered: {error}");
            None
        });
        store.offer(found);
        store
    }

    #[must_use]
    pub fn info(&self) -> Option<PackageInfo> {
        *self.stored.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn offer(&self, info: Option<PackageInfo>) {
        *self.stored.write().unwrap_or_else(PoisonError::into_inner) = info;
    }

    fn uploading(&self) -> MutexGuard<'_, Upload> {
        self.upload.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read_back(&self) -> Result<Option<PackageInfo>, StoreError> {
        let mut header = [0; HEADER_BYTES];
        self.flash.read(HEADER_OFFSET, &mut header)?;
        let Some(size) = decode_header(header) else {
            return Ok(None);
        };
        let mut bytes = vec![0; size as usize];
        self.flash.read(DATA_OFFSET, &mut bytes)?;
        let info = inspect(&bytes, self.flash.as_ref()).map_err(|_| StoreError::Backend(PACKAGE_UNREADABLE.into()))?;
        Ok(Some(info))
    }

    pub fn put_part(&self, part: usize, bytes: &[u8]) -> Result<(), UploadFault> {
        let start = part.checked_mul(PACKAGE_PART_BYTES).filter(|_| part < PARTS_MAX).ok_or(UploadFault::PartNumber)?;
        if bytes.is_empty() || bytes.len() > PACKAGE_PART_BYTES {
            return Err(UploadFault::PartLength);
        }
        let mut upload = self.uploading();
        upload.bytes.resize(PARTS_MAX * PACKAGE_PART_BYTES, 0);
        upload.bytes[start..start + bytes.len()].copy_from_slice(bytes);
        upload.lengths[part] = bytes.len();
        upload.sealed = None;
        Ok(())
    }

    pub fn forget_the_upload(&self) {
        *self.uploading() = Upload::default();
    }

    #[must_use]
    pub fn has_an_upload(&self) -> bool {
        !self.uploading().bytes.is_empty()
    }

    pub fn seal(&self, size: usize, checksum: u32) -> Result<PackageInfo, UploadFault> {
        let sealed = self.seal_the_whole(size, checksum);
        if matches!(sealed, Err(UploadFault::Checksum | UploadFault::Package(_))) {
            self.forget_the_upload();
        }
        sealed
    }

    fn seal_the_whole(&self, size: usize, checksum: u32) -> Result<PackageInfo, UploadFault> {
        let mut upload = self.uploading();
        if !upload.holds(size) {
            return Err(UploadFault::PartsMissing);
        }
        let bytes = &upload.bytes[..size];
        if self.flash.crc32(0, bytes) != checksum {
            return Err(UploadFault::Checksum);
        }
        let info = inspect(bytes, self.flash.as_ref()).map_err(UploadFault::Package)?;
        upload.sealed = Some(info);
        Ok(info)
    }

    pub fn keep_the_upload(&self) -> Result<PackageInfo, StoreError> {
        let upload = core::mem::take(&mut *self.uploading());
        let info = upload.sealed.ok_or_else(|| StoreError::Backend(NOTHING_SEALED.into()))?;
        let size = block_range(info.pages).map_or(0, |last| last.end);
        self.delete()?;
        self.program(&upload.bytes[..size])?;
        let kept = self.read_back()?;
        self.offer(kept);
        kept.ok_or_else(|| StoreError::Backend(PACKAGE_UNREADABLE.into()))
    }

    fn program(&self, bytes: &[u8]) -> Result<(), StoreError> {
        for (sector, chunk) in (0..).zip(bytes.chunks(SECTOR_BYTES as usize)) {
            let offset = DATA_OFFSET + sector * SECTOR_BYTES;
            self.flash.erase(offset, SECTOR_BYTES)?;
            self.flash.write(offset, chunk)?;
        }
        self.flash.write(HEADER_OFFSET, &encode_header(bytes.len() as u32))
    }

    pub fn delete(&self) -> Result<(), StoreError> {
        self.offer(None);
        self.flash.erase(HEADER_OFFSET, SECTOR_BYTES)
    }
}

impl FirmwareBlockReadPort for PackageStore {
    fn read_block(&self, _registry_adapter_id: u8, block: u32, out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize> {
        let range = block_range(block).filter(|_| self.info().is_some_and(|info| block <= info.pages))?;
        let offset = DATA_OFFSET + u32::try_from(range.start).ok()?;
        self.flash.read(offset, out.get_mut(..range.len())?).ok()?;
        Some(range.len())
    }
}

#[cfg(test)]
mod tests;
