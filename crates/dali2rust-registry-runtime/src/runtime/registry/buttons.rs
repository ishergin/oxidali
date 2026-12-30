use std::collections::BTreeMap;

use dali2rust_contracts::msg::{ButtonIdentity, ButtonReadout};
use dali2rust_domain::dali::db4b::{port_mode_code, port_mode_from, ButtonSerial};
use dali2rust_domain::dali::dev103::MAX_DEVICE_GROUP;
use dali2rust_domain::registry::{ButtonSettingsCopy, ButtonStatisticsCopy};
use dali2rust_platform::slice_store::{SliceKey, StoreError};

use super::device_references::Device;
use super::input_devices::MAX_INPUT_DEVICES;
use super::persistence_slices::{
    decode_grown_slice, PersistableButton, PersistableButtonsSlice, PersistableButtonsWithoutReplacements,
    PersistableButtonsWithoutSettings, PersistableControllersGroup, BUTTONS_SLICE_VERSION,
};
pub(crate) use self::port_mode::Relisted;
pub(crate) use self::replace::copy_for;
pub(crate) use self::settings::ButtonSettingsStage;
use self::presence::{Heard, Segment};
use self::replacements::Replacements;
use super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};

const LAST_SHORT_ADDRESS: u8 = 63;

pub(crate) type DeviceKey = (u8, u8);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Buttons {
    held: BTreeMap<DeviceKey, HeldButton>,
    segments: [Segment; MAX_DIRTY_ADAPTERS],
    joined_groups: u32,
    displaced: BTreeMap<ButtonSerial, Box<ButtonSettingsCopy>>,
    replacements: Replacements,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Homecoming {
    pub(crate) serial: ButtonSerial,
    pub(crate) left: Vec<DeviceKey>,
    pub(crate) displaced: Option<ButtonSerial>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HeldButton {
    readout: ButtonReadout,
    heard: Heard,
    settings: Option<Box<ButtonSettingsCopy>>,
    statistics: Option<ButtonStatisticsCopy>,
}

impl Buttons {
    pub(crate) fn at(&self, key: DeviceKey) -> Option<ButtonReadout> {
        self.held.get(&key).map(|button| button.readout)
    }

    pub(crate) fn devices(&self) -> impl Iterator<Item = DeviceKey> + '_ {
        self.held.keys().copied()
    }

    fn serials(&self) -> Vec<(DeviceKey, ButtonSerial)> {
        self.held.iter().map(|(at, button)| (*at, button.readout.identity.serial)).collect()
    }

    pub(crate) fn forget(&mut self, key: DeviceKey) -> bool {
        self.held.remove(&key).is_some()
    }

    pub(crate) fn forget_with_its_replacement(&mut self, key: DeviceKey) -> bool {
        let replacement_forgotten = self.replacements.forget(key);
        self.forget(key) || replacement_forgotten
    }

    fn homecoming(&self, key: DeviceKey, serial: ButtonSerial) -> Homecoming {
        let left = self.held.iter().filter(|(at, other)| **at != key && other.readout.identity.serial == serial);
        let known = self.at(key).map(|button| button.identity.serial);
        Homecoming { serial, left: left.map(|(at, _)| *at).collect(), displaced: known.filter(|known| *known != serial) }
    }

    fn place(&mut self, key: DeviceKey, readout: ButtonReadout) -> Vec<DeviceKey> {
        let (mut changed, moved) = self.leave_other_addresses(key, &readout.identity);
        let known = self.held.remove(&key);
        let statistics = known.as_ref().and_then(|button| button.statistics_if_same(&readout));
        let heard = known.as_ref().map(|button| button.heard_if_same(&readout)).unwrap_or_default();
        if known.as_ref().is_none_or(|button| button.readout != readout) {
            changed.push(key);
        }
        let stayed = known.and_then(|button| self.settings_at_home(button, &readout.identity));
        let settings = stayed.or(moved).or(self.displaced.remove(&readout.identity.serial));
        self.held.insert(key, HeldButton { readout, heard, settings, statistics });
        changed
    }

    fn settings_at_home(&mut self, known: HeldButton, found: &ButtonIdentity) -> Option<Box<ButtonSettingsCopy>> {
        let serial = known.readout.identity.serial;
        if serial == found.serial {
            return known.settings;
        }
        if self.displaced.len() < MAX_STORED_SETTINGS {
            self.displaced.extend(known.settings.map(|settings| (serial, settings)));
        }
        None
    }

    fn leave_other_addresses(
        &mut self,
        key: DeviceKey,
        identity: &ButtonIdentity,
    ) -> (Vec<DeviceKey>, Option<Box<ButtonSettingsCopy>>) {
        let same = |other: &HeldButton| other.readout.identity.serial == identity.serial;
        let left: Vec<DeviceKey> =
            self.held.iter().filter(|(at, other)| **at != key && same(other)).map(|(at, _)| *at).collect();
        let mut settings = None;
        for at in &left {
            log::info!("registry: button a{}/s{} is now at a{}/s{}", at.0, at.1, key.0, key.1);
            settings = self.held.remove(at).and_then(|button| button.settings).or(settings);
        }
        (left, settings)
    }
}

impl Inner {
    fn place_button(&mut self, key: DeviceKey, button: Option<ButtonReadout>) -> (Vec<DeviceKey>, bool) {
        let Some(button) = button else {
            return (self.buttons.forget(key).then_some(key).into_iter().collect(), false);
        };
        let arrival = self.buttons.homecoming(key, button.identity.serial);
        let keys_moved = self.key_actions.follow(key, &arrival);
        if keys_moved {
            self.note_key_actions();
        }
        (self.buttons.place(key, button), keys_moved)
    }
}

impl RegistryStore {
    fn mark_the_read_button(&self, key: DeviceKey, moved: bool, keys_moved: bool) {
        if moved {
            self.note_a_moved_record(SliceKey::Buttons, Device::input(key));
        }
        self.dirty.mark_buttons_dirty();
        if keys_moved {
            self.mark_moved_key_actions(key);
        }
    }

    pub(super) fn mark_moved_key_actions(&self, key: DeviceKey) {
        self.note_a_moved_record(SliceKey::KeyActions, Device::input(key));
        self.dirty.mark_key_actions_dirty();
    }

    pub(crate) fn apply_button_read(&self, key: DeviceKey, button: Option<ButtonReadout>) -> Vec<DeviceKey> {
        let devices_held = self.input_devices_held();
        let mut inner = self.write_inner();
        if !inner.input_devices.contains_key(&key) {
            return Vec::new();
        }
        let stood = inner.buttons.serials();
        let replaced = button.map(|button| self.meet_the_replacement(&mut inner, key, button)).unwrap_or_default();
        let (mut changed, keys_moved) = inner.place_button(key, button);
        changed.extend(replaced);
        if changed.is_empty() {
            return changed;
        }
        let readopted = button.is_some() && inner.readopt_controllers_group(key.0);
        if !devices_held {
            let Inner { buttons, input_devices, .. } = &mut *inner;
            buttons.held.retain(|at, _| input_devices.contains_key(at));
        }
        inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
        let moved = inner.buttons.serials() != stood;
        drop(inner);
        self.mark_the_read_button(key, moved, keys_moved);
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
    let settings = held.iter().filter_map(settings::persistable).take(MAX_STORED_SETTINGS).collect();
    let replacements = inner.buttons.replacements.stored().take(MAX_STORED_BUTTONS).collect();
    PersistableButtonsSlice { buttons, controllers_groups, settings, replacements }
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
        let button = HeldButton { readout: restored(stored), heard: Heard::default(), settings: None, statistics: None };
        if !addressed || held.insert(key, button).is_some() {
            return None;
        }
    }
    let segments = stored_segments(&slice.controllers_groups)?;
    let fits = held.len() <= MAX_STORED_BUTTONS
        && slice.settings.len() <= MAX_STORED_SETTINGS
        && slice.replacements.len() <= MAX_STORED_BUTTONS;
    let replacements = Replacements::restored(&slice.replacements)?;
    let mut buttons = fits.then_some(Buttons { held, segments, replacements, ..Buttons::default() })?;
    buttons.take_stored_settings(&slice.settings);
    Some(buttons)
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
const MAX_STORED_SETTINGS: usize = MAX_INPUT_DEVICES;

fn without_settings(before: PersistableButtonsWithoutSettings) -> PersistableButtonsSlice {
    let PersistableButtonsWithoutSettings { buttons, controllers_groups } = before;
    PersistableButtonsSlice { buttons, controllers_groups, ..PersistableButtonsSlice::default() }
}

fn without_replacements(before: PersistableButtonsWithoutReplacements) -> PersistableButtonsSlice {
    let PersistableButtonsWithoutReplacements { buttons, controllers_groups, settings } = before;
    PersistableButtonsSlice { buttons, controllers_groups, settings, replacements: Vec::new() }
}

pub(crate) fn decode_buttons(bytes: &[u8]) -> Result<PersistableButtonsSlice, StoreError> {
    let slice = decode_grown_slice(bytes, BUTTONS_SLICE_VERSION, without_replacements)
        .or_else(|_| decode_grown_slice(bytes, BUTTONS_SLICE_VERSION, without_settings))
        .map_err(|e| StoreError::Backend(e.to_string()))?;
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

pub(crate) mod leftovers;
mod port_mode;
mod presence;
mod replace;
mod replacements;
mod settings;
mod statistics;

#[cfg(test)]
pub(super) mod tests;

#[cfg(test)]
mod moved_records_tests;

#[cfg(test)]
mod stored_leftovers_tests;
