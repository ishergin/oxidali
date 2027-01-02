use dali2rust_button_core::crc::crc32;
use dali2rust_button_core::update::{PAGES_MAX, PAGE_BYTES};

pub const IMAGE_ADDRESS: u32 = 0x0800_1000;
pub const OTHER_ADDRESS: u32 = 0x0801_9000;
pub const MAGIC: u32 = u32::from_le_bytes(*b"DB4B");
pub const VECTOR_WORDS: usize = 48;
pub const HEADER_WORDS: usize = 5;
pub const HEADER_OFFSET: u32 = VECTOR_WORDS as u32 * 4;
pub const CRC_WORD: usize = VECTOR_WORDS + 4;
pub const PAGE_WORDS: usize = PAGE_BYTES / 4;
pub const SLOT_WORDS: usize = PAGES_MAX as usize * PAGE_WORDS;

const PAGE: u32 = PAGE_BYTES as u32;
const CODE_OFFSET: u32 = HEADER_OFFSET + HEADER_WORDS as u32 * 4;
const PAGES_MIN: u32 = 2;
const RAM_ADDRESS: u32 = 0x2000_0000;
const RAM_END: u32 = 0x2000_5000;
const STACK_ALIGNMENT: u32 = 8;
const THUMB: u32 = 1;

pub trait Checksum {
    fn crc32(&mut self, first: &[u32], second: &[u32]) -> u32;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SoftwareCrc;

impl Checksum for SoftwareCrc {
    fn crc32(&mut self, first: &[u32], second: &[u32]) -> u32 {
        crc32(first.iter().chain(second).copied())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Purpose {
    Product = 0,
    Service = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct ImageHeader {
    pub magic: u32,
    pub length: u32,
    pub firmware: [u8; 2],
    pub hardware_min: [u8; 2],
    pub hardware_max: [u8; 2],
    pub purpose: u8,
    pub reserved: u8,
    pub crc: u32,
}

impl ImageHeader {
    #[must_use]
    pub const fn unsealed(hardware: [u8; 2], purpose: Purpose) -> Self {
        Self {
            magic: MAGIC,
            length: 0,
            firmware: [0; 2],
            hardware_min: hardware,
            hardware_max: hardware,
            purpose: purpose as u8,
            reserved: 0,
            crc: 0,
        }
    }

    #[must_use]
    pub fn read(image: &[u32]) -> Option<Self> {
        let words: &[u32; HEADER_WORDS] = image.get(VECTOR_WORDS..)?.first_chunk()?;
        let [magic, length, versions, limits, crc] = *words;
        let [firmware_major, firmware_minor, min_major, min_minor] = versions.to_le_bytes();
        let [max_major, max_minor, purpose, reserved] = limits.to_le_bytes();
        Some(Self {
            magic,
            length,
            firmware: [firmware_major, firmware_minor],
            hardware_min: [min_major, min_minor],
            hardware_max: [max_major, max_minor],
            purpose,
            reserved,
            crc,
        })
    }

    fn fits(&self, hardware: [u8; 2]) -> bool {
        self.hardware_min <= hardware && hardware <= self.hardware_max
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFault {
    BadHeader,
    WrongLength,
    WrongHardware,
    NotForTheBus,
    BadCrc,
}

fn starts_well(image: &[u32], length: u32) -> bool {
    let &[stack, reset, ..] = image else {
        return false;
    };
    let entry = reset.wrapping_sub(IMAGE_ADDRESS);
    stack > RAM_ADDRESS
        && stack <= RAM_END
        && stack % STACK_ALIGNMENT == 0
        && entry & THUMB != 0
        && (CODE_OFFSET..length).contains(&entry)
}

fn valid_header(image: &[u32]) -> Option<ImageHeader> {
    let header = ImageHeader::read(image)?;
    let pages = header.length / PAGE;
    let whole = header.length % PAGE == 0 && (PAGES_MIN..=PAGES_MAX).contains(&pages);
    (header.magic == MAGIC && whole && starts_well(image, header.length)).then_some(header)
}

fn sealed(image: &[u32], header: &ImageHeader, checksum: &mut impl Checksum) -> bool {
    let whole = image.get(..header.length as usize / 4);
    let parts = whole.and_then(|image| Some((image.get(..CRC_WORD)?, image.get(CRC_WORD + 1..)?)));
    parts.is_some_and(|(before, after)| checksum.crc32(before, after) == header.crc)
}

#[must_use]
pub fn is_intact(image: &[u32], checksum: &mut impl Checksum) -> bool {
    valid_header(image).is_some_and(|header| sealed(image, &header, checksum))
}

pub fn check(
    image: &[u32], pages: u32, hardware: [u8; 2], checksum: &mut impl Checksum,
) -> Result<(), ImageFault> {
    let header = valid_header(image).ok_or(ImageFault::BadHeader)?;
    if header.length / PAGE != pages {
        return Err(ImageFault::WrongLength);
    }
    if !header.fits(hardware) {
        return Err(ImageFault::WrongHardware);
    }
    if header.purpose != Purpose::Product as u8 {
        return Err(ImageFault::NotForTheBus);
    }
    if sealed(image, &header, checksum) { Ok(()) } else { Err(ImageFault::BadCrc) }
}
