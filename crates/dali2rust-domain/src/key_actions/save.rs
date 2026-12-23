use dali2rust_button_record::{RecordError, Settings};

use super::standin::{is_the_same_deed, with_standin, Standin};
use super::KeyAction;
use crate::dali::dev103::event::button_filter;
use crate::dali::dev103::{ButtonEvent, EventScheme};

const UNKNOWN_BUT_SET: u8 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyEvents {
    pub scheme: Option<u8>,
    pub filter: Option<u8>,
    pub double_timer: Option<u8>,
}

impl KeyEvents {
    fn carry(&self, event: ButtonEvent, opens: u8) -> bool {
        let told_apart = event != ButtonEvent::DoublePress || self.double_timer.is_some_and(|time| time != 0);
        let heard = self.filter.is_some_and(|filter| filter & opens == opens);
        self.scheme == Some(EventScheme::DeviceInstance.code()) && heard && told_apart
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonNow {
    pub generation: u16,
    pub settings: Settings,
    pub controllers_group: Option<u8>,
    pub standin: Option<Standin>,
    pub follows: bool,
    pub loses_targets: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyNow {
    pub action: Option<KeyAction>,
    pub events: KeyEvents,
    pub button: Option<ButtonNow>,
}

#[must_use]
pub fn event_bits(event: ButtonEvent, repeats: bool) -> u8 {
    let own = match event {
        ButtonEvent::Release => button_filter::RELEASE,
        ButtonEvent::Press => button_filter::PRESS,
        ButtonEvent::ShortPress => button_filter::SHORT_PRESS,
        ButtonEvent::DoublePress => button_filter::DOUBLE_PRESS,
        ButtonEvent::LongPressStart => button_filter::LONG_PRESS_START,
        ButtonEvent::LongPressRepeat => button_filter::LONG_PRESS_REPEAT,
        ButtonEvent::LongPressStop => button_filter::LONG_PRESS_STOP,
        ButtonEvent::ButtonFree | ButtonEvent::ButtonStuck => button_filter::STUCK_FREE,
    };
    if repeats { own | button_filter::LONG_PRESS_REPEAT } else { own }
}

impl KeyNow {
    #[must_use]
    pub fn events_are_ready(&self, event: ButtonEvent) -> bool {
        let proved_by_the_save = self.action.as_ref().map(|_| UNKNOWN_BUT_SET);
        let events = KeyEvents { double_timer: self.events.double_timer.or(proved_by_the_save), ..self.events };
        events.carry(event, event_bits(event, self.action.as_ref().is_some_and(KeyAction::repeats)))
    }

    #[must_use]
    pub fn standin_follows(&self) -> bool {
        self.button.as_ref().is_some_and(|button| button.follows)
    }

    #[must_use]
    pub fn standin_is_simpler(&self) -> bool {
        let another = self.action.as_ref().is_some_and(|action| !is_the_same_deed(&action.effect));
        self.button.as_ref().is_some_and(|button| button.follows && (another || button.loses_targets))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyPlan {
    pub record: Option<(u16, Settings)>,
    pub opens: u8,
}

impl KeyPlan {
    #[must_use]
    pub const fn needs_the_button(&self) -> bool {
        self.record.is_some() || self.opens != 0
    }
}

impl KeyNow {
    pub fn plan(
        &self,
        (instance, event): (u8, ButtonEvent),
        action: Option<&KeyAction>,
        standin: Option<&Standin>,
    ) -> Result<KeyPlan, RecordError> {
        let rewritten = self.button.as_ref().filter(|button| button.standin.as_ref() != standin);
        let record = rewritten.map(|button| {
            let settings = with_standin(&button.settings, button.controllers_group, (instance, event), standin)?;
            Ok((button.generation, settings))
        });
        let repeats = action.is_some_and(KeyAction::repeats) || standin.is_some_and(|standin| standin.repeats);
        let bits = event_bits(event, repeats);
        let silent = action.is_none() && standin.is_none();
        let opens = if silent || self.events.carry(event, bits) { 0 } else { bits };
        Ok(KeyPlan { record: record.transpose()?, opens })
    }
}

#[cfg(test)]
mod tests;
