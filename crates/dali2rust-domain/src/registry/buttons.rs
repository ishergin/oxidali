use dali2rust_contracts::msg::{
    ButtonCounters, ButtonPause, Dali103FeedbackConfigureCommand, Dali103InstanceConfigureCommand, ProbeAudience,
};

use crate::dali::db4b::{crc16, Settings};
use crate::dali::dev103::MAX_SHORT_ADDRESS;

pub const DEFAULT_CONTROLLERS_GROUP: u8 = 31;

pub const SILENCES_UNTIL_GONE: u8 = 3;

pub const TAKEOVER_BLOCKED_BY_ARMED_BUTTONS: &str = "armed_buttons";
pub const TAKEOVER_BLOCKED_BY_THE_SEGMENT: &str = "segment_answered";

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonSettingsCopy {
    pub generation: u16,
    pub read_at_ms: u64,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonStatisticsCopy {
    pub read_at_ms: u64,
    pub counters: Option<ButtonCounters>,
}

impl ButtonSettingsCopy {
    #[must_use]
    pub fn checksum(&self) -> u16 {
        crc16(self.settings.bytes())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputInstanceCopy {
    pub configure: Dali103InstanceConfigureCommand,
    pub feedback: Dali103FeedbackConfigureCommand,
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
    pub const fn takeover_blocked_by(
        &self,
        waits_to_take_over: bool,
        answered_outside_the_group: bool,
    ) -> Option<&'static str> {
        match self.audience() {
            _ if !waits_to_take_over => None,
            ProbeAudience::Group(_) => None,
            _ if self.armed_buttons != 0 => Some(TAKEOVER_BLOCKED_BY_ARMED_BUTTONS),
            ProbeAudience::GroupThenSegment(_) if answered_outside_the_group => Some(TAKEOVER_BLOCKED_BY_THE_SEGMENT),
            _ => None,
        }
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
    fn armed_buttons_block_a_standby_that_still_asks_the_segment() {
        let armed = Some(TAKEOVER_BLOCKED_BY_ARMED_BUTTONS);
        for answered in [false, true] {
            assert_eq!(UNPROVED.takeover_blocked_by(true, answered), armed, "the known cause is the more precise one");
            assert_eq!(ControllersGroupView { number: None, ..UNPROVED }.takeover_blocked_by(true, answered), armed);
            assert_eq!(ControllersGroupView { confirmed: true, ..UNPROVED }.takeover_blocked_by(true, answered), None);
        }
    }

    #[test]
    fn an_answer_from_outside_a_silent_group_blocks_only_while_the_group_is_known_and_unproved() {
        let nobody_armed = ControllersGroupView { armed_buttons: 0, ..UNPROVED };
        assert_eq!(nobody_armed.takeover_blocked_by(true, true), Some(TAKEOVER_BLOCKED_BY_THE_SEGMENT));
        assert_eq!(nobody_armed.takeover_blocked_by(true, false), None);
        assert_eq!(ControllersGroupView { confirmed: true, ..nobody_armed }.takeover_blocked_by(true, true), None);
        let numberless = ControllersGroupView { number: None, ..nobody_armed };
        assert_eq!(numberless.takeover_blocked_by(true, true), None, "it may be the primary");
        assert_eq!(UNPROVED.takeover_blocked_by(false, true), None, "nobody waits for the bus");
    }

    #[test]
    fn armed_buttons_are_listed_by_address() {
        let view = ControllersGroupView { armed_buttons: 1 | 1 << 9 | 1 << 63, ..UNPROVED };
        assert_eq!(view.armed().collect::<Vec<u8>>(), [0, 9, 63]);
    }
}
