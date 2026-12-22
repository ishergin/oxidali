use std::collections::BTreeMap;

use dali2rust_contracts::msg::{ButtonIdentity, ButtonReadout};
use dali2rust_domain::dali::db4b::{port_mode_code, port_mode_from};
use dali2rust_domain::dali::dev103::MAX_DEVICE_GROUP;
use dali2rust_platform::slice_store::StoreError;

use super::input_devices::MAX_INPUT_DEVICES;
use super::persistence_slices::{
    decode_versioned_slice, PersistableButton, PersistableButtonsSlice, PersistableControllersGroup,
    BUTTONS_SLICE_VERSION,
};
use self::presence::{Heard, Segment};
use super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};

const LAST_SHORT_ADDRESS: u8 = 63;

pub(crate) type DeviceKey = (u8, u8);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Buttons {
    held: BTreeMap<DeviceKey, HeldButton>,
    segments: [Segment; MAX_DIRTY_ADAPTERS],
    joined_groups: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldButton {
    readout: ButtonReadout,
    heard: Heard,
}

impl Buttons {
    pub(crate) fn at(&self, key: DeviceKey) -> Option<ButtonReadout> {
        self.held.get(&key).map(|button| button.readout)
    }

    pub(crate) fn forget(&mut self, key: DeviceKey) -> bool {
        self.held.remove(&key).is_some()
    }

    fn place(&mut self, key: DeviceKey, readout: ButtonReadout) -> Vec<DeviceKey> {
        let mut changed = self.leave_other_addresses(key, &readout.identity);
        let known = self.held.get(&key).copied();
        let heard = known.map(|button| button.heard_if_same(&readout)).unwrap_or_default();
        self.held.insert(key, HeldButton { readout, heard });
        if known.is_none_or(|button| button.readout != readout) {
            changed.push(key);
        }
        changed
    }

    fn leave_other_addresses(&mut self, key: DeviceKey, identity: &ButtonIdentity) -> Vec<DeviceKey> {
        let same = |other: &HeldButton| other.readout.identity.serial == identity.serial;
        let left: Vec<DeviceKey> =
            self.held.iter().filter(|(at, other)| **at != key && same(other)).map(|(at, _)| *at).collect();
        for at in &left {
            log::info!("registry: button a{}/s{} is now at a{}/s{}", at.0, at.1, key.0, key.1);
            self.held.remove(at);
        }
        left
    }
}

impl RegistryStore {
    pub(crate) fn apply_button_read(&self, key: DeviceKey, button: Option<ButtonReadout>) -> Vec<DeviceKey> {
        let devices_held = self.input_devices_held();
        let mut inner = self.write_inner();
        if !inner.input_devices.contains_key(&key) {
            return Vec::new();
        }
        let changed = match button {
            Some(button) => inner.buttons.place(key, button),
            None => inner.buttons.forget(key).then_some(key).into_iter().collect(),
        };
        if changed.is_empty() {
            return changed;
        }
        let readopted = button.is_some() && inner.readopt_controllers_group(key.0);
        if !devices_held {
            let Inner { buttons, input_devices, .. } = &mut *inner;
            buttons.held.retain(|at, _| input_devices.contains_key(at));
        }
        inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
        drop(inner);
        self.dirty.mark_buttons_dirty();
        if readopted {
            self.join_the_controllers_group();
        }
        changed
    }

    pub fn input_device_button(&self, adapter_id: u8, short_address: u8) -> Option<ButtonReadout> {
        let key = (adapter_id, short_address);
        let inner = self.read_inner();
        inner.input_devices.contains_key(&key).then(|| inner.buttons.at(key)).flatten()
    }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableButtonsSlice {
    let Buttons { held, segments, .. } = &inner.buttons;
    let buttons = held.iter().map(|(key, button)| persistable(*key, &button.readout)).collect();
    let numbered = segments.iter().zip(0u8..);
    let controllers_groups = numbered
        .filter_map(|(segment, adapter_id)| {
            let group = segment.controllers_group?;
            Some(PersistableControllersGroup { adapter_id, group })
        })
        .collect();
    PersistableButtonsSlice { buttons, controllers_groups }
}

fn persistable((adapter_id, short_address): DeviceKey, button: &ButtonReadout) -> PersistableButton {
    PersistableButton {
        adapter_id,
        short_address,
        gtin: button.identity.gtin,
        firmware: button.identity.firmware,
        serial: button.identity.serial,
        hardware: button.identity.hardware,
        port_mode: button.port_mode.map(port_mode_code),
        generation: button.generation,
    }
}

fn stored_buttons(slice: &PersistableButtonsSlice) -> Option<Buttons> {
    let mut held = BTreeMap::new();
    for stored in &slice.buttons {
        let addressed = usize::from(stored.adapter_id) < MAX_DIRTY_ADAPTERS && stored.short_address <= LAST_SHORT_ADDRESS;
        let key = (stored.adapter_id, stored.short_address);
        let button = HeldButton { readout: restored(stored), heard: Heard::default() };
        if !addressed || held.insert(key, button).is_some() {
            return None;
        }
    }
    let segments = stored_segments(&slice.controllers_groups)?;
    (held.len() <= MAX_STORED_BUTTONS).then_some(Buttons { held, segments, joined_groups: 0 })
}

fn stored_segments(stored: &[PersistableControllersGroup]) -> Option<[Segment; MAX_DIRTY_ADAPTERS]> {
    let mut segments = [Segment::default(); MAX_DIRTY_ADAPTERS];
    for PersistableControllersGroup { adapter_id, group } in stored {
        let segment = segments.get_mut(usize::from(*adapter_id))?;
        let valid = *group <= MAX_DEVICE_GROUP && segment.controllers_group.is_none();
        segment.controllers_group = Some(valid.then_some(*group)?);
    }
    Some(segments)
}

fn restored(stored: &PersistableButton) -> ButtonReadout {
    ButtonReadout {
        identity: ButtonIdentity {
            gtin: stored.gtin,
            firmware: stored.firmware,
            serial: stored.serial,
            hardware: stored.hardware,
        },
        port_mode: stored.port_mode.and_then(port_mode_from),
        generation: stored.generation,
    }
}

const MAX_STORED_BUTTONS: usize = 2 * MAX_INPUT_DEVICES;

pub(crate) fn decode_buttons(bytes: &[u8]) -> Result<PersistableButtonsSlice, StoreError> {
    let slice: PersistableButtonsSlice =
        decode_versioned_slice(bytes, BUTTONS_SLICE_VERSION).map_err(|e| StoreError::Backend(e.to_string()))?;
    match stored_buttons(&slice) {
        Some(_) => Ok(slice),
        None => Err(StoreError::Backend("buttons refused: addresses".to_string())),
    }
}

pub(crate) fn hydrate_buttons_inner(inner: &mut Inner, slice: &PersistableButtonsSlice) {
    let known = std::mem::take(&mut inner.buttons);
    inner.buttons = stored_buttons(slice).unwrap_or_default();
    inner.buttons.keep_what_was_heard(&known);
    inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
}

mod presence;

#[cfg(test)]
pub(super) mod tests;
