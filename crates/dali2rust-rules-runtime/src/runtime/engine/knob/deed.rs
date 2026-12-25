use dali2rust_domain::key_actions::{KeyEffect, MAX_KELVIN};
use dali2rust_domain::registry::LevelLimits;

use super::super::outcome::LightVerb;
use super::dial::Travel;

pub(super) const UNIT: i32 = 256;
const LOWEST_LEVEL: i32 = 1;
const HIGHEST_LEVEL: i32 = 254;
const LEVELS_PER_DETENT: i32 = 8;
const MIREK_PER_DETENT: i32 = 4;
const MIREK_KELVIN: i32 = 1_000_000;
const HUES: i32 = 192;
const HUES_PER_DETENT: i32 = 8;
const HUES_PER_SECTOR: i32 = 32;
const HUE_SLOPE: i32 = 8;
const FULL: u8 = 254;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deed {
    Brightness,
    Temperature { from: u16, to: u16 },
    Colour,
}

impl Deed {
    pub(super) const fn of(effect: &KeyEffect) -> Option<Self> {
        match effect {
            KeyEffect::TurnBrightness => Some(Self::Brightness),
            KeyEffect::TurnTemperature { from_kelvin, to_kelvin } => {
                Some(Self::Temperature { from: *from_kelvin, to: *to_kelvin })
            }
            KeyEffect::TurnColour => Some(Self::Colour),
            _ => None,
        }
    }

    pub(super) fn is_like(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    pub(super) fn span(self, limits: LevelLimits) -> (i32, i32) {
        let (low, high) = match self {
            Self::Brightness => (limits.min().map_or(LOWEST_LEVEL, i32::from), limits.max().map_or(HIGHEST_LEVEL, i32::from)),
            Self::Temperature { from, to } => (0, (mirek(from) - mirek(to)).abs()),
            Self::Colour => (0, HUES - 1),
        };
        (low * UNIT, high * UNIT)
    }

    const fn per_detent(self) -> i32 {
        match self {
            Self::Brightness => LEVELS_PER_DETENT,
            Self::Temperature { .. } => MIREK_PER_DETENT,
            Self::Colour => HUES_PER_DETENT,
        }
    }

    pub(super) fn moved(self, value: i32, travel: Travel, limits: LevelLimits) -> i32 {
        let (low, high) = self.span(limits);
        let moved = match travel {
            Travel::Detents(by) => value + by * self.per_detent() * UNIT,
            Travel::Up { by, of } => value + (high - value) * by / of.max(1),
            Travel::Down { by, of } => value - (value - low) * by / of.max(1),
        };
        match (self, travel) {
            (Self::Colour, Travel::Detents(_)) => moved.rem_euclid(HUES * UNIT),
            _ => moved.clamp(low, high),
        }
    }

    pub(super) fn verb(self, value: i32) -> LightVerb {
        let value = (value.max(0) + UNIT / 2) / UNIT;
        match self {
            Self::Brightness => LightVerb::Level { level: byte(value) },
            Self::Temperature { from, to } => LightVerb::Cct { kelvin: kelvin_at(from, to, value) },
            Self::Colour => {
                let [r, g, b] = hue(value % HUES);
                LightVerb::Rgb { r, g, b }
            }
        }
    }

    pub(super) fn place_of_kelvin(self, kelvin: u16) -> i32 {
        let Self::Temperature { from, .. } = self else { return 0 };
        let (low, high) = self.span(LevelLimits::default());
        let towards = if self.cools() { mirek(from) - mirek(kelvin) } else { mirek(kelvin) - mirek(from) };
        (towards * UNIT).clamp(low, high)
    }

    const fn cools(self) -> bool {
        matches!(self, Self::Temperature { from, to } if from < to)
    }
}

pub(super) fn a_detent_below_the_minimum(limits: LevelLimits) -> i32 {
    limits.min().map_or(0, |min| (i32::from(min) - LEVELS_PER_DETENT) * UNIT)
}

fn mirek(kelvin: u16) -> i32 {
    let kelvin = i32::from(kelvin.max(1));
    (MIREK_KELVIN + kelvin / 2) / kelvin
}

fn kelvin_at(from: u16, to: u16, travelled: i32) -> u16 {
    let length = (mirek(from) - mirek(to)).abs();
    if travelled == 0 || travelled == length {
        return if travelled == 0 { from } else { to };
    }
    let mirek = if from < to { mirek(from) - travelled } else { mirek(from) + travelled };
    let kelvin = (MIREK_KELVIN + mirek / 2) / mirek.max(1);
    u16::try_from(kelvin).unwrap_or(MAX_KELVIN).clamp(from.min(to), from.max(to))
}

fn byte(value: i32) -> u8 {
    u8::try_from(value).unwrap_or(FULL).min(FULL)
}

fn hue(at: i32) -> [u8; 3] {
    let rising = byte(at % HUES_PER_SECTOR * HUE_SLOPE);
    let falling = FULL - rising;
    match at / HUES_PER_SECTOR {
        0 => [FULL, rising, 0],
        1 => [falling, FULL, 0],
        2 => [0, FULL, rising],
        3 => [0, falling, FULL],
        4 => [rising, 0, FULL],
        _ => [FULL, 0, falling],
    }
}
