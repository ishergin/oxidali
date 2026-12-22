use std::collections::HashMap;

use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, Special103Command};
use dali2rust_platform::dali::TransferOutcome;

const STANDARD_SPECIALS: u8 = Device103Address::Special(0).encode();
const DIRECT_DTR1_DTR0: u8 = Device103Address::Special(3).encode();
const LAST_LOCATION: u8 = 0xFF;

pub type BankLocations = Vec<Option<u8>>;

#[derive(Debug, Default)]
pub struct ControlDeviceBanks {
    banks: HashMap<(u8, u8), BankLocations>,
    dtr0: u8,
    dtr1: u8,
}

impl ControlDeviceBanks {
    pub fn hold(&mut self, short_address: u8, bank: u8, locations: BankLocations) {
        self.banks.insert((short_address, bank), locations);
    }

    pub fn forget(&mut self, short_address: u8) {
        self.banks.retain(|(holder, _), _| *holder != short_address);
    }

    pub fn hear(&mut self, frame: [u8; 3]) -> Option<TransferOutcome> {
        self.stage(frame);
        if let Some(register) = self.register_queried_by(frame) {
            return Some(TransferOutcome::Answer(register));
        }
        let holder = self.holder_asked(frame, Device103Command::ReadMemoryLocation)?;
        let location = self.dtr0;
        let Some(bank) = self.banks.get(&(holder, self.dtr1)) else {
            return Some(TransferOutcome::NoAnswer);
        };
        let value = bank.get(usize::from(location)).copied().flatten();
        self.dtr0 = location.saturating_add(u8::from(location < LAST_LOCATION));
        Some(value.map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer))
    }

    fn stage(&mut self, [address, selector, data]: [u8; 3]) {
        match address {
            DIRECT_DTR1_DTR0 => (self.dtr1, self.dtr0) = (selector, data),
            STANDARD_SPECIALS if selector == Special103Command::Dtr0 as u8 => self.dtr0 = data,
            STANDARD_SPECIALS if selector == Special103Command::Dtr1 as u8 => self.dtr1 = data,
            _ => {}
        }
    }

    fn register_queried_by(&self, frame: [u8; 3]) -> Option<u8> {
        let queries = [(Device103Command::QueryContentDtr0, self.dtr0), (Device103Command::QueryContentDtr1, self.dtr1)];
        queries.into_iter().find_map(|(query, held)| self.holder_asked(frame, query).map(|_| held))
    }

    fn holder_asked(&self, frame: [u8; 3], command: Device103Command) -> Option<u8> {
        self.banks
            .keys()
            .map(|(holder, _)| *holder)
            .find(|holder| command.frame(Device103Address::Short(*holder)).as_bytes() == frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLDER: u8 = 5;
    const BANK: u8 = 2;
    const READ: [u8; 3] = [0x0B, 0xFE, 0x3C];

    fn banks() -> ControlDeviceBanks {
        let mut banks = ControlDeviceBanks::default();
        banks.hold(HOLDER, BANK, vec![Some(0x83), None, Some(0x55)]);
        banks
    }

    #[test]
    fn successive_reads_walk_the_bank_and_an_unimplemented_location_is_silent() {
        let mut banks = banks();
        assert_eq!(banks.hear([0xC7, BANK, 0]), None);
        assert_eq!(banks.hear(READ), Some(TransferOutcome::Answer(0x83)));
        assert_eq!(banks.hear(READ), Some(TransferOutcome::NoAnswer));
        assert_eq!(banks.hear(READ), Some(TransferOutcome::Answer(0x55)));
        assert_eq!(banks.hear(READ), Some(TransferOutcome::NoAnswer), "past the last location");
    }

    #[test]
    fn both_ways_of_staging_the_address_select_the_same_location() {
        let mut banks = banks();
        banks.hear([0xC1, 0x31, BANK]);
        banks.hear([0xC1, 0x30, 2]);
        assert_eq!(banks.hear(READ), Some(TransferOutcome::Answer(0x55)));
    }

    #[test]
    fn an_absent_bank_is_silent_and_moves_no_location() {
        let mut banks = banks();
        banks.hear([0xC7, BANK + 1, 0]);
        assert_eq!(banks.hear(READ), Some(TransferOutcome::NoAnswer));
        banks.hear([0xC1, 0x31, BANK]);
        assert_eq!(banks.hear(READ), Some(TransferOutcome::Answer(0x83)));
    }

    #[test]
    fn a_holder_shows_where_its_pointer_stands() {
        let mut banks = banks();
        banks.hear([0xC7, BANK, 1]);
        assert_eq!(banks.hear(READ), Some(TransferOutcome::NoAnswer));
        assert_eq!(banks.hear([0x0B, 0xFE, 0x37]), Some(TransferOutcome::Answer(BANK)));
        assert_eq!(banks.hear([0x0B, 0xFE, 0x36]), Some(TransferOutcome::Answer(2)));
        assert_eq!(banks.hear([0x0D, 0xFE, 0x36]), None, "a device without banks is left to the script");
    }

    #[test]
    fn a_device_without_banks_is_left_to_the_script() {
        let mut banks = banks();
        assert_eq!(banks.hear([0x01, 0xFE, 0x3C]), None);
        banks.forget(HOLDER);
        assert_eq!(banks.hear(READ), None);
    }
}
