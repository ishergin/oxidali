use crate::crc::crc16;
use crate::settings::{Settings, FORMAT_VERSION, SETTINGS_BYTES};
use crate::sha256::sha256;

pub const SETTINGS_BANK: u8 = 2;
pub const UID_BYTES: usize = 12;
pub const SERIAL_BYTES: usize = 8;
const SERIAL_MARK: [u8; 2] = [0xDB, 0x4B];
const UNLOCKED: u8 = 0x55;
const LOCKED: u8 = 0xFF;
const COMMIT: u8 = 0xA5;

const LAST_BANK_LOCATION: u8 = 0x02;
const IDENTITY_LAST: u8 = 0x1A;
const VERSION_2_0: u8 = 0x08;
const NOT_IMPLEMENTED: u8 = 0xFF;

const STATE_AT: u8 = 0x01;
const LOCK_AT: u8 = 0x02;
const COMMIT_AT: u8 = 0x08;
const RECENTRE_AT: u8 = 0x09;
const SETTINGS_AT: u8 = 0x10;
const SETTINGS_LAST: u8 = SETTINGS_AT + SETTINGS_BYTES as u8 - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub gtin: [u8; 6],
    pub firmware: [u8; 2],
    pub serial: [u8; SERIAL_BYTES],
    pub hardware: [u8; 2],
}

#[must_use]
pub fn serial_number(uid: &[u8; UID_BYTES]) -> [u8; SERIAL_BYTES] {
    let mut serial = [0; SERIAL_BYTES];
    let (mark, unique) = serial.split_at_mut(SERIAL_MARK.len());
    mark.copy_from_slice(&SERIAL_MARK);
    for (byte, digest) in unique.iter_mut().zip(sha256(uid)) {
        *byte = digest;
    }
    serial
}

// IEC 62386-103 Table 9
#[must_use]
pub fn identity_byte(identity: &Identity, location: u8) -> Option<u8> {
    let at = |from: u8| usize::from(location - from);
    Some(match location {
        0x00 => IDENTITY_LAST,
        LAST_BANK_LOCATION => SETTINGS_BANK,
        0x03..=0x08 => identity.gtin[at(0x03)],
        0x09..=0x0A => identity.firmware[at(0x09)],
        0x0B..=0x12 => identity.serial[at(0x0B)],
        0x13..=0x14 => identity.hardware[at(0x13)],
        0x15 | 0x17 => VERSION_2_0,
        0x16 => NOT_IMPLEMENTED,
        0x18 => 1,
        0x19 | IDENTITY_LAST => 0,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Stage {
    Applied = 0,
    Staged = 1,
    Refused = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankWrite {
    Refused,
    Stored,
    Recentre,
    Commit(Settings),
}

#[derive(Debug, Clone, Copy)]
pub struct SettingsBank {
    staged: [u8; SETTINGS_BYTES],
    lock: u8,
    stage: Stage,
    pub generation: u16,
}

impl SettingsBank {
    #[must_use]
    pub const fn new(active: &Settings, generation: u16) -> Self {
        Self { staged: *active.bytes(), lock: LOCKED, stage: Stage::Applied, generation }
    }

    #[must_use]
    pub const fn is_unlocked(&self) -> bool {
        self.lock == UNLOCKED
    }

    #[must_use]
    pub fn read(&self, active: &Settings, location: u8) -> Option<u8> {
        let word = |value: u16, high: u8| value.to_be_bytes()[usize::from(location - high)];
        Some(match location {
            0x00 => SETTINGS_LAST,
            STATE_AT | COMMIT_AT => self.stage as u8,
            LOCK_AT => self.lock,
            0x03 => FORMAT_VERSION,
            0x04..=0x05 => word(self.generation, 0x04),
            0x06..=0x07 => word(crc16(active.bytes()), 0x06),
            RECENTRE_AT => 0,
            SETTINGS_AT..=SETTINGS_LAST => self.staged[usize::from(location - SETTINGS_AT)],
            _ => return None,
        })
    }

    pub fn write(&mut self, location: u8, value: u8) -> BankWrite {
        if location == LOCK_AT {
            self.lock = value;
            return BankWrite::Stored;
        }
        if !self.is_unlocked() {
            return BankWrite::Refused;
        }
        match location {
            RECENTRE_AT => BankWrite::Recentre,
            COMMIT_AT if value == COMMIT => self.commit(),
            SETTINGS_AT..=SETTINGS_LAST => {
                self.staged[usize::from(location - SETTINGS_AT)] = value;
                self.stage = Stage::Staged;
                BankWrite::Stored
            }
            _ => BankWrite::Refused,
        }
    }

    fn commit(&mut self) -> BankWrite {
        match Settings::parse(&self.staged) {
            Some(settings) => {
                self.applied(&settings);
                BankWrite::Commit(settings)
            }
            None => {
                self.stage = Stage::Refused;
                BankWrite::Stored
            }
        }
    }

    pub fn applied(&mut self, settings: &Settings) {
        self.staged = *settings.bytes();
        self.stage = Stage::Applied;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn relock(&mut self) {
        self.lock = LOCKED;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODE_AT: u8 = SETTINGS_AT;
    const TIMEOUT_AT: u8 = SETTINGS_AT + 2;

    fn bank() -> SettingsBank {
        SettingsBank::new(&Settings::DEFAULT, 7)
    }

    #[test]
    fn a_serial_number_is_the_product_mark_and_a_hash_of_the_whole_unique_id() {
        let uid = [0; UID_BYTES];
        let serial = serial_number(&uid);
        assert_eq!(serial, [0xDB, 0x4B, 0x15, 0xEC, 0x7B, 0xF0, 0xB5, 0x07]);
        for at in 0..UID_BYTES {
            let mut other = uid;
            other[at] = 1;
            assert_ne!(serial_number(&other), serial, "byte {at} of the unique ID does not count");
        }
    }

    #[test]
    fn a_locked_bank_refuses_everything_but_its_lock() {
        let mut bank = bank();
        assert_eq!(bank.write(MODE_AT, 1), BankWrite::Refused);
        assert_eq!(bank.write(LOCK_AT, UNLOCKED), BankWrite::Stored);
        assert_eq!(bank.write(MODE_AT, 1), BankWrite::Stored);
    }

    #[test]
    fn a_commit_hands_over_valid_settings_once_and_counts_a_generation() {
        let mut bank = bank();
        bank.write(LOCK_AT, UNLOCKED);
        bank.write(MODE_AT, 1);
        assert_eq!(bank.read(&Settings::DEFAULT, COMMIT_AT), Some(1));
        assert!(matches!(bank.write(COMMIT_AT, COMMIT), BankWrite::Commit(s) if s.port_mode().has_encoder()));
        assert_eq!(bank.read(&Settings::DEFAULT, COMMIT_AT), Some(0));
        assert_eq!(bank.generation, 8);
    }

    #[test]
    fn an_invalid_commit_changes_nothing_and_says_so() {
        let mut bank = bank();
        bank.write(LOCK_AT, UNLOCKED);
        bank.write(TIMEOUT_AT, 0);
        assert_eq!(bank.write(COMMIT_AT, COMMIT), BankWrite::Stored);
        assert_eq!(bank.read(&Settings::DEFAULT, COMMIT_AT), Some(2));
        assert_eq!(bank.generation, 7);
    }

    #[test]
    fn locations_outside_the_map_do_not_exist() {
        assert_eq!(bank().read(&Settings::DEFAULT, 0x0A), None);
        assert_eq!(bank().read(&Settings::DEFAULT, SETTINGS_LAST + 1), None);
        assert_eq!(bank().read(&Settings::DEFAULT, 0), Some(0x83));
    }
}
