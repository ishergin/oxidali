use dali2rust_domain::dali::db4b::port_mode_from;
use dali2rust_domain::dali::db4b::record::{Action, Condition, Gesture, Settings, Source, Step, Target, Turn};
use dali2rust_domain::dali::devices::dt8_color::dim_level_to_srgb_channel;
use dali2rust_domain::key_actions::mode::ButtonMode;
use dali2rust_domain::key_actions::standin::Standin;
use dali2rust_domain::registry::ButtonSettingsCopy;
use serde::Serialize;

use super::input_device_state::port_mode_name;

mod parse;

pub use parse::parse_button_record;
pub(super) use parse::parse_standin;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ButtonSettingsDto {
    pub generation: Option<u16>,
    pub read_at_ms: Option<u64>,
    pub settings: Option<ButtonRecordDto>,
    pub mode: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonRecordDto {
    pub port_mode: Option<&'static str>,
    pub indicators_fitted: bool,
    pub controllers_group: Option<u8>,
    pub encoder_reversed: bool,
    pub transitions_per_detent: u8,
    pub actions: Vec<ButtonActionDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonActionDto {
    pub instance: u8,
    pub gesture: &'static str,
    #[serde(flatten)]
    pub does: ButtonStandinDto,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonStandinDto {
    pub repeats: bool,
    pub condition: ButtonConditionDto,
    pub lit: Vec<ButtonStepDto>,
    pub dark: Vec<ButtonStepDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back: Option<Box<ButtonStandinDto>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ButtonConditionDto {
    Always,
    Remembered,
    Lamp { target: ButtonTargetDto },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonTargetDto {
    pub scope: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ButtonStepDto {
    pub command: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<ButtonTargetDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirek: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rgb: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_ms: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub twice: Option<bool>,
}

impl ButtonSettingsDto {
    #[must_use]
    pub fn new(copy: Option<ButtonSettingsCopy>, acts: Option<bool>) -> Self {
        copy.map_or_else(Self::default, |copy| Self {
            mode: ButtonMode::of(acts, &copy.settings).map(ButtonMode::name),
            generation: Some(copy.generation),
            read_at_ms: Some(copy.read_at_ms),
            settings: Some(ButtonRecordDto::from(&copy.settings)),
        })
    }
}

impl From<&Settings> for ButtonRecordDto {
    fn from(settings: &Settings) -> Self {
        Self {
            port_mode: port_mode_from(settings.port_mode() as u8).map(port_mode_name),
            indicators_fitted: settings.indicators_fitted(),
            controllers_group: settings.controllers_group(),
            encoder_reversed: settings.encoder_reversed(),
            transitions_per_detent: settings.transitions_per_detent(),
            actions: settings.actions().map(|(_, action)| ButtonActionDto::from(&action)).collect(),
        }
    }
}

impl From<&Action<'_>> for ButtonActionDto {
    fn from(action: &Action<'_>) -> Self {
        Self {
            instance: action.instance,
            gesture: source_name(action.source),
            does: ButtonStandinDto::from(&Standin::from(action)),
        }
    }
}

impl From<&Standin> for ButtonStandinDto {
    fn from(standin: &Standin) -> Self {
        let steps = |steps: &[Step]| steps.iter().copied().map(ButtonStepDto::from).collect();
        Self {
            repeats: standin.repeats,
            condition: standin.condition.into(),
            lit: steps(&standin.lit),
            dark: steps(&standin.dark),
            back: standin.back.as_deref().map(|back| Box::new(Self::from(back))),
        }
    }
}

impl From<Condition> for ButtonConditionDto {
    fn from(condition: Condition) -> Self {
        match condition {
            Condition::Always => Self::Always,
            Condition::Remembered => Self::Remembered,
            Condition::Lamp(target) => Self::Lamp { target: target.into() },
        }
    }
}

impl From<Target> for ButtonTargetDto {
    fn from(target: Target) -> Self {
        let (scope, address) = match target {
            Target::Short(address) => ("short", Some(address)),
            Target::Group(group) => ("group", Some(group)),
            Target::Broadcast => ("broadcast", None),
        };
        Self { scope, address }
    }
}

impl From<Step> for ButtonStepDto {
    fn from(step: Step) -> Self {
        let bare = Self { command: step_name(step), target: step.target().map(Into::into), ..Self::default() };
        match step {
            Step::Level(_, level) => Self { level: Some(level), ..bare },
            Step::Scene(_, scene) => Self { scene: Some(scene), ..bare },
            Step::Temperature(_, mirek) => Self { mirek: Some(mirek), ..bare },
            Step::Colour(_, channels) => Self { rgb: Some(channels.map(dim_level_to_srgb_channel)), ..bare },
            Step::Pause(pause_ms) => Self { pause_ms: Some(pause_ms), ..bare },
            Step::Raw16 { frame, twice } => Self { frame: Some(format!("{frame:04X}")), twice: Some(twice), ..bare },
            Step::Raw24 { frame: [address, instance, opcode], twice } => {
                Self { frame: Some(format!("{address:02X}{instance:02X}{opcode:02X}")), twice: Some(twice), ..bare }
            }
            _ => bare,
        }
    }
}

const SOURCES: [(Source, &str); 13] = [
    (Source::Key(Gesture::Released), "release"),
    (Source::Key(Gesture::Pressed), "press"),
    (Source::Key(Gesture::Short), "short_press"),
    (Source::Key(Gesture::Double), "double_press"),
    (Source::Key(Gesture::LongStart), "long_press_start"),
    (Source::Key(Gesture::LongRepeat), "long_press_repeat"),
    (Source::Key(Gesture::LongStop), "long_press_stop"),
    (Source::Key(Gesture::Free), "button_free"),
    (Source::Key(Gesture::Stuck), "button_stuck"),
    (Source::Knob(Turn::Clockwise), "clockwise"),
    (Source::Knob(Turn::CounterClockwise), "counter_clockwise"),
    (Source::Knob(Turn::PressedClockwise), "pressed_clockwise"),
    (Source::Knob(Turn::PressedCounterClockwise), "pressed_counter_clockwise"),
];

fn source_name(source: Source) -> &'static str {
    SOURCES.iter().find(|(known, _)| *known == source).map_or("", |(_, name)| name)
}

const fn step_name(step: Step) -> &'static str {
    match step {
        Step::Off(_) => "off",
        Step::Max(_) => "max",
        Step::Min(_) => "min",
        Step::LastActive(_) => "last_active",
        Step::Up(_) => "up",
        Step::Down(_) => "down",
        Step::DimAlternate(_) => "dim_alternate",
        Step::StepUp(_) => "step_up",
        Step::StepDown(_) => "step_down",
        Step::OnAndStepUp(_) => "on_and_step_up",
        Step::StepDownAndOff(_) => "step_down_and_off",
        Step::StopFading(_) => "stop_fading",
        Step::Warmer(_) => "warmer",
        Step::Cooler(_) => "cooler",
        Step::HueForward(_) => "hue_forward",
        Step::HueBack(_) => "hue_back",
        Step::Level(..) => "level",
        Step::Scene(..) => "scene",
        Step::Temperature(..) => "temperature",
        Step::Colour(..) => "colour",
        Step::Pause(_) => "pause",
        Step::Raw16 { .. } => "raw16",
        Step::Raw24 { .. } => "raw24",
    }
}

#[cfg(test)]
mod tests;
