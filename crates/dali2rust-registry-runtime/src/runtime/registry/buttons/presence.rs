use dali2rust_contracts::msg::{
    ButtonAnswer, ButtonLink, ButtonPause, ButtonPresence, ButtonReadout, Dali103ButtonSettingsReadEvent,
    Dali103ButtonStatusReadEvent,
};
use dali2rust_domain::dali::dev103::bus_unit::STATUS_APPLICATION_ACTIVE;
use dali2rust_domain::registry::{BusUnitSetter, ButtonWatchReadPort, ButtonWatchView, SILENCES_UNTIL_GONE};

use super::super::replaced_slices::ReplacedEntities;
use super::super::store::{Inner, RegistryStore};
use super::super::withheld_slices::REDUNDANCY_SETTINGS;
use super::{Buttons, DeviceKey, HeldButton};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Segment {
    pub(super) controllers_group: Option<u8>,
    paused_by: Option<ButtonPause>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Heard {
    answered: bool,
    silences: u8,
    changed_elsewhere: bool,
}

impl Heard {
    const fn after(self, answer: ButtonAnswer) -> Self {
        match answer {
            ButtonAnswer::Silence => Self { silences: self.silences.saturating_add(1), ..self },
            ButtonAnswer::Garbled | ButtonAnswer::Status(_) => self.alive(),
        }
    }

    const fn alive(self) -> Self {
        Self { answered: true, silences: 0, ..self }
    }

    pub(super) fn noted(self, known: Option<u16>, read: &Dali103ButtonSettingsReadEvent) -> Self {
        let another = known.is_some_and(|known| known != read.generation);
        let elsewhere = if known.is_none() { false } else { another || self.changed_elsewhere };
        Self { changed_elsewhere: elsewhere && !read.written_here, ..self }
    }

    const fn link(self) -> ButtonLink {
        if self.silences >= SILENCES_UNTIL_GONE {
            ButtonLink::NotAnswering
        } else if self.answered {
            ButtonLink::Present
        } else {
            ButtonLink::Unknown
        }
    }
}

#[derive(Clone, Copy)]
struct GroupsFollowed {
    unit_moved: bool,
    record_moved: bool,
}

impl HeldButton {
    pub(super) fn heard_if_same(&self, readout: &ButtonReadout) -> Heard {
        if self.readout.identity.serial == readout.identity.serial { self.heard } else { Heard::default() }
    }
}

impl Buttons {
    fn segment(&self, adapter_id: u8) -> Segment {
        self.segments.get(usize::from(adapter_id)).copied().unwrap_or_default()
    }

    pub(super) fn keep_what_was_heard(&mut self, known: &Self) {
        self.joined_groups = known.joined_groups;
        for (segment, was) in self.segments.iter_mut().zip(&known.segments) {
            segment.paused_by = was.paused_by;
        }
        for (key, button) in &mut self.held {
            let was = known.held.get(key);
            button.heard = was.map(|was| was.heard_if_same(&button.readout)).unwrap_or_default();
            button.statistics = was.cloned().and_then(|mut was| was.statistics_if_same(&button.readout));
        }
    }

    fn adopt_controllers_group(&mut self, adapter_id: u8, group: u8) -> bool {
        let segment = self.segments.get_mut(usize::from(adapter_id));
        let Some(segment) = segment.filter(|segment| segment.controllers_group.is_none()) else {
            return false;
        };
        segment.controllers_group = Some(group);
        log::info!("registry: device group {group} on adapter {adapter_id} is the controllers' group for its buttons");
        true
    }

    pub(crate) fn controllers_group(&self, adapter_id: u8) -> Option<u8> {
        self.segment(adapter_id).controllers_group
    }

    fn controllers_groups(&self) -> u32 {
        let numbered = self.segments.iter().filter_map(|segment| segment.controllers_group);
        numbered.fold(0, |mask, group| mask | 1u32.checked_shl(u32::from(group)).unwrap_or(0))
    }
}

impl Inner {
    pub(crate) fn button_presence(&self, key: DeviceKey) -> Option<ButtonPresence> {
        let device = self.input_devices.get(&key)?;
        let button = self.buttons.held.get(&key)?;
        let watched = self.poller_settings.button_watch;
        let Segment { controllers_group, paused_by } = self.buttons.segment(key.0);
        let link = if paused_by.is_some() { ButtonLink::Paused } else { button.heard.link() };
        Some(ButtonPresence {
            link: watched.then_some(link),
            paused_by: paused_by.filter(|_| watched),
            fallback_armed: device.device_status.map(|status| status & STATUS_APPLICATION_ACTIVE != 0),
            controllers_group,
        })
    }

    // IEC 62386-103 §11.6.16
    pub(crate) fn armed_buttons(&self, adapter_id: u8) -> u64 {
        let armed = |(key, button): (&DeviceKey, &HeldButton)| {
            let may_act = |status: u8| status & STATUS_APPLICATION_ACTIVE != 0;
            let armed = self.input_devices.get(key).is_some_and(|device| device.device_status.is_none_or(may_act));
            key.0 == adapter_id && armed && button.heard.link() != ButtonLink::NotAnswering
        };
        let shorts = self.buttons.held.iter().filter(|held| armed(*held)).map(|(key, _)| key.1);
        shorts.fold(0, |mask, short| mask | 1u64.checked_shl(u32::from(short)).unwrap_or(0))
    }

    pub(super) fn readopt_controllers_group(&mut self, adapter_id: u8) -> bool {
        let unit = &self.dali_settings;
        let its_own = unit.set_by.device_groups == BusUnitSetter::Controller && unit.device_groups.is_power_of_two();
        let Ok(group) = u8::try_from(unit.device_groups.trailing_zeros()) else {
            return false;
        };
        its_own && self.buttons.controllers_groups() == 0 && self.buttons.adopt_controllers_group(adapter_id, group)
    }

    fn follow_controllers_groups(&mut self, pair_unread: bool) -> GroupsFollowed {
        let wanted = self.buttons.controllers_groups();
        let was = std::mem::replace(&mut self.buttons.joined_groups, wanted);
        let pair = &mut self.redundancy_settings;
        let joined = pair.joined_groups | was | wanted;
        let number_unknown = was | wanted == 0;
        let (stays_in, record) =
            if pair.enabled || pair_unread || number_unknown { (joined, joined) } else { (wanted, 0) };
        let record_moved = std::mem::replace(&mut pair.joined_groups, record) != record;
        let unit_moved = self.dali_settings.move_device_groups(joined & !stays_in, stays_in);
        GroupsFollowed { unit_moved, record_moved }
    }

    pub(crate) fn rejoin_controllers_groups(&mut self) -> bool {
        let joined = self.buttons.controllers_groups() | self.redundancy_settings.joined_groups;
        self.dali_settings.move_device_groups(0, joined)
    }

    fn presences_on(&self, adapter_id: u8) -> Vec<(DeviceKey, ButtonPresence)> {
        let on_adapter = self.buttons.held.keys().filter(|(at, _)| *at == adapter_id);
        on_adapter.filter_map(|key| Some((*key, self.button_presence(*key)?))).collect()
    }

    fn presences_moved(&self, before: &[(DeviceKey, ButtonPresence)]) -> ReplacedEntities {
        let moved = before.iter().filter(|(key, was)| self.button_presence(*key) != Some(*was));
        ReplacedEntities::button_presences(moved.map(|(key, _)| *key).collect())
    }

    pub(crate) fn known_buttons(&self) -> Vec<DeviceKey> {
        self.buttons.held.keys().filter(|key| self.input_devices.contains_key(key)).copied().collect()
    }

    pub(crate) fn hear_from_button(&mut self, key: DeviceKey) -> bool {
        let before = self.button_presence(key);
        if let Some(button) = self.buttons.held.get_mut(&key) {
            button.heard = button.heard.alive();
        }
        self.button_presence(key) != before
    }

    fn hear_button(&mut self, key: DeviceKey, answer: ButtonAnswer, now_ms: u64) -> bool {
        let (Some(button), Some(device)) = (self.buttons.held.get_mut(&key), self.input_devices.get_mut(&key)) else {
            return false;
        };
        button.heard = button.heard.after(answer);
        let was = (device.present, device.device_status);
        if answer != ButtonAnswer::Silence {
            device.last_seen_ms = Some(now_ms);
        }
        if let ButtonAnswer::Status(status) = answer {
            device.device_status = Some(status);
        }
        device.present = match button.heard.link() {
            ButtonLink::NotAnswering => false,
            _ => device.present || answer != ButtonAnswer::Silence,
        };
        let moved = (device.present, device.device_status) != was;
        self.input_devices_revision = self.input_devices_revision.saturating_add(u32::from(moved));
        moved
    }
}

impl RegistryStore {
    pub fn button_presence(&self, adapter_id: u8, short_address: u8) -> Option<ButtonPresence> {
        self.read_inner().button_presence((adapter_id, short_address))
    }

    pub fn button_changed_elsewhere(&self, adapter_id: u8, short_address: u8) -> bool {
        let inner = self.read_inner();
        inner.buttons.held.get(&(adapter_id, short_address)).is_some_and(|button| button.heard.changed_elsewhere)
    }

    pub(crate) fn announce_button_presence(&self, key: DeviceKey) {
        if self.button_presence(key.0, key.1).is_some() {
            self.queue_announcements(ReplacedEntities::button_presences(vec![key]));
        }
    }

    pub(crate) fn apply_button_status(&self, read: &Dali103ButtonStatusReadEvent, now_ms: u64) -> bool {
        let key = (read.registry_adapter_id, read.short_address);
        let mut inner = self.write_inner();
        if inner.button_presence(key).is_none() {
            return false;
        }
        let before = inner.presences_on(key.0);
        let status_moved = inner.hear_button(key, read.answer, now_ms);
        let chosen = read.controllers_group.is_some_and(|group| inner.buttons.adopt_controllers_group(key.0, group));
        let moved = inner.presences_moved(&before);
        drop(inner);
        self.queue_announcements(moved);
        if chosen {
            self.dirty.mark_buttons_dirty();
            self.join_the_controllers_group();
        }
        status_moved
    }

    pub(crate) fn join_the_controllers_group(&self) {
        let pair_unread = self.dirty.withheld.global(REDUNDANCY_SETTINGS);
        let followed = self.write_inner().follow_controllers_groups(pair_unread);
        if followed.record_moved {
            self.dirty.mark_redundancy_settings_dirty();
        }
        if followed.unit_moved {
            self.dirty.mark_dali_settings_dirty();
            self.queue_announcements(ReplacedEntities::dali_settings());
            self.publish_bus_unit();
        }
    }

    pub(crate) fn apply_button_watch(&self, adapter_id: u8, paused_by: Option<ButtonPause>) {
        let mut inner = self.write_inner();
        let before = inner.presences_on(adapter_id);
        if let Some(segment) = inner.buttons.segments.get_mut(usize::from(adapter_id)) {
            segment.paused_by = paused_by;
        }
        let moved = inner.presences_moved(&before);
        drop(inner);
        self.queue_announcements(moved);
    }
}

impl ButtonWatchReadPort for RegistryStore {
    fn button_watch(&self, adapter_id: u8) -> ButtonWatchView {
        let inner = self.read_inner();
        let row = inner.adapters.get(usize::from(adapter_id));
        let mut view = ButtonWatchView::default();
        let on_adapter = |key: &DeviceKey| key.0 == adapter_id && inner.input_devices.contains_key(key);
        for (key, button) in inner.buttons.held.iter().filter(|(key, _)| on_adapter(key)) {
            let bit = 1u64.checked_shl(u32::from(key.1)).unwrap_or(0);
            view.short_addresses |= bit;
            view.given_up |= if button.heard.link() == ButtonLink::NotAnswering { bit } else { 0 };
        }
        let Segment { controllers_group, paused_by } = inner.buttons.segment(adapter_id);
        ButtonWatchView {
            adapter_enabled: row.is_some_and(|adapter| adapter.enabled),
            controllers_group,
            paused_by,
            watched: inner.poller_settings.button_watch,
            ..view
        }
    }
}

#[cfg(test)]
mod tests;
