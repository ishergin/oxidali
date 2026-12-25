use std::ops::Range;

use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::record::bank::{
    COMMIT, COMMIT_AT, LOCKED, LOCK_AT, RECENTRE_AT, SETTINGS_AT, UNLOCKED,
};
use dali2rust_domain::dali::db4b::{crc16, RecordState, Settings, SettingsHeader, SETTINGS_BANK, SETTINGS_BYTES};
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command};
use dali2rust_domain::registry::ButtonSettingsCopy;

use super::{header, is_copy_of, read_record};
use crate::runtime::executor::dev103::send;
use crate::runtime::executor::memory_bank::{write_device_bank, BankHolder, DEVICE_UNIT_BYTES};
use crate::runtime::executor::SemanticDaliError;

pub const SETTINGS_CHANGED: &str = "settings_changed";
pub const SETTINGS_REFUSED: &str = "button_settings_refused";
pub const LOCK_NOT_RESTORED: &str = "button_lock_not_restored";
pub const RESULT_UNKNOWN: &str = "button_settings_result_unknown";

const WRITE_ATTEMPTS: u8 = 2;
const COMMIT_ATTEMPTS: u8 = 2;
const VERDICT_ATTEMPTS: u8 = 3;
const PUT_ATTEMPTS: u8 = 3;
const RECENTRE: u8 = 1;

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
        header.checksum == crc16(self.wanted.bytes())
    }

    fn known_bytes(&self, header: &SettingsHeader) -> Option<&[u8; SETTINGS_BYTES]> {
        let known = self.known.filter(|_| header.state == RecordState::Applied)?;
        is_copy_of(known, header).then_some(known.settings.bytes())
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
    if write.is_in_force(&found) {
        let locked = found.is_settled() || close_the_lock(controller, button, PUT_ATTEMPTS);
        return Ok(SettingsWritten { header: found, locked });
    }
    if found.generation != write.base_generation {
        let _ = found.is_settled() || close_the_lock(controller, button, 1);
        return Err(SemanticDaliError::Conflict(SETTINGS_CHANGED));
    }
    let opened = open_the_lock(controller, button);
    let written = opened.and_then(|()| put_in_force(controller, button, write, &found));
    let locked = close_the_lock(controller, button, if written.is_ok() { PUT_ATTEMPTS } else { 1 });
    written.map(|header| SettingsWritten { header, locked })
}

pub fn recentre_knob(controller: &mut impl DaliApplicationController, short_address: u8) -> Result<(), SemanticDaliError> {
    let button = Device103Address::Short(short_address);
    let opened = open_the_lock(controller, button);
    let centred = opened.and_then(|()| put(controller, button, RECENTRE_AT, &[RECENTRE]));
    let locked = close_the_lock(controller, button, PUT_ATTEMPTS);
    centred?;
    if locked { Ok(()) } else { Err(SemanticDaliError::OperationFailed(LOCK_NOT_RESTORED)) }
}

// IEC 62386-103 §9.10.5
fn open_the_lock(controller: &mut impl DaliApplicationController, button: Device103Address) -> Result<(), SemanticDaliError> {
    let ends_every_write = Device103Command::QueryDeviceCapabilities.frame(Device103Address::Broadcast);
    controller.step(|c| send(c, ends_every_write, true))?;
    put(controller, button, LOCK_AT, &[UNLOCKED])
}

fn close_the_lock(controller: &mut impl DaliApplicationController, button: Device103Address, attempts: u8) -> bool {
    controller.unyielding(|c| put_within(c, button, (LOCK_AT, &[LOCKED]), attempts)).is_ok()
}

fn never_left(error: SemanticDaliError) -> bool {
    error.is_preempted() || error.is_held()
}

fn put_in_force(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    write: &SettingsWrite<'_>,
    found: &SettingsHeader,
) -> Result<SettingsHeader, SemanticDaliError> {
    let mut known = write.known_bytes(found);
    for _ in 0..WRITE_ATTEMPTS {
        match known.take() {
            Some(held) => stage(controller, button, held, write.wanted.bytes())?,
            None => stage_over_what_is_read(controller, button, write.wanted.bytes())?,
        }
        let after = commit(controller, button, found.generation)?;
        if write.is_in_force(&after) {
            return Ok(after);
        }
        if after.generation != found.generation {
            return Err(SemanticDaliError::Conflict(SETTINGS_CHANGED));
        }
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
    let mut seen = header(controller, BankHolder::Device(button))?;
    for _ in 0..COMMIT_ATTEMPTS {
        if seen.generation != generation {
            break;
        }
        match put_once(controller, button, COMMIT_AT, &[COMMIT]) {
            Err(error) if never_left(error) => return Err(error),
            _ => seen = verdict(controller, button)?,
        }
        if seen.state != RecordState::Staged {
            break;
        }
    }
    Ok(seen)
}

fn verdict(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
) -> Result<SettingsHeader, SemanticDaliError> {
    let judged = controller.unyielding(|c| {
        (0..VERDICT_ATTEMPTS).find_map(|_| header(c, BankHolder::Device(button)).ok())
    });
    judged.ok_or(SemanticDaliError::OperationFailed(RESULT_UNKNOWN))
}

fn put(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    location: u8,
    bytes: &[u8],
) -> Result<(), SemanticDaliError> {
    put_within(controller, button, (location, bytes), PUT_ATTEMPTS)
}

fn put_within(
    controller: &mut impl DaliApplicationController,
    button: Device103Address,
    (location, bytes): (u8, &[u8]),
    attempts: u8,
) -> Result<(), SemanticDaliError> {
    let mut put = put_once(controller, button, location, bytes);
    for _ in 1..attempts {
        if !put.is_err_and(|error| error.is_unproved() || error.is_bus_contended()) {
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
