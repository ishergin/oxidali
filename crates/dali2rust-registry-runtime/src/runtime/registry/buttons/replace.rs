use dali2rust_contracts::msg::{
    Dali103FeedbackConfigureCommand, Dali103InstanceConfigureCommand, FeedbackPatchField, InstancePatchField,
};
use dali2rust_domain::dali::dev103::INSTANCE_STATUS_ACTIVE;
use dali2rust_domain::registry::InputInstanceCopy;

use super::super::input_devices::{InputDeviceRecord, InstanceRecord};
use super::super::store::RegistryStore;
use super::port_mode::listed;
use super::{Buttons, DeviceKey};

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

impl Buttons {
    fn take_the_place(&mut self, home: DeviceKey, left: DeviceKey) {
        if let Some(button) = self.held.remove(&left) {
            self.held.insert(home, button);
        }
    }
}

impl RegistryStore {
    pub(crate) fn replace_button(&self, home: DeviceKey, left: DeviceKey) -> Vec<DeviceKey> {
        let mut guard = self.write_inner();
        let inner = &mut *guard;
        let known = inner.buttons.at(left).is_some() && inner.input_devices.contains_key(&home);
        let Some(arrived) = known.then(|| inner.input_devices.remove(&left)).flatten() else {
            return Vec::new();
        };
        inner.retracted_inputs.insert(left, arrived.instance_views());
        if let Some(gone) = inner.input_devices.remove(&home) {
            inner.input_devices.insert(home, arrived.take_the_place_of(gone));
        }
        inner.buttons.take_the_place(home, left);
        inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
        log::info!("registry: button a{}/s{} was replaced by the one from s{}", home.0, home.1, left.1);
        let keys_dropped = inner.forget_key_actions(left);
        drop(guard);
        self.dirty.mark_input_devices_dirty();
        self.dirty.mark_buttons_dirty();
        if keys_dropped {
            self.dirty.mark_key_actions_dirty();
        }
        vec![home, left]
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
