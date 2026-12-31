use std::hash::{DefaultHasher, Hash, Hasher};

use serde::{Deserialize, Serialize};

use super::night::NightBegins;
use super::{Column, Room};
use crate::dali::dev103::MAX_INSTANCE_INDEX;
use crate::key_actions::named;
use crate::mqtt_topic::mqtt_topic_is_exact;
use crate::registry::{MAX_ADAPTERS, MAX_SHORT_ADDRESSES};

pub const MAX_ROOM_SENSORS: usize = 4;
pub const MAX_MQTT_SENSORS: usize = 16;
pub const MAX_SENSOR_TOPIC_BYTES: usize = 96;
pub const MAX_SENSOR_KEY_BYTES: usize = 32;
pub const MAX_SENSOR_WORD_BYTES: usize = 16;
pub const SENSOR_HOLD_S: core::ops::RangeInclusive<u16> = 10..=14_400;
pub const MAX_HALF_LIGHT_S: u8 = 60;

const USUAL_HOLD_S: u16 = 30 * 60;
const NIGHT_HOLD_S: u16 = 2 * 60;
const HALF_LIGHT_S: u8 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomSensor {
    Mqtt(MqttSensor),
    Dali(DaliSensor),
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct MqttSensor {
    pub topic: String,
    pub key: Option<String>,
    pub somebody: String,
    pub nobody: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaliSensor {
    pub adapter_id: u8,
    pub short_address: u8,
    pub instance: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UsualBySensor {
    AfterSunset,
    Always,
    LeaveToKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NightBySensor {
    Always,
    LeaveToKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BySensor {
    pub usual: UsualBySensor,
    pub night: NightBySensor,
    pub usual_hold_s: u16,
    pub night_hold_s: u16,
    pub half_light_s: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSensors {
    pub sensors: Vec<RoomSensor>,
    pub does: BySensor,
}

pub trait SunReadPort: Send + Sync {
    fn is_down(&self) -> Option<bool>;
}

impl RoomSensor {
    #[must_use]
    pub const fn mqtt(&self) -> Option<&MqttSensor> {
        match self {
            Self::Mqtt(sensor) => Some(sensor),
            Self::Dali(_) => None,
        }
    }

    #[must_use]
    pub const fn dali(&self) -> Option<&DaliSensor> {
        match self {
            Self::Mqtt(_) => None,
            Self::Dali(sensor) => Some(sensor),
        }
    }

    #[must_use]
    pub fn tells_nobody(&self) -> bool {
        self.mqtt().is_none_or(|sensor| sensor.nobody.is_some())
    }

    fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::Mqtt(sensor) => sensor.check(),
            Self::Dali(sensor) => sensor.check(),
        }
    }
}

impl MqttSensor {
    #[must_use]
    pub fn tag(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    fn check(&self) -> Result<(), &'static str> {
        if !mqtt_topic_is_exact(&self.topic) || self.topic.len() > MAX_SENSOR_TOPIC_BYTES {
            return Err("topic");
        }
        if self.key.as_ref().is_some_and(|key| !is_said_within(key, MAX_SENSOR_KEY_BYTES)) {
            return Err("key");
        }
        if !is_said_within(&self.somebody, MAX_SENSOR_WORD_BYTES) {
            return Err("somebody");
        }
        let tells_apart = |nobody: &String| is_said_within(nobody, MAX_SENSOR_WORD_BYTES) && *nobody != self.somebody;
        self.nobody.as_ref().is_none_or(tells_apart).then_some(()).ok_or("nobody")
    }
}

impl DaliSensor {
    fn check(self) -> Result<(), &'static str> {
        if self.adapter_id >= MAX_ADAPTERS {
            return Err("adapter_id");
        }
        if usize::from(self.short_address) >= MAX_SHORT_ADDRESSES {
            return Err("short_address");
        }
        (self.instance <= MAX_INSTANCE_INDEX).then_some(()).ok_or("instance")
    }
}

impl Default for BySensor {
    fn default() -> Self {
        Self::at_first(&NightBegins::default())
    }
}

impl BySensor {
    #[must_use]
    pub const fn at_first(night: &NightBegins) -> Self {
        let (usual, night) = match night {
            NightBegins::WithTheHouse => (UsualBySensor::AfterSunset, NightBySensor::Always),
            NightBegins::ByItself(_) => (UsualBySensor::LeaveToKey, NightBySensor::LeaveToKey),
        };
        Self { usual, night, usual_hold_s: USUAL_HOLD_S, night_hold_s: NIGHT_HOLD_S, half_light_s: HALF_LIGHT_S }
    }

    #[must_use]
    pub fn lights_in(&self, column: Column, is_the_sun_down: impl FnOnce() -> bool) -> bool {
        match column {
            Column::Usual => self.usual == UsualBySensor::Always || self.usual == UsualBySensor::AfterSunset && is_the_sun_down(),
            Column::Night => self.night == NightBySensor::Always,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let at = |field: &str| format!("by_sensor.{field}");
        named(SENSOR_HOLD_S.contains(&self.usual_hold_s), &at("usual_hold_s"))?;
        named(SENSOR_HOLD_S.contains(&self.night_hold_s), &at("night_hold_s"))?;
        named(self.half_light_s <= MAX_HALF_LIGHT_S, &at("half_light_s"))
    }
}

pub fn check_sensors(sensors: &[RoomSensor]) -> Result<(), String> {
    named(sensors.len() <= MAX_ROOM_SENSORS, "sensors")?;
    for (index, sensor) in sensors.iter().enumerate() {
        named(!sensors[..index].contains(sensor), &format!("sensors[{index}]"))?;
        sensor.check().map_err(|field| format!("sensors[{index}].{field}"))?;
    }
    Ok(())
}

impl RoomSensors {
    fn check(&self) -> Result<(), String> {
        named(!self.sensors.is_empty(), "sensors")?;
        check_sensors(&self.sensors)?;
        self.does.check()
    }
}

impl Room {
    #[must_use]
    pub fn sensors(&self) -> &[RoomSensor] {
        self.sensing.as_ref().map_or(&[], |sensing| &sensing.sensors)
    }

    #[must_use]
    pub fn by_sensor(&self) -> BySensor {
        self.sensing.as_ref().map_or_else(|| BySensor::at_first(&self.night), |sensing| sensing.does)
    }

    #[must_use]
    pub fn sensed_by(mut self, sensors: Vec<RoomSensor>, does: Option<BySensor>) -> Self {
        let does = does.unwrap_or_else(|| BySensor::at_first(&self.night));
        self.sensing = (!sensors.is_empty()).then_some(RoomSensors { sensors, does });
        self
    }

    #[must_use]
    pub fn waits_for_the_sunset(&self) -> bool {
        self.sensing.as_ref().is_some_and(|sensing| sensing.does.usual == UsualBySensor::AfterSunset)
    }

    pub(super) fn check_sensing(&self) -> Result<(), String> {
        self.sensing.as_ref().map_or(Ok(()), RoomSensors::check)
    }

    pub(super) fn mqtt_sensors(&self) -> usize {
        self.sensors().iter().filter_map(RoomSensor::mqtt).count()
    }
}

fn is_said_within(word: &str, limit: usize) -> bool {
    !word.is_empty() && word.len() <= limit && !word.chars().any(char::is_control)
}

#[cfg(test)]
mod tests;
