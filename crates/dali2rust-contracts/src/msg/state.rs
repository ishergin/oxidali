use serde::{Deserialize, Serialize};

use super::errors::ErrorCode;
use super::kinds::{ButtonLink, ButtonPause, ButtonPortMode, ColorMode, LastDapcSource, PowerState, RuntimeSource};

pub const MAX_EXTENDED_VERSIONS: usize = 8;
// IEC 62386-102 §9.3
pub const ARC_POWER_OFF: u8 = 0;

// IEC 62386-102 §11.6.2
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtendedVersionEntry {
    pub device_type: u8,
    pub version_number: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusFlags {
    pub raw: u8,
    pub lamp_failure: bool,
    pub gear_failure: bool,
    pub lamp_on: bool,
    pub limit_error: bool,
    pub fade_running: bool,
    pub reset_state: bool,
    pub missing_short_address: bool,
    pub power_cycle_seen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailureStatus {
    pub raw: u8,
    pub lamp_failure: bool,
    pub gear_failure: bool,
    pub communication_failure: bool,
    pub source: RuntimeSource,
}

impl Default for FailureStatus {
    fn default() -> Self {
        Self {
            raw: 0,
            lamp_failure: false,
            gear_failure: false,
            communication_failure: false,
            source: RuntimeSource::Poller,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ColorValue {
    pub mode: ColorMode,
    pub color_temperature_kelvin: u16,
    pub x: u16,
    pub y: u16,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub w: u8,
    pub a: u8,
    pub f: u8,
}

impl ColorValue {
    pub fn cct(&self) -> Option<u16> {
        (self.mode == ColorMode::Cct && self.color_temperature_kelvin > 0)
            .then_some(self.color_temperature_kelvin)
    }

    pub fn xy_wire(&self) -> Option<(u16, u16)> {
        (self.mode == ColorMode::Xy && (self.x > 0 || self.y > 0)).then_some((self.x, self.y))
    }

    pub fn rgb_channels(&self) -> Option<(u8, u8, u8)> {
        matches!(self.mode, ColorMode::Rgb | ColorMode::Rgbwaf).then_some((self.r, self.g, self.b))
    }

    pub fn waf_channels(&self) -> Option<(u8, u8, u8)> {
        (self.mode == ColorMode::Rgbwaf).then_some((self.w, self.a, self.f))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub raw_level: u8,
    pub source: RuntimeSource,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightSetpoint {
    pub power: PowerState,
    pub level: Option<u8>,
    pub color: Option<ColorValue>,
}

impl Default for LightSetpoint {
    fn default() -> Self {
        Self {
            power: PowerState::Unknown,
            level: None,
            color: None,
        }
    }
}

impl PowerState {
    pub const fn for_level(level: u8) -> Self {
        if level > 0 {
            Self::On
        } else {
            Self::Off
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetpointDimensions {
    pub level: bool,
    pub color: bool,
}

impl SetpointDimensions {
    pub const fn intersects(self, other: Self) -> bool {
        (self.level && other.level) || (self.color && other.color)
    }
}

impl LightSetpoint {
    pub fn states_a_value(&self) -> bool {
        self.power != PowerState::Unknown || self.level.is_some() || self.color.is_some()
    }

    pub fn merge_from(&mut self, next: &Self) {
        if next.power == PowerState::On && next.level.is_none() && self.states_a_lit_level() {
            self.power = PowerState::On;
        } else if next.power != PowerState::Unknown {
            self.power = next.power;
            self.level = next.level;
        } else if let Some(level) = next.level {
            self.power = if self.power == PowerState::Unknown { self.power } else { PowerState::for_level(level) };
            self.level = next.level;
        }
        if next.states_color() || (next.color.is_some() && !self.states_color()) {
            self.color = next.color;
        }
    }

    fn states_a_lit_level(&self) -> bool {
        self.dapc_level().is_some_and(|level| level != ARC_POWER_OFF)
    }

    pub const fn from_level(level: u8, color: Option<ColorValue>) -> Self {
        Self {
            power: PowerState::for_level(level),
            level: Some(level),
            color,
        }
    }

    pub const fn commanded_power(&self) -> Option<bool> {
        match (self.power, self.level) {
            (PowerState::Off, _) => Some(false),
            (PowerState::On, _) => Some(true),
            (_, Some(level)) => Some(level > 0),
            (_, None) => None,
        }
    }

    pub const fn dapc_level(&self) -> Option<u8> {
        match (self.power, self.level) {
            (PowerState::Off, _) => Some(ARC_POWER_OFF),
            (PowerState::On, Some(ARC_POWER_OFF)) | (_, None) => None,
            (_, Some(level)) => Some(level),
        }
    }

    pub const fn dimensions(&self) -> SetpointDimensions {
        SetpointDimensions {
            level: self.states_level(),
            color: match &self.color {
                Some(color) => color.mode.speaks_of_a_colour(),
                None => false,
            },
        }
    }

    pub const fn states_level(&self) -> bool {
        self.commanded_power().is_some()
    }

    pub const fn states_color(&self) -> bool {
        match &self.color {
            Some(color) => color.mode.states_a_colour(),
            None => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeObservation {
    pub status_flags: Option<StatusFlags>,
    pub failure_status: Option<FailureStatus>,
    pub value_source: Option<RuntimeSource>,
    pub last_seen_ms: Option<u64>,
    pub last_dapc_source: LastDapcSource,
    pub error: Option<ErrorCode>,
}

impl RuntimeObservation {
    pub fn timestamped(source: RuntimeSource, last_seen_ms: u64) -> Self {
        Self {
            status_flags: None,
            failure_status: None,
            value_source: Some(source),
            last_seen_ms: Some(last_seen_ms),
            last_dapc_source: LastDapcSource::default(),
            error: None,
        }
    }

    pub fn api_timestamped(last_seen_ms: u64) -> Self {
        Self::timestamped(RuntimeSource::Api, last_seen_ms)
    }

    pub fn sniffer_timestamped(last_seen_ms: u64) -> Self {
        Self::timestamped(RuntimeSource::Sniffer, last_seen_ms)
    }

    #[must_use]
    pub fn device_absent(source: RuntimeSource) -> Self {
        Self {
            status_flags: None,
            failure_status: None,
            value_source: Some(source),
            last_seen_ms: None,
            last_dapc_source: LastDapcSource::default(),
            error: Some(ErrorCode::DeviceAbsent),
        }
    }

    #[must_use]
    pub fn reports_absence(&self) -> bool {
        self.error == Some(ErrorCode::DeviceAbsent)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityFlags {
    pub brightness: bool,
    pub cct: bool,
    pub xy: bool,
    pub rgb: bool,
    pub rgbwaf: bool,
    pub scenes: bool,
    pub groups: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneRow {
    pub included: bool,
    pub setpoint: Option<LightSetpoint>,
    pub capabilities: CapabilityFlags,
    pub dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dt6ReadSnapshot {
    pub gear_type: Option<u8>,
    pub dimming_curve: Option<u8>,
    pub possible_operating_mode: Option<u8>,
    pub features: Option<u8>,
    pub failure_status: Option<u8>,
    pub short_circuit: Option<u8>,
    pub open_circuit: Option<u8>,
    pub load_decrease: Option<u8>,
    pub load_increase: Option<u8>,
    pub current_protector_active: Option<u8>,
    pub thermal_shutdown: Option<u8>,
    pub thermal_overload: Option<u8>,
    pub reference_running: Option<u8>,
    pub reference_measurement_failed: Option<u8>,
    pub current_protector_enabled: Option<u8>,
    pub operating_mode: Option<u8>,
    pub fast_fade_time: Option<u8>,
    pub min_fast_fade_time: Option<u8>,
    pub extended_version_number: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dt7ReadSnapshot {
    pub features: Option<u8>,
    pub switch_status: Option<u8>,
    pub up_switch_on_threshold: Option<u8>,
    pub up_switch_off_threshold: Option<u8>,
    pub down_switch_on_threshold: Option<u8>,
    pub down_switch_off_threshold: Option<u8>,
    pub error_hold_off: Option<u8>,
    pub gear_type: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dt7SwitchingWrite {
    pub up_switch_on_threshold: Option<u8>,
    pub up_switch_off_threshold: Option<u8>,
    pub down_switch_on_threshold: Option<u8>,
    pub down_switch_off_threshold: Option<u8>,
    pub error_hold_off: Option<u8>,
}

impl Dt7SwitchingWrite {
    pub const WORST: Self = Self {
        up_switch_on_threshold: Some(u8::MAX),
        up_switch_off_threshold: Some(u8::MAX),
        down_switch_on_threshold: Some(u8::MAX),
        down_switch_off_threshold: Some(u8::MAX),
        error_hold_off: Some(u8::MAX),
    };

    pub const fn is_empty(&self) -> bool {
        self.up_switch_on_threshold.is_none()
            && self.up_switch_off_threshold.is_none()
            && self.down_switch_on_threshold.is_none()
            && self.down_switch_off_threshold.is_none()
            && self.error_hold_off.is_none()
    }
}

#[cfg(test)]
mod setpoint_wire_tests {
    use super::{ColorMode, ColorValue, LightSetpoint, PowerState};

    #[test]
    fn a_colour_made_unknown_moves_the_colour_and_a_modeless_one_does_not() {
        let with = |mode| LightSetpoint {
            color: Some(ColorValue { mode, color_temperature_kelvin: 4000, ..ColorValue::default() }),
            ..LightSetpoint::default()
        };
        assert!(with(ColorMode::Unknown).dimensions().color);
        assert!(!with(ColorMode::Unknown).states_color());
        assert!(with(ColorMode::Cct).dimensions().color);
        assert!(!with(ColorMode::None).dimensions().color);
        assert!(!LightSetpoint::default().dimensions().color);
    }

    const LEVEL: u8 = 120;

    fn setpoint(power: PowerState, level: Option<u8>) -> LightSetpoint {
        LightSetpoint {
            power,
            level,
            color: None,
        }
    }

    #[test]
    fn switching_on_after_a_stated_level_keeps_that_level() {
        let on = setpoint(PowerState::On, None);
        for (earlier, level) in [
            (setpoint(PowerState::On, Some(LEVEL)), Some(LEVEL)),
            (setpoint(PowerState::Unknown, Some(LEVEL)), Some(LEVEL)),
            (setpoint(PowerState::Unknown, Some(0)), None),
            (setpoint(PowerState::Off, Some(0)), None),
            (setpoint(PowerState::Off, Some(LEVEL)), None),
        ] {
            let mut merged = earlier.clone();
            merged.merge_from(&on);
            assert_eq!(merged, setpoint(PowerState::On, level), "{earlier:?} then ON");
        }
    }

    #[test]
    fn a_later_level_without_a_power_is_the_light_the_lamp_ends_at() {
        for earlier in [
            setpoint(PowerState::Off, None),
            setpoint(PowerState::Off, Some(0)),
            setpoint(PowerState::On, None),
            setpoint(PowerState::On, Some(LEVEL)),
            setpoint(PowerState::Unknown, Some(LEVEL)),
            setpoint(PowerState::Unknown, None),
        ] {
            for level in [0, 1, LEVEL] {
                let later = setpoint(PowerState::Unknown, Some(level));
                let mut merged = earlier.clone();
                merged.merge_from(&later);
                assert_eq!(merged.dapc_level(), Some(level), "{earlier:?} then level {level}");
                assert_eq!(merged.commanded_power(), later.commanded_power(), "{earlier:?} then level {level}");
            }
        }
    }

    #[test]
    fn a_bare_level_over_a_bare_one_leaves_nothing_of_the_earlier() {
        let later = setpoint(PowerState::Unknown, Some(1));
        let mut merged = setpoint(PowerState::Unknown, Some(LEVEL));
        merged.merge_from(&later);
        assert_eq!(merged, later, "the earlier one is superseded, so the fold must be the later one and no more");
    }

    #[test]
    fn a_level_of_zero_is_a_level_and_an_unknown_one_says_nothing() {
        let cases = [
            (PowerState::Unknown, None, None, None),
            (PowerState::Unknown, Some(0), Some(0), Some(false)),
            (PowerState::Unknown, Some(LEVEL), Some(LEVEL), Some(true)),
            (PowerState::Off, None, Some(0), Some(false)),
            (PowerState::Off, Some(LEVEL), Some(0), Some(false)),
            (PowerState::On, None, None, Some(true)),
            (PowerState::On, Some(0), None, Some(true)),
            (PowerState::On, Some(LEVEL), Some(LEVEL), Some(true)),
        ];
        for (power, level, dapc, commanded) in cases {
            let sp = setpoint(power, level);
            assert_eq!(sp.dapc_level(), dapc, "{power:?} {level:?} on the wire");
            assert_eq!(sp.commanded_power(), commanded, "{power:?} {level:?} power");
        }
    }

    #[test]
    fn from_level_puts_a_zero_on_the_wire_as_off() {
        assert_eq!(LightSetpoint::from_level(0, None).dapc_level(), Some(0));
        assert_eq!(LightSetpoint::from_level(0, None).power, PowerState::Off);
        assert_eq!(LightSetpoint::from_level(LEVEL, None).dapc_level(), Some(LEVEL));
    }
}

// IEC 62386-103 §9.10.6
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonIdentity {
    pub gtin: Option<[u8; 6]>,
    pub firmware: Option<[u8; 2]>,
    pub serial: [u8; 8],
    pub hardware: Option<[u8; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonReadout {
    pub identity: ButtonIdentity,
    pub port_mode: Option<ButtonPortMode>,
    pub generation: u16,
}

impl ButtonReadout {
    pub const WORST: Self = Self {
        identity: ButtonIdentity {
            gtin: Some([u8::MAX; 6]),
            firmware: Some([u8::MAX; 2]),
            serial: [u8::MAX; 8],
            hardware: Some([u8::MAX; 2]),
        },
        port_mode: Some(ButtonPortMode::EncoderWithPushAndKey),
        generation: u16::MAX,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonPresence {
    pub link: Option<ButtonLink>,
    pub paused_by: Option<ButtonPause>,
    pub fallback_armed: Option<bool>,
    pub controllers_group: Option<u8>,
}

impl ButtonPresence {
    pub const WORST: Self = Self {
        link: Some(ButtonLink::Unknown),
        paused_by: Some(ButtonPause::BusJob),
        fallback_armed: Some(true),
        controllers_group: Some(31),
    };
}
