use crate::settings::SETTINGS_BYTES;

pub const SETTINGS_BANK: u8 = 2;
pub const FORMAT_VERSION: u8 = 2;

pub const STATE_AT: u8 = 0x01;
pub const LOCK_AT: u8 = 0x02;
pub const FORMAT_AT: u8 = 0x03;
pub const GENERATION_AT: u8 = 0x04;
pub const CRC_AT: u8 = 0x06;
pub const COMMIT_AT: u8 = 0x08;
pub const RECENTRE_AT: u8 = 0x09;
pub const SETTINGS_AT: u8 = 0x10;
pub const SETTINGS_LAST: u8 = SETTINGS_AT + SETTINGS_BYTES as u8 - 1;

pub const UNLOCKED: u8 = 0x55;
pub const LOCKED: u8 = 0xFF;
pub const COMMIT: u8 = 0xA5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    Applied = 0,
    Staged = 1,
    Refused = 2,
}

const CRC16_REFLECTED: u16 = 0xA001;
pub const CRC16_SEED: u16 = 0xFFFF;

// IEC 62386-105 Annex B
#[must_use]
pub fn crc16_step(crc: u16, byte: u8) -> u16 {
    (0..8).fold(crc ^ u16::from(byte), |crc, _| {
        (crc >> 1) ^ if crc & 1 == 1 { CRC16_REFLECTED } else { 0 }
    })
}

#[must_use]
pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(CRC16_SEED, |crc, &byte| crc16_step(crc, byte))
}
