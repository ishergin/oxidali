use serde_json::{json, Value};

use super::discovery::{entity_payload, input_label, EntityBase, EntityTopics};
use super::topics::NIGHT_OBJECT_ID;
use super::{HaDevice, HaTopics};

pub const SWITCH: &str = "switch";
pub const SWITCH_ON: &str = "ON";
pub const SWITCH_OFF: &str = "OFF";
pub const SWITCH_UNKNOWN: &str = "None";

const NIGHT_NAME: &str = "Night";

#[must_use]
pub const fn switch_state(on: Option<bool>) -> &'static str {
    match on {
        Some(true) => SWITCH_ON,
        Some(false) => SWITCH_OFF,
        None => SWITCH_UNKNOWN,
    }
}

#[must_use]
pub fn switch_command(payload: &[u8]) -> Option<bool> {
    match payload.trim_ascii() {
        asked if asked == SWITCH_ON.as_bytes() => Some(true),
        asked if asked == SWITCH_OFF.as_bytes() => Some(false),
        _ => None,
    }
}

pub(crate) fn switch_entity_json(base: EntityBase<'_>, topics: EntityTopics) -> String {
    let mut m = entity_payload(base);
    m.insert("state_topic".into(), json!(topics.state));
    m.insert("command_topic".into(), json!(topics.command));
    m.insert("payload_on".into(), json!(SWITCH_ON));
    m.insert("payload_off".into(), json!(SWITCH_OFF));
    Value::Object(m).to_string()
}

#[must_use]
pub fn key_switch_discovery_json(
    topics: &HaTopics,
    device: &HaDevice<'_>,
    device_name: Option<&str>,
    (adapter_id, short_address, instance_number): (u8, u8, u8),
) -> String {
    let object_id = HaTopics::key_switch_object_id(adapter_id, short_address, instance_number);
    let name = format!("{} on/off", input_label(device_name, short_address, instance_number));
    let paired = EntityTopics {
        state: topics.key_switch_state_topic(adapter_id, short_address, instance_number),
        command: topics.key_switch_command_topic(adapter_id, short_address, instance_number),
    };
    switch_entity_json(EntityBase::of(topics, device, &object_id, &name), paired)
}

#[must_use]
pub fn night_switch_discovery_json(topics: &HaTopics, device: &HaDevice<'_>) -> String {
    let paired = EntityTopics { state: topics.night_state_topic(), command: topics.night_command_topic() };
    switch_entity_json(EntityBase::of(topics, device, NIGHT_OBJECT_ID, NIGHT_NAME), paired)
}

#[must_use]
pub fn master_switch_discovery_json(topics: &HaTopics, device: &HaDevice<'_>, (number, name): (u8, &str)) -> String {
    let object_id = HaTopics::master_switch_object_id(number);
    let paired = EntityTopics { state: topics.master_switch_state_topic(number), command: topics.master_switch_command_topic(number) };
    switch_entity_json(EntityBase::of(topics, device, &object_id, name), paired)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_told_in_capitals_and_takes_nothing_else() {
        assert_eq!([Some(true), Some(false), None].map(switch_state), ["ON", "OFF", "None"]);
        assert_eq!(switch_command(b"ON"), Some(true));
        assert_eq!(switch_command(b" OFF\n"), Some(false));
        for payload in [b"on".as_slice(), b"", b"1", b"{\"state\":\"ON\"}"] {
            assert_eq!(switch_command(payload), None, "{payload:?}");
        }
    }

    #[test]
    fn the_switch_of_a_key_stands_on_the_controllers_device_beside_the_keys_event() {
        let topics = HaTopics::new("homeassistant", "dali", "ctl1");
        let device = HaDevice { controller_id: "ctl1", version: "0.1.0", cluster: None };
        let told = |name| {
            let text = key_switch_discovery_json(&topics, &device, name, (0, 5, 2));
            serde_json::from_str::<Value>(&text).expect("json")
        };
        let named = told(Some("Hall"));
        assert_eq!(named["name"], "Hall 2 on/off");
        assert_eq!(named["unique_id"], "ctl1_a0_in5_2_switch");
        assert_eq!(named["state_topic"], "dali/ctl1/a0/in/5/2/switch/state");
        assert_eq!(named["command_topic"], "dali/ctl1/a0/in/5/2/switch/set");
        assert_eq!([&named["payload_on"], &named["payload_off"]], ["ON", "OFF"]);
        assert_eq!(told(None)["name"], "Input 5/2 on/off");
    }

    #[test]
    fn the_night_is_one_switch_of_the_controllers_device() {
        let topics = HaTopics::new("homeassistant", "dali", "ctl1");
        let device = HaDevice { controller_id: "ctl1", version: "0.1.0", cluster: None };
        let told: Value = serde_json::from_str(&night_switch_discovery_json(&topics, &device)).expect("json");
        assert_eq!([&told["name"], &told["unique_id"]], ["Night", "ctl1_night"]);
        assert_eq!([&told["state_topic"], &told["command_topic"]], ["dali/ctl1/house/night/state", "dali/ctl1/house/night/set"]);
        assert_eq!([&told["payload_on"], &told["payload_off"]], ["ON", "OFF"]);
        assert_eq!(told["availability_topic"], "dali/ctl1/availability");
    }

    #[test]
    fn a_master_switch_is_a_switch_of_the_controllers_device_under_its_own_name() {
        let topics = HaTopics::new("homeassistant", "dali", "ctl1");
        let device = HaDevice { controller_id: "ctl1", version: "0.1.0", cluster: None };
        let told: Value = serde_json::from_str(&master_switch_discovery_json(&topics, &device, (2, "Whole \"house\""))).expect("json");
        assert_eq!([&told["name"], &told["unique_id"]], ["Whole \"house\"", "ctl1_master_2"]);
        assert_eq!([&told["state_topic"], &told["command_topic"]], ["dali/ctl1/house/master_2/state", "dali/ctl1/house/master_2/set"]);
        assert_eq!([&told["payload_on"], &told["payload_off"]], ["ON", "OFF"]);
        assert_eq!(told["device"]["identifiers"], json!(["ctl1"]));
    }
}
