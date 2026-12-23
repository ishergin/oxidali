use dali2rust_button_record::{RecordError, Settings};

use super::mode::{check_mode, group_to_write, has_own_actions, may_act_itself, NoMode};
use super::standin::{does_the_same, event_of, with_standin, Standin};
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
    #[must_use]
    pub fn carry(&self, opens: u8) -> bool {
        let told_apart = opens & button_filter::DOUBLE_PRESS == 0 || self.double_timer.is_some_and(|time| time != 0);
        let heard = self.filter.is_some_and(|filter| filter & opens == opens);
        self.scheme == Some(EventScheme::DeviceInstance.code()) && heard && told_apart
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonNow {
    pub generation: u16,
    pub settings: Settings,
    pub controllers_group: Option<u8>,
    pub application_controller: Option<bool>,
    pub standin: Option<Standin>,
    pub follower: Option<Standin>,
    pub loses_targets: bool,
    pub names_an_unknown_lamp: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyNow {
    pub action: Option<KeyAction>,
    pub own_standin: bool,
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
        events.carry(event_bits(event, self.action.as_ref().is_some_and(KeyAction::repeats)))
    }

    #[must_use]
    pub fn standin_follows(&self) -> bool {
        self.button.as_ref().is_some_and(|button| match self.action {
            Some(_) => !self.own_standin,
            None => button.standin.is_none(),
        })
    }

    #[must_use]
    pub fn standin_is_outdated(&self) -> bool {
        self.standin_follows() && self.button.as_ref().is_some_and(|button| button.standin != button.follower)
    }

    #[must_use]
    pub fn standin_is_simpler(&self) -> bool {
        let Some((button, action)) = self.button.as_ref().zip(self.action.as_ref()) else { return false };
        let another = button.follower.as_ref().is_none_or(|follower| !does_the_same(&action.effect, follower));
        self.standin_follows() && (another || button.loses_targets)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPlan {
    Record(RecordError),
    Mode(NoMode),
    ButtonActsItself,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListeningKey {
    pub instance_number: u8,
    pub asked: u8,
    pub events: KeyEvents,
}

#[must_use]
pub fn events_of_the_record(settings: &Settings) -> Vec<(u8, u8)> {
    let mut asked: Vec<(u8, u8)> = Vec::new();
    for (_, action) in settings.actions() {
        let Some(event) = event_of(action.source) else { continue };
        ask(&mut asked, action.instance, event_bits(event, action.repeats));
    }
    asked
}

pub fn ask(asked: &mut Vec<(u8, u8)>, instance: u8, bits: u8) {
    match asked.iter_mut().find(|(at, _)| *at == instance) {
        Some((_, held)) => *held |= bits,
        None => asked.push((instance, bits)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenButton {
    pub generation: u16,
    pub application_controller: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyPlan {
    pub seen: Option<SeenButton>,
    pub record: Option<Settings>,
    pub opens: u8,
}

impl KeyPlan {
    #[must_use]
    pub const fn needs_the_button(&self) -> bool {
        self.seen.is_some() || self.opens != 0
    }
}

impl ButtonNow {
    fn rewritten(&self, key: (u8, ButtonEvent), standin: Option<&Standin>) -> Result<Option<Settings>, RecordError> {
        let group = group_to_write(&self.settings, None, self.controllers_group);
        let elsewhere = group.is_some() && self.settings.controllers_group() != group;
        let written = elsewhere && has_own_actions(&self.settings) || self.standin.as_ref() != standin;
        written.then(|| with_standin(&self.settings, group, key, standin)).transpose()
    }

    const fn seen(&self) -> SeenButton {
        SeenButton { generation: self.generation, application_controller: self.application_controller }
    }

    fn record(&self, key: (u8, ButtonEvent), standin: Option<&Standin>) -> Result<Option<Settings>, NoPlan> {
        let written = self.rewritten(key, standin).map_err(NoPlan::Record)?;
        check_mode((self.application_controller, &self.settings), None, written.as_ref().unwrap_or(&self.settings)).map_err(NoPlan::Mode)?;
        Ok(written)
    }
}

impl KeyNow {
    #[must_use]
    pub fn acts_itself(&self) -> bool {
        self.button.as_ref().is_some_and(|button| may_act_itself(button.application_controller, &button.settings))
    }

    pub fn plan(
        &self,
        (instance, event): (u8, ButtonEvent),
        action: Option<&KeyAction>,
        standin: Option<&Standin>,
    ) -> Result<KeyPlan, NoPlan> {
        if self.acts_itself() && action.is_some() && action != self.action.as_ref() {
            return Err(NoPlan::ButtonActsItself);
        }
        let record = self.button.as_ref().map(|button| button.record((instance, event), standin)).transpose()?.flatten();
        let repeats = action.is_some_and(KeyAction::repeats) || standin.is_some_and(|standin| standin.repeats);
        let bits = event_bits(event, repeats);
        let silent = action.is_none() && standin.is_none();
        let opens = if silent || self.events.carry(bits) { 0 } else { bits };
        Ok(KeyPlan { seen: self.button.as_ref().map(ButtonNow::seen), record, opens })
    }
}

#[cfg(test)]
mod tests;
