mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_api::http::cluster_info_state::ClusterInfoSource;
use dali2rust_bus::BusFrame;
use dali2rust_contracts::msg::{BusCommandPayload, ClusterAction, ClusterSourceClass};
use dali2rust_domain::registry::{ClusterFace, HomeAssistantSettingsView};
use dali2rust_mqtt_runtime::MockMqttClient;
use dali2rust_test_support::{recv_command_matching, remains_false_for, wait_until};
use serde_json::Value;
use support::cluster::{
    edit, edit_node, record, shared_world, FakeCluster, SharedWorld, WorldLamp, WorldNode, CLUSTER_ROOT,
};
use dali2rust_bus::BusChannel;
use support::{enabled_settings, runtime_frame, spawn_bridge_in_cluster, Harness, StubHaReadPort, StubSettings};

const WAIT_S: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(2);
const NEIGHBOUR: u8 = 1;
const NEIGHBOUR_LAMP: u8 = 12;
const OWN_LAMP: u8 = 3;
const NEIGHBOUR_CONFIG: &str = "homeassistant/light/ctl2/a0_vl_12/config";
const OWN_CONFIG: &str = "homeassistant/light/ctl1/a0_vl_3/config";
const FIRST_PASS_HOLD: Duration = Duration::from_millis(dali2rust_mqtt_runtime::runtime::face::FACE_FIRST_PASS_HOLD_MS as u64);

fn neighbour_topic(leaf: &str) -> String {
    format!("{CLUSTER_ROOT}/n1/a0/vl/12/{leaf}")
}

fn neighbour_availability() -> String {
    format!("{CLUSTER_ROOT}/n1/vl/12/availability")
}

fn settings_of(controller_id: &str) -> HomeAssistantSettingsView {
    HomeAssistantSettingsView { controller_id: controller_id.to_owned(), show_cluster: true, ..enabled_settings() }
}

fn two_node_world() -> SharedWorld {
    let world = shared_world();
    edit(&world, |w| {
        let mut own = WorldNode::whole("ctl1");
        own.lamps.insert(OWN_LAMP, WorldLamp::lit("Hall", 128));
        let mut neighbour = WorldNode::whole("ctl2");
        neighbour.lamps.insert(NEIGHBOUR_LAMP, WorldLamp::lit("Kitchen", 200));
        neighbour.channels.insert(17, record(17, "Downstairs", 4));
        neighbour.scenes.insert(20, record(20, "Evening", 2));
        w.nodes.insert(0, own);
        w.nodes.insert(NEIGHBOUR, neighbour);
    });
    world
}

fn node_bridge(node: u8, controller_id: &str, world: &SharedWorld, face: ClusterFace) -> (Harness, Arc<FakeCluster>) {
    let cluster = FakeCluster::new(node, world, face);
    let settings = StubSettings::new(settings_of(controller_id));
    let harness = spawn_bridge_in_cluster(settings, StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    (harness, cluster)
}

fn last_on(mock: &MockMqttClient, topic: &str) -> Option<String> {
    mock.published_on(topic).pop().map(|message| String::from_utf8(message.payload).unwrap())
}

fn json_on(mock: &MockMqttClient, topic: &str) -> Value {
    serde_json::from_str(&last_on(mock, topic).unwrap_or_default()).unwrap_or(Value::Null)
}

fn wait_for_payload(mock: &Arc<MockMqttClient>, topic: &str, payload: &str) {
    let (mock, topic, payload) = (Arc::clone(mock), topic.to_owned(), payload.to_owned());
    wait_until(move || last_on(&mock, &topic).as_deref() == Some(payload.as_str()), WAIT_S);
}

fn wait_for_any(mock: &Arc<MockMqttClient>, topic: &str) {
    let (mock, topic) = (Arc::clone(mock), topic.to_owned());
    wait_until(move || !mock.published_on(&topic).is_empty(), WAIT_S);
}

#[test]
fn the_face_publishes_a_neighbour_s_lamp_under_the_neighbour_s_own_identity() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_CONFIG);
    let config = json_on(&face.mock, NEIGHBOUR_CONFIG);
    assert_eq!(config["unique_id"], "ctl2_a0_vl_12");
    assert_eq!(config["state_topic"], neighbour_topic("state"));
    assert_eq!(config["command_topic"], neighbour_topic("set"));
    assert_eq!(config["device"]["identifiers"][0], "dali-cluster-00c0ffee");
    wait_for_payload(&face.mock, &neighbour_availability(), "online");
    let state = json_on(&face.mock, &neighbour_topic("state"));
    assert_eq!(state["state"], "ON");
}

#[test]
fn the_face_s_own_lamp_keeps_its_own_discovery_topic_and_leaves_the_own_state_topic() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, OWN_CONFIG);
    assert_eq!(json_on(&face.mock, OWN_CONFIG)["state_topic"], format!("{CLUSTER_ROOT}/n0/a0/vl/3/state"));
    assert_eq!(face.mock.published_on(OWN_CONFIG).len(), 1, "one entity, one config: {:?}", face.mock.published_on(OWN_CONFIG));
}

#[test]
fn the_face_s_will_is_the_cluster_s_availability_and_it_says_online_there() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let availability = format!("{CLUSTER_ROOT}/availability");
    wait_for_payload(&face.mock, &availability, "online");
    assert_eq!(face.mock.last_will().map(|will| will.topic), Some(availability));
}

#[test]
fn a_withdrawn_node_publishes_no_lamp_and_retracts_its_groups_and_scenes() {
    let world = two_node_world();
    let (withdrawn, _) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    let counters = Arc::clone(&withdrawn.counters);
    wait_until(move || counters.is_connected(), WAIT_S);
    wait_for_payload(&withdrawn.mock, "homeassistant/select/ctl1/a0_scene_select/config", "");
    let mock = Arc::clone(&withdrawn.mock);
    assert!(remains_false_for(move || !mock.published_on(OWN_CONFIG).is_empty(), QUIET), "a withdrawn node's lamp belongs to the face");
    assert_eq!(withdrawn.mock.last_will().map(|will| will.topic).as_deref(), Some("dali/ctl1/availability"));
}

#[test]
fn an_unknown_lamp_is_unavailable_and_never_off() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        node.lamps.insert(NEIGHBOUR_LAMP, WorldLamp::unknown("Kitchen"));
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &neighbour_availability(), "offline");
    assert!(face.mock.published_on(&neighbour_topic("state")).is_empty(), "an unknown lamp states nothing");
}

#[test]
fn a_silent_node_s_lamp_goes_unavailable_and_keeps_its_entity() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &neighbour_availability(), "online");
    edit_node(&world, NEIGHBOUR, |node| {
        node.source = ClusterInfoSource::Stale;
        node.state_set = Some(2);
    });
    wait_for_payload(&face.mock, &format!("{CLUSTER_ROOT}/n1/availability"), "offline");
    edit(&world, |w| {
        w.nodes.remove(&NEIGHBOUR);
    });
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || last_on(&mock, NEIGHBOUR_CONFIG).as_deref() == Some(""), QUIET), "a forgotten node's lamp is never withdrawn");
}

#[test]
fn a_lamp_is_withdrawn_once_its_node_s_whole_info_drops_it() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &neighbour_availability(), "online");
    edit_node(&world, NEIGHBOUR, |node| {
        node.lamps.remove(&NEIGHBOUR_LAMP);
        node.info_set = Some(2);
    });
    wait_for_payload(&face.mock, NEIGHBOUR_CONFIG, "");
}

#[test]
fn a_node_whose_info_is_not_whole_has_no_lamp_published() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| node.info_set = None);
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, OWN_CONFIG);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || !mock.published_on(NEIGHBOUR_CONFIG).is_empty(), QUIET));
}

#[test]
fn a_channel_is_a_light_of_the_cluster_whose_unknown_state_is_unknown() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let topic = "homeassistant/light/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
    wait_for_any(&face.mock, topic);
    assert_eq!(json_on(&face.mock, topic)["unique_id"], "dali-cluster-00c0ffee_ch17_4_deadbeef");
    wait_for_payload(&face.mock, &format!("{CLUSTER_ROOT}/ch/17/state"), r#"{"state":null}"#);
    edit_node(&world, NEIGHBOUR, |node| {
        node.channels.insert(17, record(17, "Downstairs", 5));
        node.info_set = Some(2);
    });
    wait_for_payload(&face.mock, topic, "");
    wait_for_any(&face.mock, "homeassistant/light/dali-cluster-00c0ffee/ch17_5_deadbeef/config");
}

#[test]
fn a_cluster_scene_is_one_option_of_the_cluster_s_scene_select() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let topic = "homeassistant/select/dali-cluster-00c0ffee/scene_select/config";
    wait_for_any(&face.mock, topic);
    assert_eq!(json_on(&face.mock, topic)["options"], serde_json::json!(["None", "Evening"]));
}

#[test]
fn a_neighbour_s_lamp_command_becomes_a_cluster_command_from_home_assistant() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_CONFIG);
    face.mock.deliver(&neighbour_topic("set"), br#"{"state":"ON"}"#);
    recv_command_matching(&face.cmd_rx, WAIT_S, |payload| {
        matches!(payload, BusCommandPayload::ClusterCommandCommand(c)
            if c.source == ClusterSourceClass::HomeAssistant && matches!(c.action, ClusterAction::Light { .. }))
    });
}

#[test]
fn a_refused_command_is_counted_and_sends_nothing() {
    let world = two_node_world();
    edit(&world, |w| w.refusal = Some("cluster_not_running"));
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_CONFIG);
    face.mock.deliver(&neighbour_topic("set"), br#"{"state":"ON"}"#);
    let counters = Arc::clone(&face.counters);
    wait_until(move || counters.cluster_commands_refused_total.load(Ordering::Relaxed) == 1, WAIT_S);
    let commands = &face.cmd_rx;
    assert!(remains_false_for(move || commands.try_recv().is_ok_and(|frame| matches!(frame, BusFrame::Command(c) if matches!(c.payload, BusCommandPayload::ClusterCommandCommand(_)))), QUIET));
}

#[test]
fn a_late_will_of_an_old_face_is_answered_with_online() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let availability = format!("{CLUSTER_ROOT}/availability");
    wait_for_payload(&face.mock, &availability, "online");
    face.mock.deliver(&availability, b"offline");
    let mock = Arc::clone(&face.mock);
    let topic = availability.clone();
    wait_until(move || mock.published_on(&topic).len() >= 2, WAIT_S);
    assert_eq!(last_on(&face.mock, &availability).as_deref(), Some("online"));
}

#[test]
fn leaving_the_face_for_the_node_s_own_discovery_retracts_the_cluster_s_entities() {
    let world = two_node_world();
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let channel = "homeassistant/light/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
    wait_for_any(&face.mock, channel);
    cluster.set_face(ClusterFace::Off);
    wait_for_payload(&face.mock, channel, "");
    wait_for_payload(&face.mock, &format!("{CLUSTER_ROOT}/availability"), "offline");
    wait_for_any(&face.mock, "dali/ctl1/a0/vl/3/availability");
}

#[test]
fn the_face_s_publishes_stay_within_the_named_rate_and_burst() {
    use dali2rust_mqtt_runtime::runtime::face::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
    let world = shared_world();
    edit(&world, |w| {
        for node in 0..8_u8 {
            let mut held = WorldNode::whole(&format!("ctl{node}"));
            for lamp in 0..64_u8 {
                held.lamps.insert(lamp, WorldLamp::lit("Lamp", 100));
            }
            w.nodes.insert(node, held);
        }
    });
    let spawned = Instant::now();
    let (face, _) = node_bridge(0, "ctl0", &world, ClusterFace::Publishing);
    let paced = |mock: &MockMqttClient| mock.published().iter().filter(|m| m.topic.contains("_vl_") || (m.topic.starts_with(CLUSTER_ROOT) && !m.topic.ends_with("/availability") || m.topic.contains("/vl/"))).count();
    let progress = 4 * usize::try_from(FACE_PUBLISH_RATE_PER_S).unwrap();
    wait_until(
        || {
            let earned = spawned.elapsed().saturating_sub(FIRST_PASS_HOLD).as_secs_f64() * f64::from(FACE_PUBLISH_RATE_PER_S);
            let ceiling = f64::from(FACE_PUBLISH_BURST) + earned;
            let count = paced(&face.mock);
            assert!(count as f64 <= ceiling, "{count} publishes by {:?}, ceiling {ceiling}", spawned.elapsed());
            count >= progress
        },
        Duration::from_secs(20),
    );
    assert!(paced(&face.mock) >= progress, "the pass made progress");
}

#[test]
fn a_face_that_moves_publishes_the_same_discovery_bytes_from_the_new_node() {
    let world = two_node_world();
    let (a, a_cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let (b, b_cluster) = node_bridge(NEIGHBOUR, "ctl2", &world, ClusterFace::Elsewhere { node: 0 });
    wait_for_any(&a.mock, NEIGHBOUR_CONFIG);
    wait_for_any(&a.mock, OWN_CONFIG);
    a_cluster.set_face(ClusterFace::Elsewhere { node: NEIGHBOUR });
    b_cluster.set_face(ClusterFace::Publishing);
    wait_for_any(&b.mock, NEIGHBOUR_CONFIG);
    wait_for_any(&b.mock, OWN_CONFIG);
    for topic in [NEIGHBOUR_CONFIG, OWN_CONFIG] {
        assert_eq!(last_on(&a.mock, topic), last_on(&b.mock, topic), "{topic}");
    }
    let mock = Arc::clone(&a.mock);
    assert!(remains_false_for(move || last_on(&mock, &format!("{CLUSTER_ROOT}/availability")).as_deref() == Some("offline"), QUIET));
}

fn node_availability(node: u8) -> String {
    format!("{CLUSTER_ROOT}/n{node}/availability")
}

#[test]
fn a_fresh_face_marks_a_node_it_does_not_know_unavailable() {
    let world = two_node_world();
    edit(&world, |w| {
        w.nodes.remove(&NEIGHBOUR);
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &node_availability(0), "online");
    wait_for_payload(&face.mock, &node_availability(NEIGHBOUR), "offline");
    wait_for_any(&face.mock, OWN_CONFIG);
    let config = json_on(&face.mock, OWN_CONFIG);
    let availability: Vec<&str> = config["availability"].as_array().unwrap().iter().filter_map(|entry| entry["topic"].as_str()).collect();
    assert!(availability.contains(&node_availability(0).as_str()), "a lamp's entity follows its node: {availability:?}");
}

#[test]
fn a_fresh_face_publishes_no_config_for_a_stale_node_and_marks_it_unavailable() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| node.source = ClusterInfoSource::Stale);
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &node_availability(NEIGHBOUR), "offline");
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || !mock.published_on(NEIGHBOUR_CONFIG).is_empty(), QUIET), "a stale node's own discovery may hold the topic");
}

#[test]
fn a_neighbour_that_renames_its_controller_moves_its_lamp_and_leaves_no_copy() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_CONFIG);
    edit_node(&world, NEIGHBOUR, |node| {
        node.controller_id = "ctl9".to_owned();
        node.info_set = Some(2);
    });
    wait_for_any(&face.mock, "homeassistant/light/ctl9/a0_vl_12/config");
    wait_for_payload(&face.mock, NEIGHBOUR_CONFIG, "");
}

#[test]
fn renaming_the_cluster_retires_the_old_device_s_channels_and_scenes() {
    let world = two_node_world();
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let channel = "homeassistant/light/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
    let scenes = "homeassistant/select/dali-cluster-00c0ffee/scene_select/config";
    wait_for_any(&face.mock, channel);
    wait_for_any(&face.mock, scenes);
    cluster.set_identity(0x0000_beef, "hall");
    wait_for_any(&face.mock, "homeassistant/light/dali-cluster-0000beef/ch17_4_deadbeef/config");
    wait_for_payload(&face.mock, channel, "");
    wait_for_payload(&face.mock, scenes, "");
    assert_eq!(last_on(&face.mock, &format!("{CLUSTER_ROOT}/availability")).as_deref(), Some("offline"));
}

#[test]
fn a_face_that_stands_down_goes_unavailable_and_retracts_nothing() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let channel = "homeassistant/light/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
    wait_for_any(&face.mock, channel);
    face.settings.set(HomeAssistantSettingsView { enabled: false, ..settings_of("ctl1") });
    wait_for_payload(&face.mock, &format!("{CLUSTER_ROOT}/availability"), "offline");
    assert!(face.mock.published_on(channel).iter().all(|message| !message.payload.is_empty()), "the next face keeps the entity");
}

const PER_NODE: u8 = 16;

fn channel_config(number: u8) -> String {
    format!("homeassistant/light/dali-cluster-00c0ffee/ch{number}_4_deadbeef/config")
}

fn many_channels_face() -> (Harness, Arc<FakeCluster>) {
    let world = two_node_world();
    edit(&world, |w| {
        for node in 1..=3_u8 {
            let held = w.nodes.entry(node).or_insert_with(|| WorldNode::whole(&format!("ctl{node}")));
            held.channels.clear();
            for number in node * PER_NODE..(node + 1) * PER_NODE {
                held.channels.insert(number, record(number, "Channel", 4));
            }
        }
    });
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let last = channel_config(4 * PER_NODE - 1);
    wait_until({ let mock = Arc::clone(&face.mock); move || !mock.published_on(&last).is_empty() }, Duration::from_secs(20));
    (face, cluster)
}

fn retracted(mock: &MockMqttClient) -> usize {
    mock.published().iter().filter(|m| m.topic.contains("/dali-cluster-00c0ffee/ch") && m.payload.is_empty()).count()
}

fn every_channel_ends(mock: &MockMqttClient, retracted: bool) -> bool {
    (PER_NODE..4 * PER_NODE).all(|number| last_on(mock, &channel_config(number)).is_some_and(|payload| payload.is_empty() == retracted))
}

#[test]
fn a_retiring_face_retracts_its_channels_at_the_named_rate() {
    use dali2rust_mqtt_runtime::runtime::face::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
    let (face, cluster) = many_channels_face();
    cluster.set_face(ClusterFace::Off);
    let left = Instant::now();
    wait_until(
        || {
            let ceiling = f64::from(FACE_PUBLISH_BURST) + left.elapsed().as_secs_f64() * f64::from(FACE_PUBLISH_RATE_PER_S);
            let count = retracted(&face.mock);
            assert!(count as f64 <= ceiling, "{count} retractions by {:?}, ceiling {ceiling}", left.elapsed());
            every_channel_ends(&face.mock, true)
        },
        WAIT_S,
    );
    assert!(every_channel_ends(&face.mock, true), "every channel is retracted");
}

#[test]
fn a_retirement_survives_a_stand_down_and_finishes_in_the_next_session() {
    let (face, cluster) = many_channels_face();
    cluster.set_face(ClusterFace::Off);
    wait_until({ let mock = Arc::clone(&face.mock); move || retracted(&mock) > 0 }, WAIT_S);
    face.settings.set(HomeAssistantSettingsView { enabled: false, ..settings_of("ctl1") });
    let counters = Arc::clone(&face.counters);
    wait_until(move || !counters.is_connected(), WAIT_S);
    face.settings.set(settings_of("ctl1"));
    let mock = Arc::clone(&face.mock);
    wait_until(move || every_channel_ends(&mock, true), Duration::from_secs(20));
}

#[test]
fn a_face_that_returns_before_its_retirement_drains_keeps_its_channels() {
    let (face, cluster) = many_channels_face();
    cluster.set_face(ClusterFace::Off);
    wait_until({ let mock = Arc::clone(&face.mock); move || retracted(&mock) > 0 }, WAIT_S);
    cluster.set_face(ClusterFace::Publishing);
    let mock = Arc::clone(&face.mock);
    wait_until(move || every_channel_ends(&mock, false), Duration::from_secs(20));
    assert!(retracted(&face.mock) < usize::from(3 * PER_NODE), "the face's own topics are spared from the carried retirement");
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || !every_channel_ends(&mock, false), QUIET), "a carried retraction deleted a channel the face shows again");
}

#[test]
fn a_face_that_left_while_the_broker_was_down_retires_on_reconnect() {
    let world = two_node_world();
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let channel = channel_config(17);
    wait_for_any(&face.mock, &channel);
    face.mock.fail_next_connects(u32::MAX);
    face.mock.set_connected(false);
    cluster.set_face(ClusterFace::Off);
    let dialled = face.mock.connect_calls();
    wait_until({ let mock = Arc::clone(&face.mock); move || mock.connect_calls() > dialled }, Duration::from_secs(20));
    face.mock.fail_next_connects(0);
    let mock = Arc::clone(&face.mock);
    wait_until(move || last_on(&mock, &channel).as_deref() == Some(""), Duration::from_secs(20));
}

#[test]
fn a_fresh_face_marks_a_live_node_s_absent_lamps_unavailable() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let ghost = format!("{CLUSTER_ROOT}/n1/vl/5/availability");
    wait_for_payload(&face.mock, &ghost, "offline");
    wait_for_payload(&face.mock, &neighbour_availability(), "online");
    assert!(face.mock.published_on(&neighbour_availability()).iter().all(|m| m.payload == b"online"), "a present lamp is never swept");
}

#[test]
fn a_fresh_face_marks_a_present_lamp_whose_entity_is_off_unavailable() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        if let Some(lamp) = node.lamps.get_mut(&NEIGHBOUR_LAMP) {
            lamp.ha_entity = false;
        }
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &neighbour_availability(), "offline");
}

#[test]
fn a_withdrawn_node_keeps_its_own_lamp_s_state_current() {
    let world = two_node_world();
    let (withdrawn, _) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    let counters = Arc::clone(&withdrawn.counters);
    wait_until(move || counters.is_connected(), WAIT_S);
    let _ = withdrawn.publisher.try_publish(BusChannel::Events, runtime_frame(OWN_LAMP, 50));
    wait_for_any(&withdrawn.mock, "dali/ctl1/a0/vl/3/state");
    assert!(withdrawn.mock.published_on(OWN_CONFIG).is_empty(), "the state goes out, the entity stays the face's");
}

#[test]
fn an_unavailable_lamp_whose_first_publish_failed_is_published_again() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        node.lamps.insert(NEIGHBOUR_LAMP, WorldLamp::unknown("Kitchen"));
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    face.mock.fail_next_publish_on(&neighbour_availability());
    wait_for_payload(&face.mock, &neighbour_availability(), "offline");
}
