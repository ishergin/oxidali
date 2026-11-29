use serde_json::json;

use super::{FaceDevice, FaceInputAddress, FaceTopics};
use crate::ha::discovery::{input_component, input_instance_discovery_payload, HaDevice};
use crate::ha::topics::HaTopics;
use crate::http::cluster_inputs_state::ClusterInputOwnerDto;

const AVAILABILITY_MODE_ALL: &str = "all";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceInputConfig {
    pub discovery_topic: String,
    pub payload: String,
}

#[derive(Clone, Copy, Debug)]
pub struct FaceInput<'a> {
    pub address: FaceInputAddress,
    pub name: Option<&'a str>,
    pub instance_type: u8,
}

fn owner_topics(owner: &ClusterInputOwnerDto) -> HaTopics {
    HaTopics::new(&owner.discovery_prefix, "", &owner.controller_id)
}

#[must_use]
pub fn face_input_discovery_topic(owner: &ClusterInputOwnerDto, instance_type: u8, address: FaceInputAddress) -> Option<String> {
    let component = input_component(instance_type)?;
    let object_id = HaTopics::input_object_id(address.adapter, address.short_address, address.instance);
    Some(owner_topics(owner).discovery_topic(component, &object_id))
}

#[must_use]
pub fn face_input_discovery(topics: &FaceTopics, device: &FaceDevice<'_>, owner: &ClusterInputOwnerDto, input: FaceInput<'_>) -> Option<FaceInputConfig> {
    let FaceInput { address, name, instance_type } = input;
    let shape_device = HaDevice { controller_id: "", version: "" };
    let own = owner_topics(owner);
    let mut payload = input_instance_discovery_payload(&own, &shape_device, address.adapter, name, address.short_address, address.instance, instance_type)?;
    let m = payload.as_object_mut()?;
    m.remove("availability_topic");
    m.insert("state_topic".into(), json!(topics.input_topic(address, "state")));
    let availability = [topics.availability_topic(), topics.inputs_availability_topic(address.node)];
    m.insert("availability".into(), json!(availability.map(|topic| json!({ "topic": topic }))));
    m.insert("availability_mode".into(), json!(AVAILABILITY_MODE_ALL));
    m.insert("device".into(), device.to_json());
    let discovery_topic = face_input_discovery_topic(owner, instance_type, address)?;
    Some(FaceInputConfig { discovery_topic, payload: payload.to_string() })
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::dali::dev103::event::instance_type::{GENERAL_PURPOSE_SENSOR, OCCUPANCY, PUSH_BUTTON};
    use serde_json::Value;

    use super::*;
    use crate::ha::HaDevice;

    const ADDRESS: FaceInputAddress = FaceInputAddress { node: 2, adapter: 0, short_address: 3, instance: 1 };

    fn owner() -> ClusterInputOwnerDto {
        ClusterInputOwnerDto { controller_id: "barn".to_owned(), discovery_prefix: "homeassistant".to_owned() }
    }

    fn face(instance_type: u8) -> Option<(FaceInputConfig, Value)> {
        let topics = FaceTopics::new("homeassistant", "dali", 0x00c0_ffee);
        let device = FaceDevice { cluster_id: &topics.cluster_id, name: "home" };
        let config = face_input_discovery(&topics, &device, &owner(), FaceInput { address: ADDRESS, name: Some("Hall"), instance_type })?;
        let json = serde_json::from_str(&config.payload).ok()?;
        Some((config, json))
    }

    fn local(instance_type: u8) -> Value {
        let topics = HaTopics::new("homeassistant", "dali", "barn");
        let device = HaDevice { controller_id: "barn", version: "1" };
        input_instance_discovery_payload(&topics, &device, ADDRESS.adapter, Some("Hall"), ADDRESS.short_address, ADDRESS.instance, instance_type).unwrap()
    }

    #[test]
    fn an_instance_keeps_its_own_node_s_identity_and_every_field_but_the_face_s_topics_and_device() {
        let (config, mut face) = face(OCCUPANCY).unwrap();
        assert_eq!(config.discovery_topic, "homeassistant/binary_sensor/barn/a0_in3_1/config");
        assert_eq!(face["state_topic"], "dali/dali-cluster-00c0ffee/n2/a0/in/3/1/state");
        assert_eq!(face["availability_mode"], "all");
        let topics: Vec<&str> = face["availability"].as_array().unwrap().iter().filter_map(|entry| entry["topic"].as_str()).collect();
        assert_eq!(topics, ["dali/dali-cluster-00c0ffee/availability", "dali/dali-cluster-00c0ffee/n2/in/availability"]);
        assert_eq!(face["device"]["identifiers"][0], "dali-cluster-00c0ffee");
        let mut local = local(OCCUPANCY);
        for key in ["state_topic", "availability", "availability_mode", "device", "availability_topic"] {
            face.as_object_mut().unwrap().remove(key);
            local.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(face, local, "unique_id, object_id, name and the component's fields are the node's own");
        assert_eq!(face["unique_id"], "barn_a0_in3_1");
    }

    #[test]
    fn the_discovery_topic_is_the_one_the_node_itself_publishes() {
        let object_id = HaTopics::input_object_id(ADDRESS.adapter, ADDRESS.short_address, ADDRESS.instance);
        let own = HaTopics::new("homeassistant", "dali", "barn").discovery_topic("event", &object_id);
        assert_eq!(face(PUSH_BUTTON).unwrap().0.discovery_topic, own);
    }

    #[test]
    fn an_instance_type_home_assistant_has_no_entity_for_publishes_nothing() {
        assert!(face(GENERAL_PURPOSE_SENSOR).is_none());
        assert!(face_input_discovery_topic(&owner(), GENERAL_PURPOSE_SENSOR, ADDRESS).is_none());
    }
}
