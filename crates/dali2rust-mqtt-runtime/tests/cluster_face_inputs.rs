mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_api::http::cluster_info_state::ClusterInfoSource;
use dali2rust_bus::BusChannel;
use dali2rust_contracts::msg::{ClusterInputEventObservedEvent, InputDeviceChangedEvent, InputEventKind};
use dali2rust_domain::dali::dev103::event::instance_type::{GENERAL_PURPOSE_SENSOR, OCCUPANCY, PUSH_BUTTON};
use dali2rust_domain::registry::{ClusterFace, HomeAssistantSettingsView};
use dali2rust_mqtt_runtime::runtime::face::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
use dali2rust_mqtt_runtime::MockMqttClient;
use dali2rust_test_support::{remains_false_for, wait_until};
use serde_json::Value;
use support::cluster::{edit, edit_node, shared_world, FakeCluster, SharedWorld, WorldInputDevice, WorldInputs, WorldNode, CLUSTER_ROOT};
use support::{button_press_frame, enabled_settings, registry_event, spawn_bridge_in_cluster, Harness, StubHaReadPort, StubSettings};

const WAIT_S: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(2);
const NEIGHBOUR: u8 = 1;
const PANEL: (u8, u8) = (0, 3);
const OWN_PANEL: (u8, u8) = (0, 5);
const NEIGHBOUR_BUTTON: &str = "homeassistant/event/ctl2/a0_in3_0/config";
const NEIGHBOUR_OCCUPANCY: &str = "homeassistant/binary_sensor/ctl2/a0_in3_1/config";
const OWN_BUTTON: &str = "homeassistant/event/ctl1/a0_in5_0/config";
const OWN_LAMP: u8 = 3;
const BEYOND_MARKS: u8 = 32;
const FIRST_PASS_HOLD: Duration = Duration::from_millis(dali2rust_mqtt_runtime::runtime::face::FACE_FIRST_PASS_HOLD_MS as u64);

fn neighbour_state() -> String {
    format!("{CLUSTER_ROOT}/n1/a0/in/3/0/state")
}

fn inputs_availability(node: u8) -> String {
    format!("{CLUSTER_ROOT}/n{node}/in/availability")
}

fn settings_of(controller_id: &str) -> HomeAssistantSettingsView {
    HomeAssistantSettingsView { controller_id: controller_id.to_owned(), show_cluster: true, expose_input_devices: true, ..enabled_settings() }
}

fn inputs_of(devices: &[((u8, u8), WorldInputDevice)]) -> WorldInputs {
    let mut inputs = WorldInputs::whole();
    inputs.devices.extend(devices.iter().cloned());
    inputs
}

fn two_node_world() -> SharedWorld {
    let world = shared_world();
    edit(&world, |w| {
        let mut own = WorldNode::whole("ctl1");
        own.inputs = Some(inputs_of(&[(OWN_PANEL, WorldInputDevice::named("Door", &[(0, PUSH_BUTTON)]))]));
        let mut neighbour = WorldNode::whole("ctl2");
        neighbour.inputs = Some(inputs_of(&[(PANEL, WorldInputDevice::named("Hall", &[(0, PUSH_BUTTON), (1, OCCUPANCY)]))]));
        w.nodes.insert(0, own);
        w.nodes.insert(NEIGHBOUR, neighbour);
    });
    world
}

fn node_bridge(node: u8, controller_id: &str, world: &SharedWorld, face: ClusterFace) -> (Harness, Arc<FakeCluster>) {
    bridge_sharing(node, controller_id, world, face, true)
}

fn bridge_sharing(node: u8, controller_id: &str, world: &SharedWorld, face: ClusterFace, shares: bool) -> (Harness, Arc<FakeCluster>) {
    let cluster = FakeCluster::new(node, world, face);
    cluster.set_shares_inputs(shares);
    let settings = StubSettings::new(settings_of(controller_id));
    let read_port = StubHaReadPort::with_lamp(OWN_LAMP);
    read_port.set_button_device(OWN_PANEL.1, 1);
    let harness = spawn_bridge_in_cluster(settings, read_port, cluster.ports());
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

fn wait_for_device(mock: &Arc<MockMqttClient>, topic: &str, identifier: &str) {
    let (mock, topic, identifier) = (Arc::clone(mock), topic.to_owned(), identifier.to_owned());
    wait_until(move || json_on(&mock, &topic)["device"]["identifiers"][0] == identifier.as_str(), WAIT_S);
}

fn stays_silent(mock: &Arc<MockMqttClient>, topic: &str) -> bool {
    let (mock, topic) = (Arc::clone(mock), topic.to_owned());
    remains_false_for(move || !mock.published_on(&topic).is_empty(), QUIET)
}

fn stays_silent_after(mock: &Arc<MockMqttClient>, topic: &str, count: usize) -> bool {
    let (mock, topic) = (Arc::clone(mock), topic.to_owned());
    remains_false_for(move || mock.published_on(&topic).len() > count, QUIET)
}

fn neighbour_press(instance: Option<u8>) -> ClusterInputEventObservedEvent {
    ClusterInputEventObservedEvent {
        node: NEIGHBOUR,
        registry_adapter_id: PANEL.0,
        short_address: PANEL.1,
        instance_number: instance,
        instance_type: Some(PUSH_BUTTON),
        instance_groups: [None; 3],
        scheme: 2,
        event_info: 2,
        typed: InputEventKind::Button,
        typed_value: 2,
        received_at_mono_ms: 1,
    }
}

#[test]
fn the_face_publishes_a_neighbour_s_instance_under_the_neighbour_s_own_identity() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    let config = json_on(&face.mock, NEIGHBOUR_BUTTON);
    assert_eq!(config["unique_id"], "ctl2_a0_in3_0");
    assert_eq!(config["state_topic"], neighbour_state());
    assert_eq!(config["device"]["identifiers"][0], "dali-cluster-00c0ffee");
    assert!(config.get("availability_topic").is_none(), "the face's entity follows its availability list");
    wait_for_any(&face.mock, NEIGHBOUR_OCCUPANCY);
    assert_eq!(json_on(&face.mock, NEIGHBOUR_OCCUPANCY)["device_class"], "occupancy");
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
}

#[test]
fn the_face_s_own_instance_keeps_its_own_topic_and_is_never_published_on_the_node_s_device() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, OWN_BUTTON);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || mock.published_on(OWN_BUTTON).len() > 1, QUIET), "one entity, one config");
    let config = json_on(&face.mock, OWN_BUTTON);
    assert_eq!(config["unique_id"], "ctl1_a0_in5_0");
    assert_eq!(config["device"]["identifiers"][0], "dali-cluster-00c0ffee");
    wait_for_payload(&face.mock, &inputs_availability(0), "online");
}

#[test]
fn a_face_that_does_not_share_keeps_its_own_instance_on_its_own_device_and_still_shows_its_neighbours() {
    let world = two_node_world();
    let (face, _) = bridge_sharing(0, "ctl1", &world, ClusterFace::Publishing, false);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    wait_for_device(&face.mock, OWN_BUTTON, "ctl1");
    wait_for_payload(&face.mock, &inputs_availability(0), "offline");
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || json_on(&mock, OWN_BUTTON)["device"]["identifiers"][0] == "dali-cluster-00c0ffee", QUIET));
}

#[test]
fn a_face_that_stops_sharing_takes_its_own_instance_back_to_its_own_device() {
    let world = two_node_world();
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_device(&face.mock, OWN_BUTTON, "dali-cluster-00c0ffee");
    cluster.set_shares_inputs(false);
    wait_for_device(&face.mock, OWN_BUTTON, "ctl1");
    wait_for_payload(&face.mock, &inputs_availability(0), "offline");
    cluster.set_shares_inputs(true);
    wait_for_device(&face.mock, OWN_BUTTON, "dali-cluster-00c0ffee");
}

#[test]
fn a_change_of_the_face_s_own_input_device_reaches_its_entity_on_the_cluster_device() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_device(&face.mock, OWN_BUTTON, "dali-cluster-00c0ffee");
    edit_node(&world, 0, |node| node.inputs = Some(inputs_of(&[(OWN_PANEL, WorldInputDevice::named("Gate", &[(0, PUSH_BUTTON)]))])));
    let changed = InputDeviceChangedEvent { adapter_id: OWN_PANEL.0, short_address: OWN_PANEL.1 };
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(changed));
    let mock = Arc::clone(&face.mock);
    wait_until(move || json_on(&mock, OWN_BUTTON)["name"] == "Gate 0", WAIT_S);
}

#[test]
fn an_instance_is_published_only_when_its_device_is_an_entity_and_its_type_has_a_component() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        let mut hidden = WorldInputDevice::named("Hall", &[(0, PUSH_BUTTON)]);
        hidden.ha_entity = false;
        node.inputs = Some(inputs_of(&[(PANEL, hidden), ((0, 4), WorldInputDevice::named("Probe", &[(0, GENERAL_PURPOSE_SENSOR)]))]));
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
    wait_for_any(&face.mock, OWN_BUTTON);
    let configs = |mock: &MockMqttClient| mock.published().iter().filter(|m| m.topic.contains("/ctl2/a0_in")).count();
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || configs(&mock) > 0, QUIET), "neither a hidden device nor a type without a component is shown");
}

#[test]
fn an_instance_numbered_beyond_what_the_face_marks_gets_no_entity() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| node.inputs = Some(inputs_of(&[(PANEL, WorldInputDevice::named("Hall", &[(0, PUSH_BUTTON), (BEYOND_MARKS, PUSH_BUTTON)]))])));
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    let beyond = format!("homeassistant/event/ctl2/a0_in3_{BEYOND_MARKS}/config");
    assert!(stays_silent(&face.mock, &beyond), "an instance the face cannot mark would be republished every pass");
}

#[test]
fn a_stale_neighbour_s_instances_get_no_config_and_are_unavailable() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| node.inputs.as_mut().unwrap().source = ClusterInfoSource::Stale);
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "offline");
    assert!(stays_silent(&face.mock, NEIGHBOUR_BUTTON), "a stale node's own discovery may hold the topic");
}

#[test]
fn a_silent_neighbour_s_instances_go_unavailable_and_keep_their_entity() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
    edit_node(&world, NEIGHBOUR, |node| node.inputs.as_mut().unwrap().source = ClusterInfoSource::Stale);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "offline");
    edit_node(&world, NEIGHBOUR, |node| node.inputs = None);
    let mock = Arc::clone(&face.mock);
    assert!(remains_false_for(move || last_on(&mock, NEIGHBOUR_BUTTON).as_deref() == Some(""), QUIET), "stale is not deleted");
}

#[test]
fn an_instance_or_a_device_the_next_whole_set_drops_is_retracted() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_OCCUPANCY);
    edit_node(&world, NEIGHBOUR, |node| {
        node.inputs = Some(WorldInputs { set: Some(2), ..inputs_of(&[(PANEL, WorldInputDevice::named("Hall", &[(0, PUSH_BUTTON)]))]) });
    });
    wait_for_payload(&face.mock, NEIGHBOUR_OCCUPANCY, "");
    assert_eq!(face.mock.published_on(NEIGHBOUR_BUTTON).len(), 1, "the instance it keeps is not published again");
    edit_node(&world, NEIGHBOUR, |node| node.inputs = Some(WorldInputs { set: Some(3), ..inputs_of(&[]) }));
    wait_for_payload(&face.mock, NEIGHBOUR_BUTTON, "");
}

#[test]
fn a_neighbour_that_renames_its_controller_moves_its_instances_and_leaves_no_copy() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    edit_node(&world, NEIGHBOUR, |node| node.controller_id = "ctl9".to_owned());
    wait_for_any(&face.mock, "homeassistant/event/ctl9/a0_in3_0/config");
    wait_for_payload(&face.mock, NEIGHBOUR_BUTTON, "");
}

#[test]
fn a_device_a_renamed_neighbour_drops_is_retracted_under_the_name_it_was_shown_under() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    wait_for_any(&face.mock, NEIGHBOUR_OCCUPANCY);
    edit_node(&world, NEIGHBOUR, |node| {
        node.controller_id = "ctl9".to_owned();
        node.inputs = Some(inputs_of(&[((0, 4), WorldInputDevice::named("Porch", &[(0, PUSH_BUTTON)]))]));
    });
    wait_for_any(&face.mock, "homeassistant/event/ctl9/a0_in4_0/config");
    wait_for_payload(&face.mock, NEIGHBOUR_BUTTON, "");
    wait_for_payload(&face.mock, NEIGHBOUR_OCCUPANCY, "");
    assert!(face.mock.published_on("homeassistant/event/ctl9/a0_in3_0/config").is_empty(), "the new name never held the dropped device");
}

#[test]
fn a_neighbour_whose_owner_is_unknown_is_unavailable_and_keeps_its_entities() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
    edit_node(&world, NEIGHBOUR, |node| node.controller_id = String::new());
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "offline");
    edit_node(&world, NEIGHBOUR, |node| node.controller_id = "ctl2".to_owned());
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
    assert!(stays_silent_after(&face.mock, NEIGHBOUR_BUTTON, 1), "the entity it kept is neither retracted nor republished");
}

#[test]
fn presses_of_an_instance_the_face_does_not_show_reread_the_node_once() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        let mut hidden = WorldInputDevice::named("Hall", &[(0, PUSH_BUTTON)]);
        hidden.ha_entity = false;
        node.inputs = Some(inputs_of(&[(PANEL, hidden)]));
    });
    let (face, cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
    wait_for_any(&face.mock, OWN_BUTTON);
    let swept = Arc::clone(&cluster);
    wait_until(move || swept.input_list_ends(NEIGHBOUR) == 1, WAIT_S);
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(neighbour_press(Some(0))));
    let rescanned = Arc::clone(&cluster);
    wait_until(move || rescanned.input_list_ends(NEIGHBOUR) == 2, WAIT_S);
    let after = cluster.input_device_reads();
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(neighbour_press(Some(0))));
    let rereads = Arc::clone(&cluster);
    assert!(remains_false_for(move || rereads.input_device_reads() > after, QUIET), "a press the face cannot show does not reread the node again");
}

#[test]
fn a_neighbour_s_press_is_published_on_the_topic_its_discovery_names() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(neighbour_press(None)));
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(neighbour_press(Some(0))));
    wait_for_payload(&face.mock, &neighbour_state(), r#"{"event_type":"short_press"}"#);
    let published = face.mock.published_on(&neighbour_state());
    assert_eq!(published.len(), 1, "an event that names no instance has no entity");
    assert!(!published[0].retain, "a press is never retained");
}

#[test]
fn a_press_of_a_shown_instance_is_not_published_once_its_node_goes_stale() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_any(&face.mock, NEIGHBOUR_BUTTON);
    edit_node(&world, NEIGHBOUR, |node| node.inputs.as_mut().unwrap().source = ClusterInfoSource::Stale);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "offline");
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(neighbour_press(Some(0))));
    assert!(stays_silent(&face.mock, &neighbour_state()), "an unavailable node's entity gets no event");
}

#[test]
fn a_press_of_an_instance_the_face_does_not_show_is_not_published_on_a_shown_node() {
    let world = two_node_world();
    edit_node(&world, NEIGHBOUR, |node| {
        let mut hidden = WorldInputDevice::named("Hall", &[(0, PUSH_BUTTON)]);
        hidden.ha_entity = false;
        node.inputs = Some(inputs_of(&[(PANEL, hidden)]));
    });
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_payload(&face.mock, &inputs_availability(NEIGHBOUR), "online");
    wait_for_any(&face.mock, OWN_BUTTON);
    let _ = face.publisher.try_publish(BusChannel::Events, registry_event(neighbour_press(Some(0))));
    assert!(stays_silent(&face.mock, &neighbour_state()), "an instance without an entity has no state topic");
}

#[test]
fn a_press_on_the_face_s_own_panel_goes_to_the_face_s_topic_only() {
    let world = two_node_world();
    let (face, _) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    wait_for_device(&face.mock, OWN_BUTTON, "dali-cluster-00c0ffee");
    let _ = face.publisher.try_publish(BusChannel::Events, button_press_frame(OWN_PANEL.1, 0));
    wait_for_payload(&face.mock, &format!("{CLUSTER_ROOT}/n0/a0/in/5/0/state"), r#"{"event_type":"short_press"}"#);
    assert!(face.mock.published_on("dali/ctl1/a0/in/5/0/state").is_empty(), "the node's own topic has no entity behind it");
}

#[test]
fn a_withdrawn_node_that_shares_publishes_nothing_of_its_input_devices() {
    let world = two_node_world();
    let (withdrawn, _) = node_bridge(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    wait_for_payload(&withdrawn.mock, "homeassistant/select/ctl1/a0_scene_select/config", "");
    let _ = withdrawn.publisher.try_publish(BusChannel::Events, button_press_frame(OWN_PANEL.1, 0));
    assert!(stays_silent(&withdrawn.mock, "dali/ctl1/a0/in/5/0/state"), "the face publishes the press it hears from the cluster");
    assert!(withdrawn.mock.published_on(OWN_BUTTON).is_empty(), "the face owns the entity");
}

#[test]
fn a_withdrawn_node_that_does_not_share_keeps_its_own_input_devices() {
    let world = two_node_world();
    let (withdrawn, _) = bridge_sharing(0, "ctl1", &world, ClusterFace::Elsewhere { node: NEIGHBOUR }, false);
    wait_for_device(&withdrawn.mock, OWN_BUTTON, "ctl1");
    let _ = withdrawn.publisher.try_publish(BusChannel::Events, button_press_frame(OWN_PANEL.1, 0));
    wait_for_payload(&withdrawn.mock, "dali/ctl1/a0/in/5/0/state", r#"{"event_type":"short_press"}"#);
}

#[test]
fn a_device_beyond_what_the_cluster_carries_stays_on_the_node_s_own_device() {
    const BEYOND: u8 = 40;
    let world = two_node_world();
    edit_node(&world, 0, |node| {
        let carried = (0..=BEYOND).map(|short| ((0, short), WorldInputDevice::named("Panel", &[(0, PUSH_BUTTON)])));
        node.inputs.as_mut().unwrap().devices.extend(carried);
    });
    let cluster = FakeCluster::new(0, &world, ClusterFace::Elsewhere { node: NEIGHBOUR });
    let read_port = StubHaReadPort::with_lamp(OWN_LAMP);
    read_port.set_button_device(OWN_PANEL.1, 1);
    read_port.set_button_device(BEYOND, 1);
    let withdrawn = spawn_bridge_in_cluster(StubSettings::new(settings_of("ctl1")), read_port, cluster.ports());
    wait_for_device(&withdrawn.mock, &format!("homeassistant/event/ctl1/a0_in{BEYOND}_0/config"), "ctl1");
    assert!(withdrawn.mock.published_on(OWN_BUTTON).is_empty(), "a carried device belongs to the face");
}

#[test]
fn a_face_that_moves_publishes_the_same_input_discovery_bytes_from_the_new_node() {
    let world = two_node_world();
    let (a, a_cluster) = node_bridge(0, "ctl1", &world, ClusterFace::Publishing);
    let (b, b_cluster) = node_bridge(NEIGHBOUR, "ctl2", &world, ClusterFace::Elsewhere { node: 0 });
    wait_for_any(&a.mock, NEIGHBOUR_OCCUPANCY);
    wait_for_device(&a.mock, OWN_BUTTON, "dali-cluster-00c0ffee");
    a_cluster.set_face(ClusterFace::Elsewhere { node: NEIGHBOUR });
    b_cluster.set_face(ClusterFace::Publishing);
    for topic in [NEIGHBOUR_BUTTON, NEIGHBOUR_OCCUPANCY, OWN_BUTTON] {
        wait_for_any(&b.mock, topic);
        assert_eq!(last_on(&a.mock, topic), last_on(&b.mock, topic), "{topic}");
    }
}

#[test]
fn the_face_s_input_publishes_stay_within_the_named_rate_and_burst() {
    let world = shared_world();
    edit(&world, |w| {
        for node in 0..8_u8 {
            let mut held = WorldNode { info_set: None, ..WorldNode::whole(&format!("ctl{node}")) };
            let devices = (0..32_u8).map(|short| ((0, short), WorldInputDevice::named("Panel", &[(0, PUSH_BUTTON), (1, OCCUPANCY)])));
            held.inputs = Some(inputs_of(&devices.collect::<Vec<_>>()));
            w.nodes.insert(node, held);
        }
    });
    let spawned = Instant::now();
    let (face, _) = node_bridge(0, "ctl0", &world, ClusterFace::Publishing);
    let paced = |mock: &MockMqttClient| mock.published().iter().filter(|m| m.topic.contains("_in") || m.topic.ends_with("/in/availability")).count();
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
    assert_eq!(face.counters.publish_failures_total.load(Ordering::Relaxed), 0, "every paced publish reached the client");
}
