use dali2rust_button_record::bank::{
    crc16, Stage, COMMIT, COMMIT_AT, CRC_AT, FORMAT_AT, FORMAT_VERSION, GENERATION_AT, LOCKED, LOCK_AT, RECENTRE_AT,
    SETTINGS_AT, SETTINGS_LAST, STATE_AT, UNLOCKED,
};
pub use dali2rust_button_record::bank::SETTINGS_BANK;
pub use dali2rust_button_record::statistics::STATISTICS_BANK;

use crate::settings::{Settings, SETTINGS_BYTES};
use crate::sha256::sha256;

pub const UID_BYTES: usize = 12;
pub const SERIAL_BYTES: usize = 8;
const SERIAL_MARK: [u8; 2] = [0xDB, 0x4B];

const LAST_BANK_LOCATION: u8 = 0x02;
const IDENTITY_LAST: u8 = 0x1A;
const VERSION_2_0: u8 = 0x08;
const NOT_IMPLEMENTED: u8 = 0xFF;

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
        LAST_BANK_LOCATION => STATISTICS_BANK,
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
pub enum BankWrite {
    Refused,
    Stored,
    Recentre,
    Commit,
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
            FORMAT_AT => FORMAT_VERSION,
            GENERATION_AT..=0x05 => word(self.generation, GENERATION_AT),
            CRC_AT..=0x07 => word(crc16(active.bytes()), CRC_AT),
            RECENTRE_AT => 0,
            SETTINGS_AT..=SETTINGS_LAST => self.staged[usize::from(location - SETTINGS_AT)],
            _ => return None,
        })
    }

    pub fn write(&mut self, active: &Settings, location: u8, value: u8) -> BankWrite {
        if location == LOCK_AT {
            self.lock = value;
            if !self.is_unlocked() {
                self.discard(active);
            }
            return BankWrite::Stored;
        }
        if !self.is_unlocked() {
            return BankWrite::Refused;
        }
        match location {
            RECENTRE_AT => BankWrite::Recentre,
            COMMIT_AT if value == COMMIT => BankWrite::Commit,
            SETTINGS_AT..=SETTINGS_LAST => {
                self.staged[usize::from(location - SETTINGS_AT)] = value;
                self.stage = Stage::Staged;
                BankWrite::Stored
            }
            _ => BankWrite::Refused,
        }
    }

    pub fn commit(&mut self) -> Option<Settings> {
        let settings = Settings::parse(&self.staged).ok();
        match &settings {
            Some(settings) => self.applied(settings),
            None => self.stage = Stage::Refused,
        }
        settings
    }

    pub fn applied(&mut self, settings: &Settings) {
        self.discard(settings);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn relock(&mut self, active: &Settings) {
        self.lock = LOCKED;
        self.discard(active);
    }

    fn discard(&mut self, active: &Settings) {
        self.staged = *active.bytes();
        self.stage = Stage::Applied;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODE_AT: u8 = SETTINGS_AT;
    const GROUP_AT: u8 = SETTINGS_AT + 2;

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
        assert_eq!(bank.write(&Settings::DEFAULT, MODE_AT, 1), BankWrite::Refused);
        assert_eq!(bank.write(&Settings::DEFAULT, LOCK_AT, UNLOCKED), BankWrite::Stored);
        assert_eq!(bank.write(&Settings::DEFAULT, MODE_AT, 1), BankWrite::Stored);
    }

    #[test]
    fn a_commit_hands_over_valid_settings_once_and_counts_a_generation() {
        let mut bank = bank();
        bank.write(&Settings::DEFAULT, LOCK_AT, UNLOCKED);
        bank.write(&Settings::DEFAULT, MODE_AT, 1);
        assert_eq!(bank.read(&Settings::DEFAULT, COMMIT_AT), Some(1));
        assert_eq!(bank.write(&Settings::DEFAULT, COMMIT_AT, COMMIT), BankWrite::Commit);
        assert!(bank.commit().is_some_and(|settings| settings.port_mode().has_encoder()));
        assert_eq!(bank.read(&Settings::DEFAULT, COMMIT_AT), Some(0));
        assert_eq!(bank.generation, 8);
    }

    #[test]
    fn an_invalid_commit_changes_nothing_and_says_so() {
        let mut bank = bank();
        bank.write(&Settings::DEFAULT, LOCK_AT, UNLOCKED);
        bank.write(&Settings::DEFAULT, GROUP_AT, 32);
        assert_eq!(bank.write(&Settings::DEFAULT, COMMIT_AT, COMMIT), BankWrite::Commit);
        assert_eq!(bank.commit(), None);
        assert_eq!(bank.read(&Settings::DEFAULT, COMMIT_AT), Some(2));
        assert_eq!(bank.generation, 7);
    }

    #[test]
    fn closing_the_lock_discards_what_was_staged_or_refused() {
        for (at, value, commits) in [(MODE_AT, 1, false), (GROUP_AT, 32, true)] {
            let mut bank = bank();
            bank.write(&Settings::DEFAULT, LOCK_AT, UNLOCKED);
            bank.write(&Settings::DEFAULT, at, value);
            assert!(!commits || bank.commit().is_none());
            assert_ne!(bank.read(&Settings::DEFAULT, STATE_AT), Some(0));
            bank.write(&Settings::DEFAULT, LOCK_AT, LOCKED);
            assert_eq!(bank.read(&Settings::DEFAULT, STATE_AT), Some(0));
            assert_eq!(bank.read(&Settings::DEFAULT, at), Some(Settings::DEFAULT.bytes()[usize::from(at - SETTINGS_AT)]));
            assert_eq!(bank.generation, 7);
        }
    }

    #[test]
    fn opening_the_lock_again_keeps_what_was_staged() {
        let mut bank = bank();
        bank.write(&Settings::DEFAULT, LOCK_AT, UNLOCKED);
        bank.write(&Settings::DEFAULT, MODE_AT, 1);
        bank.write(&Settings::DEFAULT, LOCK_AT, UNLOCKED);
        assert_eq!(bank.read(&Settings::DEFAULT, MODE_AT), Some(1));
        assert_eq!(bank.read(&Settings::DEFAULT, STATE_AT), Some(1));
    }

    #[test]
    fn locations_outside_the_map_do_not_exist() {
        assert_eq!(bank().read(&Settings::DEFAULT, 0x0A), None);
        assert_eq!(bank().read(&Settings::DEFAULT, SETTINGS_LAST + 1), None);
        assert_eq!(bank().read(&Settings::DEFAULT, 0), Some(0xFB));
    }
}
