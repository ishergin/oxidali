use dali2rust_contracts::msg::{ButtonSettingsChunk, KeyAddress, KeyRoom, BUTTON_SETTINGS_CHUNK_BYTES};
use serde::{Deserialize, Serialize};

use crate::dali::dev103::ButtonEvent;
use crate::registry::{is_cluster_record_number, GROUP_COUNT, MAX_ADAPTERS, SCENE_COUNT, VIRTUAL_LAMP_COUNT};

pub use gesture::KeyGesture;
use indicator::{KeyIndicator, KeyPlace};

pub use dali2rust_button_record::{step::PAUSE_MAX_MS as MAX_WAIT_MS, MAX_STEPS as MAX_KEY_STEPS};

pub const MAX_KEY_ACTIONS: usize = 128;
pub const MAX_KEY_TARGETS: usize = 8;
pub const MIN_CYCLED_SCENES: usize = 2;
pub const MIN_KELVIN: u16 = 1_000;
pub const MAX_KELVIN: u16 = 10_000;
pub const MAX_ON_SECONDS: u32 = 24 * 60 * 60;
pub const MINUTES_PER_DAY: u16 = 24 * 60;
const HOLD: KeyGesture = KeyGesture::Button(ButtonEvent::LongPressStart);
pub(crate) const MAX_LEVEL: u8 = dali2rust_button_record::step::LEVEL_MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyTarget {
    Lamp { adapter_id: u8, id: u8 },
    Group { adapter_id: u8, id: u8 },
    All { adapter_id: u8 },
    Channel(u8),
}

impl KeyTarget {
    #[must_use]
    pub const fn adapter_id(self) -> Option<u8> {
        match self {
            Self::Lamp { adapter_id, .. } | Self::Group { adapter_id, .. } | Self::All { adapter_id } => Some(adapter_id),
            Self::Channel(_) => None,
        }
    }

    pub(crate) fn is_valid(self) -> bool {
        let numbered = match self {
            Self::Lamp { id, .. } => id < VIRTUAL_LAMP_COUNT,
            Self::Group { id, .. } => id < GROUP_COUNT,
            Self::All { .. } => true,
            Self::Channel(number) => is_cluster_record_number(number),
        };
        numbered && self.adapter_id().is_none_or(|adapter_id| adapter_id < MAX_ADAPTERS)
    }

    const fn takes_a_scene(self) -> bool {
        !matches!(self, Self::Channel(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyVerb {
    Off,
    LastActive,
    Max,
    Min,
    Up,
    Down,
    StepUp,
    StepDown,
    OnAndStepUp,
    StepDownAndOff,
    StopFading,
    Level(u8),
    Scene(u8),
    Temperature(u16),
    Colour([u8; 3]),
}

impl KeyVerb {
    fn is_valid(self) -> bool {
        match self {
            Self::Level(level) => level <= MAX_LEVEL,
            Self::Scene(scene) => scene < SCENE_COUNT,
            Self::Temperature(kelvin) => is_white(kelvin),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyStep {
    Light { target: KeyTarget, verb: KeyVerb },
    Wait(u16),
}

impl KeyStep {
    fn is_valid(self) -> bool {
        match self {
            Self::Light { target, verb: KeyVerb::Scene(scene) } => {
                target.is_valid() && target.takes_a_scene() && scene < SCENE_COUNT
            }
            Self::Light { target, verb } => target.is_valid() && verb.is_valid(),
            Self::Wait(time) => time != 0 && time <= MAX_WAIT_MS,
        }
    }

    fn switches(self, target: KeyTarget) -> bool {
        matches!(self, Self::Light { target: at, verb: KeyVerb::Off | KeyVerb::LastActive | KeyVerb::Max } if at == target)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyCommands {
    pub depends_on: Option<KeyTarget>,
    pub lit: Vec<KeyStep>,
    pub dark: Vec<KeyStep>,
    pub repeats: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyEffect {
    Toggle { level: Option<u8> },
    On { level: u8 },
    Off,
    Scene { scene: u8 },
    Temperature { kelvin: u16, level: Option<u8> },
    Colour { rgb: [u8; 3], level: Option<u8> },
    Commands(KeyCommands),
    OnThenOff { level: Option<u8>, seconds: u32 },
    Night { level: Option<u8>, night_level: u8, from_min: u16, to_min: u16 },
    NextScene { scenes: Vec<u8> },
    AllOff,
    Dim,
    TurnBrightness,
    TurnTemperature { from_kelvin: u16, to_kelvin: u16 },
    TurnColour,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyAction {
    pub targets: Vec<KeyTarget>,
    pub effect: KeyEffect,
}

pub trait KeyRoomsReadPort: Send + Sync {
    fn key_rooms(&self) -> Vec<(KeyAddress, KeyRoom)>;
    fn all_off_keys(&self) -> Vec<KeyAddress>;
}


pub trait KeyActionsReadPort: KeyRoomsReadPort {
    fn key_actions_revision(&self) -> u32;
    fn key_actions(&self) -> Vec<(KeyAddress, KeyAction)>;
    fn key_action(&self, key: &KeyAddress) -> Option<KeyAction>;
    fn key_indicators(&self) -> Vec<(KeyPlace, KeyIndicator)>;
}

#[must_use]
pub fn action_bytes(action: &KeyAction) -> Vec<u8> {
    postcard::to_allocvec(action).unwrap_or_default()
}

#[must_use]
pub fn action_from(bytes: &[u8]) -> Option<KeyAction> {
    postcard::from_bytes(bytes).ok()
}

pub fn action_chunks(bytes: &[u8]) -> impl Iterator<Item = (u8, ButtonSettingsChunk)> + '_ {
    let chunks = bytes.chunks(BUTTON_SETTINGS_CHUNK_BYTES);
    (0..).zip(chunks.map(|chunk| chunk.iter().copied().collect()))
}

const fn is_white(kelvin: u16) -> bool {
    kelvin >= MIN_KELVIN && kelvin <= MAX_KELVIN
}

const fn lights(level: u8) -> bool {
    level != 0 && level <= MAX_LEVEL
}

fn lights_if_set(level: Option<u8>) -> bool {
    level.is_none_or(lights)
}

pub(crate) fn named(valid: bool, field: &str) -> Result<(), String> {
    if valid { Ok(()) } else { Err(field.to_owned()) }
}

impl KeyAction {
    pub fn check(&self, gesture: KeyGesture) -> Result<(), String> {
        self.check_targets()?;
        named(self.effect.is_for_a_turn() == gesture.is_a_turn(), "kind")?;
        match &self.effect {
            KeyEffect::Commands(commands) => commands.check(gesture),
            KeyEffect::Dim => named(gesture == HOLD, "kind"),
            effect => effect.check(),
        }
    }

    fn check_targets(&self) -> Result<(), String> {
        let (least, most) = match self.effect {
            KeyEffect::Commands(_) | KeyEffect::AllOff => (0, 0),
            KeyEffect::NextScene { .. } => (0, 1),
            _ => (1, MAX_KEY_TARGETS),
        };
        named((least..=most).contains(&self.targets.len()), "targets")?;
        let scenes_only = matches!(self.effect, KeyEffect::Scene { .. } | KeyEffect::NextScene { .. });
        for (index, target) in self.targets.iter().enumerate() {
            let fits = target.is_valid() && (target.takes_a_scene() || !scenes_only);
            let once = !self.targets[..index].contains(target);
            named(fits && once, &format!("targets[{index}]"))?;
        }
        Ok(())
    }

    #[must_use]
    pub fn repeats(&self) -> bool {
        match &self.effect {
            KeyEffect::Dim => true,
            KeyEffect::Commands(commands) => commands.repeats,
            _ => false,
        }
    }

    #[must_use]
    pub fn drives_a_light(&self) -> bool {
        let names_none = matches!(self.effect, KeyEffect::NextScene { .. } | KeyEffect::AllOff);
        names_none || self.every_target().next().is_some()
    }

    #[must_use]
    pub fn switches(&self, target: KeyTarget) -> bool {
        match &self.effect {
            KeyEffect::Toggle { .. } | KeyEffect::Off | KeyEffect::OnThenOff { .. } | KeyEffect::Night { .. } => self.targets.contains(&target),
            KeyEffect::Commands(commands) => commands.lit.iter().chain(&commands.dark).any(|step| step.switches(target)),
            _ => false,
        }
    }

    pub fn every_target(&self) -> impl Iterator<Item = KeyTarget> + '_ {
        let commands = match &self.effect {
            KeyEffect::Commands(commands) => Some(commands),
            _ => None,
        };
        let steps = commands.into_iter().flat_map(|commands| commands.lit.iter().chain(&commands.dark));
        let stepped = steps.filter_map(|step| match step {
            KeyStep::Light { target, .. } => Some(*target),
            KeyStep::Wait(_) => None,
        });
        self.targets.iter().copied().chain(commands.and_then(|commands| commands.depends_on)).chain(stepped)
    }
}

impl KeyEffect {
    #[must_use]
    pub const fn is_for_a_turn(&self) -> bool {
        matches!(self, Self::TurnBrightness | Self::TurnTemperature { .. } | Self::TurnColour)
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Self::Toggle { level } => named(lights_if_set(*level), "level"),
            Self::On { level } => named(lights(*level), "level"),
            Self::Scene { scene } => named(*scene < SCENE_COUNT, "scene"),
            Self::Temperature { kelvin, level } => {
                named(is_white(*kelvin), "kelvin")?;
                named(lights_if_set(*level), "level")
            }
            Self::Colour { level, .. } => named(lights_if_set(*level), "level"),
            Self::OnThenOff { level, seconds } => {
                named(lights_if_set(*level), "level")?;
                named((1..=MAX_ON_SECONDS).contains(seconds), "seconds")
            }
            Self::Night { level, night_level, from_min, to_min } => {
                named(lights_if_set(*level), "level")?;
                named(lights(*night_level), "night_level")?;
                named(*from_min < MINUTES_PER_DAY, "from")?;
                named(*to_min < MINUTES_PER_DAY && to_min != from_min, "to")
            }
            Self::NextScene { scenes } => {
                let known = scenes.iter().all(|scene| *scene < SCENE_COUNT);
                let most = usize::from(SCENE_COUNT);
                named(known && (MIN_CYCLED_SCENES..=most).contains(&scenes.len()), "scenes")
            }
            Self::TurnTemperature { from_kelvin, to_kelvin } => {
                named(is_white(*from_kelvin), "from_kelvin")?;
                named(is_white(*to_kelvin) && to_kelvin != from_kelvin, "to_kelvin")
            }
            Self::Off | Self::AllOff | Self::Dim | Self::Commands(_) | Self::TurnBrightness | Self::TurnColour => Ok(()),
        }
    }
}

impl KeyCommands {
    fn check(&self, gesture: KeyGesture) -> Result<(), String> {
        named(self.depends_on.is_none_or(KeyTarget::is_valid), "depends_on")?;
        for (list, name) in [(&self.lit, "lit"), (&self.dark, "dark")] {
            named(list.len() <= MAX_KEY_STEPS, name)?;
            if let Some(index) = list.iter().position(|step| !step.is_valid()) {
                return Err(format!("{name}[{index}]"));
            }
        }
        let branched = self.depends_on.is_some();
        named(!self.lit.is_empty() || (branched && !self.dark.is_empty()), "lit")?;
        named(branched || self.dark.is_empty(), "dark")?;
        let waits = self.lit.iter().chain(&self.dark).any(|step| matches!(step, KeyStep::Wait(_)));
        named(!self.repeats || (gesture == HOLD && !waits), "repeats")
    }
}

pub mod choice;
mod gesture;
pub mod indicator;
pub mod mode;
pub mod room;
pub mod save;
pub mod standin;

#[cfg(test)]
mod tests;
