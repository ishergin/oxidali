use dali2rust_button_core::banks::{serial_number, Identity, UID_BYTES};
use dali2rust_button_link::image::{Purpose, HEADER_OFFSET, IMAGE_ADDRESS};

use crate::registers::Registers;

const WITHOUT_A_TAG: [u8; 2] = [4, 1];
const WITH_A_TAG: [u8; 2] = [4, 2];

pub const HARDWARE: [u8; 2] = if cfg!(feature = "nfc") { WITH_A_TAG } else { WITHOUT_A_TAG };
pub const PURPOSE: Purpose =
    if cfg!(any(feature = "provision", feature = "emulation")) { Purpose::Service } else { Purpose::Product };

const GTIN: [u8; 6] = [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30];
const FIRMWARE_ADDRESS: u32 = IMAGE_ADDRESS + HEADER_OFFSET + 8;
const UID_ADDRESSES: [u32; 3] = [0x1FF8_0050, 0x1FF8_0054, 0x1FF8_0064];
const HASH_START: u32 = 2_166_136_261;
const HASH_PRIME: u32 = 16_777_619;

pub fn uid(registers: impl Registers) -> [u32; 3] {
    UID_ADDRESSES.map(|address| registers.read(address))
}

fn uid_bytes(registers: impl Registers) -> [u8; UID_BYTES] {
    let mut bytes = [0; UID_BYTES];
    for (to, word) in bytes.chunks_exact_mut(4).zip(uid(registers)) {
        to.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

pub fn identity(registers: impl Registers) -> Identity {
    let [major, minor, ..] = registers.read(FIRMWARE_ADDRESS).to_le_bytes();
    Identity { gtin: GTIN, firmware: [major, minor], serial: serial_number(&uid_bytes(registers)), hardware: HARDWARE }
}

pub fn random_seed(registers: impl Registers) -> u32 {
    let hash = uid_bytes(registers)
        .iter()
        .fold(HASH_START, |hash, byte| (hash ^ u32::from(*byte)).wrapping_mul(HASH_PRIME));
    hash.max(1)
}
