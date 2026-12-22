use dali2rust_button_core::crc::{crc16, crc32};
use dali2rust_button_core::sha256::sha256;
use dali2rust_button_core::update::PAGE_BYTES;

pub const FACTORY_KEY: &[u8] = b"the maker of the button";
pub const STRANGER_KEY: &[u8] = b"somebody else";
pub const PUBLIC_KEY: &[u8] = FACTORY_KEY;

const PAGE_WORDS: usize = PAGE_BYTES / 4;
const HEADER_AT: usize = 48;
const MAGIC: u32 = 0x4234_4244;
const LENGTH_AT: usize = HEADER_AT + 1;
const VERSIONS_AT: usize = HEADER_AT + 2;
const CRC_AT: usize = HEADER_AT + 4;
const CODE_AT: usize = HEADER_AT + 5;
const STACK_TOP: u32 = 0x2000_5000;
const ENTRY: u32 = 0x0800_1101;
const HANGS: u32 = 0xDEAD_10CC;
const DIGEST_WORDS: usize = 8;

const SESSION: [u8; 8] = *b"BDD-0001";
const DEVICE_KEY: [u8; 16] = *b"DB4B\x01\x01\0\0\0\0\0\0\0\0\0\0";

fn crc_without(words: &[u32], left_out: usize) -> u32 {
    let kept: Vec<u32> = words.iter().enumerate().filter(|(at, _)| *at != left_out).map(|(_, word)| *word).collect();
    crc32(&kept)
}

#[derive(Debug, Clone)]
pub struct Image {
    words: Vec<u32>,
    version: [u8; 2],
}

impl Image {
    pub const GTIN: [u8; 6] = [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30];
    pub const HARDWARE: [u8; 2] = [4, 1];

    #[must_use]
    pub fn new(version: [u8; 2], pages: usize, confirms: bool) -> Self {
        let mut words: Vec<u32> = (0..pages * PAGE_WORDS).map(|at| at as u32 ^ u32::from(version[0]) << 24).collect();
        words[..HEADER_AT].fill(ENTRY);
        words[0] = STACK_TOP;
        words[HEADER_AT] = MAGIC;
        words[LENGTH_AT] = (pages * PAGE_BYTES) as u32;
        let [major, minor] = version;
        let [hardware, revision] = Self::HARDWARE;
        words[VERSIONS_AT] = u32::from_le_bytes([major, minor, hardware, 0]);
        words[VERSIONS_AT + 1] = u32::from_le_bytes([hardware, revision, 0, 0]);
        words[CODE_AT] = if confirms { 0 } else { HANGS };
        words[CRC_AT] = crc_without(&words, CRC_AT);
        Self { words, version }
    }

    pub fn words(&self) -> impl Iterator<Item = u32> + '_ {
        self.words.iter().copied()
    }

    #[must_use]
    pub fn version(slot: &[u32]) -> [u8; 2] {
        let [major, minor, ..] = slot[VERSIONS_AT].to_le_bytes();
        [major, minor]
    }

    #[must_use]
    pub fn hangs(slot: &[u32]) -> bool {
        slot[CODE_AT] == HANGS
    }

    fn signature(words: &[u32], key: &[u8]) -> [u32; DIGEST_WORDS] {
        let message: Vec<u8> = key.iter().copied().chain(words.iter().flat_map(|word| word.to_le_bytes())).collect();
        let digest = sha256(&message);
        core::array::from_fn(|at| u32::from_le_bytes(core::array::from_fn(|byte| digest[at * 4 + byte])))
    }

    #[must_use]
    pub fn authentic(slot: &[u32], pages: usize, key: &[u8]) -> bool {
        let words = (pages - 1) * PAGE_WORDS;
        slot[LENGTH_AT] as usize == words * 4 && slot[words..][..DIGEST_WORDS] == Self::signature(&slot[..words], key)
    }

    #[must_use]
    pub fn package(&self, key: &[u8]) -> Vec<Vec<u8>> {
        let mut signed = self.words.clone();
        signed.extend(Self::signature(&self.words, key));
        signed.resize(self.words.len() + PAGE_WORDS, 0);
        let pages = signed.chunks(PAGE_WORDS);
        let information = self.information(pages.len());
        std::iter::once(information).chain((1..).zip(pages).map(|(number, page)| data_block(number, page))).collect()
    }

    // IEC 62386-105 Table 3
    fn information(&self, total: usize) -> Vec<u8> {
        let mut bytes = vec![0x3D, 0];
        bytes.extend(&(total as u32).to_be_bytes()[1..]);
        bytes.extend(Self::GTIN);
        bytes.extend([Self::HARDWARE[0], 0, Self::HARDWARE[0], 0xFF]);
        bytes.extend([0, 0, self.version[0], self.version[1]]);
        bytes.extend([0; 8]);
        bytes.extend([0xFF; 8]);
        bytes.extend(SESSION);
        bytes.extend(DEVICE_KEY);
        sealed(bytes)
    }
}

// IEC 62386-105 Table 4
fn data_block(number: u32, page: &[u32]) -> Vec<u8> {
    let data: Vec<u8> = page.iter().flat_map(|word| word.to_le_bytes()).collect();
    let mut bytes = (data.len() as u16).to_be_bytes().to_vec();
    bytes.extend(SESSION);
    bytes.extend(&number.to_be_bytes()[1..]);
    bytes.extend(crc16(&data).to_be_bytes());
    bytes.extend(data);
    sealed(bytes)
}

fn sealed(mut bytes: Vec<u8>) -> Vec<u8> {
    let crc = crc16(&bytes);
    bytes.extend(crc.to_be_bytes());
    bytes
}
