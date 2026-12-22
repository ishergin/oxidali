use std::collections::HashMap;

use dali2rust_domain::dali::db4b::SETTINGS_BANK;
use dali2rust_domain::dali::dev103::{
    Device103Address, Device103Command, ForwardFrame24, Instance103Command, InstanceAddress, Special103Command,
};
use dali2rust_gear_model::device_memory::ButtonMemory;
use dali2rust_gear_model::input_device::instances_of;
use dali2rust_platform::dali::TransferOutcome;

const STANDARD_SPECIALS: u8 = Device103Address::Special(0).encode();
const DIRECT_DTR1_DTR0: u8 = Device103Address::Special(3).encode();
const LAST_LOCATION: u8 = 0xFF;

const KEYS: usize = 4;
const SCHEME_AFTER_A_RESET: u8 = 0;

pub type BankLocations = Vec<Option<u8>>;

#[derive(Debug, Default)]
pub struct ControlDeviceBanks {
    banks: HashMap<(u8, u8), BankLocations>,
    buttons: HashMap<u8, ButtonMemory>,
    schemes: HashMap<u8, [u8; KEYS]>,
    setting: Option<[u8; 3]>,
    dtr0: u8,
    dtr1: u8,
    enabling: Option<u8>,
    write_enabled: Option<u8>,
}

impl ControlDeviceBanks {
    pub fn hold(&mut self, short_address: u8, bank: u8, locations: BankLocations) {
        self.banks.insert((short_address, bank), locations);
    }

    pub fn hold_button(&mut self, short_address: u8, button: ButtonMemory) {
        self.buttons.insert(short_address, button);
    }

    pub fn hold_event_schemes(&mut self, short_address: u8, scheme: u8) {
        self.schemes.insert(short_address, [scheme; KEYS]);
    }

    #[must_use]
    pub fn button(&self, short_address: u8) -> Option<&ButtonMemory> {
        self.buttons.get(&short_address)
    }

    pub fn forget(&mut self, short_address: u8) {
        self.banks.retain(|(holder, _), _| *holder != short_address);
        self.buttons.remove(&short_address);
        self.schemes.remove(&short_address);
    }

    pub fn hear(&mut self, frame: [u8; 3]) -> Option<TransferOutcome> {
        self.stage(frame);
        self.follow_the_schemes(frame);
        let enabling = std::mem::take(&mut self.enabling);
        if let Some(register) = self.register_queried_by(frame) {
            return Some(TransferOutcome::Answer(register));
        }
        if let Some(value) = written_by(frame) {
            return self.write(value);
        }
        self.follow_the_enable(frame, enabling);
        match self.holder_asked(frame, Device103Command::ReadMemoryLocation) {
            Some(holder) => Some(self.read_by(holder)),
            None => self.listed_by(frame),
        }
    }

    fn read_by(&mut self, holder: u8) -> TransferOutcome {
        let location = self.dtr0;
        let value = match (self.buttons.get(&holder), self.banks.get(&(holder, self.dtr1))) {
            (Some(button), _) if self.dtr1 == SETTINGS_BANK => button.read(location),
            (_, Some(bank)) => bank.get(usize::from(location)).copied().flatten(),
            _ => return TransferOutcome::NoAnswer,
        };
        self.answer_and_move_on(value)
    }

    // IEC 62386-103 §9.10.5
    fn write(&mut self, value: u8) -> Option<TransferOutcome> {
        let holder = self.write_enabled?;
        let button = self.buttons.get_mut(&holder).filter(|_| self.dtr1 == SETTINGS_BANK)?;
        let mode = button.settings().port_mode();
        let stored = button.write(self.dtr0, value);
        if button.settings().port_mode() != mode {
            self.schemes.entry(holder).and_modify(|schemes| *schemes = [SCHEME_AFTER_A_RESET; KEYS]);
        }
        Some(self.answer_and_move_on(stored))
    }

    // IEC 62386-103 §9.6.2
    fn follow_the_schemes(&mut self, frame: [u8; 3]) {
        let set = scheme_of(frame, Instance103Command::SetEventScheme);
        let twice = std::mem::replace(&mut self.setting, set.map(|_| frame)) == Some(frame);
        let Some((holder, key)) = set.filter(|_| twice) else { return };
        self.setting = None;
        if let Some(scheme) = self.schemes.get_mut(&holder).and_then(|schemes| schemes.get_mut(key)) {
            *scheme = self.dtr0;
        }
    }

    fn follow_the_enable(&mut self, frame: [u8; 3], enabling: Option<u8>) {
        if is_a_register(frame) {
            return;
        }
        let asked = self.holder_asked(frame, Device103Command::EnableWriteMemory);
        self.write_enabled = asked.filter(|_| enabling == asked);
        self.enabling = asked.filter(|_| self.write_enabled.is_none());
    }

    fn answer_and_move_on(&mut self, value: Option<u8>) -> TransferOutcome {
        self.dtr0 = self.dtr0.saturating_add(u8::from(self.dtr0 < LAST_LOCATION));
        value.map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer)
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

    fn listed_by(&self, frame: [u8; 3]) -> Option<TransferOutcome> {
        let count = self.holder_asked(frame, Device103Command::QueryNumberOfInstances);
        if let Some(button) = count.and_then(|holder| self.buttons.get(&holder)) {
            return Some(TransferOutcome::Answer(button.settings().port_mode().instances() as u8));
        }
        if let Some((holder, key)) = scheme_of(frame, Instance103Command::QueryEventScheme) {
            return self.schemes.get(&holder)?.get(key).copied().map(TransferOutcome::Answer);
        }
        let query = ForwardFrame24::from_bytes(frame);
        let (Some(Device103Address::Short(holder)), Some(InstanceAddress::Number(number))) =
            (query.address(), query.instance())
        else {
            return None;
        };
        let asked = query.opcode() == Instance103Command::QueryInstanceType.metadata().opcode;
        let listed = instances_of(self.buttons.get(&holder).filter(|_| asked)?.settings().port_mode());
        let kind = listed.get(usize::from(number)).map(|instance| instance.instance_type);
        Some(kind.map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer))
    }

    fn holder_asked(&self, frame: [u8; 3], command: Device103Command) -> Option<u8> {
        self.banks
            .keys()
            .map(|(holder, _)| *holder)
            .chain(self.buttons.keys().copied())
            .find(|holder| command.frame(Device103Address::Short(*holder)).as_bytes() == frame)
    }
}

fn scheme_of(frame: [u8; 3], command: Instance103Command) -> Option<(u8, usize)> {
    let frame = ForwardFrame24::from_bytes(frame);
    match (frame.address(), frame.instance()) {
        (Some(Device103Address::Short(holder)), Some(InstanceAddress::Number(number))) => {
            (frame.opcode() == command.metadata().opcode).then_some((holder, usize::from(number)))
        }
        _ => None,
    }
}

fn written_by([address, selector, value]: [u8; 3]) -> Option<u8> {
    (address == STANDARD_SPECIALS && selector == Special103Command::WriteMemoryLocation as u8).then_some(value)
}

fn is_a_register([address, selector, _]: [u8; 3]) -> bool {
    let registers = [Special103Command::Dtr0 as u8, Special103Command::Dtr1 as u8, Special103Command::Dtr2 as u8];
    address == DIRECT_DTR1_DTR0 || address == STANDARD_SPECIALS && registers.contains(&selector)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_domain::dali::db4b::record::bank::{COMMIT, COMMIT_AT, LOCK_AT, SETTINGS_AT, UNLOCKED};
    use dali2rust_domain::dali::db4b::record::{PortMode, Settings, SettingsWriter};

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

    #[test]
    fn a_button_takes_a_write_only_between_the_enable_pair_and_the_next_command() {
        const ENABLE: [u8; 3] = [0x0B, 0xFE, 0x15];
        const UNLOCK: [u8; 3] = [0xC1, 0x20, UNLOCKED];
        let mut banks = ControlDeviceBanks::default();
        banks.hold_button(HOLDER, ButtonMemory::new(Settings::DEFAULT, 7));
        let point_at_the_lock = [0xC7, SETTINGS_BANK, LOCK_AT];
        banks.hear(point_at_the_lock);
        assert_eq!(banks.hear(UNLOCK), None, "nobody enabled the write");
        banks.hear(ENABLE);
        assert_eq!(banks.hear(UNLOCK), None, "one frame of the pair enables nothing");
        banks.hear(ENABLE);
        banks.hear(ENABLE);
        assert_eq!(banks.hear(UNLOCK), Some(TransferOutcome::Answer(UNLOCKED)));
        banks.hear(point_at_the_lock);
        assert_eq!(banks.hear(READ), Some(TransferOutcome::Answer(UNLOCKED)));
        banks.hear(point_at_the_lock);
        assert_eq!(banks.hear(UNLOCK), None, "the reading ended the enable");
    }

    #[test]
    fn a_button_lists_the_instances_of_the_port_mode_in_force() {
        let mut banks = ControlDeviceBanks::default();
        let knob = SettingsWriter::new(PortMode::EncoderAndTwoKeys).finish().expect("a valid record");
        banks.hold_button(HOLDER, ButtonMemory::new(knob, 7));
        assert_eq!(banks.hear([0x0B, 0xFE, 0x35]), Some(TransferOutcome::Answer(3)));
        let types: Vec<_> = (0..4).map(|number| banks.hear([0x0B, number, 0x80])).collect();
        let [knob, key] = [2, 1].map(|kind| Some(TransferOutcome::Answer(kind)));
        assert_eq!(types, [knob, key, key, Some(TransferOutcome::NoAnswer)]);
        assert_eq!(banks.hear([0x0B, 0, 0x8B]), None, "the scheme stays the script's");
    }

    #[test]
    fn a_button_takes_a_scheme_sent_twice_and_forgets_it_with_another_port_mode() {
        const SET: [u8; 3] = [0x0B, 1, 0x67];
        let mut banks = ControlDeviceBanks::default();
        banks.hold_button(HOLDER, ButtonMemory::new(Settings::DEFAULT, 7));
        banks.hold_event_schemes(HOLDER, 0);
        let scheme = |banks: &mut ControlDeviceBanks, key| banks.hear([0x0B, key, 0x8B]);
        banks.hear([0xC1, 0x30, 2]);
        banks.hear(SET);
        assert_eq!(scheme(&mut banks, 1), Some(TransferOutcome::Answer(0)), "one frame of the pair sets nothing");
        banks.hear(SET);
        banks.hear(SET);
        assert_eq!([0, 1].map(|key| scheme(&mut banks, key)), [0, 2].map(|held| Some(TransferOutcome::Answer(held))));
        let knob = SettingsWriter::new(PortMode::EncoderAndTwoKeys).finish().expect("a valid record");
        for (location, value) in [(LOCK_AT, UNLOCKED), (SETTINGS_AT, knob.bytes()[0]), (COMMIT_AT, COMMIT)] {
            banks.hear([0xC7, SETTINGS_BANK, location]);
            banks.hear([0x0B, 0xFE, 0x15]);
            banks.hear([0x0B, 0xFE, 0x15]);
            banks.hear([0xC1, 0x20, value]);
        }
        assert_eq!(banks.button(HOLDER).expect("the button").settings().port_mode(), PortMode::EncoderAndTwoKeys);
        assert_eq!(scheme(&mut banks, 1), Some(TransferOutcome::Answer(0)));
    }
}
