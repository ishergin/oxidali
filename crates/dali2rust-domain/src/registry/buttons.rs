use dali2rust_contracts::msg::ButtonPause;

use crate::dali::dev103::MAX_SHORT_ADDRESS;

pub const DEFAULT_CONTROLLERS_GROUP: u8 = 31;

pub const SILENCES_UNTIL_GONE: u8 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonWatchView {
    pub adapter_enabled: bool,
    pub short_addresses: u64,
    pub controllers_group: Option<u8>,
    pub paused_by: Option<ButtonPause>,
}

impl ButtonWatchView {
    pub fn listed(&self) -> impl Iterator<Item = u8> + '_ {
        (0..=MAX_SHORT_ADDRESS).filter(|short| self.lists(*short))
    }

    #[must_use]
    pub const fn lists(&self, short_address: u8) -> bool {
        match 1u64.checked_shl(short_address as u32) {
            Some(bit) => self.short_addresses & bit != 0,
            None => false,
        }
    }
}

pub trait ButtonWatchReadPort: Send + Sync {
    fn button_watch(&self, adapter_id: u8) -> ButtonWatchView;
}
