use log::warn;

use super::super::store::{Inner, RegistryStore};
use super::{Buttons, DeviceKey};

impl Buttons {
    pub(crate) fn forget_the_replacement_from(&mut self, left: DeviceKey) -> bool {
        self.replacements.forget_finished_from(left)
    }
}

impl Inner {
    fn finish_the_stored_replacements(&mut self) -> bool {
        let finished: Vec<_> = self.buttons.replacements.finished().collect();
        let mut brought = false;
        for (home, left) in finished {
            brought |= self.bring_the_device_home(home, left);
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
        if self.input_devices_held() {
            return;
        }
        let mut inner = self.write_inner();
        let brought = inner.finish_the_stored_replacements();
        let dropped = inner.drop_buttons_of_no_device();
        drop(inner);
        if brought {
            warn!("persistence: finished a button replacement whose device list was not saved");
            self.dirty.mark_input_devices_dirty();
        }
        if dropped {
            warn!("persistence: dropped stored buttons no input device backs");
            self.dirty.mark_buttons_dirty();
        }
    }
}
