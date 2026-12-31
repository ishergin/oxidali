use dali2rust_contracts::msg::SensorHeard;
use dali2rust_domain::rooms::presence::{Attendance, ToldLast};
use dali2rust_domain::rooms::sensors::{BySensor, DaliSensor, MqttSensor, NightBySensor, RoomSensor, UsualBySensor};
use serde::Serialize;
use serde_json::Value;

use super::json_node::Node;

const USUALLY: [(&str, UsualBySensor); 3] =
    [("after_sunset", UsualBySensor::AfterSunset), ("always", UsualBySensor::Always), ("leave_to_key", UsualBySensor::LeaveToKey)];
const AT_NIGHT: [(&str, NightBySensor); 2] = [("always", NightBySensor::Always), ("leave_to_key", NightBySensor::LeaveToKey)];
const STATES: [(&str, Attendance); 3] = [("unknown", Attendance::Unknown), ("somebody", Attendance::Somebody), ("nobody", Attendance::Nobody)];
const STATE: &str = "state";
const SAID: &str = "said";
const TROUBLE: &str = "trouble";
const MQTT: &str = "mqtt";
const DALI: &str = "dali";
const MQTT_FIELDS: &[&str] = &["source", "topic", "key", "somebody", "nobody", STATE, SAID, TROUBLE];
const DALI_FIELDS: &[&str] = &["source", "adapter_id", "short_address", "instance", STATE];
const BY_SENSOR_FIELDS: &[&str] = &["usual", "night", "usual_hold_s", "night_hold_s", "half_light_s"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum RoomSensorDto {
    Mqtt {
        topic: String,
        key: Option<String>,
        somebody: String,
        nobody: Option<String>,
        state: &'static str,
        said: Option<String>,
        trouble: Option<&'static str>,
    },
    Dali { adapter_id: u8, short_address: u8, instance: u8, state: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BySensorDto {
    pub usual: &'static str,
    pub night: &'static str,
    pub usual_hold_s: u16,
    pub night_hold_s: u16,
    pub half_light_s: u8,
}

impl RoomSensorDto {
    pub(super) fn of(sensor: &RoomSensor, ToldLast { attendance, said }: ToldLast) -> Self {
        let state = name_of(&STATES, attendance);
        match sensor.clone() {
            RoomSensor::Mqtt(MqttSensor { topic, key, somebody, nobody }) => {
                let (trouble, said) = said.map_or((None, None), |(heard, said)| (trouble(heard), Some(said)));
                Self::Mqtt { topic, key, somebody, nobody, state, said, trouble }
            }
            RoomSensor::Dali(DaliSensor { adapter_id, short_address, instance }) => Self::Dali { adapter_id, short_address, instance, state },
        }
    }
}

const fn trouble(heard: SensorHeard) -> Option<&'static str> {
    match heard {
        SensorHeard::Somebody | SensorHeard::Nobody => None,
        SensorHeard::NeitherWord => Some("neither_word"),
        SensorHeard::NoSuchKey => Some("no_such_key"),
        SensorHeard::TooLong => Some("too_long"),
    }
}

impl From<BySensor> for BySensorDto {
    fn from(BySensor { usual, night, usual_hold_s, night_hold_s, half_light_s }: BySensor) -> Self {
        Self { usual: name_of(&USUALLY, usual), night: name_of(&AT_NIGHT, night), usual_hold_s, night_hold_s, half_light_s }
    }
}

pub(super) fn sensor(node: &Node<'_>) -> Result<RoomSensor, String> {
    match node.read("source", Value::as_str)? {
        MQTT => mqtt_sensor(node).map(RoomSensor::Mqtt),
        DALI => dali_sensor(node).map(RoomSensor::Dali),
        _ => Err(node.at("source")),
    }
}

fn mqtt_sensor(node: &Node<'_>) -> Result<MqttSensor, String> {
    node.only(MQTT_FIELDS)?;
    Ok(MqttSensor {
        topic: node.read("topic", text)?,
        key: node.read("key", text_or_null)?,
        somebody: node.read("somebody", text)?,
        nobody: node.read("nobody", text_or_null)?,
    })
}

fn dali_sensor(node: &Node<'_>) -> Result<DaliSensor, String> {
    node.only(DALI_FIELDS)?;
    Ok(DaliSensor {
        adapter_id: node.number("adapter_id")?,
        short_address: node.number("short_address")?,
        instance: node.number("instance")?,
    })
}

pub(super) fn by_sensor(node: &Node<'_>) -> Result<BySensor, String> {
    node.only(BY_SENSOR_FIELDS)?;
    Ok(BySensor {
        usual: node.read("usual", |told| named(&USUALLY, told))?,
        night: node.read("night", |told| named(&AT_NIGHT, told))?,
        usual_hold_s: node.number("usual_hold_s")?,
        night_hold_s: node.number("night_hold_s")?,
        half_light_s: node.number("half_light_s")?,
    })
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn text_or_null(value: &Value) -> Option<Option<String>> {
    if value.is_null() { Some(None) } else { text(value).map(Some) }
}

fn name_of<T: PartialEq>(names: &[(&'static str, T)], one: T) -> &'static str {
    names.iter().find(|(_, named)| *named == one).map_or("", |(name, _)| name)
}

fn named<T: Copy>(names: &[(&str, T)], told: &Value) -> Option<T> {
    let told = told.as_str()?;
    names.iter().find(|(name, _)| *name == told).map(|(_, one)| *one)
}
