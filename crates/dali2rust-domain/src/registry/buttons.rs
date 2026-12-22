use dali2rust_contracts::msg::{ButtonPause, ProbeAudience};

use crate::dali::dev103::MAX_SHORT_ADDRESS;

pub const DEFAULT_CONTROLLERS_GROUP: u8 = 31;

pub const SILENCES_UNTIL_GONE: u8 = 3;

pub const TAKEOVER_BLOCKED_BY_ARMED_BUTTONS: &str = "armed_buttons";

const fn holds(mask: u64, short_address: u8) -> bool {
    match 1u64.checked_shl(short_address as u32) {
        Some(bit) => mask & bit != 0,
        None => false,
    }
}

fn shorts_in(mask: u64) -> impl Iterator<Item = u8> {
    (0..=MAX_SHORT_ADDRESS).filter(move |short| holds(mask, *short))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonWatchView {
    pub adapter_enabled: bool,
    pub short_addresses: u64,
    pub controllers_group: Option<u8>,
    pub paused_by: Option<ButtonPause>,
    pub watched: bool,
    pub given_up: u64,
}

impl ButtonWatchView {
    pub fn listed(&self) -> impl Iterator<Item = u8> {
        shorts_in(self.short_addresses)
    }

    #[must_use]
    pub const fn lists(&self, short_address: u8) -> bool {
        holds(self.short_addresses, short_address)
    }

    #[must_use]
    pub const fn gives_up(&self, short_address: u8) -> bool {
        holds(self.given_up, short_address)
    }
}

pub trait ButtonWatchReadPort: Send + Sync {
    fn button_watch(&self, adapter_id: u8) -> ButtonWatchView;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControllersGroupView {
    pub number: Option<u8>,
    pub confirmed: bool,
    pub armed_buttons: u64,
}

impl ControllersGroupView {
    #[must_use]
    pub const fn audience(&self) -> ProbeAudience {
        match (self.number, self.confirmed) {
            (Some(group), true) => ProbeAudience::Group(group),
            (Some(group), false) => ProbeAudience::GroupThenSegment(group),
            (None, _) => ProbeAudience::Segment,
        }
    }

    pub fn armed(&self) -> impl Iterator<Item = u8> {
        shorts_in(self.armed_buttons)
    }

    #[must_use]
    pub fn takeover_blocked_by(&self, enabled: bool, standby_role: bool) -> Option<&'static str> {
        let asks_the_segment = !matches!(self.audience(), ProbeAudience::Group(_));
        let blocked = enabled && standby_role && asks_the_segment && self.armed_buttons != 0;
        blocked.then_some(TAKEOVER_BLOCKED_BY_ARMED_BUTTONS)
    }
}

pub trait ControllersGroupReadPort: Send + Sync {
    fn controllers_group(&self, adapter_id: u8) -> ControllersGroupView;
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNPROVED: ControllersGroupView =
        ControllersGroupView { number: Some(31), confirmed: false, armed_buttons: 1 << 5 };

    #[test]
    fn a_probe_is_for_the_group_alone_only_once_the_group_has_answered() {
        assert_eq!(UNPROVED.audience(), ProbeAudience::GroupThenSegment(31));
        assert_eq!(ControllersGroupView { confirmed: true, ..UNPROVED }.audience(), ProbeAudience::Group(31));
        assert_eq!(ControllersGroupView { number: None, ..UNPROVED }.audience(), ProbeAudience::Segment);
        assert_eq!(
            ControllersGroupView { number: None, confirmed: true, ..UNPROVED }.audience(),
            ProbeAudience::Segment
        );
    }

    #[test]
    fn armed_buttons_block_only_a_standby_that_still_asks_the_segment() {
        let blocked = |view: ControllersGroupView| view.takeover_blocked_by(true, true);
        assert_eq!(blocked(UNPROVED), Some(TAKEOVER_BLOCKED_BY_ARMED_BUTTONS));
        assert_eq!(blocked(ControllersGroupView { number: None, ..UNPROVED }), Some(TAKEOVER_BLOCKED_BY_ARMED_BUTTONS));
        assert_eq!(blocked(ControllersGroupView { confirmed: true, ..UNPROVED }), None);
        assert_eq!(blocked(ControllersGroupView { armed_buttons: 0, ..UNPROVED }), None);
        assert_eq!(UNPROVED.takeover_blocked_by(false, true), None, "nothing probes");
        assert_eq!(UNPROVED.takeover_blocked_by(true, false), None, "a primary never takes over");
    }

    #[test]
    fn armed_buttons_are_listed_by_address() {
        let view = ControllersGroupView { armed_buttons: 1 | 1 << 9 | 1 << 63, ..UNPROVED };
        assert_eq!(view.armed().collect::<Vec<u8>>(), [0, 9, 63]);
    }
}
