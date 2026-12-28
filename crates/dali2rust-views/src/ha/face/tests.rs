use dali2rust_contracts::msg::{ClusterChannelKind, ClusterLightVerb, ClusterRecallScope};

use super::*;
use crate::http::cluster_info_state::ClusterInfoSource;
use crate::http::cluster_records_state::ClusterBirthMarkDto;

const TAG: u32 = 0x00c0_ffee;

fn topics() -> FaceTopics {
    FaceTopics::new("homeassistant", "dali", TAG)
}

fn device(topics: &FaceTopics) -> FaceDevice<'_> {
    FaceDevice { cluster_id: &topics.cluster_id, name: "home" }
}

fn record(number: u8, name: &str) -> ClusterRecordDto {
    ClusterRecordDto {
        number,
        home_node: 0,
        birth_mark: ClusterBirthMarkDto { generation: 4, nonce: 0xdead_beef },
        name: name.to_owned(),
        revision: 1,
        source: ClusterInfoSource::Own,
        holds: Some(ClusterChannelKind::Lamps),
    }
}

#[test]
fn a_channel_is_named_by_its_number_and_birth_mark_and_is_unknown_rather_than_off() {
    let topics = topics();
    let v: Value = serde_json::from_str(&face_channel_discovery_json(&topics, &device(&topics), &record(5, "Hall"))).unwrap();
    assert_eq!(v["unique_id"], "dali-cluster-00c0ffee_ch5_4_deadbeef");
    assert_eq!(v["supported_color_modes"], json!(["color_temp", "rgb"]));
    assert_eq!(v["command_topic"], "dali/dali-cluster-00c0ffee/ch/5/set");
    assert_eq!(topics.channel_discovery_topic(&record(5, "Hall")), "homeassistant/light/dali-cluster-00c0ffee/ch5_4_deadbeef/config");
    let buried = ClusterBirthMark { generation: 4, nonce: 0xdead_beef };
    assert_eq!(topics.marked_channel_discovery_topics(5, buried)[0], topics.channel_discovery_topic(&record(5, "Hall")));
    assert_eq!(face_channel_state(&record(5, "Hall"), None), r#"{"state":null}"#);
    assert_eq!(face_channel_state(&record(5, "Hall"), Some(false)), r#"{"state":"OFF"}"#);
}

#[test]
fn a_switch_channel_is_a_switch_of_the_cluster_and_takes_on_and_off_alone() {
    let (topics, party) = (topics(), ClusterRecordDto { holds: Some(ClusterChannelKind::Switch), ..record(4, "Party") });
    let v: Value = serde_json::from_str(&face_channel_discovery_json(&topics, &device(&topics), &party)).unwrap();
    assert_eq!(v["unique_id"], "dali-cluster-00c0ffee_ch4_4_deadbeef");
    assert_eq!(v["state_topic"], "dali/dali-cluster-00c0ffee/ch/4/state");
    assert_eq!(v["command_topic"], "dali/dali-cluster-00c0ffee/ch/4/set");
    assert_eq!(v.get("supported_color_modes"), None);
    let config = topics.channel_discovery_topic(&party);
    assert_eq!(config, "homeassistant/switch/dali-cluster-00c0ffee/ch4_4_deadbeef/config");
    let buried = ClusterBirthMark { generation: 4, nonce: 0xdead_beef };
    assert_eq!(topics.marked_channel_discovery_topics(4, buried)[1], config, "a grave clears both kinds");
    assert_eq!([Some(true), Some(false), None].map(|on| face_channel_state(&party, on)), ["ON", "OFF", "None"]);
    let turned = |payload: &[u8]| match face_channel_action(&party, payload) {
        Ok(ClusterAction::Light { verb: ClusterLightVerb::Setpoint(asked), .. }) => Some((asked.power, asked.level)),
        _ => None,
    };
    assert_eq!(turned(b"ON"), Some((PowerState::On, None)));
    assert_eq!(turned(b"OFF"), Some((PowerState::Off, None)));
    assert_eq!(turned(br#"{"state":"ON"}"#), None, "a switch reads no light command");
}

#[test]
fn two_scenes_of_one_name_are_told_apart_by_their_number() {
    let labels = face_scene_labels(&[record(1, "Evening"), record(40, "Evening"), record(41, ""), record(42, "Night")]);
    assert_eq!(labels, ["Evening (1)", "Evening (40)", "Scene 41", "Night"]);
}

#[test]
fn every_command_topic_round_trips_and_a_foreign_one_is_refused() {
    let t = topics();
    assert_eq!(t.parse_command_topic(&t.channel_topic(9, "set")), Some(FaceCommandTarget::Channel(9)));
    assert_eq!(t.parse_command_topic(&t.scene_select_topic("set")), Some(FaceCommandTarget::SceneSelect));
    assert_eq!(t.parse_command_topic(&t.availability_topic()), Some(FaceCommandTarget::Availability));
    let neighbour_lamp = "dali/dali-cluster-00c0ffee/n3/a0/vl/12/set".to_owned();
    for topic in [t.channel_topic(9, "state"), neighbour_lamp, "dali/dali-cluster-00c0ffee0/ch/1/set".to_owned(), "dali/other/ch/1/set".to_owned()] {
        assert_eq!(t.parse_command_topic(&topic), None, "accepted {topic}");
    }
}

#[test]
fn a_channel_takes_brightness_and_colour_and_a_scene_recalls_on_every_node() {
    let payload = br#"{"state":"ON","brightness":128,"color":{"r":255,"g":0,"b":0}}"#;
    let action = face_channel_action(&record(5, "Hall"), payload).unwrap();
    assert!(matches!(action, ClusterAction::Light { target: ClusterTarget::Channel(channel), verb: ClusterLightVerb::Setpoint(_) } if channel.number == 5));
    let ClusterAction::RecallScene { scene, scope } = face_scene_action(&record(40, "Evening")) else { panic!("a recall") };
    assert_eq!((scene.number, scene.mark.nonce, scope), (40, 0xdead_beef, ClusterRecallScope::Node));
}
