use std::collections::BTreeMap;

use dali2rust_button_record::Settings;
use dali2rust_domain::dali::db4b::{
    crc16, BankSpan, RecordState, SettingsHeader, HEADER, IDENTITY, IDENTITY_LEN, LAST_BANK, RECORD,
    SETTINGS_BANK,
};

const LAST_LOCATION: u8 = 0xFF;
const PORT_MODE_AT: usize = 0;
const GTIN_LEN: u16 = 6;
// IEC 62386-103 Table 9
const FIRMWARE_VERSION: BankSpan = BankSpan { bank: IDENTITY.bank, start: IDENTITY.start + GTIN_LEN, length: 2 };

#[derive(Debug, Clone, Copy)]
pub struct ButtonSpec {
    pub identity: [u8; IDENTITY_LEN],
    pub port_mode: u8,
    pub generation: u16,
}

#[derive(Debug, Clone, Default)]
pub struct DeviceMemory(BTreeMap<u8, BTreeMap<u16, u8>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankRead {
    pub value: Option<u8>,
    pub next_location: u8,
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
        let mut record = *Settings::DEFAULT.bytes();
        record[PORT_MODE_AT] = button.port_mode;
        let header = SettingsHeader {
            state: RecordState::Applied,
            generation: button.generation,
            checksum: crc16(&record),
        };
        let mut memory = Self::default();
        memory.hold(LAST_BANK, &[SETTINGS_BANK]);
        memory.hold(IDENTITY, &button.identity);
        memory.hold(HEADER, &header.to_bytes());
        memory.hold(RECORD, &record);
        memory
    }

    pub fn hold_firmware_version(&mut self, version: [u8; 2]) {
        self.hold(FIRMWARE_VERSION, &version);
    }

    fn hold(&mut self, span: BankSpan, bytes: &[u8]) {
        self.0.entry(span.bank).or_default().extend((span.start..).zip(bytes.iter().copied()));
    }

    // IEC 62386-103 §9.10.4
    #[must_use]
    pub fn read(&self, bank: u8, location: u8) -> Option<BankRead> {
        self.0.get(&bank).map(|locations| BankRead {
            value: locations.get(&u16::from(location)).copied(),
            next_location: location.saturating_add(u8::from(location < LAST_LOCATION)),
        })
    }
}
