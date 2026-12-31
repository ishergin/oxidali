use dali2rust_button_record::{RecordError, Settings};
use dali2rust_contracts::msg::KeyRoom;

use super::indicator::KeyIndicator;
use super::mode::{check_mode, group_to_write, has_own_actions, may_act_itself, NoMode};
use super::standin::{does_the_same, gesture_of, with_standin, Standin};
use super::{KeyAction, KeyGesture};
use crate::dali::dev103::event::{button_filter, magnitude_filter};
use crate::dali::dev103::EventScheme;

const UNKNOWN_BUT_SET: u8 = 1;
const WITH_THE_PUSH: u8 = 1 << 1;
const PUSH_EVENTS: u8 = button_filter::PRESS | button_filter::RELEASE;
const KNOB: u8 = 0;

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
    pub room: Option<KeyRoom>,
    pub own_standin: bool,
    pub events: KeyEvents,
    pub push_events: KeyEvents,
    pub button: Option<ButtonNow>,
}

// IEC 62386-301 Table 5
#[must_use]
pub const fn opens(gesture: KeyGesture, repeats: bool, has_push: bool) -> u8 {
    match gesture {
        KeyGesture::Button(event) if repeats => event.filter_bit() | button_filter::LONG_PRESS_REPEAT,
        KeyGesture::Button(event) => event.filter_bit(),
        KeyGesture::Turn if !has_push => magnitude_filter::POSITION,
        KeyGesture::Turn | KeyGesture::PushAndTurn => magnitude_filter::POSITION | WITH_THE_PUSH,
    }
}

#[must_use]
pub fn opened_at((instance, gesture): (u8, KeyGesture), opens: u8) -> Vec<(u8, u8)> {
    if opens == 0 {
        return Vec::new();
    }
    if !gesture.is_a_turn() {
        return vec![(instance, opens)];
    }
    let push = (opens & WITH_THE_PUSH != 0).then_some((push_of(instance), PUSH_EVENTS));
    std::iter::once((instance, magnitude_filter::POSITION)).chain(push).collect()
}

#[must_use]
pub const fn push_of(knob: u8) -> u8 {
    knob.saturating_add(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonCopy {
    Current,
    Older,
    Missing,
}

impl KeyNow {
    #[must_use]
    pub fn copy_in_the_button(&self) -> Option<ButtonCopy> {
        let follows = self.standin_follows() && !self.acts_itself();
        let button = self.button.as_ref().filter(|_| follows)?;
        match (&button.standin, &button.follower) {
            (None, None) => None,
            (None, Some(_)) => Some(ButtonCopy::Missing),
            (held, follower) if held == follower => Some(ButtonCopy::Current),
            _ => Some(ButtonCopy::Older),
        }
    }

    #[must_use]
    pub fn is_left_in_the_button(&self) -> bool {
        self.action.is_some() && !self.own_standin && self.button.as_ref().is_some_and(|button| button.standin.is_some())
    }

    #[must_use]
    pub fn is_taken_from(&self, room: &KeyRoom) -> bool {
        let has_work = self.action.is_some() || self.button.as_ref().is_some_and(|button| button.standin.is_some());
        has_work && self.room.is_none_or(|held| held.room_id != room.room_id)
    }

    #[must_use]
    pub fn has_push(&self) -> bool {
        self.button.as_ref().is_some_and(|button| button.settings.port_mode().has_push())
    }

    fn carry(&self, gesture: KeyGesture, opens: u8, own: &KeyEvents) -> bool {
        let at = opened_at((KNOB, gesture), opens);
        at.iter().all(|(instance, bits)| if *instance == KNOB { own.carry(*bits) } else { self.push_events.carry(*bits) })
    }

    #[must_use]
    pub fn events_are_ready(&self, gesture: KeyGesture) -> bool {
        let proved_by_the_save = self.action.as_ref().map(|_| UNKNOWN_BUT_SET);
        let events = KeyEvents { double_timer: self.events.double_timer.or(proved_by_the_save), ..self.events };
        let repeats = self.action.as_ref().is_some_and(KeyAction::repeats);
        self.carry(gesture, opens(gesture, repeats, self.has_push()), &events)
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
    NoPush,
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
        let Some(gesture) = gesture_of(action.source) else { continue };
        let opens = opens(gesture, action.repeats, settings.port_mode().has_push());
        for (instance, bits) in opened_at((action.instance, gesture), opens) {
            ask(&mut asked, instance, bits);
        }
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
    fn rewritten(&self, key: (u8, KeyGesture), standin: Option<&Standin>) -> Result<Option<Settings>, RecordError> {
        let group = group_to_write(&self.settings, None, self.controllers_group);
        let elsewhere = group.is_some() && self.settings.controllers_group() != group;
        let written = elsewhere && has_own_actions(&self.settings) || self.standin.as_ref() != standin;
        written.then(|| with_standin(&self.settings, group, key, standin)).transpose()
    }

    const fn seen(&self) -> SeenButton {
        SeenButton { generation: self.generation, application_controller: self.application_controller }
    }

    fn record(&self, key: (u8, KeyGesture), standin: Option<&Standin>) -> Result<Option<Settings>, NoPlan> {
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
        key: (u8, KeyGesture),
        action: Option<&KeyAction>,
        standin: Option<&Standin>,
    ) -> Result<KeyPlan, NoPlan> {
        if self.acts_itself() && action.is_some() && action != self.action.as_ref() {
            return Err(NoPlan::ButtonActsItself);
        }
        let silent = action.is_none() && standin.is_none();
        if key.1 == KeyGesture::PushAndTurn && !silent && !self.has_push() {
            return Err(NoPlan::NoPush);
        }
        let record = self.button.as_ref().map(|button| button.record(key, standin)).transpose()?.flatten();
        let repeats = action.is_some_and(KeyAction::repeats) || standin.is_some_and(|standin| standin.repeats);
        let wanted = opens(key.1, repeats, self.has_push());
        let opens = if silent || self.carry(key.1, wanted, &self.events) { 0 } else { wanted };
        Ok(KeyPlan { seen: self.button.as_ref().map(ButtonNow::seen), record, opens })
    }

    pub fn plan_to_show(&self, indicator: &KeyIndicator) -> Result<KeyPlan, NoPlan> {
        if self.acts_itself() {
            return Err(NoPlan::ButtonActsItself);
        }
        let wanted = opens(indicator.gesture, false, self.has_push());
        let heard = !indicator.counts_presses() || self.carry(indicator.gesture, wanted, &self.events);
        if heard {
            return Ok(KeyPlan::default());
        }
        Ok(KeyPlan { seen: self.button.as_ref().map(ButtonNow::seen), record: None, opens: wanted })
    }
}

#[cfg(test)]
mod tests;
