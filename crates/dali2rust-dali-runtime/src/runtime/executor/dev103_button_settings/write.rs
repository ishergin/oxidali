use std::ops::Range;

use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::record::bank::{
    COMMIT, COMMIT_AT, LOCKED, LOCK_AT, SETTINGS_AT, UNLOCKED,
};
use dali2rust_domain::dali::db4b::{crc16, RecordState, Settings, SettingsHeader, SETTINGS_BANK, SETTINGS_BYTES};
use dali2rust_domain::dali::dev103::Device103Address;
use dali2rust_domain::registry::ButtonSettingsCopy;

use super::{header, read_record};
use crate::runtime::executor::memory_bank::{write_device_bank, BankHolder, DEVICE_UNIT_BYTES};
use crate::runtime::executor::SemanticDaliError;

pub const SETTINGS_CHANGED: &str = "settings_changed";
pub const SETTINGS_REFUSED: &str = "button_settings_refused";
pub const LOCK_NOT_RESTORED: &str = "button_lock_not_restored";

const WRITE_ATTEMPTS: u8 = 2;
const COMMIT_ATTEMPTS: u8 = 2;
const PUT_ATTEMPTS: u8 = 3;

#[derive(Debug, Clone, Copy)]
pub struct SettingsWrite<'a> {
    pub base_generation: u16,
    pub wanted: &'a Settings,
    pub known: Option<&'a ButtonSettingsCopy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsWritten {
    pub header: SettingsHeader,
    pub locked: bool,
}

impl SettingsWrite<'_> {
    fn is_in_force(&self, header: &SettingsHeader) -> bool {
        header.state == RecordState::Applied && header.checksum == crc16(self.wanted.bytes())
    }

    fn known_bytes(&self, header: &SettingsHeader) -> Option<&[u8; SETTINGS_BYTES]> {
        let known = self.known.filter(|_| header.state == RecordState::Applied)?;
        let same = (known.generation, known.checksum()) == (header.generation, header.checksum);
        same.then_some(known.settings.bytes())
    }
}

// IEC 62386-103 §9.10.5
pub fn write_button_settings(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    write: &SettingsWrite<'_>,
) -> Result<SettingsWritten, SemanticDaliError> {
    let button = Device103Address::Short(short_address);
    let found = header(controller, BankHolder::Device(button))?;
    if found.generation != write.base_generation {
        return Err(SemanticDaliError::Conflict(SETTINGS_CHANGED));
    }
    if write.is_in_force(&found) {
        return Ok(SettingsWritten { header: found, locked: true });
    }
    put(controller, button, LOCK_AT, &[UNLOCKED])?;
    let written = put_in_force(controller, button, write, &found);
    let locked = put(controller, button, LOCK_AT, &[LOCKED]).is_ok();
    written.map(|header| SettingsWritten { header, locked })
}

fn leaves_the_line(error: SemanticDaliError) -> bool {
    error.is_preempted() || error.is_held()
}

fn put_in_force(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    write: &SettingsWrite<'_>,
    found: &SettingsHeader,
) -> Result<SettingsHeader, SemanticDaliError> {
    let mut known = write.known_bytes(found);
    let mut generation = found.generation;
    for _ in 0..WRITE_ATTEMPTS {
        match known.take() {
            Some(held) => stage(controller, button, held, write.wanted.bytes())?,
            None => stage_over_what_is_read(controller, button, write.wanted.bytes())?,
        }
        let after = commit(controller, button, generation)?;
        if write.is_in_force(&after) {
            return Ok(after);
        }
        if after.state == RecordState::Applied && after.generation != generation.wrapping_add(1) {
            return Err(SemanticDaliError::Conflict(SETTINGS_CHANGED));
        }
        generation = after.generation;
    }
    Err(SemanticDaliError::Conflict(SETTINGS_REFUSED))
}

#[inline(never)]
fn stage_over_what_is_read(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    wanted: &[u8; SETTINGS_BYTES],
) -> Result<(), SemanticDaliError> {
    let held = read_record(controller, BankHolder::Device(button))?;
    stage(controller, button, &held, wanted)
}

fn stage(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    held: &[u8; SETTINGS_BYTES],
    wanted: &[u8; SETTINGS_BYTES],
) -> Result<(), SemanticDaliError> {
    changed_units(held, wanted)
        .into_iter()
        .try_for_each(|unit| put(controller, button, SETTINGS_AT + unit.start as u8, &wanted[unit]))
}

fn changed_units(held: &[u8; SETTINGS_BYTES], wanted: &[u8; SETTINGS_BYTES]) -> Vec<Range<usize>> {
    let differs = |at: &usize| held[*at] != wanted[*at];
    let mut units = Vec::new();
    let mut from = 0;
    while let Some(first) = (from..SETTINGS_BYTES).find(differs) {
        let end = (first + DEVICE_UNIT_BYTES).min(SETTINGS_BYTES);
        let last = (first..end).rfind(differs).unwrap_or(first);
        units.push(first..last + 1);
        from = end;
    }
    units
}

fn commit(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    generation: u16,
) -> Result<SettingsHeader, SemanticDaliError> {
    let holder = BankHolder::Device(button);
    let mut seen = header(controller, holder)?;
    for _ in 0..COMMIT_ATTEMPTS {
        if seen.generation != generation {
            return Err(SemanticDaliError::Conflict(SETTINGS_CHANGED));
        }
        match put_once(controller, button, COMMIT_AT, &[COMMIT]) {
            Err(error) if leaves_the_line(error) => return Err(error),
            _ => seen = header(controller, holder)?,
        }
        if seen.generation != generation || seen.state != RecordState::Staged {
            return Ok(seen);
        }
    }
    Ok(seen)
}

fn put(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    location: u8,
    bytes: &[u8],
) -> Result<(), SemanticDaliError> {
    let mut put = put_once(controller, button, location, bytes);
    for _ in 1..PUT_ATTEMPTS {
        if !put.is_err_and(SemanticDaliError::is_unproved) {
            break;
        }
        put = put_once(controller, button, location, bytes);
    }
    put
}

fn put_once(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    location: u8,
    bytes: &[u8],
) -> Result<(), SemanticDaliError> {
    controller.step(|c| write_device_bank(c, button, (SETTINGS_BANK, location), bytes))
}

#[cfg(test)]
mod tests;
