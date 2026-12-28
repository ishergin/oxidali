mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_views::ha::face::cluster_id;
use dali2rust_bus::{BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::msg::{
    AdapterSettingsChangedEvent, BusCommandPayload, ClusterSettingsChangedEvent, ClusterPlacementEntity as Placed, FixedText64, GroupChangedEvent,
    HaHome, InputDeviceChangedEvent, VirtualLampChangedEvent,
};
use dali2rust_domain::registry::{
    CapabilityFlagsView, ClusterIdentity, HaGroupView, HaInputInstanceView, HaInputView, HaLampView, HaSceneView,
    HomeAssistantSettingsView,
};
use dali2rust_mqtt_runtime::runtime::face::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
use dali2rust_mqtt_runtime::{MockMqttClient, PublishedMessage};
use dali2rust_platform::mqtt::MqttQos;
use dali2rust_test_support::{recv_command_matching, remains_false_for, try_recv_command_matching, wait_until};
use serde_json::Value;
use support::{enabled_settings, registry_event, runtime_frame, spawn_bridge, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(1);
const HOME: &str = "home";
const CONTROLLER_DEVICE: &str = "ctl1";
const LAMP: u8 = 3;
const GROUP: u8 = 5;
const PANEL: u8 = 2;
const PANEL_INSTANCES: u8 = 2;
const LAMP_CONFIG: &str = "homeassistant/light/ctl1/a0_vl_3/config";
const LAMP_STATE: &str = "dali/ctl1/a0/vl/3/state";
const LAMP_AVAILABILITY: &str = "dali/ctl1/a0/vl/3/availability";
const LAMP_COMMAND: &str = "dali/ctl1/a0/vl/3/set";
const CONTROLLER_AVAILABILITY: &str = "dali/ctl1/availability";
const GROUP_CONFIG: &str = "homeassistant/light/ctl1/a0_group_5/config";
const SELECT_CONFIG: &str = "homeassistant/select/ctl1/a0_scene_select/config";
const LAMP_COUNT: u8 = 64;
const PROOF: &str = "dali/ctl1/delivered";

fn cluster() -> ClusterIdentity {
    ClusterIdentity::named(HOME)
}

fn cluster_home() -> HaHome {
    HaHome::Cluster { tag: cluster().tag }
}

fn cluster_device() -> String {
    cluster_id(cluster().tag)
}

fn settings() -> HomeAssistantSettingsView {
    HomeAssistantSettingsView { expose_input_devices: true, ..enabled_settings() }
}

fn panel_configs() -> Vec<String> {
    (0..PANEL_INSTANCES).map(|instance| format!("homeassistant/event/ctl1/a0_in{PANEL}_{instance}/config")).collect()
}

fn world() -> Arc<StubHaReadPort> {
    let port = StubHaReadPort::with_lamp(LAMP);
    port.set_group(HaGroupView {
        group_id: GROUP,
        name: "Hall".to_owned(),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
        state: Default::default(),
    });
    port.set_scenes(vec![HaSceneView { scene_id: 1, name: "Evening".to_owned(), ha_select_enabled: true }]);
    port.set_button_device(PANEL, PANEL_INSTANCES);
    port
}

fn bridge(port: &Arc<StubHaReadPort>) -> Harness {
    spawn_bridge(StubSettings::new(settings()), Arc::clone(port))
}

fn on(mock: &MockMqttClient, topic: &str) -> Vec<PublishedMessage> {
    mock.published_on(topic)
}

fn device_of(message: &PublishedMessage) -> Option<String> {
    let config: Value = serde_json::from_slice(&message.payload).ok()?;
    config["device"]["identifiers"][0].as_str().map(str::to_owned)
}

fn ends_under(mock: &MockMqttClient, topic: &str, device: &str) -> bool {
    on(mock, topic).last().is_some_and(|last| device_of(last).as_deref() == Some(device))
}

fn wait_ends_under(mock: &Arc<MockMqttClient>, topics: &[String], device: &str) {
    let (mock, topics, device) = (Arc::clone(mock), topics.to_vec(), device.to_owned());
    wait_until(move || topics.iter().all(|topic| ends_under(&mock, topic, &device)), WAIT);
}

fn assert_moved(mock: &MockMqttClient, topic: &str, device: &str) {
    let sent = on(mock, topic);
    let shape: Vec<(bool, MqttQos, bool, Option<String>)> =
        sent.iter().map(|m| (m.payload.is_empty(), m.qos, m.retain, device_of(m))).collect();
    assert_eq!(
        shape,
        vec![(true, MqttQos::AtLeastOnce, true, None), (false, MqttQos::AtLeastOnce, true, Some(device.to_owned()))],
        "{topic}: an empty retained config, then the config under {device}"
    );
}

fn wait_for_moved(h: &Harness, entity: Placed, home: HaHome) {
    recv_command_matching(&h.cmd_rx, WAIT, |payload| {
        matches!(payload, BusCommandPayload::HomeAssistantDeviceMovedCommand(moved)
            if moved.adapter_id == 0 && moved.entity == entity && moved.home == Some(home))
    });
}

fn event(h: &Harness, frame: BusFrame) {
    assert_eq!(h.publisher.try_publish(BusChannel::Events, frame), PublishResult::Queued);
}

fn wake(h: &Harness, entity: Placed) {
    let frame = match entity {
        Placed::Lamp(lamp) => registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: lamp }),
        Placed::Group(group) => registry_event(GroupChangedEvent { adapter_id: 0, group_id: group }),
        Placed::InputDevice(short_address) => registry_event(InputDeviceChangedEvent { adapter_id: 0, short_address }),
        Placed::SceneSelect | Placed::NewEntities => {
            registry_event(AdapterSettingsChangedEvent { adapter_id: 0, name: FixedText64::default(), enabled: true })
        }
    };
    event(h, frame);
}

fn untouched(mock: &MockMqttClient, topics: &[&str]) {
    for topic in topics {
        assert!(on(mock, topic).iter().all(|m| !m.payload.is_empty()), "{topic} is never retracted by a move");
    }
}

fn move_there_and_back(entity: Placed, topics: &[String]) {
    let port = world();
    port.place(0, entity, Some(cluster()));
    let h = bridge(&port);
    wait_ends_under(&h.mock, topics, &cluster_device());
    wait_for_moved(&h, entity, cluster_home());
    topics.iter().for_each(|topic| assert_moved(&h.mock, topic, &cluster_device()));
    untouched(&h.mock, &[CONTROLLER_AVAILABILITY]);

    port.place(0, entity, None);
    port.record_delivered(0, entity, Some(cluster_home()));
    h.mock.clear();
    wake(&h, entity);
    wait_ends_under(&h.mock, topics, CONTROLLER_DEVICE);
    wait_for_moved(&h, entity, HaHome::Controller);
    topics.iter().for_each(|topic| assert_moved(&h.mock, topic, CONTROLLER_DEVICE));
}

#[test]
fn a_lamp_moves_to_the_cluster_device_and_back_keeping_its_own_topics() {
    let port = world();
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    let h = bridge(&port);
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], &cluster_device());
    assert_moved(&h.mock, LAMP_CONFIG, &cluster_device());
    let config: Value = serde_json::from_slice(&on(&h.mock, LAMP_CONFIG)[1].payload).expect("json");
    assert_eq!(config["unique_id"], "ctl1_a0_vl_3", "the entity keeps its identity");
    assert_eq!(config["command_topic"], LAMP_COMMAND);
    assert_eq!(config["state_topic"], LAMP_STATE);
    untouched(&h.mock, &[LAMP_STATE, LAMP_AVAILABILITY, CONTROLLER_AVAILABILITY]);

    h.mock.deliver(LAMP_COMMAND, br#"{"state":"ON","brightness":180}"#);
    recv_command_matching(&h.cmd_rx, WAIT, |payload| matches!(payload, BusCommandPayload::DaliSetTargetStateCommand(_)));
}

#[test]
fn a_lamp_goes_to_the_cluster_device_and_comes_back_through_the_same_unit() {
    move_there_and_back(Placed::Lamp(LAMP), &[LAMP_CONFIG.to_owned()]);
}

#[test]
fn a_group_goes_to_the_cluster_device_and_comes_back() {
    move_there_and_back(Placed::Group(GROUP), &[GROUP_CONFIG.to_owned()]);
}

#[test]
fn the_scene_select_goes_to_the_cluster_device_and_comes_back() {
    move_there_and_back(Placed::SceneSelect, &[SELECT_CONFIG.to_owned()]);
}

#[test]
fn every_entity_of_an_input_device_goes_to_the_cluster_device_and_comes_back() {
    move_there_and_back(Placed::InputDevice(PANEL), &panel_configs());
}

#[test]
fn a_node_outside_a_cluster_publishes_everything_under_the_controller_without_a_move() {
    let port = world();
    port.place(0, Placed::Lamp(LAMP), None);
    let h = bridge(&port);
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned(), GROUP_CONFIG.to_owned(), SELECT_CONFIG.to_owned()], CONTROLLER_DEVICE);
    let mock = Arc::clone(&h.mock);
    assert!(
        remains_false_for(move || mock.published().iter().any(|m| device_of(m).is_some_and(|d| d != CONTROLLER_DEVICE)), QUIET),
        "no config names another device"
    );
    assert!(on(&h.mock, LAMP_CONFIG).iter().all(|m| !m.payload.is_empty()), "nothing to move, nothing retracted");
}

#[test]
fn a_failed_config_between_the_two_halves_ends_published_under_the_new_device() {
    let port = world();
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    let h = bridge(&port);
    h.mock.refuse_payloads_on(LAMP_CONFIG);
    let mock = Arc::clone(&h.mock);
    wait_until(move || on(&mock, LAMP_CONFIG).iter().any(|m| m.payload.is_empty()), WAIT);
    let mock = Arc::clone(&h.mock);
    assert!(remains_false_for(move || on(&mock, LAMP_CONFIG).len() > 1, QUIET), "the second half is refused");
    h.mock.accept_payloads();
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], &cluster_device());
    wait_for_moved(&h, Placed::Lamp(LAMP), cluster_home());
}

#[test]
fn a_reconnect_between_the_two_halves_ends_published_under_the_new_device() {
    let port = world();
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    let h = bridge(&port);
    h.mock.refuse_payloads_on(LAMP_CONFIG);
    let mock = Arc::clone(&h.mock);
    wait_until(move || on(&mock, LAMP_CONFIG).iter().any(|m| m.payload.is_empty()), WAIT);
    let calls = h.mock.connect_calls();
    h.mock.set_connected(false);
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.connect_calls() > calls, WAIT);
    h.mock.accept_payloads();
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], &cluster_device());
    let configs: Vec<Option<String>> = on(&h.mock, LAMP_CONFIG).iter().filter(|m| !m.payload.is_empty()).map(device_of).collect();
    assert_eq!(configs, vec![Some(cluster_device())], "never published under the controller again");
    wait_for_moved(&h, Placed::Lamp(LAMP), cluster_home());
}

fn moved_ack(h: &Harness, within: Duration) -> bool {
    try_recv_command_matching(&h.cmd_rx, within, |payload| matches!(payload, BusCommandPayload::HomeAssistantDeviceMovedCommand(moved) if moved.home.is_some()))
        .is_some()
}

fn since(mock: &MockMqttClient, topic: &str, from: usize) -> Vec<PublishedMessage> {
    mock.published().into_iter().skip(from).filter(|m| m.topic == topic).collect()
}

#[test]
fn a_session_lost_right_after_the_pair_was_sent_moves_the_entity_again_in_the_next() {
    let port = world();
    port.record_delivered(0, Placed::Lamp(LAMP), Some(HaHome::Controller));
    let h = bridge(&port);
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], CONTROLLER_DEVICE);
    h.mock.hold_subacks();
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    h.mock.clear();
    wake(&h, Placed::Lamp(LAMP));
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.subscriptions().iter().any(|topic| topic == PROOF), WAIT);
    assert_moved(&h.mock, LAMP_CONFIG, &cluster_device());
    assert!(!moved_ack(&h, QUIET), "a pair the broker never answered for is not delivered");
    let (calls, from) = (h.mock.connect_calls(), h.mock.published().len());
    h.mock.set_connected(false);
    h.mock.release_subacks();
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.connect_calls() > calls, WAIT);
    let mock = Arc::clone(&h.mock);
    wait_until(move || since(&mock, LAMP_CONFIG, from).len() >= 2, WAIT);
    let again: Vec<(bool, Option<String>)> =
        since(&h.mock, LAMP_CONFIG, from).iter().map(|m| (m.payload.is_empty(), device_of(m))).collect();
    assert_eq!(again[..2], [(true, None), (false, Some(cluster_device()))], "the next session moves it again, never in place");
    wait_for_moved(&h, Placed::Lamp(LAMP), cluster_home());
}

fn reconnect(h: &Harness) {
    let calls = h.mock.connect_calls();
    h.mock.set_connected(false);
    h.mock.release_subacks();
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.connect_calls() > calls, WAIT);
}

fn moved_since(mock: &MockMqttClient, topic: &str, from: usize, device: &str) -> bool {
    let sent: Vec<(bool, Option<String>)> = since(mock, topic, from).iter().map(|m| (m.payload.is_empty(), device_of(m))).collect();
    let retracted = sent.iter().position(|(empty, _)| *empty);
    retracted.is_some_and(|at| sent[at..].iter().any(|(_, under)| under.as_deref() == Some(device)))
        && sent.last().and_then(|(_, under)| under.as_deref()) == Some(device)
        && sent.iter().take_while(|(empty, _)| !*empty).all(|(_, under)| under.as_deref() != Some(device))
}

fn wait_moved_since(mock: &Arc<MockMqttClient>, topic: &str, from: usize, device: &str) {
    let (mock, topic, device) = (Arc::clone(mock), topic.to_owned(), device.to_owned());
    wait_until(move || moved_since(&mock, &topic, from, &device), WAIT);
}

#[test]
fn a_device_wanted_back_between_the_two_halves_ends_published_not_retracted() {
    let port = world();
    let h = bridge(&port);
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], CONTROLLER_DEVICE);
    h.mock.refuse_payloads_on(LAMP_CONFIG);
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    wake(&h, Placed::Lamp(LAMP));
    let mock = Arc::clone(&h.mock);
    wait_until(move || on(&mock, LAMP_CONFIG).last().is_some_and(|m| m.payload.is_empty()), WAIT);
    port.place(0, Placed::Lamp(LAMP), None);
    wake(&h, Placed::Lamp(LAMP));
    h.mock.accept_payloads();
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], CONTROLLER_DEVICE);
    wait_for_moved(&h, Placed::Lamp(LAMP), HaHome::Controller);
}

#[test]
fn a_device_wanted_back_after_an_unproven_pair_moves_again_rather_than_in_place() {
    let port = world();
    let h = bridge(&port);
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], CONTROLLER_DEVICE);
    h.mock.hold_subacks();
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    wake(&h, Placed::Lamp(LAMP));
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.subscriptions().iter().any(|topic| topic == PROOF), WAIT);
    port.place(0, Placed::Lamp(LAMP), None);
    let from = h.mock.published().len();
    reconnect(&h);
    wait_moved_since(&h.mock, LAMP_CONFIG, from, CONTROLLER_DEVICE);
}

#[test]
fn an_input_device_whose_instances_change_mid_move_moves_every_remaining_instance() {
    let port = world();
    let instances = |numbers: &[u8]| HaInputView {
        short_address: PANEL,
        name: Some("Panel".to_owned()),
        ha_expose: true,
        instances: numbers.iter().map(|&instance_number| HaInputInstanceView { instance_number, instance_type: Some(1), own_switch: false }).collect(),
    };
    port.set_input_device(instances(&[0, 1, 2]));
    let topic = |instance: u8| format!("homeassistant/event/ctl1/a0_in{PANEL}_{instance}/config");
    let h = bridge(&port);
    wait_ends_under(&h.mock, &[topic(1), topic(2)], CONTROLLER_DEVICE);
    let from = h.mock.published().len();
    h.mock.refuse_payloads_on(&topic(1));
    port.place(0, Placed::InputDevice(PANEL), Some(cluster()));
    wake(&h, Placed::InputDevice(PANEL));
    let (mock, retracted) = (Arc::clone(&h.mock), topic(1));
    wait_until(move || since(&mock, &retracted, from).iter().any(|m| m.payload.is_empty()), WAIT);
    port.set_input_device(instances(&[1, 2]));
    h.mock.accept_payloads();
    for instance in [1, 2] {
        wait_moved_since(&h.mock, &topic(instance), from, &cluster_device());
    }
}

#[test]
fn a_state_committed_while_its_lamp_moves_is_published_on_its_own_topic() {
    let port = world();
    port.record_delivered(0, Placed::Lamp(LAMP), None);
    port.hold_placement(true);
    let h = bridge(&port);
    h.mock.refuse_payloads_on(LAMP_CONFIG);
    port.hold_placement(false);
    event(&h, registry_event(ClusterSettingsChangedEvent { enabled: true }));
    let mock = Arc::clone(&h.mock);
    wait_until(move || on(&mock, LAMP_CONFIG).iter().any(|m| m.payload.is_empty()), WAIT);
    assert!(on(&h.mock, LAMP_CONFIG).iter().all(|m| m.payload.is_empty()), "the lamp is between the halves of its move");
    event(&h, runtime_frame(LAMP, 77));
    let mock = Arc::clone(&h.mock);
    wait_until(move || on(&mock, LAMP_STATE).iter().any(|m| String::from_utf8_lossy(&m.payload).contains("77")), WAIT);
    assert!(on(&h.mock, LAMP_AVAILABILITY).is_empty(), "availability goes out with the config, once");
    h.mock.accept_payloads();
    wait_ends_under(&h.mock, &[LAMP_CONFIG.to_owned()], CONTROLLER_DEVICE);
    assert_eq!(on(&h.mock, LAMP_AVAILABILITY).len(), 1);
}

#[test]
fn a_held_placement_publishes_nothing_until_it_is_read() {
    let port = world();
    port.place(0, Placed::Lamp(LAMP), Some(cluster()));
    port.hold_placement(true);
    let h = bridge(&port);
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT);
    let mock = Arc::clone(&h.mock);
    let configs = move || mock.published().iter().any(|m| m.topic.starts_with("homeassistant/"));
    assert!(remains_false_for(configs, QUIET), "an unread placement publishes nothing");
    port.hold_placement(false);
    event(&h, registry_event(ClusterSettingsChangedEvent { enabled: true }));
    let all = [LAMP_CONFIG.to_owned(), GROUP_CONFIG.to_owned(), SELECT_CONFIG.to_owned()];
    wait_ends_under(&h.mock, &all[..1], &cluster_device());
    wait_ends_under(&h.mock, &all[1..], CONTROLLER_DEVICE);
    assert_moved(&h.mock, LAMP_CONFIG, &cluster_device());
}

fn lamp_config(lamp: u8) -> String {
    format!("homeassistant/light/ctl1/a0_vl_{lamp}/config")
}

fn moved_messages(mock: &MockMqttClient) -> usize {
    mock.published().iter().filter(|m| m.topic.starts_with("homeassistant/light/ctl1/a0_vl_")).count()
}

#[test]
fn moving_every_lamp_at_once_stays_within_the_named_rate_and_burst() {
    let port = world();
    for lamp in 0..LAMP_COUNT {
        port.set_lamp(HaLampView {
            virtual_lamp_id: lamp,
            name: format!("Lamp {lamp}"),
            ha_entity_enabled: true,
            capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
            color_temperature_range: None,
            unreachable: false,
        });
        port.place(0, Placed::Lamp(lamp), Some(cluster()));
    }
    let started = Instant::now();
    let h = bridge(&port);
    let topics: Vec<String> = (0..LAMP_COUNT).map(lamp_config).collect();
    let (mock, ends) = (Arc::clone(&h.mock), topics.clone());
    wait_until(
        move || {
            let ceiling = f64::from(FACE_PUBLISH_BURST) + started.elapsed().as_secs_f64() * f64::from(FACE_PUBLISH_RATE_PER_S);
            let count = moved_messages(&mock);
            assert!(count as f64 <= ceiling, "{count} move publishes by {:?}, ceiling {ceiling}", started.elapsed());
            ends.iter().all(|topic| ends_under(&mock, topic, &cluster_device()))
        },
        Duration::from_secs(20),
    );
    topics.iter().for_each(|topic| assert_moved(&h.mock, topic, &cluster_device()));
}
