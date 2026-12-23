use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::{crc16, BankSpan, RecordState, Settings, SettingsHeader, HEADER, RECORD, SETTINGS_BYTES};
use dali2rust_domain::dali::dev103::Device103Address;
use dali2rust_domain::registry::ButtonSettingsCopy;

use super::dev103_button::{read_span, RECORD_IN_CHANGE};
use super::memory_bank::BankHolder;
use crate::runtime::executor::SemanticDaliError;

pub const NOT_A_BUTTON: &str = "not_a_button";
pub const RECORD_UNKNOWN: &str = "button_record_unknown";

mod write;

pub use write::{recentre_knob, write_button_settings, SettingsWrite, SettingsWritten, LOCK_NOT_RESTORED, RESULT_UNKNOWN, SETTINGS_CHANGED};

const READ_ATTEMPTS: u8 = 3;
const PIECE: u16 = 59;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsRead {
    pub header: SettingsHeader,
    pub changed: Option<Settings>,
}

pub fn read_button_settings(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    known: Option<&ButtonSettingsCopy>,
) -> Result<SettingsRead, SemanticDaliError> {
    let holder = BankHolder::Device(Device103Address::Short(short_address));
    let mut before = header(controller, holder)?;
    for _ in 0..READ_ATTEMPTS {
        if known.is_some_and(|known| is_copy_of(known, &before)) {
            return Ok(SettingsRead { header: before, changed: None });
        }
        if before.state != RecordState::Applied {
            return Err(SemanticDaliError::Conflict(RECORD_IN_CHANGE));
        }
        let record = read_record(controller, holder)?;
        let after = header(controller, holder)?;
        if after == before && crc16(&record) == before.checksum {
            let settings = Settings::parse(&record).map_err(|_| SemanticDaliError::Conflict(RECORD_UNKNOWN))?;
            return Ok(SettingsRead { header: before, changed: Some(settings) });
        }
        before = after;
    }
    Err(SemanticDaliError::Conflict(RECORD_IN_CHANGE))
}

pub fn settings_generation(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
) -> Result<u16, SemanticDaliError> {
    header(controller, BankHolder::Device(Device103Address::Short(short_address))).map(|header| header.generation)
}

fn is_copy_of(known: &ButtonSettingsCopy, header: &SettingsHeader) -> bool {
    (known.generation, known.checksum()) == (header.generation, header.checksum)
}

fn header(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<SettingsHeader, SemanticDaliError> {
    SettingsHeader::parse(&read_span(controller, holder, HEADER)?).ok_or(SemanticDaliError::Conflict(NOT_A_BUTTON))
}

fn read_record(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<[u8; SETTINGS_BYTES], SemanticDaliError> {
    let mut record = [0; SETTINGS_BYTES];
    for (start, piece) in (RECORD.start..).step_by(usize::from(PIECE)).zip(record.chunks_mut(usize::from(PIECE))) {
        let read = read_span(controller, holder, BankSpan { start, length: piece.len() as u16, ..RECORD })?;
        piece.copy_from_slice(&read);
    }
    Ok(record)
}

#[cfg(test)]
mod tests;
