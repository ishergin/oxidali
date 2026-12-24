use dali2rust_contracts::msg::{ClusterLightVerb, ColorMode, ColorValue, LevelTransition, LightSetpoint, PowerState};
use dali2rust_domain::dali::devices::dt8_color::COLOUR_VALUE_MASK;

use crate::runtime::engine::{LampState, LightVerb};

const COORDINATE_ONE: u32 = 10_000;

pub(super) fn setpoint_of(verb: &LightVerb, current: Option<&LampState>) -> Option<LightSetpoint> {
    let powered = |power| LightSetpoint { power, ..LightSetpoint::default() };
    Some(match verb {
        LightVerb::On { level } => LightSetpoint { level: *level, ..powered(PowerState::On) },
        LightVerb::Off => powered(PowerState::Off),
        LightVerb::Level { level } => LightSetpoint::from_level(*level, None),
        LightVerb::Dim { delta } => {
            let lamp = current.filter(|lamp| lamp.is_on)?;
            LightSetpoint::from_level(clamp_level(i32::from(lamp.level?) + i32::from(*delta)), None)
        }
        LightVerb::Cct { .. }
        | LightVerb::CctRelative { .. }
        | LightVerb::Xy { .. }
        | LightVerb::Rgb { .. } => LightSetpoint {
            color: Some(colour_of(verb, current)?),
            ..LightSetpoint::default()
        },
        LightVerb::LastActive => powered(PowerState::On),
        LightVerb::StopFade
        | LightVerb::RecallMax
        | LightVerb::RecallMin
        | LightVerb::DimUp
        | LightVerb::DimDown
        | LightVerb::Step(_) => return None,
    })
}

pub(super) fn cluster_verb(verb: &LightVerb) -> Option<ClusterLightVerb> {
    Some(match verb {
        LightVerb::RecallMax => ClusterLightVerb::Transition(LevelTransition::RecallMaxLevel),
        LightVerb::RecallMin => ClusterLightVerb::Transition(LevelTransition::RecallMinLevel),
        LightVerb::DimUp => ClusterLightVerb::Transition(LevelTransition::Up),
        LightVerb::DimDown => ClusterLightVerb::Transition(LevelTransition::Down),
        LightVerb::Step(step) => ClusterLightVerb::Transition(step.transition()),
        LightVerb::StopFade => ClusterLightVerb::StopFade,
        LightVerb::Dim { .. } | LightVerb::CctRelative { .. } => return None,
        absolute => ClusterLightVerb::Setpoint(setpoint_of(absolute, None)?),
    })
}

fn colour_of(
    verb: &LightVerb,
    current: Option<&LampState>,
) -> Option<ColorValue> {
    Some(match verb {
        LightVerb::Cct { kelvin } => cct(*kelvin),
        LightVerb::CctRelative { delta_k } => {
            let base = current?.cct_kelvin?;
            cct(clamp_kelvin(i64::from(base) + i64::from(*delta_k)))
        }
        LightVerb::Xy { x_1e4, y_1e4 } => ColorValue {
            mode: ColorMode::Xy,
            x: coordinate_of(*x_1e4),
            y: coordinate_of(*y_1e4),
            ..cct(0)
        },
        LightVerb::Rgb { r, g, b } => {
            ColorValue { mode: ColorMode::Rgb, r: *r, g: *g, b: *b, ..cct(0) }
        }
        _ => return None,
    })
}

fn coordinate_of(ten_thousandths: u16) -> u16 {
    let scaled = u32::from(ten_thousandths) * u32::from(COLOUR_VALUE_MASK) / COORDINATE_ONE;
    u16::try_from(scaled).unwrap_or(COLOUR_VALUE_MASK).min(COLOUR_VALUE_MASK - 1)
}

fn cct(kelvin: u16) -> ColorValue {
    ColorValue {
        mode: if kelvin == 0 { ColorMode::None } else { ColorMode::Cct },
        color_temperature_kelvin: kelvin,
        x: 0,
        y: 0,
        r: 0,
        g: 0,
        b: 0,
        w: 0,
        a: 0,
        f: 0,
    }
}

fn clamp_level(level: i32) -> u8 {
    level.clamp(0, 254) as u8
}

fn clamp_kelvin(kelvin: i64) -> u16 {
    kelvin.clamp(1000, 20_000) as u16
}
