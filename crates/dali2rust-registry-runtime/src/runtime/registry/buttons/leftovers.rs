use log::warn;
use dali2rust_platform::slice_store::SliceKey;

use super::super::persistence_slices::{
    decode_versioned_slice, encode_persistence_blob, PersistableButtonReplacement, PersistableButtonsSlice, PersistenceEnvelope, ReplacementStage, BUTTONS_SLICE_VERSION,
};
use super::super::store::{Inner, RegistryStore};
use super::{Buttons, DeviceKey};

impl Buttons {
    pub(crate) fn forget_the_replacement_from(&mut self, left: DeviceKey) -> bool {
        self.replacements.forget_finished_from(left)
    }
}

pub(crate) fn with_no_device_left_behind(stored: &[u8]) -> Option<Vec<u8>> {
    let mut slice: PersistableButtonsSlice = decode_versioned_slice(stored, BUTTONS_SLICE_VERSION).ok()?;
    let is_leaving = |row: &PersistableButtonReplacement| row.stage == ReplacementStage::LeavesItsDevice;
    if !slice.replacements.iter().any(is_leaving) {
        return None;
    }
    slice.replacements.iter_mut().filter(|row| is_leaving(row)).for_each(|row| row.stage = ReplacementStage::Finished);
    encode_persistence_blob(&PersistenceEnvelope::new(BUTTONS_SLICE_VERSION, slice)).ok()
}

impl Inner {
    fn bring_the_leftovers_home(&mut self) -> bool {
        let leaving: Vec<_> = self.buttons.replacements.leaving_a_device().collect();
        let mut brought = false;
        for (home, left) in leaving {
            brought |= self.buttons.at(left).is_none() && self.bring_the_device_home(home, left);
        }
        brought
    }

    fn drop_buttons_of_no_device(&mut self) -> bool {
        let Self { buttons, input_devices, .. } = self;
        let stored = buttons.held.len();
        buttons.held.retain(|at, _| input_devices.contains_key(at));
        buttons.held.len() != stored
    }
}

impl RegistryStore {
    pub(crate) fn settle_stored_buttons(&self) {
        let mut inner = self.write_inner();
        if inner.bring_the_leftovers_home() {
            warn!("persistence: finished a button replacement whose device list was not saved");
            self.dirty.mark_input_devices_dirty();
        } else if inner.buttons.replacements.leave_nothing() {
            self.dirty.mark_buttons_dirty();
        }
        if inner.drop_buttons_of_no_device() {
            warn!("persistence: dropped stored buttons no input device backs");
            self.dirty.mark_buttons_dirty();
        }
    }

    pub(crate) fn note_the_devices_left_are_saved(&self) {
        let mut inner = self.write_inner();
        let saved = !self.input_devices_held() && !self.dirty.unflushed(SliceKey::InputDevices { bank: 0 });
        if saved && inner.buttons.replacements.leave_nothing() {
            self.dirty.mark_buttons_dirty();
        }
    }
}
