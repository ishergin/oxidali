use dali2rust_contracts::msg::{ClusterLightVerb, ClusterRecallScope, PowerState};
use dali2rust_domain::registry::{PhysicalDeviceStateView, VirtualLampView};

use super::*;
use crate::ha::lamp_discovery_payload;
use crate::http::cluster_lamps_state::ha_identity_dto;
use crate::http::cluster_records_state::ClusterBirthMarkDto;
use crate::http::virtual_lamp_state::virtual_lamp_view_to_dto;

const TAG: u32 = 0x00c0_ffee;
const NODE: u8 = 3;
const LAMP: u8 = 12;

fn topics() -> FaceTopics {
    FaceTopics::new("homeassistant", "dali", TAG)
}

fn device(topics: &FaceTopics) -> FaceDevice<'_> {
    FaceDevice { cluster_id: &topics.cluster_id, name: "home" }
}

fn view(power: PowerState) -> VirtualLampView {
    VirtualLampView {
        adapter_id: 0,
        virtual_lamp_id: LAMP,
        name: "Kitchen 1".to_owned(),
        ha_entity_enabled: true,
        state: PhysicalDeviceStateView { power: power.rest_name().to_owned(), level: Some(180), color_mode: "cct".to_owned(), color_temperature_kelvin: Some(3000), ..PhysicalDeviceStateView::default() },
        capabilities: CapabilityFlagsView { brightness: true, cct: true, ..CapabilityFlagsView::default() },
        color_temperature_range: Some(ColorTemperatureRangeView { min_kelvin: 2700, max_kelvin: 6500 }),
        ..VirtualLampView::default()
    }
}

fn lamp(source: ClusterInfoSource, power: PowerState) -> ClusterLampDto {
    ClusterLampDto {
        cluster_address: ClusterLampAddressDto { node: NODE, adapter: 0, lamp: LAMP },
        source,
        lamp: virtual_lamp_view_to_dto(view(power)),
        bound: true,
        observation_age_ms: None,
        home_assistant: Some(ha_identity_dto("dali-b1", "homeassistant", 0, LAMP)),
        channels: Vec::new(),
    }
}

fn record(number: u8, name: &str) -> ClusterRecordDto {
    ClusterRecordDto {
        number,
        home_node: 0,
        birth_mark: ClusterBirthMarkDto { generation: 4, nonce: 0xdead_beef },
        name: name.to_owned(),
        revision: 1,
        source: ClusterInfoSource::Own,
    }
}

#[test]
fn a_lamp_keeps_its_own_node_s_identity_and_takes_the_face_s_topics() {
    let topics = topics();
    let dto = lamp(ClusterInfoSource::Cached, PowerState::On);
    let ha = dto.home_assistant.clone().unwrap();
    let v: Value = serde_json::from_str(&face_lamp_discovery_json(&topics, &device(&topics), &dto, &ha)).unwrap();
    assert_eq!(v["unique_id"], "dali-b1_a0_vl_12");
    assert_eq!(ha.discovery_topic, "homeassistant/light/dali-b1/a0_vl_12/config");
    assert_eq!(v["state_topic"], "dali/dali-cluster-00c0ffee/n3/a0/vl/12/state");
    assert_eq!(v["command_topic"], "dali/dali-cluster-00c0ffee/n3/a0/vl/12/set");
    let availability = json!([
        { "topic": "dali/dali-cluster-00c0ffee/availability" },
        { "topic": "dali/dali-cluster-00c0ffee/n3/availability" },
        { "topic": "dali/dali-cluster-00c0ffee/n3/vl/12/availability" }
    ]);
    assert_eq!(v["availability"], availability);
    assert_eq!(v["device"], json!({ "identifiers": ["dali-cluster-00c0ffee"], "name": "DALI cluster home", "manufacturer": "dali2rust", "model": "DALI-2 cluster" }));
}

#[test]
fn every_other_field_of_a_lamp_is_the_field_its_own_node_publishes() {
    let topics = topics();
    let dto = lamp(ClusterInfoSource::Cached, PowerState::On);
    let ha = dto.home_assistant.clone().unwrap();
    let mut face: Value = serde_json::from_str(&face_lamp_discovery_json(&topics, &device(&topics), &dto, &ha)).unwrap();
    let own_topics = HaTopics::new("homeassistant", "dali", "dali-b1");
    let own_device = HaDevice { controller_id: "dali-b1", version: "0.1.0" };
    let mut own = lamp_discovery_payload(&own_topics, &own_device, 0, &face_lamp_view(&dto));
    for key in ["state_topic", "command_topic", "availability", "device"] {
        face.as_object_mut().unwrap().remove(key);
        own.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(face, own);
}

#[test]
fn an_unknown_stale_or_absent_lamp_is_unavailable_and_never_off() {
    let unknown = lamp(ClusterInfoSource::Cached, PowerState::Unknown);
    assert!(!face_lamp_available(&unknown));
    assert_eq!(face_lamp_state_json(&unknown), None);
    let stale = lamp(ClusterInfoSource::Stale, PowerState::Off);
    assert!(!face_lamp_available(&stale));
    assert_eq!(face_lamp_state_json(&stale), None, "a stale off is not an off");
    let off = lamp(ClusterInfoSource::Cached, PowerState::Off);
    assert!(face_lamp_available(&off));
    let state: Value = serde_json::from_str(&face_lamp_state_json(&off).unwrap()).unwrap();
    assert_eq!(state["state"], "OFF");
    assert!(state.get("brightness").is_none());
}

#[test]
fn a_lit_lamp_reports_its_level_and_colour() {
    let state: Value = serde_json::from_str(&face_lamp_state_json(&lamp(ClusterInfoSource::Own, PowerState::On)).unwrap()).unwrap();
    assert_eq!(state, json!({ "state": "ON", "brightness": 180, "color_mode": "color_temp", "color_temp": 3000 }));
}

#[test]
fn a_channel_is_named_by_its_number_and_birth_mark_and_is_unknown_rather_than_off() {
    let topics = topics();
    let v: Value = serde_json::from_str(&face_channel_discovery_json(&topics, &device(&topics), &record(5, "Hall"))).unwrap();
    assert_eq!(v["unique_id"], "dali-cluster-00c0ffee_ch5_4_deadbeef");
    assert_eq!(v["supported_color_modes"], json!(["color_temp", "rgb"]));
    assert_eq!(v["command_topic"], "dali/dali-cluster-00c0ffee/ch/5/set");
    assert_eq!(topics.channel_discovery_topic(&record(5, "Hall")), "homeassistant/light/dali-cluster-00c0ffee/ch5_4_deadbeef/config");
    assert_eq!(face_channel_state_json(None), r#"{"state":null}"#);
    assert_eq!(face_channel_state_json(Some(false)), r#"{"state":"OFF"}"#);
}

#[test]
fn two_scenes_of_one_name_are_told_apart_by_their_number() {
    let labels = face_scene_labels(&[record(1, "Evening"), record(40, "Evening"), record(41, ""), record(42, "Night")]);
    assert_eq!(labels, ["Evening (1)", "Evening (40)", "Scene 41", "Night"]);
}

#[test]
fn every_command_topic_round_trips_and_a_foreign_one_is_refused() {
    let t = topics();
    let address = ClusterLampAddressDto { node: NODE, adapter: 0, lamp: LAMP };
    assert_eq!(t.parse_command_topic(&t.lamp_topic(address, "set")), Some(FaceCommandTarget::Lamp(address)));
    assert_eq!(t.parse_command_topic(&t.channel_topic(9, "set")), Some(FaceCommandTarget::Channel(9)));
    assert_eq!(t.parse_command_topic(&t.scene_select_topic("set")), Some(FaceCommandTarget::SceneSelect));
    assert_eq!(t.parse_command_topic(&t.availability_topic()), Some(FaceCommandTarget::Availability));
    for topic in [t.lamp_topic(address, "state"), "dali/dali-cluster-00c0ffee0/ch/1/set".to_owned(), "dali/other/ch/1/set".to_owned()] {
        assert_eq!(t.parse_command_topic(&topic), None, "accepted {topic}");
    }
}

#[test]
fn a_lamp_command_is_refused_as_the_rest_route_refuses_it() {
    let on = br#"{"state":"ON"}"#;
    let cached = lamp(ClusterInfoSource::Cached, PowerState::Off);
    assert_eq!(face_lamp_action(&cached, (Some("cluster_not_running"), Some(false)), on), Err("cluster_not_running"));
    assert_eq!(face_lamp_action(&lamp(ClusterInfoSource::Stale, PowerState::Off), (None, Some(false)), on), Err("cluster_lamp_stale"));
    assert_eq!(face_lamp_action(&cached, (None, Some(false)), b"{"), Err(FACE_COMMAND_UNPARSED));
    let unbound = ClusterLampDto { bound: false, ..cached.clone() };
    assert_eq!(face_lamp_action(&unbound, (None, Some(false)), on), Err("cluster_lamp_unbound"));
    assert_eq!(face_lamp_action(&cached, (None, Some(false)), on), Err("cluster_lamp_not_accepted"));
    assert!(matches!(face_lamp_action(&cached, (None, None), on), Ok(ClusterAction::Light { target: ClusterTarget::Lamp(_), .. })));
    assert!(matches!(face_lamp_action(&cached, (None, Some(true)), on), Ok(ClusterAction::Light { target: ClusterTarget::Lamp(_), .. })));
}

#[test]
fn a_channel_takes_brightness_and_colour_and_a_scene_recalls_on_every_node() {
    let payload = br#"{"state":"ON","brightness":128,"color":{"r":255,"g":0,"b":0}}"#;
    let action = face_channel_action(&record(5, "Hall"), payload).unwrap();
    assert!(matches!(action, ClusterAction::Light { target: ClusterTarget::Channel(channel), verb: ClusterLightVerb::Setpoint(_) } if channel.number == 5));
    let ClusterAction::RecallScene { scene, scope } = face_scene_action(&record(40, "Evening")) else { panic!("a recall") };
    assert_eq!((scene.number, scene.mark.nonce, scope), (40, 0xdead_beef, ClusterRecallScope::Node));
}
