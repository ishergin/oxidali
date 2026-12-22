use dali2rust_domain::dali::dev103::MAX_DEVICE_GROUP;
use dali2rust_domain::registry::{ControllersGroupReadPort, ControllersGroupView};

use super::persistence_slices::PersistableControllersGroup;
use super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};

pub(crate) type ConfirmedGroups = [Option<u8>; MAX_DIRTY_ADAPTERS];

pub(crate) fn persistable_confirmed_groups(confirmed: &ConfirmedGroups) -> Vec<PersistableControllersGroup> {
    let numbered = confirmed.iter().zip(0u8..);
    numbered.filter_map(|(group, adapter_id)| Some(PersistableControllersGroup { adapter_id, group: (*group)? })).collect()
}

pub(crate) fn restored_confirmed_groups(stored: &[PersistableControllersGroup]) -> ConfirmedGroups {
    let mut confirmed = ConfirmedGroups::default();
    for row in stored.iter().filter(|row| row.group <= MAX_DEVICE_GROUP) {
        if let Some(group) = confirmed.get_mut(usize::from(row.adapter_id)) {
            *group = Some(row.group);
        }
    }
    confirmed
}

impl Inner {
    fn confirmed_group(&self, adapter_id: u8) -> Option<u8> {
        self.redundancy_settings.confirmed_groups.get(usize::from(adapter_id)).copied().flatten()
    }

    fn confirm_controllers_group(&mut self, adapter_id: u8, group: u8) -> bool {
        let asked = self.buttons.controllers_group(adapter_id) == Some(group);
        let known = self.confirmed_group(adapter_id) == Some(group);
        let slot = self.redundancy_settings.confirmed_groups.get_mut(usize::from(adapter_id));
        let Some(slot) = slot.filter(|_| asked && !known) else {
            return false;
        };
        *slot = Some(group);
        true
    }

    fn forget_confirmations_of_other_groups(&mut self) -> bool {
        let Self { buttons, redundancy_settings, .. } = self;
        let mut forgotten = false;
        for (confirmed, adapter_id) in redundancy_settings.confirmed_groups.iter_mut().zip(0u8..) {
            if confirmed.is_some() && *confirmed != buttons.controllers_group(adapter_id) {
                *confirmed = None;
                forgotten = true;
            }
        }
        forgotten
    }
}

impl RegistryStore {
    pub(crate) fn confirm_controllers_group(&self, adapter_id: u8, group: u8) {
        if self.write_inner().confirm_controllers_group(adapter_id, group) {
            log::info!("registry: a controller answered in device group {group} on adapter {adapter_id}");
            self.dirty.mark_redundancy_settings_dirty();
        }
    }

    pub(crate) fn forget_confirmations_of_other_groups(&self) {
        if self.write_inner().forget_confirmations_of_other_groups() {
            self.dirty.mark_redundancy_settings_dirty();
        }
    }
}

impl ControllersGroupReadPort for RegistryStore {
    fn controllers_group(&self, adapter_id: u8) -> ControllersGroupView {
        let inner = self.read_inner();
        let number = inner.buttons.controllers_group(adapter_id);
        ControllersGroupView {
            number,
            confirmed: number.is_some() && number == inner.confirmed_group(adapter_id),
            armed_buttons: inner.armed_buttons(adapter_id),
        }
    }
}

#[cfg(test)]
mod tests;
