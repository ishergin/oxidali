use dali2rust_contracts::msg::{ButtonSettingsChunk, Dali103ButtonSettingsReadEvent};
use dali2rust_domain::dali::db4b::record::PortMode;
use dali2rust_domain::dali::db4b::{crc16, port_mode_from, Settings, SettingsAssembly, SETTINGS_BYTES, SETTINGS_CHUNKS};
use dali2rust_domain::key_actions::mode::may_act_itself;
use dali2rust_domain::registry::ButtonSettingsCopy;

use super::super::persistence_slices::PersistableButtonSettings;
use super::super::store::{Inner, RegistryStore};
use super::{Buttons, DeviceKey, HeldButton};

#[derive(Debug)]
pub(crate) struct ButtonSettingsStage {
    correlation_id: u64,
    key: DeviceKey,
    record: SettingsAssembly,
}

impl ButtonSettingsStage {
    fn finished(&self, checksum: u16) -> Option<Settings> {
        let record = self.record.whole().filter(|record| crc16(*record) == checksum)?;
        Settings::parse(record).ok()
    }
}

impl HeldButton {
    fn learn(&mut self, copy: ButtonSettingsCopy) -> bool {
        let mut readout = self.readout;
        readout.generation = copy.generation;
        readout.port_mode = port_mode_from(copy.settings.port_mode() as u8);
        let same = |known: &ButtonSettingsCopy| ButtonSettingsCopy { read_at_ms: copy.read_at_ms, ..*known } == copy;
        let moved = readout != self.readout || !self.settings.as_deref().is_some_and(same);
        self.readout = readout;
        self.settings = Some(Box::new(copy));
        moved
    }
}

impl RegistryStore {
    pub(crate) fn stage_button_settings(&self, corr: u64, key: DeviceKey, index: u8, chunk: &ButtonSettingsChunk) {
        let mut inner = self.write_inner();
        let Some(slot) = inner.button_settings_stage.get_mut(usize::from(key.0)) else {
            return;
        };
        if !slot.as_ref().is_some_and(|stage| stage.correlation_id == corr && stage.key == key) {
            let record = SettingsAssembly::default();
            *slot = Some(Box::new(ButtonSettingsStage { correlation_id: corr, key, record }));
        }
        if let Some(stage) = slot {
            stage.record.put(index, chunk);
        }
    }

    pub(crate) fn apply_button_settings(&self, corr: u64, read: &Dali103ButtonSettingsReadEvent, now_ms: u64) -> bool {
        let key = (read.registry_adapter_id, read.short_address);
        let mut inner = self.write_inner();
        let staged = inner.button_settings_stage.get_mut(usize::from(key.0)).and_then(Option::take);
        let staged = staged.filter(|stage| stage.correlation_id == corr && stage.key == key);
        let Some(button) = inner.buttons.held.get_mut(&key) else {
            return false;
        };
        let settings = match read.chunk_count {
            0 => button.settings.as_ref().filter(|known| known.checksum() == read.checksum).map(|known| known.settings),
            SETTINGS_CHUNKS => staged.and_then(|stage| stage.finished(read.checksum)),
            _ => None,
        };
        let Some(settings) = settings else {
            log::warn!("registry: the settings of button a{}/s{} came incomplete", key.0, key.1);
            return false;
        };
        let before = button.settings.as_ref().map(|known| known.settings);
        let stood_alone = button.settings.as_ref().is_some_and(|known| known.settings.controllers_group().is_none());
        button.heard = button.heard.noted(button.settings.as_ref().map(|known| known.generation), read);
        let moved = button.learn(ButtonSettingsCopy { generation: read.generation, read_at_ms: now_ms, settings });
        if moved {
            inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
            self.dirty.mark_buttons_dirty();
        }
        let changed = before.is_some_and(|before| inner.note_what_the_button_changed(key, &before, &settings));
        let joined = stood_alone && settings.controllers_group().is_some();
        if joined && inner.adopt_what_the_button_did(key, &settings) || changed {
            self.dirty.mark_key_actions_dirty();
        }
        moved
    }

    pub fn input_device_button_settings(&self, adapter_id: u8, short_address: u8) -> Option<ButtonSettingsCopy> {
        let key = (adapter_id, short_address);
        let inner = self.read_inner();
        let button = inner.buttons.held.get(&key).filter(|_| inner.input_devices.contains_key(&key))?;
        button.settings.as_deref().copied()
    }
}

impl Inner {
    pub(crate) fn port_mode_of(&self, device: DeviceKey) -> Option<PortMode> {
        self.buttons.held.get(&device)?.settings.as_ref().map(|copy| copy.settings.port_mode())
    }

    pub(crate) fn button_acts_itself(&self, device: DeviceKey) -> bool {
        let settings = self.buttons.held.get(&device).and_then(|button| button.settings.as_deref());
        let acts = self.button_presence(device).and_then(|presence| presence.fallback_armed);
        settings.is_some_and(|copy| may_act_itself(acts, &copy.settings))
    }
}

pub(super) fn persistable((key, button): (&DeviceKey, &HeldButton)) -> Option<PersistableButtonSettings> {
    let copy = button.settings.as_deref()?;
    let record = copy.settings.bytes();
    let used = record.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
    Some(PersistableButtonSettings {
        adapter_id: key.0,
        short_address: key.1,
        generation: copy.generation,
        read_at_ms: copy.read_at_ms,
        record: record[..used].to_vec(),
    })
}

fn restored(stored: &PersistableButtonSettings) -> Option<ButtonSettingsCopy> {
    let mut record = [0; SETTINGS_BYTES];
    record.get_mut(..stored.record.len())?.copy_from_slice(&stored.record);
    let settings = Settings::parse(&record).ok()?;
    Some(ButtonSettingsCopy { generation: stored.generation, read_at_ms: stored.read_at_ms, settings })
}

impl Buttons {
    pub(super) fn take_stored_settings(&mut self, stored: &[PersistableButtonSettings]) {
        for row in stored {
            if let Some(button) = self.held.get_mut(&(row.adapter_id, row.short_address)) {
                button.settings = restored(row).map(Box::new);
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
