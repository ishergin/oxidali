use dali2rust_rules_model::limits::MAX_LEVEL;

use super::outcome::LightVerb;
use super::world::LampState;

impl LightVerb {
    pub(crate) fn counted_from(self, lamp: Option<&LampState>) -> Option<Self> {
        Some(match self {
            Self::Dim { delta } => {
                let base = lamp.filter(|lamp| lamp.is_on)?.level?;
                Self::Level { level: moved_level(base, i64::from(delta)) }
            }
            Self::CctRelative { delta_k } => Self::Cct { kelvin: moved_kelvin(lamp?.cct_kelvin?, delta_k) },
            stated => stated,
        })
    }
}

pub(crate) fn moved_level(base: u8, delta: i64) -> u8 {
    clamp_level(i64::from(base) + delta)
}

pub(crate) fn moved_kelvin(base: u16, delta_k: i32) -> u16 {
    clamp_kelvin(i64::from(base) + i64::from(delta_k))
}

pub(crate) fn clamp_level(value: i64) -> u8 {
    value.clamp(0, i64::from(MAX_LEVEL)) as u8
}

pub(crate) fn clamp_kelvin(value: i64) -> u16 {
    value.clamp(0, i64::from(u16::MAX)) as u16
}
