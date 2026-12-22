use std::collections::BTreeMap;

use dali2rust_contracts::msg::{ButtonIdentity, ButtonReadout};
use dali2rust_domain::dali::db4b::{port_mode_code, port_mode_from};
use dali2rust_platform::slice_store::StoreError;

use super::input_devices::MAX_INPUT_DEVICES;
use super::persistence_slices::{
    decode_versioned_slice, PersistableButton, PersistableButtonsSlice, BUTTONS_SLICE_VERSION,
};
use super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};

const LAST_SHORT_ADDRESS: u8 = 63;

type DeviceKey = (u8, u8);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Buttons(BTreeMap<DeviceKey, ButtonReadout>);

impl Buttons {
    pub(crate) fn at(&self, key: DeviceKey) -> Option<ButtonReadout> {
        self.0.get(&key).copied()
    }

    pub(crate) fn forget(&mut self, key: DeviceKey) -> bool {
        self.0.remove(&key).is_some()
    }

    fn place(&mut self, key: DeviceKey, button: ButtonReadout) -> Vec<DeviceKey> {
        let mut changed = self.leave_other_addresses(key, &button.identity);
        if self.0.insert(key, button) != Some(button) {
            changed.push(key);
        }
        changed
    }

    fn leave_other_addresses(&mut self, key: DeviceKey, identity: &ButtonIdentity) -> Vec<DeviceKey> {
        let same = |other: &ButtonReadout| identity.serial.is_some() && other.identity.serial == identity.serial;
        let left: Vec<DeviceKey> =
            self.0.iter().filter(|(at, other)| **at != key && same(other)).map(|(at, _)| *at).collect();
        for at in &left {
            log::info!("registry: button a{}/s{} is now at a{}/s{}", at.0, at.1, key.0, key.1);
            self.0.remove(at);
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
        if !devices_held {
            let Inner { buttons, input_devices, .. } = &mut *inner;
            buttons.0.retain(|at, _| input_devices.contains_key(at));
        }
        inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
        drop(inner);
        self.dirty.mark_buttons_dirty();
        changed
    }

    pub fn input_device_button(&self, adapter_id: u8, short_address: u8) -> Option<ButtonReadout> {
        let key = (adapter_id, short_address);
        let inner = self.read_inner();
        inner.input_devices.contains_key(&key).then(|| inner.buttons.at(key)).flatten()
    }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableButtonsSlice {
    let persist = |(key, button): (&DeviceKey, &ButtonReadout)| PersistableButton {
        adapter_id: key.0,
        short_address: key.1,
        gtin: button.identity.gtin,
        firmware: button.identity.firmware,
        serial: button.identity.serial,
        hardware: button.identity.hardware,
        port_mode: button.port_mode.map(port_mode_code),
        generation: button.generation,
    };
    PersistableButtonsSlice { buttons: inner.buttons.0.iter().map(persist).collect() }
}

fn stored_buttons(slice: &PersistableButtonsSlice) -> Option<Buttons> {
    let mut buttons = BTreeMap::new();
    for stored in &slice.buttons {
        let addressed = usize::from(stored.adapter_id) < MAX_DIRTY_ADAPTERS && stored.short_address <= LAST_SHORT_ADDRESS;
        let key = (stored.adapter_id, stored.short_address);
        if !addressed || buttons.insert(key, restored(stored)).is_some() {
            return None;
        }
    }
    (buttons.len() <= MAX_STORED_BUTTONS).then_some(Buttons(buttons))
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
    inner.buttons = stored_buttons(slice).unwrap_or_default();
    inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
}

#[cfg(test)]
mod tests;
