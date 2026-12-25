use dali2rust_contracts::msg::{
    ButtonIdentity, ButtonReadout, Dali103FeedbackConfigureCommand, Dali103InstanceConfigureCommand, FeedbackPatchField, InstancePatchField,
};
use dali2rust_domain::dali::dev103::INSTANCE_STATUS_ACTIVE;
use dali2rust_domain::dali::db4b::ButtonSerial;
use dali2rust_domain::registry::{ButtonSettingsCopy, InputInstanceCopy};
use dali2rust_platform::slice_store::SliceKey;

use super::super::device_references::Device;
use super::super::input_devices::{InputDeviceRecord, InstanceRecord};
use super::super::persistence_slices::ReplacementStage;
use super::super::store::{Inner, RegistryStore};
use super::port_mode::listed;
use super::{Buttons, DeviceKey, Heard, HeldButton};

const PROBE_THE_FEEDBACK: u8 = 0;

pub(crate) fn copy_for(held: &InstanceRecord, registry_adapter_id: u8, short_address: u8) -> InputInstanceCopy {
    let instance_number = held.instance_number;
    let mut configure = Dali103InstanceConfigureCommand {
        registry_adapter_id,
        short_address,
        instance_number,
        patch_mask: 0,
        event_scheme: held.event_scheme.value.unwrap_or_default(),
        event_filter: held.event_filter.value.unwrap_or_default(),
        event_priority: held.event_priority.value.unwrap_or_default(),
        instance_groups: held.instance_groups.map(|group| group.value.flatten()),
        timer_multipliers: held.timers.map(|timer| timer.value),
        instance_enabled: held.instance_status.is_some_and(|status| status & INSTANCE_STATUS_ACTIVE != 0),
    };
    for (field, known) in known_fields(held) {
        if known {
            configure.patch(field);
        }
    }
    InputInstanceCopy { configure, feedback: feedback_of(held, registry_adapter_id, short_address) }
}

fn known_fields(held: &InstanceRecord) -> impl Iterator<Item = (InstancePatchField, bool)> + '_ {
    let groups = held.instance_groups.iter().map(|group| group.value.is_some());
    let timers = held.timers.iter().map(|timer| timer.value.is_some());
    let single = [
        (InstancePatchField::EventScheme, held.event_scheme.value.is_some()),
        (InstancePatchField::EventFilter, held.event_filter.value.is_some()),
        (InstancePatchField::EventPriority, held.event_priority.value.is_some()),
        (InstancePatchField::InstanceEnabled, held.instance_status.is_some()),
    ];
    let single = single.into_iter().chain(InstancePatchField::INSTANCE_GROUPS.into_iter().zip(groups));
    single.chain(InstancePatchField::TIMERS.into_iter().zip(timers))
}

fn feedback_of(held: &InstanceRecord, registry_adapter_id: u8, short_address: u8) -> Dali103FeedbackConfigureCommand {
    let mut feedback = Dali103FeedbackConfigureCommand {
        registry_adapter_id,
        short_address,
        instance_number: held.instance_number,
        patch_mask: 0,
        timing: 0,
        active_brightness: 0,
        active_colour: 0,
        inactive_brightness: 0,
        inactive_colour: 0,
        opcode_map: PROBE_THE_FEEDBACK,
    };
    for (field, read) in [
        (FeedbackPatchField::Timing, held.feedback_timing),
        (FeedbackPatchField::ActiveBrightness, held.feedback_active_brightness),
        (FeedbackPatchField::ActiveColour, held.feedback_active_colour),
        (FeedbackPatchField::InactiveBrightness, held.feedback_inactive_brightness),
        (FeedbackPatchField::InactiveColour, held.feedback_inactive_colour),
    ] {
        if let Some(value) = read.value {
            feedback.patch(field, value);
        }
    }
    feedback
}

impl InputDeviceRecord {
    fn take_the_place_of(self, gone: Self) -> Self {
        Self {
            adapter_id: gone.adapter_id,
            short_address: gone.short_address,
            name: gone.name,
            notes: gone.notes,
            ha_expose: gone.ha_expose,
            bank: gone.bank,
            ..self
        }
    }
}

impl HeldButton {
    fn of_the_same_make(gone: &Self, serial: ButtonSerial) -> Self {
        let identity = ButtonIdentity { serial, firmware: None, hardware: None, ..gone.readout.identity };
        Self { readout: ButtonReadout { identity, ..gone.readout }, heard: Heard::default(), settings: None, statistics: None }
    }

    fn with_the_settings_of(mut self, gone: Self) -> Self {
        if let Some(copy) = gone.settings {
            let copy = self.settings.filter(|own| own.settings == copy.settings).unwrap_or(copy);
            self.settings = Some(Box::new(ButtonSettingsCopy { generation: self.readout.generation, ..*copy }));
        }
        self
    }
}

impl Buttons {
    fn holds(&self, key: DeviceKey, serial: ButtonSerial) -> bool {
        self.at(key).is_some_and(|button| button.identity.serial == serial)
    }

    fn take_the_place(&mut self, home: DeviceKey, left: DeviceKey, newcomer: Newcomer) {
        let Newcomer { serial, found } = newcomer;
        self.displaced.remove(&serial);
        let arrived = if self.holds(left, serial) { self.held.remove(&left) } else { None };
        let gone = self.held.remove(&home);
        let Some(mut placed) = arrived.or_else(|| gone.as_ref().map(|gone| HeldButton::of_the_same_make(gone, serial))) else {
            return;
        };
        placed.readout = found.unwrap_or(placed.readout);
        let placed = match gone {
            Some(gone) => placed.with_the_settings_of(gone),
            None => placed,
        };
        self.held.insert(home, placed);
    }
}

#[derive(Clone, Copy)]
struct Newcomer {
    serial: ButtonSerial,
    found: Option<ButtonReadout>,
}

impl Inner {
    pub(super) fn bring_the_device_home(&mut self, home: DeviceKey, left: DeviceKey) -> bool {
        let Some(arrived) = self.input_devices.remove(&left) else {
            return false;
        };
        self.retracted_inputs.insert(left, arrived.instance_views());
        if let Some(gone) = self.input_devices.remove(&home) {
            self.input_devices.insert(home, arrived.take_the_place_of(gone));
        }
        true
    }

    fn finish_the_replacement(&mut self, home: DeviceKey, left: DeviceKey, newcomer: Newcomer) -> Vacated {
        let serial = newcomer.serial;
        let vacated = self.buttons.holds(left, serial) && self.bring_the_device_home(home, left);
        self.buttons.take_the_place(home, left, newcomer);
        let stage = if vacated { ReplacementStage::LeavesItsDevice } else { ReplacementStage::Finished };
        self.buttons.replacements.finish(home, serial, stage);
        self.input_devices_revision = self.input_devices_revision.saturating_add(1);
        log::info!("registry: button a{}/s{} was replaced by the one from s{}", home.0, home.1, left.1);
        self.key_actions.forget_the_displaced(serial);
        let keys_dropped = vacated && self.forget_key_actions(left);
        Vacated { device: vacated.then_some(left), keys_dropped }
    }
}

struct Vacated {
    device: Option<DeviceKey>,
    keys_dropped: bool,
}

impl RegistryStore {
    fn finish_and_mark(&self, inner: &mut Inner, home: DeviceKey, left: DeviceKey, newcomer: Newcomer) -> Vec<DeviceKey> {
        let Vacated { device, keys_dropped } = inner.finish_the_replacement(home, left, newcomer);
        [home, left].into_iter().for_each(|key| self.tell_the_sensors_at(inner, key));
        [SliceKey::InputDevices { bank: 0 }, SliceKey::Buttons]
            .into_iter()
            .for_each(|slice| self.note_a_moved_record(slice, Device::input(home)));
        self.dirty.mark_input_devices_dirty();
        self.dirty.mark_buttons_dirty();
        if keys_dropped {
            self.mark_moved_key_actions(home);
        }
        std::iter::once(home).chain(device).collect()
    }

    pub(super) fn meet_the_replacement(&self, inner: &mut Inner, at: DeviceKey, found: ButtonReadout) -> Vec<DeviceKey> {
        let serial = found.identity.serial;
        if inner.buttons.replacements.met(at, serial) {
            self.note_a_moved_record(SliceKey::Buttons, Device::input(at));
            self.dirty.mark_buttons_dirty();
        }
        let awaited = inner.buttons.replacements.awaited_at(at, serial);
        let newcomer = Newcomer { serial, found: Some(found) };
        awaited.map(|left| self.finish_and_mark(inner, at, left, newcomer)).unwrap_or_default()
    }

    pub(crate) fn replace_button(&self, home: DeviceKey, left: DeviceKey, serial: ButtonSerial) -> Vec<DeviceKey> {
        let mut inner = self.write_inner();
        let awaited = inner.buttons.replacements.awaited_at(home, serial) == Some(left);
        if !awaited || !inner.input_devices.contains_key(&home) {
            return Vec::new();
        }
        self.finish_and_mark(&mut inner, home, left, Newcomer { serial, found: None })
    }

    pub(crate) fn reset_button(&self, key: DeviceKey) -> Vec<DeviceKey> {
        let mut guard = self.write_inner();
        let inner = &mut *guard;
        let mode = inner.buttons.at(key).and_then(|button| button.port_mode);
        let Some((record, mode)) = inner.input_devices.get_mut(&key).zip(mode) else {
            return Vec::new();
        };
        record.instances = listed(mode);
        inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
        let keys_dropped = inner.forget_key_actions(key);
        drop(guard);
        self.dirty.mark_input_devices_dirty();
        if keys_dropped {
            self.dirty.mark_key_actions_dirty();
        }
        vec![key]
    }
}

#[cfg(test)]
mod tests;
