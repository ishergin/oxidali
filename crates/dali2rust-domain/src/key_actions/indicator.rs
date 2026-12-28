use dali2rust_contracts::msg::{KeyAddress, KeyIndicatorShows};

use super::KeyGesture;
use crate::dali::dev103::ButtonEvent;
use crate::registry::is_cluster_record_number;

pub const MAX_KEY_INDICATORS: usize = 128;

pub const INDICATOR_GESTURES: [KeyGesture; 3] = [
    KeyGesture::Button(ButtonEvent::ShortPress),
    KeyGesture::Button(ButtonEvent::DoublePress),
    KeyGesture::Button(ButtonEvent::LongPressStart),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyPlace {
    pub registry_adapter_id: u8,
    pub short_address: u8,
    pub instance_number: u8,
}

impl KeyPlace {
    #[must_use]
    pub const fn device(&self) -> (u8, u8) {
        (self.registry_adapter_id, self.short_address)
    }
}

impl From<&KeyAddress> for KeyPlace {
    fn from(key: &KeyAddress) -> Self {
        let KeyAddress { registry_adapter_id, short_address, instance_number, .. } = *key;
        Self { registry_adapter_id, short_address, instance_number }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyIndicator {
    pub gesture: KeyGesture,
    pub shows: KeyIndicatorShows,
}

impl KeyIndicator {
    #[must_use]
    pub fn of(gesture: KeyGesture, shows: KeyIndicatorShows) -> Option<Self> {
        let numbered = match shows {
            KeyIndicatorShows::Own { channel: Some(number) } => is_cluster_record_number(number),
            KeyIndicatorShows::Own { channel: None } | KeyIndicatorShows::Light => true,
        };
        (numbered && INDICATOR_GESTURES.contains(&gesture)).then_some(Self { gesture, shows })
    }

    #[must_use]
    pub const fn channel(&self) -> Option<u8> {
        match self.shows {
            KeyIndicatorShows::Own { channel } => channel,
            KeyIndicatorShows::Light => None,
        }
    }

    #[must_use]
    pub const fn counts_presses(&self) -> bool {
        matches!(self.shows, KeyIndicatorShows::Own { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_indicator_goes_by_a_press_a_double_press_or_a_hold_and_names_a_real_channel() {
        let made = |gesture, shows| KeyIndicator::of(gesture, shows).is_some();
        for gesture in KeyGesture::all() {
            assert_eq!(made(gesture, KeyIndicatorShows::Light), INDICATOR_GESTURES.contains(&gesture), "{gesture:?}");
        }
        let [press, ..] = INDICATOR_GESTURES;
        let own = |channel| made(press, KeyIndicatorShows::Own { channel });
        assert_eq!([own(None), own(Some(4)), own(Some(u8::MAX))], [true, true, false]);
    }
}
