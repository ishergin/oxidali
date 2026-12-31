use std::io::{self, Write};

use dali2rust_contracts::msg::{KeyAddress, KeyRoom, RoomVerb};
use dali2rust_domain::key_actions::indicator::KeyPlace;
use dali2rust_domain::key_actions::save::KeyNow;
use dali2rust_domain::key_actions::standin::Standin;
use dali2rust_domain::key_actions::{KeyAction, KeyCommands, KeyEffect, KeyGesture, KeyStep, KeyTarget, KeyVerb};
use dali2rust_domain::rooms::masters::{is_a_master_id, number_of_a_master};
use dali2rust_domain::rooms::WHOLE_HOUSE;
use serde::{Serialize, Serializer};

use super::button_settings::ButtonStandinDto;
use super::key_indicators::KeyIndicatorDto;

mod parse;

pub(super) use parse::{minute, room_verb, target as key_target};
pub use parse::{parse_key_save, KeySave, WithoutController};

const MINUTES_PER_HOUR: u16 = 60;

pub fn write_keys(state: &dyn KeyActionsHttpState, (adapter_id, short_address): (u8, u8), out: &mut dyn Write) -> io::Result<()> {
    out.write_all(br#"{"keys":["#)?;
    let mut told = Ok(());
    let mut comma: &[u8] = b"";
    state.each_key(adapter_id, short_address, &mut |row| {
        if told.is_ok() && row.says_something() {
            told = out.write_all(comma).and_then(|()| Ok(serde_json::to_writer(&mut *out, &row)?));
            comma = b",";
        }
    });
    told?;
    out.write_all(br#"],"indicators":"#)?;
    serde_json::to_writer(&mut *out, &state.indicators(adapter_id, short_address))?;
    out.write_all(b"}")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyDto {
    pub instance: u8,
    pub gesture: &'static str,
    pub action: Option<KeyActionDto>,
    pub room: Option<KeyRoomDto>,
    pub master: Option<KeyMasterDto>,
    pub events_ready: bool,
    pub without_controller: Option<WithoutControllerDto>,
    pub rules: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct KeyRoomDto {
    pub room_id: Option<u8>,
    #[serde(serialize_with = "verb_by_its_name")]
    pub verb: RoomVerb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct KeyMasterDto {
    pub master_id: u8,
    #[serde(serialize_with = "verb_by_its_name")]
    pub verb: RoomVerb,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyDetailDto {
    #[serde(flatten)]
    pub key: KeyDto,
    pub rule_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WithoutControllerDto {
    pub same: bool,
    pub simpler: bool,
    pub outdated: bool,
    pub unknown_lamp: bool,
    pub action: Option<ButtonStandinDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeyActionDto {
    Toggle { targets: Vec<KeyTargetDto>, level: Option<u8> },
    On { targets: Vec<KeyTargetDto>, level: u8 },
    Off { targets: Vec<KeyTargetDto> },
    Scene { targets: Vec<KeyTargetDto>, scene: u8 },
    Temperature { targets: Vec<KeyTargetDto>, kelvin: u16, level: Option<u8> },
    Colour { targets: Vec<KeyTargetDto>, rgb: [u8; 3], level: Option<u8> },
    Commands { depends_on: Option<KeyTargetDto>, lit: Vec<KeyStepDto>, dark: Vec<KeyStepDto>, repeats: bool },
    OnThenOff { targets: Vec<KeyTargetDto>, level: Option<u8>, seconds: u32 },
    Night { targets: Vec<KeyTargetDto>, level: Option<u8>, night_level: u8, from: String, to: String },
    NextScene { targets: Vec<KeyTargetDto>, scenes: Vec<u8> },
    AllOff,
    Dim { targets: Vec<KeyTargetDto> },
    TurnBrightness { targets: Vec<KeyTargetDto> },
    TurnTemperature { targets: Vec<KeyTargetDto>, from_kelvin: u16, to_kelvin: u16 },
    TurnColour { targets: Vec<KeyTargetDto> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum KeyTargetDto {
    VirtualLamp { adapter_id: u8, id: u8 },
    Group { adapter_id: u8, id: u8 },
    Broadcast { adapter_id: u8 },
    ClusterChannel { id: u8 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct KeyStepDto {
    pub command: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<KeyTargetDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kelvin: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rgb: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_ms: Option<u16>,
}

const ROOM_VERBS: [(&str, RoomVerb); 9] = [
    ("toggle", RoomVerb::Toggle),
    ("on", RoomVerb::On),
    ("off", RoomVerb::Off),
    ("usual_on", RoomVerb::UsualOn),
    ("dim", RoomVerb::DimAlternate),
    ("dim_up", RoomVerb::DimUp),
    ("dim_down", RoomVerb::DimDown),
    ("good_night", RoomVerb::GoodNight),
    ("good_morning", RoomVerb::GoodMorning),
];

const PLAIN_VERBS: [(&str, KeyVerb); 11] = [
    ("off", KeyVerb::Off),
    ("last_active", KeyVerb::LastActive),
    ("max", KeyVerb::Max),
    ("min", KeyVerb::Min),
    ("up", KeyVerb::Up),
    ("down", KeyVerb::Down),
    ("step_up", KeyVerb::StepUp),
    ("step_down", KeyVerb::StepDown),
    ("on_and_step_up", KeyVerb::OnAndStepUp),
    ("step_down_and_off", KeyVerb::StepDownAndOff),
    ("stop_fading", KeyVerb::StopFading),
];

impl KeyDto {
    #[must_use]
    pub fn new(key: &KeyAddress, gesture: KeyGesture, now: &KeyNow, rules: Vec<String>) -> Self {
        let without_controller = now.button.as_ref().map(|button| WithoutControllerDto {
            same: now.standin_follows(),
            simpler: now.standin_is_simpler(),
            outdated: now.standin_is_outdated(),
            unknown_lamp: button.names_an_unknown_lamp,
            action: button.standin.as_ref().map(ButtonStandinDto::from),
        });
        Self {
            instance: key.instance_number,
            gesture: gesture.name(),
            action: now.action.as_ref().map(KeyActionDto::from),
            room: now.room.filter(|led| !is_a_master_id(led.room_id)).map(Into::into),
            master: now.room.filter(|led| is_a_master_id(led.room_id)).map(Into::into),
            events_ready: now.events_are_ready(gesture),
            without_controller,
            rules,
        }
    }
}

impl KeyDto {
    fn says_something(&self) -> bool {
        let stands_in = self.without_controller.as_ref().is_some_and(|without| without.action.is_some());
        self.action.is_some() || stands_in || !self.rules.is_empty()
    }
}

impl From<KeyRoom> for KeyRoomDto {
    fn from(KeyRoom { room_id, verb }: KeyRoom) -> Self {
        Self { room_id: Some(room_id).filter(|id| *id != WHOLE_HOUSE), verb }
    }
}

impl From<KeyRoom> for KeyMasterDto {
    fn from(KeyRoom { room_id, verb }: KeyRoom) -> Self {
        Self { master_id: number_of_a_master(room_id), verb }
    }
}

impl From<&KeyAction> for KeyActionDto {
    fn from(action: &KeyAction) -> Self {
        let targets = action.targets.iter().copied().map(KeyTargetDto::from).collect();
        match &action.effect {
            KeyEffect::Toggle { level } => Self::Toggle { targets, level: *level },
            KeyEffect::On { level } => Self::On { targets, level: *level },
            KeyEffect::Off => Self::Off { targets },
            KeyEffect::Scene { scene } => Self::Scene { targets, scene: *scene },
            KeyEffect::Temperature { kelvin, level } => Self::Temperature { targets, kelvin: *kelvin, level: *level },
            KeyEffect::Colour { rgb, level } => Self::Colour { targets, rgb: *rgb, level: *level },
            KeyEffect::Commands(commands) => Self::from(commands),
            KeyEffect::OnThenOff { level, seconds } => Self::OnThenOff { targets, level: *level, seconds: *seconds },
            KeyEffect::Night { level, night_level, from_min, to_min } => {
                Self::Night { targets, level: *level, night_level: *night_level, from: clock(*from_min), to: clock(*to_min) }
            }
            KeyEffect::NextScene { scenes } => Self::NextScene { targets, scenes: scenes.clone() },
            KeyEffect::AllOff => Self::AllOff,
            KeyEffect::Dim => Self::Dim { targets },
            KeyEffect::TurnBrightness => Self::TurnBrightness { targets },
            KeyEffect::TurnTemperature { from_kelvin, to_kelvin } => {
                Self::TurnTemperature { targets, from_kelvin: *from_kelvin, to_kelvin: *to_kelvin }
            }
            KeyEffect::TurnColour => Self::TurnColour { targets },
        }
    }
}

impl From<&KeyCommands> for KeyActionDto {
    fn from(commands: &KeyCommands) -> Self {
        let steps = |steps: &[KeyStep]| steps.iter().copied().map(KeyStepDto::from).collect();
        Self::Commands {
            depends_on: commands.depends_on.map(Into::into),
            lit: steps(&commands.lit),
            dark: steps(&commands.dark),
            repeats: commands.repeats,
        }
    }
}

impl From<KeyTarget> for KeyTargetDto {
    fn from(target: KeyTarget) -> Self {
        match target {
            KeyTarget::Lamp { adapter_id, id } => Self::VirtualLamp { adapter_id, id },
            KeyTarget::Group { adapter_id, id } => Self::Group { adapter_id, id },
            KeyTarget::All { adapter_id } => Self::Broadcast { adapter_id },
            KeyTarget::Channel(id) => Self::ClusterChannel { id },
        }
    }
}

impl From<KeyStep> for KeyStepDto {
    fn from(step: KeyStep) -> Self {
        let (target, verb) = match step {
            KeyStep::Wait(time) => return Self { command: "pause", pause_ms: Some(time), ..Self::default() },
            KeyStep::Light { target, verb } => (Some(target.into()), verb),
        };
        let with = |command| Self { command, target, ..Self::default() };
        match verb {
            KeyVerb::Level(level) => Self { level: Some(level), ..with("level") },
            KeyVerb::Scene(scene) => Self { scene: Some(scene), ..with("scene") },
            KeyVerb::Temperature(kelvin) => Self { kelvin: Some(kelvin), ..with("temperature") },
            KeyVerb::Colour(rgb) => Self { rgb: Some(rgb), ..with("colour") },
            plain => with(PLAIN_VERBS.iter().find(|(_, verb)| *verb == plain).map_or("", |(name, _)| name)),
        }
    }
}

pub(super) fn verb_by_its_name<S: Serializer>(verb: &RoomVerb, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(ROOM_VERBS.iter().find(|(_, named)| named == verb).map_or("", |(name, _)| name))
}

pub(super) fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / MINUTES_PER_HOUR, minute % MINUTES_PER_HOUR)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRoomAction {
    Unknown,
    NothingToDo,
    Unreadable,
}

pub trait KeyActionsHttpState: Send + Sync {
    fn each_key(&self, adapter_id: u8, short_address: u8, tell: &mut dyn FnMut(KeyDto));
    fn key(&self, key: &KeyAddress, gesture: KeyGesture) -> Option<KeyDetailDto>;
    fn now(&self, key: &KeyAddress, gesture: KeyGesture) -> KeyNow;
    fn standin_of(&self, adapter_id: u8, action: &KeyAction) -> Option<Standin>;
    fn room_action(&self, room: &KeyRoom) -> Result<KeyAction, NoRoomAction>;
    fn own_node(&self) -> u8;
    fn indicators(&self, adapter_id: u8, short_address: u8) -> Vec<KeyIndicatorDto>;

    fn indicator(&self, key: &KeyPlace) -> KeyIndicatorDto {
        let KeyPlace { registry_adapter_id, short_address, instance_number } = *key;
        let mut held = self.indicators(registry_adapter_id, short_address).into_iter();
        held.find(|row| row.instance == instance_number).unwrap_or_else(|| KeyIndicatorDto::off(instance_number))
    }
}

#[cfg(test)]
mod tests;
