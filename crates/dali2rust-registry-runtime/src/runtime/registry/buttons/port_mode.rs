use dali2rust_contracts::msg::{ButtonPortMode, ButtonReadout};
use dali2rust_domain::dali::db4b::instance_type_of;

use super::super::input_devices::{InputDeviceRecord, InstanceRecord};
use super::super::store::RegistryStore;
use super::DeviceKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relisted {
    ByTheScan,
    BySettings,
}

fn listed(mode: ButtonPortMode) -> Vec<InstanceRecord> {
    let typed = |number| Some(InstanceRecord { instance_type: Some(instance_type_of(mode, number)?), ..InstanceRecord::empty(number) });
    (0..).map_while(typed).collect()
}

impl InputDeviceRecord {
    fn relist(&mut self, mode: ButtonPortMode, evidence: Relisted) {
        let listed = listed(mode);
        self.instance_count = u8::try_from(listed.len()).unwrap_or(u8::MAX);
        match evidence {
            Relisted::ByTheScan => self.instances.retain(|held| held.instance_number < self.instance_count),
            Relisted::BySettings => self.instances = listed,
        }
    }
}

impl RegistryStore {
    pub(crate) fn relist_button(&self, key: DeviceKey, before: &ButtonReadout, evidence: Relisted) -> bool {
        let mut guard = self.write_inner();
        let inner = &mut *guard;
        let same = inner.buttons.at(key).filter(|now| now.identity.serial == before.identity.serial);
        let modes = before.port_mode.zip(same.and_then(|now| now.port_mode));
        let Some((old, new)) = modes.filter(|(old, new)| old != new) else {
            return false;
        };
        let Some(record) = inner.input_devices.get_mut(&key) else {
            return false;
        };
        log::info!("registry: button a{}/s{} went from {old:?} to {new:?}, its keys are listed anew", key.0, key.1);
        record.relist(new, evidence);
        inner.input_devices_revision = inner.input_devices_revision.saturating_add(1);
        let keys_dropped = inner.drop_keys_that_changed(key, old, new);
        drop(guard);
        if keys_dropped {
            self.dirty.mark_key_actions_dirty();
        }
        self.dirty.mark_input_devices_dirty();
        true
    }
}

#[cfg(test)]
mod tests;
