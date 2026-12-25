use core::ops::Range;

use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_contracts::msg::ButtonIdentity;
use dali2rust_domain::dali::db4b::crc16;
use dali2rust_domain::dali::dev105::BLOCK_BYTES_MAX;

pub type Version = [u8; 2];
pub type Serial = [u8; 8];
pub type PackageId = [u8; 8];

const INFORMATION_BYTES: usize = 0x3D;
const PAGE_BYTES: usize = 128;
const PAGES_MAX: usize = 736;
const CRC_BYTES: usize = 2;

pub const PACKAGE_BYTES_MAX: usize = INFORMATION_BYTES + PAGES_MAX * BLOCK_BYTES_MAX;

const TOTAL: Range<usize> = 0x02..0x05;
const GTIN: Range<usize> = 0x05..0x0B;
const HARDWARE_AT: usize = 0x0B;
const FIRMWARE_AT: usize = 0x0F;
const SERIAL_AT: usize = 0x13;
const SESSION: Range<usize> = 0x23..0x2B;
const DEVICE_KEY: Range<usize> = 0x2B..0x3B;
const DB4B_KEY: [u8; 16] = *b"DB4B\x01\x01\0\0\0\0\0\0\0\0\0\0";

const BLOCK_SIZE: Range<usize> = 0x00..0x02;
const BLOCK_SESSION: Range<usize> = 0x02..0x0A;
const BLOCK_NUMBER: Range<usize> = 0x0A..0x0D;
const BLOCK_DATA_CRC: Range<usize> = 0x0D..0x0F;
const BLOCK_DATA: Range<usize> = 0x0F..0x0F + PAGE_BYTES;

const HEADER_PAGE: usize = 1;
const HEADER_IN_PAGE: usize = 0x40;
const HEADER_MAGIC: &[u8] = b"DB4B";
const HEADER_LENGTH: Range<usize> = 4..8;
const HEADER_VERSION: Range<usize> = 8..10;
const HEADER_HARDWARE_AT: usize = 10;
const HEADER_PURPOSE_AT: usize = 14;
const PRODUCT_IMAGE: u8 = 0;
const HEADER_CRC: Range<usize> = 16..20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageFault {
    Length,
    Information,
    Product,
    Block,
    ImageHeader,
    ImageChecksum,
    Hardware,
    ServiceImage,
}

impl PackageFault {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Length => "package_length",
            Self::Information => "package_information",
            Self::Product => "package_not_for_db4b",
            Self::Block => "package_block",
            Self::ImageHeader => "image_header",
            Self::ImageChecksum => "image_checksum",
            Self::Hardware => "image_hardware",
            Self::ServiceImage => "image_for_service",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misfit {
    Unknown,
    Product,
    Hardware,
    Firmware,
    Serial,
    UpToDate,
}

impl Misfit {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "identity_unknown",
            Self::Product => "another_product",
            Self::Hardware => "another_hardware",
            Self::Firmware => "another_firmware",
            Self::Serial => "another_serial",
            Self::UpToDate => "up_to_date",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span<const N: usize> {
    pub first: [u8; N],
    pub last: [u8; N],
}

impl<const N: usize> Span<N> {
    fn holds(&self, value: &[u8; N]) -> bool {
        self.first <= *value && *value <= self.last
    }

    fn shared_with(&self, other: &Self) -> Option<Self> {
        let shared = Self { first: self.first.max(other.first), last: self.last.min(other.last) };
        (shared.first <= shared.last).then_some(shared)
    }

    fn at(bytes: &[u8], offset: usize) -> Option<Self> {
        Some(Self { first: field(bytes, offset..offset + N)?, last: field(bytes, offset + N..offset + 2 * N)? })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageInfo {
    pub version: Version,
    pub gtin: [u8; 6],
    pub hardware: Span<2>,
    pub firmware: Span<2>,
    pub serial: Span<8>,
    pub session: PackageId,
    pub pages: u32,
}

impl PackageInfo {
    #[must_use]
    pub const fn image_bytes(&self) -> u32 {
        self.pages * PAGE_BYTES as u32
    }

    // IEC 62386-105 §9.6.2.1
    pub fn suits(&self, button: &ButtonIdentity) -> Result<(), Misfit> {
        let (Some(gtin), Some(hardware), Some(firmware)) = (button.gtin, button.hardware, button.firmware) else {
            return Err(Misfit::Unknown);
        };
        let checks = [
            (gtin == self.gtin, Misfit::Product),
            (self.hardware.holds(&hardware), Misfit::Hardware),
            (self.firmware.holds(&firmware), Misfit::Firmware),
            (self.serial.holds(&button.serial), Misfit::Serial),
            (firmware != self.version, Misfit::UpToDate),
        ];
        checks.iter().find(|(met, _)| !met).map_or(Ok(()), |(_, misfit)| Err(*misfit))
    }
}

fn field<const N: usize>(bytes: &[u8], range: Range<usize>) -> Option<[u8; N]> {
    bytes.get(range)?.try_into().ok()
}

fn number(bytes: Option<&[u8]>) -> Option<usize> {
    bytes.map(|bytes| bytes.iter().fold(0, |number, byte| number << 8 | usize::from(*byte)))
}

fn sealed(block: &[u8]) -> bool {
    let body = block.len().checked_sub(CRC_BYTES).and_then(|at| block.split_at_checked(at));
    body.is_some_and(|(body, crc)| crc16(body).to_be_bytes() == crc)
}

#[must_use]
pub fn block_range(block: u32) -> Option<Range<usize>> {
    let Some(page) = block.checked_sub(1) else {
        return Some(0..INFORMATION_BYTES);
    };
    let page = usize::try_from(page).ok().filter(|page| *page < PAGES_MAX)?;
    let start = INFORMATION_BYTES + page * BLOCK_BYTES_MAX;
    Some(start..start + BLOCK_BYTES_MAX)
}

fn information(bytes: &[u8]) -> Result<PackageInfo, PackageFault> {
    let block = bytes.get(..INFORMATION_BYTES).filter(|block| sealed(block)).ok_or(PackageFault::Information)?;
    if block[..2] != [INFORMATION_BYTES as u8, 0] {
        return Err(PackageFault::Information);
    }
    if block[DEVICE_KEY] != DB4B_KEY {
        return Err(PackageFault::Product);
    }
    let read = || {
        Some(PackageInfo {
            version: [0; 2],
            gtin: field(block, GTIN)?,
            hardware: Span::at(block, HARDWARE_AT)?,
            firmware: Span::at(block, FIRMWARE_AT)?,
            serial: Span::at(block, SERIAL_AT)?,
            session: field(block, SESSION)?,
            pages: u32::try_from(number(block.get(TOTAL))?).ok()?,
        })
    };
    read().ok_or(PackageFault::Information)
}

// IEC 62386-105 §9.6.2.2
fn page<'a>(bytes: &'a [u8], number_wanted: u32, session: &[u8; 8]) -> Option<&'a [u8]> {
    let block = bytes.get(block_range(number_wanted)?).filter(|block| sealed(block))?;
    let data = block.get(BLOCK_DATA)?;
    let ours = number(block.get(BLOCK_SIZE))? == PAGE_BYTES
        && block.get(BLOCK_SESSION)? == session
        && number(block.get(BLOCK_NUMBER))? == number_wanted as usize
        && *block.get(BLOCK_DATA_CRC)? == crc16(data).to_be_bytes();
    ours.then_some(data)
}

fn is_whole(bytes: &[u8], pages: u32) -> bool {
    pages > HEADER_PAGE as u32 && block_range(pages).is_some_and(|last| last.end == bytes.len())
}

pub fn inspect(bytes: &[u8], flash: &dyn RawFlash) -> Result<PackageInfo, PackageFault> {
    let info = information(bytes)?;
    if !is_whole(bytes, info.pages) {
        return Err(PackageFault::Length);
    }
    let mut checksum = 0;
    for number in 1..=info.pages {
        let data = page(bytes, number, &info.session).ok_or(PackageFault::Block)?;
        checksum = crc32_of_the_image(checksum, number as usize - 1, data, flash);
    }
    let header = page(bytes, HEADER_PAGE as u32 + 1, &info.session).and_then(|data| data.get(HEADER_IN_PAGE..));
    judge_header(header.ok_or(PackageFault::ImageHeader)?, info, checksum)
}

fn crc32_of_the_image(seed: u32, page: usize, data: &[u8], flash: &dyn RawFlash) -> u32 {
    if page != HEADER_PAGE {
        return flash.crc32(seed, data);
    }
    let checksum = HEADER_IN_PAGE + HEADER_CRC.start..HEADER_IN_PAGE + HEADER_CRC.end;
    flash.crc32(flash.crc32(seed, &data[..checksum.start]), &data[checksum.end..])
}

fn judge_header(header: &[u8], info: PackageInfo, checksum: u32) -> Result<PackageInfo, PackageFault> {
    let length = field(header, HEADER_LENGTH).map(u32::from_le_bytes);
    if !header.starts_with(HEADER_MAGIC) || length != Some(info.image_bytes()) {
        return Err(PackageFault::ImageHeader);
    }
    if field(header, HEADER_CRC).map(u32::from_le_bytes) != Some(checksum) {
        return Err(PackageFault::ImageChecksum);
    }
    if header.get(HEADER_PURPOSE_AT) != Some(&PRODUCT_IMAGE) {
        return Err(PackageFault::ServiceImage);
    }
    let runs_on = Span::at(header, HEADER_HARDWARE_AT).ok_or(PackageFault::ImageHeader)?;
    let hardware = info.hardware.shared_with(&runs_on).ok_or(PackageFault::Hardware)?;
    let version = field(header, HEADER_VERSION).ok_or(PackageFault::ImageHeader)?;
    Ok(PackageInfo { version, hardware, ..info })
}

#[cfg(test)]
mod tests;
