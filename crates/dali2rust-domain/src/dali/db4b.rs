use dali2rust_contracts::msg::{ButtonIdentity, ButtonPortMode, ButtonReadout};

use super::banks::identity::MASK;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankSpan {
    pub bank: u8,
    pub start: u16,
    pub length: u16,
}

const IDENTITY_BANK: u8 = 0;
pub const SETTINGS_BANK: u8 = 2;

const GTIN_LEN: usize = 6;
const VERSION_LEN: usize = 2;
const SERIAL_LEN: usize = 8;
pub const IDENTITY_LEN: usize = GTIN_LEN + VERSION_LEN + SERIAL_LEN + VERSION_LEN;
pub const HEADER_LEN: usize = 8;
pub const RECORD_LEN: usize = 116;

// IEC 62386-103 §9.10.6
pub const LAST_BANK: BankSpan = BankSpan { bank: IDENTITY_BANK, start: 0x02, length: 1 };
pub const IDENTITY: BankSpan = BankSpan { bank: IDENTITY_BANK, start: 0x03, length: IDENTITY_LEN as u16 };
pub const HEADER: BankSpan = BankSpan { bank: SETTINGS_BANK, start: 0x00, length: HEADER_LEN as u16 };
pub const RECORD: BankSpan = BankSpan { bank: SETTINGS_BANK, start: 0x10, length: RECORD_LEN as u16 };

const LAST_LOCATION: u8 = (RECORD.start + RECORD.length - 1) as u8;
const LOCKED: u8 = 0xFF;
const FORMAT_1: u8 = 1;
const PORT_MODE_AT: usize = 0;

const CRC16_REFLECTED: u16 = 0xA001;

// IEC 62386-105 Annex B
#[must_use]
pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(u16::MAX, |crc, byte| {
        (0..u8::BITS).fold(crc ^ u16::from(*byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { CRC16_REFLECTED } else { 0 }
        })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordState {
    Applied,
    Staged,
    Refused,
    Unread,
}

impl RecordState {
    const fn of(code: u8) -> Self {
        match code {
            0 => Self::Applied,
            1 => Self::Staged,
            2 => Self::Refused,
            _ => Self::Unread,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Applied => 0,
            Self::Staged => 1,
            Self::Refused => 2,
            Self::Unread => MASK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsHeader {
    pub state: RecordState,
    pub generation: u16,
    pub checksum: u16,
}

impl SettingsHeader {
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        match *bytes {
            [LAST_LOCATION, state, _, FORMAT_1, generation_high, generation_low, checksum_high, checksum_low] => {
                Some(Self {
                    state: RecordState::of(state),
                    generation: u16::from_be_bytes([generation_high, generation_low]),
                    checksum: u16::from_be_bytes([checksum_high, checksum_low]),
                })
            }
            _ => None,
        }
    }

    #[must_use]
    pub const fn to_bytes(self) -> [u8; HEADER_LEN] {
        let [generation_high, generation_low] = self.generation.to_be_bytes();
        let [checksum_high, checksum_low] = self.checksum.to_be_bytes();
        [
            LAST_LOCATION, self.state.code(), LOCKED, FORMAT_1,
            generation_high, generation_low, checksum_high, checksum_low,
        ]
    }

    #[must_use]
    pub fn vouches_for(&self, record: &[u8]) -> bool {
        record.len() == RECORD_LEN && crc16(record) == self.checksum
    }
}

// IEC 62386-103 §9.10.6
#[must_use]
pub fn parse_identity(bytes: &[u8]) -> Option<ButtonIdentity> {
    let bytes: &[u8; IDENTITY_LEN] = bytes.try_into().ok()?;
    let (gtin, rest) = bytes.split_first_chunk::<GTIN_LEN>()?;
    let (firmware, rest) = rest.split_first_chunk::<VERSION_LEN>()?;
    let (serial, rest) = rest.split_first_chunk::<SERIAL_LEN>()?;
    let (hardware, _) = rest.split_first_chunk::<VERSION_LEN>()?;
    Some(ButtonIdentity {
        gtin: unmasked(gtin),
        firmware: unmasked(firmware),
        serial: unmasked(serial),
        hardware: unmasked(hardware),
    })
}

fn unmasked<const N: usize>(bytes: &[u8; N]) -> Option<[u8; N]> {
    (*bytes != [MASK; N]).then_some(*bytes)
}

#[must_use]
pub fn identity_bytes(identity: &ButtonIdentity) -> [u8; IDENTITY_LEN] {
    let fields = identity.gtin.unwrap_or([MASK; GTIN_LEN]).into_iter()
        .chain(identity.firmware.unwrap_or([MASK; VERSION_LEN]))
        .chain(identity.serial.unwrap_or([MASK; SERIAL_LEN]))
        .chain(identity.hardware.unwrap_or([MASK; VERSION_LEN]));
    let mut bytes = [MASK; IDENTITY_LEN];
    for (slot, byte) in bytes.iter_mut().zip(fields) {
        *slot = byte;
    }
    bytes
}

#[must_use]
pub const fn port_mode_code(mode: ButtonPortMode) -> u8 {
    match mode {
        ButtonPortMode::FourKeys => 0,
        ButtonPortMode::EncoderAndTwoKeys => 1,
        ButtonPortMode::EncoderWithPushAndKey => 2,
    }
}

#[must_use]
pub const fn port_mode_from(code: u8) -> Option<ButtonPortMode> {
    match code {
        0 => Some(ButtonPortMode::FourKeys),
        1 => Some(ButtonPortMode::EncoderAndTwoKeys),
        2 => Some(ButtonPortMode::EncoderWithPushAndKey),
        _ => None,
    }
}

#[must_use]
pub fn readout(identity: ButtonIdentity, header: &SettingsHeader, record: &[u8]) -> Option<ButtonReadout> {
    header.vouches_for(record).then(|| ButtonReadout {
        identity,
        port_mode: record.get(PORT_MODE_AT).copied().and_then(port_mode_from),
        generation: header.generation,
    })
}

#[cfg(test)]
mod tests;
