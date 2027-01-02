mod support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_bus::{BusChannel, BusFrame};
use dali2rust_contracts::msg::{
    BusCommandPayload, ClusterAction, ClusterBirthMark, ClusterChannelKind, ClusterCommandCommand, ClusterLightVerb,
    ClusterPlacementEntity, ClusterRecordRef, ClusterSourceClass, ClusterStateChangedEvent, ClusterSubject, ClusterTarget, PowerState,
};
use dali2rust_domain::registry::{ClusterFace, ClusterIdentity, ClusterSwitchView, HomeAssistantSettingsView};
use dali2rust_views::http::cluster_records_state::ClusterRecordDto;
use dali2rust_mqtt_runtime::runtime::face::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
use dali2rust_mqtt_runtime::{MockMqttClient, MqttCounters};
use dali2rust_test_support::{recv_command_matching, remains_false_for, wait_until};
use serde_json::Value;
use support::cluster::{edit, edit_node, record, shared_world, FakeCluster, SharedWorld, WorldNode, CLUSTER_ROOT, CLUSTER_TAG};
use support::{enabled_settings, spawn_bridge_in_cluster, Harness, StubHaReadPort, StubSettings};

const WAIT_S: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(2);
const READS_TO_A_TURN_AFTER_THE_SET: u32 = 2;
const NEIGHBOUR: u8 = 1;
const OWN_LAMP: u8 = 3;
const OWN_CONFIG: &str = "homeassistant/light/ctl1/a0_vl_3/config";
const OWN_AVAILABILITY: &str = "dali/ctl1/availability";
const CHANNEL_CONFIG: &str = "homeassistant/light/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
const SWITCH_CONFIG: &str = "homeassistant/switch/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
const SCENES_CONFIG: &str = "homeassistant/select/dali-cluster-00c0ffee/scene_select/config";
const FIRST_PASS_HOLD: Duration = Duration::from_millis(dali2rust_mqtt_runtime::runtime::face::FACE_FIRST_PASS_HOLD_MS as u64);

fn cluster_availability() -> String {
    format!("{CLUSTER_ROOT}/availability")
}

fn settings_of(controller_id: &str) -> HomeAssistantSettingsView {
    HomeAssistantSettingsView { controller_id: controller_id.to_owned(), show_cluster: true, ..enabled_settings() }
}

fn two_node_world() -> SharedWorld {
    let world = shared_world();
    edit(&world, |w| {
        let own = WorldNode::whole("ctl1");
        let mut neighbour = WorldNode::whole("ctl2");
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
fn the_face_publishes_its_own_lamp_on_its_own_topics_and_no_lamp_of_a_neighbour() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    wait_for_any(&face.mock, OWN_CONFIG);
    assert_eq!(json_on(&face.mock, OWN_CONFIG)["state_topic"], "dali/ctl1/a0/vl/3/state");
    assert_eq!(json_on(&face.mock, OWN_CONFIG)["device"]["identifiers"][0], "ctl1");
    let mock = Arc::clone(&face.mock);
    let foreign = move || mock.published().iter().any(|m| m.topic.contains("/ctl2/"));
    assert!(remains_false_for(foreign, QUIET), "the face publishes nothing of another node's lamps");
}

fn device_block(payload: &str) -> &str {
    let start = payload.find("\"device\":").expect("a device block") + "\"device\":".len();
    let mut depth = 0usize;
    for (at, byte) in payload.bytes().enumerate().skip(start) {
        match byte {
            b'{' => depth += 1,
            b'}' if depth == 1 => return &payload[start..=at],
            b'}' => depth -= 1,
            _ => {}
        }
    }
    panic!("an unclosed device block")
}

#[test]
fn an_own_entity_on_the_cluster_device_carries_the_face_s_device_block_byte_for_byte() {
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    let port = StubHaReadPort::with_lamp(OWN_LAMP);
    let identity = ClusterIdentity { tag: CLUSTER_TAG, name: "home".to_owned() };
    port.place(0, ClusterPlacementEntity::Lamp(OWN_LAMP), Some(identity));
    let face = spawn_bridge_in_cluster(StubSettings::new(settings_of("ctl1")), port, cluster.ports());
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    let mock = Arc::clone(&face.mock);
    wait_until(move || json_on(&mock, OWN_CONFIG)["device"]["identifiers"][0] == "dali-cluster-00c0ffee", WAIT_S);
    let (own, channel) = (last_on(&face.mock, OWN_CONFIG).unwrap(), last_on(&face.mock, CHANNEL_CONFIG).unwrap());
    assert_eq!(device_block(&own), device_block(&channel), "one builder, one device in Home Assistant");
    assert_eq!(json_on(&face.mock, OWN_CONFIG)["unique_id"], "ctl1_a0_vl_3", "still the node's own entity");
}

#[test]
fn the_face_s_will_is_its_own_availability_and_it_says_online_on_the_cluster_s() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &cluster_availability(), "online");
    assert_eq!(face.mock.last_will().map(|will| will.topic).as_deref(), Some(OWN_AVAILABILITY));
}

#[test]
fn a_node_beside_a_face_publishes_its_own_lamp_and_nothing_of_the_cluster() {
    let world = two_node_world();
    let (beside, _) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&beside.mock, OWN_CONFIG);
    let _ = beside.publisher.try_publish(BusChannel::Events, beside.port.runtime_frame(OWN_LAMP, 50));
    wait_for_any(&beside.mock, "dali/ctl1/a0/vl/3/state");
    assert_eq!(beside.mock.last_will().map(|will| will.topic).as_deref(), Some(OWN_AVAILABILITY));
    assert!(beside.mock.published().iter().all(|m| !m.topic.contains(CLUSTER_ROOT) && !m.topic.contains("dali-cluster-")));
}

#[test]
fn a_channel_command_becomes_a_cluster_command_from_home_assistant() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    face.mock.deliver(&format!("{CLUSTER_ROOT}/ch/17/set"), br#"{"state":"ON"}"#);
    recv_command_matching(&face.cmd_rx, WAIT_S, |payload| {
        matches!(payload, BusCommandPayload::ClusterCommandCommand(c)
            if c.source == ClusterSourceClass::HomeAssistant && matches!(c.action, ClusterAction::Light { .. }))
    });
}

#[test]
fn a_channel_command_the_broker_kept_is_counted_and_sends_nothing() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    face.mock.deliver_retained(&format!("{CLUSTER_ROOT}/ch/17/set"), br#"{"state":"ON"}"#);
    face.mock.deliver(&format!("{CLUSTER_ROOT}/scene_select/set"), b"Evening");
    recv_command_matching(&face.cmd_rx, WAIT_S, |payload| {
        let BusCommandPayload::ClusterCommandCommand(command) = payload else { return false };
        assert!(matches!(command.action, ClusterAction::RecallScene { .. }), "the kept word came first: {command:?}");
        true
    });
    assert_eq!(face.counters.commands_retained_total.load(Ordering::Relaxed), 1);
}

#[test]
fn a_refused_command_is_counted_and_sends_nothing() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    edit(&world, |w| w.refusal = Some("cluster_not_running"));
    face.mock.deliver(&format!("{CLUSTER_ROOT}/ch/17/set"), br#"{"state":"ON"}"#);
    let counters = Arc::clone(&face.counters);
    wait_until(move || counters.cluster_commands_refused_total.load(Ordering::Relaxed) == 1, WAIT_S);
    let commands = &face.cmd_rx;
    assert!(remains_false_for(move || commands.try_recv().is_ok_and(|frame| matches!(frame, BusFrame::Command(c) if matches!(c.payload, BusCommandPayload::ClusterCommandCommand(_)))), QUIET));
}

#[test]
fn the_face_s_publishes_stay_within_the_named_rate_and_burst() {
    let world = shared_world();
    edit(&world, |w| {
        for node in 0..8_u8 {
            let mut held = WorldNode::whole(&format!("ctl{node}"));
            for number in node * PER_NODE..(node + 1) * PER_NODE {
                held.channels.insert(number, record(number, "Channel", 4));
            }
            w.nodes.insert(node, held);
        }
    });
    let spawned = Instant::now();
    let (face, _) = node_bridge(0, "ctl0", &world, ClusterFace::Publishing);
    let paced = |mock: &MockMqttClient| mock.published().iter().filter(|m| m.topic.contains("/dali-cluster-00c0ffee/ch")).count();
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
fn a_face_that_moves_publishes_the_same_channel_bytes_from_the_new_node_and_retracts_nothing() {
    let world = two_node_world();
    let (a, a_cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let (b, b_cluster) = node_bridge(NEIGHBOUR, "ctl2", &world, ClusterFace::Elsewhere { node: 0 });
    wait_for_any(&a.mock, CHANNEL_CONFIG);
    wait_for_any(&a.mock, SCENES_CONFIG);
    a_cluster.set_face(ClusterFace::Elsewhere { node: NEIGHBOUR });
    b_cluster.set_face(ClusterFace::Publishing);
    wait_for_any(&b.mock, CHANNEL_CONFIG);
    wait_for_any(&b.mock, SCENES_CONFIG);
    for topic in [CHANNEL_CONFIG, SCENES_CONFIG] {
        assert_eq!(last_on(&a.mock, topic), last_on(&b.mock, topic), "{topic}");
    }
    let mock = Arc::clone(&a.mock);
    let left = move || {
        last_on(&mock, &cluster_availability()).as_deref() == Some("offline")
            || [CHANNEL_CONFIG, SCENES_CONFIG].iter().any(|topic| mock.published_on(topic).iter().any(|m| m.payload.is_empty()))
    };
    assert!(remains_false_for(left, QUIET), "the old face retracts nothing the new one shows");
    assert_eq!(own_availability(&a.mock), ["online"], "the old face keeps its own entities available");
    assert_eq!(MqttCounters::load(&b.counters.connects_total), 1, "the new face keeps its session");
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

fn turn_the_switch(world: &SharedWorld, on: Option<bool>) {
    let mark = ClusterBirthMark { generation: 4, nonce: 0xdead_beef };
    let held = ClusterSwitchView { record: ClusterRecordRef { number: 17, mark }, on };
    edit(world, |w| {
        w.switches.insert(17, held);
    });
}

#[test]
fn a_channel_without_lamps_is_a_switch_of_the_cluster_that_home_assistant_turns() {
    let world = two_node_world();
    turn_the_switch(&world, None);
    edit_node(&world, NEIGHBOUR, |node| {
        node.channels.insert(17, ClusterRecordDto { holds: Some(ClusterChannelKind::Switch), ..record(17, "Party", 4) });
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let state = format!("{CLUSTER_ROOT}/ch/17/state");
    wait_for_any(&face.mock, SWITCH_CONFIG);
    assert_eq!(json_on(&face.mock, SWITCH_CONFIG)["name"], "Party");
    wait_for_payload(&face.mock, &state, "None");
    turn_the_switch(&world, Some(true));
    face.publish(ClusterStateChangedEvent { subject: ClusterSubject::Lamps });
    wait_for_payload(&face.mock, &state, "ON");
    face.mock.deliver(&format!("{CLUSTER_ROOT}/ch/17/set"), b"OFF");
    the_switch_is_asked_to_go_off(&face);
    assert!(face.mock.published_on(CHANNEL_CONFIG).is_empty(), "a switch was never a light");
}

fn the_switch_is_asked_to_go_off(face: &Harness) {
    recv_command_matching(&face.cmd_rx, WAIT_S, |payload| {
        matches!(payload, BusCommandPayload::ClusterCommandCommand(ClusterCommandCommand {
            action: ClusterAction::Light { target: ClusterTarget::Channel(asked), verb: ClusterLightVerb::Setpoint(setpoint) }, ..
        }) if asked.number == 17 && setpoint.power == PowerState::Off)
    });
}

#[test]
fn home_assistant_turns_a_switch_while_the_lamps_of_the_cluster_are_refused() {
    let world = two_node_world();
    turn_the_switch(&world, Some(true));
    edit_node(&world, NEIGHBOUR, |node| {
        node.channels.insert(17, ClusterRecordDto { holds: Some(ClusterChannelKind::Switch), ..record(17, "Party", 4) });
        node.channels.insert(18, record(18, "Downstairs", 4));
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, SWITCH_CONFIG);
    edit(&world, |w| w.refusal = Some("cluster_not_running"));
    face.mock.deliver(&format!("{CLUSTER_ROOT}/ch/18/set"), br#"{"state":"OFF"}"#);
    face.mock.deliver(&format!("{CLUSTER_ROOT}/ch/17/set"), b"OFF");
    the_switch_is_asked_to_go_off(&face);
    assert_eq!(face.counters.cluster_commands_refused_total.load(Ordering::Relaxed), 1, "the lamps are refused");
}

#[test]
fn a_channel_that_turns_out_to_be_a_switch_leaves_no_light_behind() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    turn_the_switch(&world, Some(false));
    edit_node(&world, NEIGHBOUR, |node| {
        node.channels.insert(17, ClusterRecordDto { holds: Some(ClusterChannelKind::Switch), ..record(17, "Party", 4) });
    });
    face.publish(ClusterStateChangedEvent { subject: ClusterSubject::Info });
    wait_for_any(&face.mock, SWITCH_CONFIG);
    assert_eq!(last_on(&face.mock, CHANNEL_CONFIG).as_deref(), Some(""));
    wait_for_payload(&face.mock, &format!("{CLUSTER_ROOT}/ch/17/state"), "OFF");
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
fn an_offline_found_on_the_cluster_topic_is_answered_with_online() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let availability = format!("{CLUSTER_ROOT}/availability");
    wait_for_payload(&face.mock, &availability, "online");
    let answers = |count: usize| wait_until(|| face.mock.published_on(&availability).len() == count, WAIT_S);
    answers(1);
    face.mock.deliver(&availability, b"offline");
    answers(2);
    face.mock.deliver_retained(&availability, b"offline");
    answers(3);
    assert_eq!(last_on(&face.mock, &availability).as_deref(), Some("online"));
}

#[test]
fn leaving_the_face_when_no_face_takes_over_retracts_the_cluster_s_entities_in_the_same_session() {
    for next in [ClusterFace::Off, ClusterFace::FellSilent { node: NEIGHBOUR }] {
        let world = two_node_world();
        let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
        wait_for_any(&face.mock, CHANNEL_CONFIG);
        cluster.set_face(next);
        wait_for_payload(&face.mock, CHANNEL_CONFIG, "");
        wait_for_payload(&face.mock, &cluster_availability(), "offline");
        assert_eq!(own_availability(&face.mock), ["online"], "{next:?}");
        assert_eq!(MqttCounters::load(&face.counters.connects_total), 1, "{next:?}");
    }
}

fn own_availability(mock: &MockMqttClient) -> Vec<String> {
    mock.published_on("dali/ctl1/availability").into_iter().map(|m| String::from_utf8(m.payload).unwrap()).collect()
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

#[test]
fn the_scene_select_does_not_wait_behind_the_channels() {
    let (face, _cluster) = many_channels_face();
    let published = face.mock.published();
    let position = |topic: &str| published.iter().position(|message| message.topic == topic).expect(topic);
    assert!(position(SCENES_CONFIG) < position(&channel_config(4 * PER_NODE - 1)), "the scene select waited for every channel");
}

fn retracted(mock: &MockMqttClient) -> usize {
    mock.published().iter().filter(|m| m.topic.contains("/dali-cluster-00c0ffee/ch") && m.payload.is_empty()).count()
}

fn every_channel_ends(mock: &MockMqttClient, retracted: bool) -> bool {
    (PER_NODE..4 * PER_NODE).all(|number| last_on(mock, &channel_config(number)).is_some_and(|payload| payload.is_empty() == retracted))
}

#[test]
fn a_retiring_face_retracts_its_channels_at_the_named_rate() {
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

fn cluster_filters(mock: &MockMqttClient) -> Vec<String> {
    let mut held: Vec<String> = mock.active_subscriptions().into_iter().filter(|filter| filter.starts_with(CLUSTER_ROOT)).collect();
    held.sort();
    held
}

fn face_filters() -> Vec<String> {
    let mut filters = vec![format!("{CLUSTER_ROOT}/availability"), format!("{CLUSTER_ROOT}/ch/+/set"), format!("{CLUSTER_ROOT}/scene_select/set")];
    filters.sort();
    filters
}

#[test]
fn becoming_and_leaving_the_face_subscribes_and_unsubscribes_the_cluster_s_commands_in_the_session() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    assert!(cluster_filters(&node.mock).is_empty());
    cluster.set_face(ClusterFace::Publishing);
    wait_until({ let mock = Arc::clone(&node.mock); move || cluster_filters(&mock) == face_filters() }, WAIT_S);
    cluster.set_face(ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_until({ let mock = Arc::clone(&node.mock); move || cluster_filters(&mock).is_empty() }, WAIT_S);
    assert_eq!(own_availability(&node.mock), ["online"]);
    assert_eq!(MqttCounters::load(&node.counters.connects_total), 1);
}

#[test]
fn a_rule_following_the_cluster_s_availability_does_not_cost_the_new_face_its_subscription() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    let availability = cluster_availability();
    node.rule_topics.set(&[availability.as_str()]);
    wait_until({ let (mock, topic) = (Arc::clone(&node.mock), availability.clone()); move || mock.active_subscriptions().contains(&topic) }, WAIT_S);
    cluster.set_face(ClusterFace::Publishing);
    wait_for_payload(&node.mock, &availability, "online");
    let mock = Arc::clone(&node.mock);
    let topic = availability.clone();
    assert!(remains_false_for(move || !mock.active_subscriptions().contains(&topic), QUIET), "the face keeps its availability subscription");
    assert!(!node.mock.unsubscriptions().contains(&availability), "the rule's subscription is handed to the face, not unsubscribed");
    node.mock.deliver(&availability, b"offline");
    wait_until({ let mock = Arc::clone(&node.mock); let topic = availability.clone(); move || mock.published_on(&topic).len() >= 2 }, WAIT_S);
    assert_eq!(last_on(&node.mock, &availability).as_deref(), Some("online"));
}

fn wait_for_a_turn_on_the_standing(cluster: &Arc<FakeCluster>) {
    let after_set = cluster.face_reads() + READS_TO_A_TURN_AFTER_THE_SET;
    wait_until({ let cluster = Arc::clone(cluster); move || cluster.face_reads() >= after_set }, WAIT_S);
}

#[test]
fn a_node_beside_a_face_that_fell_silent_states_the_cluster_offline_once_and_a_clean_leave_states_nothing() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    cluster.set_face(ClusterFace::FellSilent { node: NEIGHBOUR });
    wait_for_payload(&node.mock, &cluster_availability(), "offline");
    let mock = Arc::clone(&node.mock);
    assert!(remains_false_for(move || mock.published_on(&cluster_availability()).len() > 1, QUIET), "the vacancy is stated once");
    assert!(node.mock.published_on(&cluster_availability()).iter().all(|message| message.retain));
    cluster.set_face(ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_a_turn_on_the_standing(&cluster);
    cluster.set_face(ClusterFace::Off);
    wait_for_a_turn_on_the_standing(&cluster);
    let mock = Arc::clone(&node.mock);
    assert!(remains_false_for(move || mock.published_on(&cluster_availability()).len() > 1, QUIET), "a face that left cleanly states its own leave");
    assert!(cluster_filters(&node.mock).is_empty(), "a node beside the cluster subscribes nothing of it");
    assert_eq!(MqttCounters::load(&node.counters.connects_total), 1);
}

#[test]
fn a_vacancy_whose_offline_failed_is_stated_again_in_the_same_session() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    node.mock.fail_next_publish_on(&cluster_availability());
    cluster.set_face(ClusterFace::FellSilent { node: NEIGHBOUR });
    wait_for_payload(&node.mock, &cluster_availability(), "offline");
    let mock = Arc::clone(&node.mock);
    assert!(remains_false_for(move || mock.published_on(&cluster_availability()).len() > 1, QUIET), "the vacancy is stated once it lands");
    assert_eq!(MqttCounters::load(&node.counters.connects_total), 1);
}

#[test]
fn a_vacancy_is_stated_again_in_a_new_session_after_the_link_dropped() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    cluster.set_face(ClusterFace::FellSilent { node: NEIGHBOUR });
    wait_for_payload(&node.mock, &cluster_availability(), "offline");
    node.mock.set_connected(false);
    wait_until({ let mock = Arc::clone(&node.mock); move || mock.published_on(&cluster_availability()).len() == 2 }, Duration::from_secs(20));
    assert_eq!(last_on(&node.mock, &cluster_availability()).as_deref(), Some("offline"));
    assert_eq!(MqttCounters::load(&node.counters.connects_total), 2);
}

#[test]
fn a_retirement_stops_when_another_face_takes_the_cluster_over() {
    let (face, cluster) = many_channels_face();
    cluster.set_face(ClusterFace::Off);
    wait_until({ let mock = Arc::clone(&face.mock); move || retracted(&mock) > 0 }, WAIT_S);
    cluster.set_face(ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_until({ let cluster = Arc::clone(&cluster); let reads = cluster.face_reads(); move || cluster.face_reads() > reads + 2 }, WAIT_S);
    let settled = retracted(&face.mock);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || retracted(&mock) > settled, QUIET), "the next face keeps the cluster's channels");
    assert!(settled < usize::from(3 * PER_NODE), "the retirement stopped short of the whole cluster");
}

#[test]
fn a_face_whose_announcement_failed_announces_again_in_the_same_session() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    node.mock.fail_next_publish_on(&cluster_availability());
    cluster.set_face(ClusterFace::Publishing);
    wait_for_payload(&node.mock, &cluster_availability(), "online");
    wait_until({ let mock = Arc::clone(&node.mock); move || cluster_filters(&mock) == face_filters() }, WAIT_S);
    assert_eq!(MqttCounters::load(&node.counters.connects_total), 1);
}

#[test]
fn a_face_left_before_its_subscriptions_went_through_leaves_no_online_and_no_subscription_behind() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    node.mock.fail_next_subscribes(u32::MAX);
    cluster.set_face(ClusterFace::Publishing);
    wait_for_payload(&node.mock, &cluster_availability(), "online");
    cluster.set_face(ClusterFace::Off);
    wait_for_payload(&node.mock, &cluster_availability(), "offline");
    node.mock.fail_next_subscribes(0);
    let mock = Arc::clone(&node.mock);
    assert!(remains_false_for(move || !cluster_filters(&mock).is_empty() || last_on(&mock, &cluster_availability()).as_deref() != Some("offline"), QUIET));
}

#[test]
fn a_face_whose_subscriptions_failed_completes_them_in_the_same_session() {
    let world = two_node_world();
    let (node, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_any(&node.mock, OWN_CONFIG);
    node.mock.fail_next_subscribes(2);
    cluster.set_face(ClusterFace::Publishing);
    wait_until({ let mock = Arc::clone(&node.mock); move || cluster_filters(&mock) == face_filters() }, WAIT_S);
    assert_eq!(node.mock.published_on(&cluster_availability()).len(), 1, "online is said once");
    assert_eq!(MqttCounters::load(&node.counters.connects_total), 1);
}

#[test]
fn the_face_states_the_homes_of_its_scene_select_again_while_its_own_announcement_does_not_show_them() {
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    cluster.announce_homes(0);
    let settings = StubSettings::new(settings_of("ctl1"));
    let face = spawn_bridge_in_cluster(settings, StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    let neighbour_homes = |payload: &BusCommandPayload| {
        matches!(payload, BusCommandPayload::ClusterSceneSelectHomesCommand(stated) if stated.homes == 1 << NEIGHBOUR)
    };
    recv_command_matching(&face.cmd_rx, WAIT_S, neighbour_homes);
    recv_command_matching(&face.cmd_rx, WAIT_S, neighbour_homes);
}

#[test]
fn a_face_takes_the_homes_its_own_announcer_holds_while_its_last_sent_set_does_not_show_them() {
    const UNHEARD: u8 = 5;
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    cluster.announce_homes(0);
    cluster.hold_homes(1 << UNHEARD);
    let settings = StubSettings::new(settings_of("ctl1"));
    let face = spawn_bridge_in_cluster(settings, StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    let held_kept = |payload: &BusCommandPayload| {
        matches!(payload, BusCommandPayload::ClusterSceneSelectHomesCommand(stated) if stated.homes == 1 << NEIGHBOUR | 1 << UNHEARD)
    };
    recv_command_matching(&face.cmd_rx, WAIT_S, held_kept);
}

#[test]
fn the_face_publishes_its_scene_select_only_once_its_own_announcement_shows_the_homes_of_its_scenes() {
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    cluster.announce_homes(0);
    let settings = StubSettings::new(settings_of("ctl1"));
    let face = spawn_bridge_in_cluster(settings, StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || !mock.published_on(SCENES_CONFIG).is_empty(), QUIET), "the select waits for the announcement");
    cluster.announce_homes(1 << NEIGHBOUR);
    wait_for_any(&face.mock, SCENES_CONFIG);
}

fn channel_state() -> String {
    format!("{CLUSTER_ROOT}/ch/17/state")
}

fn scene_select_state() -> String {
    format!("{CLUSTER_ROOT}/scene_select/state")
}

#[test]
fn a_deleted_channel_and_an_emptied_scene_select_take_their_retained_state_with_them() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, &channel_state());
    wait_for_any(&face.mock, &scene_select_state());
    edit_node(&world, NEIGHBOUR, |node| {
        node.channels.clear();
        node.scenes.clear();
        node.info_set = Some(2);
    });
    wait_for_payload(&face.mock, CHANNEL_CONFIG, "");
    wait_for_payload(&face.mock, SCENES_CONFIG, "");
    wait_for_payload(&face.mock, &channel_state(), "");
    wait_for_payload(&face.mock, &scene_select_state(), "");
}

#[test]
fn a_retiring_face_clears_the_retained_state_of_what_it_retracts() {
    let world = two_node_world();
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, &channel_state());
    wait_for_any(&face.mock, &scene_select_state());
    cluster.set_face(ClusterFace::Off);
    wait_for_payload(&face.mock, CHANNEL_CONFIG, "");
    wait_for_payload(&face.mock, &channel_state(), "");
    wait_for_payload(&face.mock, &scene_select_state(), "");
}

const FLOOD_GAP: Duration = Duration::from_millis(50);
const FAR_CHANNEL: u8 = 7 * PER_NODE + 8;

struct Flood {
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Flood {
    fn of_lamp_states(face: &Harness) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (publisher, port, stopped) = (face.publisher.clone(), Arc::clone(&face.port), Arc::clone(&stop));
        let worker = std::thread::spawn(move || {
            let mut level = 1_u8;
            while !stopped.load(Ordering::Relaxed) {
                let _ = publisher.try_publish(BusChannel::Events, port.runtime_frame(OWN_LAMP, level));
                level = level % 200 + 1;
                std::thread::park_timeout(FLOOD_GAP);
            }
        });
        Self { stop, worker: Some(worker) }
    }
}

impl Drop for Flood {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[test]
fn a_channel_of_the_last_node_is_shown_while_lamp_states_keep_waking_the_face() {
    let world = two_node_world();
    edit(&world, |w| {
        let mut far = WorldNode::whole("ctl8");
        far.channels.insert(FAR_CHANNEL, record(FAR_CHANNEL, "Attic", 4));
        w.nodes.insert(7, far);
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let flood = Flood::of_lamp_states(&face);
    wait_for_any(&face.mock, &channel_config(FAR_CHANNEL));
    let woken = face.mock.published_on("dali/ctl1/a0/vl/3/state").len();
    drop(flood);
    assert!(woken >= 2, "{woken} lamp states were published while the pass ran");
}

#[test]
fn the_homes_are_stated_again_while_lamp_states_keep_waking_the_face() {
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    cluster.announce_homes(0);
    let settings = StubSettings::new(settings_of("ctl1"));
    let face = spawn_bridge_in_cluster(settings, StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    let _flood = Flood::of_lamp_states(&face);
    let neighbour_homes = |payload: &BusCommandPayload| {
        matches!(payload, BusCommandPayload::ClusterSceneSelectHomesCommand(stated) if stated.homes == 1 << NEIGHBOUR)
    };
    recv_command_matching(&face.cmd_rx, WAIT_S, neighbour_homes);
    recv_command_matching(&face.cmd_rx, WAIT_S, neighbour_homes);
}

#[test]
fn a_channel_deleted_while_no_face_held_it_loses_its_config_and_its_retained_state() {
    let world = two_node_world();
    edit(&world, |w| {
        w.nodes.get_mut(&NEIGHBOUR).expect("the neighbour").channels.clear();
        w.tombstones.insert(17, ClusterBirthMark { generation: 4, nonce: 0xdead_beef });
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, CHANNEL_CONFIG, "");
    wait_for_payload(&face.mock, &channel_state(), "");
    assert!(face.mock.published_on(&channel_state()).iter().all(|message| message.retain), "an empty retained message clears the topic");
}

#[test]
fn a_buried_channel_keeps_its_state_while_its_home_node_s_set_is_arriving_and_loses_it_once_the_set_is_whole() {
    let world = two_node_world();
    edit(&world, |w| {
        w.nodes.get_mut(&NEIGHBOUR).expect("the neighbour").channels.clear();
        w.tombstones.insert(17, ClusterBirthMark { generation: 4, nonce: 0xdead_beef });
        w.behind = 1 << NEIGHBOUR;
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, CHANNEL_CONFIG, "");
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || !mock.published_on(&channel_state()).is_empty(), QUIET), "the arriving set may still hold the channel");
    edit(&world, |w| {
        w.behind = 0;
        w.nodes.get_mut(&NEIGHBOUR).expect("the neighbour").info_set = Some(2);
    });
    wait_for_payload(&face.mock, &channel_state(), "");
}

#[test]
fn a_reborn_channel_keeps_the_state_its_number_shows_while_its_old_mark_is_buried() {
    let world = two_node_world();
    edit(&world, |w| {
        w.nodes.get_mut(&NEIGHBOUR).expect("the neighbour").channels.insert(17, record(17, "Downstairs", 5));
        w.tombstones.insert(17, ClusterBirthMark { generation: 4, nonce: 0xdead_beef });
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, CHANNEL_CONFIG, "");
    wait_for_any(&face.mock, "homeassistant/light/dali-cluster-00c0ffee/ch17_5_deadbeef/config");
    wait_for_any(&face.mock, &channel_state());
    let mock = Arc::clone(&face.mock);
    let cleared = move || mock.published_on(&channel_state()).iter().any(|message| message.payload.is_empty());
    assert!(remains_false_for(cleared, QUIET), "the live channel of that number owns the state topic");
}

#[test]
fn the_scene_select_states_none_once_the_refused_state_goes_through() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    face.mock.fail_next_publish_on(&scene_select_state());
    wait_for_any(&face.mock, SCENES_CONFIG);
    wait_for_payload(&face.mock, &scene_select_state(), "None");
    assert_eq!(face.mock.published_on(SCENES_CONFIG).len(), 1, "the config is not sent again for its state");
}

#[test]
fn a_channel_whose_publish_is_refused_is_tried_once_a_recheck_and_does_not_hold_the_next_one_back() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        node.channels.insert(18, record(18, "Upstairs", 4));
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    face.mock.refuse_payloads_on(CHANNEL_CONFIG);
    wait_for_any(&face.mock, &channel_config(18));
    let refused = MqttCounters::load(&face.counters.publish_failures_total);
    assert!(refused >= 1, "the refused channel was tried");
    let counters = Arc::clone(&face.counters);
    let paced = QUIET.as_millis() as u32 / dali2rust_mqtt_runtime::runtime::face::FACE_RECHECK_MS + 1;
    let hammered = move || MqttCounters::load(&counters.publish_failures_total) > refused + paced;
    assert!(remains_false_for(hammered, QUIET), "a refused publish waits one recheck");
    face.mock.accept_payloads();
    wait_for_any(&face.mock, CHANNEL_CONFIG);
}

#[test]
fn a_face_whose_own_offline_was_refused_states_it_again() {
    let world = two_node_world();
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &cluster_availability(), "online");
    wait_for_any(&face.mock, CHANNEL_CONFIG);
    face.mock.fail_next_publish_on(&cluster_availability());
    cluster.set_face(ClusterFace::Off);
    wait_for_payload(&face.mock, &cluster_availability(), "offline");
}

const OWN_SCENE: u8 = 2;

#[test]
fn a_face_in_doubt_keeps_its_emptied_scene_select_across_a_change_of_broker_settings() {
    let world = two_node_world();
    edit(&world, |w| {
        w.nodes.get_mut(&NEIGHBOUR).expect("the neighbour").scenes.clear();
        w.nodes.get_mut(&0).expect("the face").scenes.insert(OWN_SCENE, record(OWN_SCENE, "Morning", 2));
        w.behind = 1 << NEIGHBOUR;
    });
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, SCENES_CONFIG);
    edit(&world, |w| {
        w.nodes.remove(&NEIGHBOUR);
        w.behind = 0;
    });
    let retracted = |mock: &Arc<MockMqttClient>| {
        let mock = Arc::clone(mock);
        move || mock.published_on(SCENES_CONFIG).iter().any(|message| message.payload.is_empty())
    };
    assert!(remains_false_for(retracted(&face.mock), QUIET), "a forgotten node alone retracts nothing");
    cluster.hold_homes(1);
    edit_node(&world, 0, |node| node.scenes.clear());
    assert!(remains_false_for(retracted(&face.mock), QUIET), "a face in doubt holds the select");
    face.settings.set(HomeAssistantSettingsView { broker_username: "another".to_owned(), ..settings_of("ctl1") });
    wait_until({ let counters = Arc::clone(&face.counters); move || MqttCounters::load(&counters.connects_total) == 2 }, WAIT_S);
    assert!(remains_false_for(retracted(&face.mock), FIRST_PASS_HOLD + QUIET), "the doubt outlives the session");
}

const OWN_STATE: &str = "dali/ctl1/a0/vl/3/state";
const WAKES_SEEN: usize = 5;

fn said_on(mock: &MockMqttClient, topic: &str) -> Vec<(Vec<u8>, bool)> {
    mock.published_on(topic).into_iter().map(|m| (m.payload, m.retain)).collect()
}

#[test]
fn an_unmoved_unretained_channel_holds_through_lamp_wakes_and_a_retain_flip_states_it_once() {
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    let settings = StubSettings::new(HomeAssistantSettingsView { retain_state: false, ..settings_of("ctl1") });
    let face = spawn_bridge_in_cluster(Arc::clone(&settings), StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    wait_for_any(&face.mock, &channel_state());
    let _waking = Flood::of_lamp_states(&face);
    let mock = Arc::clone(&face.mock);
    wait_until(move || mock.published_on(OWN_STATE).len() >= WAKES_SEEN, WAIT_S);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || mock.published_on(&channel_state()).len() > 1, QUIET), "lamp wakes do not restate every channel");
    let unknown = br#"{"state":null}"#.to_vec();
    settings.set(settings_of("ctl1"));
    let mock = Arc::clone(&face.mock);
    wait_until(move || mock.published_on(&channel_state()).last().is_some_and(|m| m.retain), WAIT_S);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || mock.published_on(&channel_state()).len() > 2, QUIET));
    assert_eq!(said_on(&face.mock, &channel_state()), [(unknown.clone(), false), (unknown, true)], "the same state under another flag is news, once");
}

#[test]
fn a_retain_flip_on_a_quiet_cluster_states_every_channel_and_the_scene_select_once() {
    let world = two_node_world();
    let cluster = FakeCluster::new(0, &world, ClusterFace::Publishing);
    let settings = StubSettings::new(HomeAssistantSettingsView { retain_state: false, ..settings_of("ctl1") });
    let face = spawn_bridge_in_cluster(Arc::clone(&settings), StubHaReadPort::with_lamp(OWN_LAMP), cluster.ports());
    wait_for_any(&face.mock, &channel_state());
    wait_for_any(&face.mock, &scene_select_state());
    settings.set(settings_of("ctl1"));
    for topic in [channel_state(), scene_select_state()] {
        let mock = Arc::clone(&face.mock);
        wait_until(move || mock.published_on(&topic).last().is_some_and(|m| m.retain), WAIT_S);
    }
    let mock = Arc::clone(&face.mock);
    let restated = move || [channel_state(), scene_select_state()].iter().any(|topic| mock.published_on(topic).len() > 2);
    assert!(remains_false_for(restated, QUIET), "each is said once more, under the new flag");
}
