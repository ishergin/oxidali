use std::collections::BTreeMap;

use dali2rust_button_core::banks::{BankWrite, SettingsBank};
use dali2rust_button_record::{PortMode, Settings, SettingsWriter};
use dali2rust_domain::dali::db4b::{BankSpan, IDENTITY, IDENTITY_LEN, LAST_BANK, SETTINGS_BANK};

const LAST_LOCATION: u8 = 0xFF;
const GTIN_LEN: u16 = 6;
// IEC 62386-103 Table 9
const FIRMWARE_VERSION: BankSpan = BankSpan { bank: IDENTITY.bank, start: IDENTITY.start + GTIN_LEN, length: 2 };

#[derive(Debug, Clone, Copy)]
pub struct ButtonSpec {
    pub identity: [u8; IDENTITY_LEN],
    pub port_mode: PortMode,
    pub generation: u16,
}

#[derive(Debug, Clone)]
pub struct ButtonMemory {
    active: Settings,
    bank: SettingsBank,
}

impl ButtonMemory {
    #[must_use]
    pub const fn new(active: Settings, generation: u16) -> Self {
        Self { bank: SettingsBank::new(&active, generation), active }
    }

    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.active
    }

    #[must_use]
    pub fn read(&self, location: u8) -> Option<u8> {
        self.bank.read(&self.active, location)
    }

    // IEC 62386-103 §9.10.5
    pub fn write(&mut self, location: u8, value: u8) -> Option<u8> {
        match self.bank.write(&self.active, location, value) {
            BankWrite::Refused => return None,
            BankWrite::Commit => self.active = self.bank.commit().unwrap_or(self.active),
            BankWrite::Stored | BankWrite::Recentre => {}
        }
        Some(value)
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeviceMemory {
    banks: BTreeMap<u8, BTreeMap<u16, u8>>,
    button: Option<ButtonMemory>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankAnswer {
    pub value: Option<u8>,
    pub next_location: u8,
}

impl BankAnswer {
    // IEC 62386-103 §9.10.4
    const fn at(location: u8, value: Option<u8>) -> Self {
        Self { value, next_location: location.saturating_add((location < LAST_LOCATION) as u8) }
    }
}

impl DeviceMemory {
    // IEC 62386-103 §9.10.6
    #[must_use]
    pub fn of_panel() -> Self {
        let mut memory = Self::default();
        memory.hold(LAST_BANK, &[LAST_BANK.bank]);
        memory
    }

    #[must_use]
    pub fn of_button(button: &ButtonSpec) -> Self {
        let settings = SettingsWriter::new(button.port_mode).finish().unwrap_or_default();
        let mut memory = Self { button: Some(ButtonMemory::new(settings, button.generation)), ..Self::default() };
        memory.hold(LAST_BANK, &[SETTINGS_BANK]);
        memory.hold(IDENTITY, &button.identity);
        memory
    }

    pub fn hold_firmware_version(&mut self, version: [u8; 2]) {
        self.hold(FIRMWARE_VERSION, &version);
    }

    fn hold(&mut self, span: BankSpan, bytes: &[u8]) {
        self.banks.entry(span.bank).or_default().extend((span.start..).zip(bytes.iter().copied()));
    }

    #[must_use]
    pub fn settings(&self) -> Option<&Settings> {
        self.button.as_ref().map(ButtonMemory::settings)
    }

    // IEC 62386-103 §9.10.4
    #[must_use]
    pub fn read(&self, bank: u8, location: u8) -> Option<BankAnswer> {
        let value = match &self.button {
            Some(button) if bank == SETTINGS_BANK => button.read(location),
            _ => self.banks.get(&bank)?.get(&u16::from(location)).copied(),
        };
        Some(BankAnswer::at(location, value))
    }

    // IEC 62386-103 §9.10.5
    pub fn write(&mut self, bank: u8, location: u8, value: u8) -> Option<BankAnswer> {
        let stored = match &mut self.button {
            Some(button) if bank == SETTINGS_BANK => button.write(location, value),
            _ => self.banks.get(&bank).map(|_| None)?,
        };
        Some(BankAnswer::at(location, stored))
    }
}
