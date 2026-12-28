mod support;

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::msg::{
    BusEventPayload, ColorMode, ColorValue, GroupChangedEvent, GroupMatrixChangedEvent,
    InputDeviceChangedEvent, LightSetpoint, OperationWorkerSignal, PhysicalDeviceChangedEvent,
    SceneChangedEvent, VirtualLampChangedEvent,
};
use dali2rust_domain::registry::{
    CapabilityFlagsView, ClusterFace, ColorTemperatureRangeView, HaGroupStateView, HaGroupView, HaInputInstanceView, HaInputView,
    HaLampView, HaSceneView, HomeAssistantSettingsView,
};
use dali2rust_mqtt_runtime::{MqttCounters, PublishedMessage};
use dali2rust_platform::mqtt::MqttQos;
use dali2rust_test_support::{recv_event_matching, remains_false_for};
use support::cluster::{edit, record, shared_world, FakeCluster, SharedWorld, WorldNode};
use support::{
    absence_frame, button_press_frame, commit_frame, enabled_settings, registry_event,
    runtime_frame, spawn_bridge, spawn_bridge_for_adapters, spawn_bridge_in_cluster, Harness, StubHaReadPort, StubSettings,
};

const WAIT: Duration = Duration::from_secs(8);
const LAMP_IDS: u8 = 5;
const GROUP_IDS: u8 = 10;
const BOUND_SHORT: u8 = 7;
const PANEL: u8 = 0;
const HIDDEN_PANEL: u8 = 1;
const DOORBELL: u8 = 2;
const STRIP: u8 = 0;
const PORCH: u8 = 2;
const SHELF: u8 = 3;
const DESK: u8 = 4;
const NIGHT: u8 = 4;
const SECOND_ADAPTER: u8 = 1;
const ADAPTER_COUNT: u8 = 2;
const SMALL_ID_SPAN: u8 = 2;
const SMALL_GROUP: u8 = 1;
const MANUAL_RUN: u64 = 77;
const DOORBELL_STATE: &str = "dali/ctl1/a0/in/2/0/state";
const PANEL_STATE: &str = "dali/ctl1/a0/in/0/0/state";
const SELECT_STATE: &str = "dali/ctl1/a0/scene_select/state";
const HALL_STATE: &str = "dali/ctl1/a0/group/5/state";
const HALL_CONFIG: &str = "homeassistant/light/ctl1/a0_group_5/config";
const LAMP_STATE: &str = "dali/ctl1/a0/vl/1/state";
const LAMP_AVAILABILITY: &str = "dali/ctl1/a0/vl/1/availability";
const SHELF_STATE: &str = "dali/ctl1/a0/vl/3/state";
const STRIP_STATE: &str = "dali/ctl1/a0/vl/0/state";
const SEEDED_LEVEL: u8 = 30;
const SECOND_ADAPTER_SEEDED_LEVEL: u8 = 31;
const HALL_LEVEL: u8 = 42;
const DESK_STATE: &str = "dali/ctl1/a0/vl/4/state";
const PORCH_CONFIG: &str = "homeassistant/light/ctl1/a0_vl_2/config";
const DESK_CONFIG: &str = "homeassistant/light/ctl1/a0_vl_4/config";
const SHELF_AVAILABILITY: &str = "dali/ctl1/a0/vl/3/availability";
const SECOND_ADAPTER_GROUP_STATE: &str = "dali/ctl1/a1/group/1/state";
const SECOND_ADAPTER_LAMP_STATE: &str = "dali/ctl1/a1/vl/1/state";
const STANDING_READS: u32 = 5;
const FACE_CHANNEL: u8 = 17;
const FACE_SCENE: u8 = 20;
const COUNTERS_LINE: &str = "## counters:";
const CLUSTER_DEVICE: &str = "dali-cluster-00c0ffee";
const FACE_CHANNEL_CONFIG: &str = "homeassistant/light/dali-cluster-00c0ffee/ch17_4_deadbeef/config";
const EMPTY_PAYLOAD: &str = "<empty>";
const FRESH_SESSION: &str = "## a fresh session announces everything";
const RECONNECT: &str = "## a reconnect retracts the lamp again in the fresh session";
const VACANCY_LINE: &str = "q1 retained dali/dali-cluster-00c0ffee/availability offline";
const RETAINED_GOLDEN: &str = include_str!("golden/ha_wire_retained.txt");
const UNRETAINED_GOLDEN: &str = include_str!("golden/ha_wire_unretained.txt");
const HIDDEN_INPUTS_GOLDEN: &str = include_str!("golden/ha_wire_hidden_inputs.txt");
const TWO_ADAPTERS_GOLDEN: &str = include_str!("golden/ha_wire_two_adapters.txt");

#[test]
fn every_publish_keeps_its_topic_payload_qos_retain_and_order_when_everything_is_retained() {
    let settings = HomeAssistantSettingsView {
        expose_input_devices: true,
        ..enabled_settings()
    };
    assert_matches_golden("ha_wire_retained", &record_session(settings, spawn_bridge), RETAINED_GOLDEN);
}

fn retained_settings() -> HomeAssistantSettingsView {
    HomeAssistantSettingsView { expose_input_devices: true, ..enabled_settings() }
}

fn spawn_in_cluster(face: ClusterFace) -> (Arc<FakeCluster>, impl FnOnce(Arc<StubSettings>, Arc<StubHaReadPort>) -> Harness) {
    let cluster = FakeCluster::new(0, &channel_world(), face);
    let ports = cluster.ports();
    (cluster, move |settings, port| spawn_bridge_in_cluster(settings, port, ports))
}

fn channel_world() -> SharedWorld {
    let world = shared_world();
    edit(&world, |w| {
        let mut neighbour = WorldNode::whole("ctl2");
        neighbour.channels.insert(FACE_CHANNEL, record(FACE_CHANNEL, "Downstairs", 4));
        neighbour.scenes.insert(FACE_SCENE, record(FACE_SCENE, "Evening", 2));
        w.nodes.insert(0, WorldNode::whole("ctl1"));
        w.nodes.insert(1, neighbour);
    });
    world
}

fn face_settings() -> HomeAssistantSettingsView {
    HomeAssistantSettingsView { show_cluster: true, ..retained_settings() }
}

fn own_lines(recorded: &str) -> String {
    let own = |line: &&str| !line.contains(CLUSTER_DEVICE) && !line.starts_with(COUNTERS_LINE);
    recorded.lines().filter(own).map(|line| format!("{line}\n")).collect()
}

fn cluster_lines(recorded: &str) -> Vec<(&str, &str)> {
    let mut section = "";
    let mut lines = Vec::new();
    for line in recorded.lines() {
        if line.starts_with("## ") {
            section = line;
        } else if line.contains(CLUSTER_DEVICE) {
            lines.push((section, line));
        }
    }
    lines
}

fn assert_matches_own_golden(recorded: &str) {
    assert_matches_golden("ha_wire_retained", &own_lines(recorded), &own_lines(RETAINED_GOLDEN));
}

#[test]
fn a_node_beside_a_face_publishes_what_it_publishes_without_a_cluster() {
    let (_cluster, spawn) = spawn_in_cluster(ClusterFace::Elsewhere { node: 1 });
    assert_matches_golden("ha_wire_retained", &record_session(retained_settings(), spawn), RETAINED_GOLDEN);
    let (_cluster, spawn) = spawn_in_cluster(ClusterFace::FellSilent { node: 1 });
    let recorded = record_session(retained_settings(), spawn);
    assert_matches_own_golden(&recorded);
    let stated = [(FRESH_SESSION, VACANCY_LINE), (RECONNECT, VACANCY_LINE)];
    assert_eq!(cluster_lines(&recorded), stated, "a node beside a silent face states only the cluster's offline, once a session");
}

#[test]
fn a_face_that_comes_and_goes_changes_nothing_a_node_publishes() {
    let (cluster, spawn) = spawn_in_cluster(ClusterFace::Elsewhere { node: 1 });
    let standings = [
        ClusterFace::Off,
        ClusterFace::Publishing,
        ClusterFace::Elsewhere { node: 1 },
        ClusterFace::Publishing,
        ClusterFace::FellSilent { node: 1 },
        ClusterFace::Elsewhere { node: 1 },
    ];
    cluster.cycle_faces(&standings, STANDING_READS);
    assert_matches_own_golden(&record_session(face_settings(), spawn));
    assert!(cluster.face_reads() > STANDING_READS * 6, "the standing moved through every face while the session ran");
}

#[test]
fn the_face_publishes_its_own_entities_and_the_shared_ones_in_one_session() {
    let (_cluster, spawn) = spawn_in_cluster(ClusterFace::Publishing);
    let port = seeded_registry();
    let log = WireLog::new(spawn(StubSettings::new(face_settings()), Arc::clone(&port)), port);
    let channel = Arc::clone(&log.bridge.mock);
    assert!(!remains_false_for(move || !channel.published_on(FACE_CHANNEL_CONFIG).is_empty(), WAIT), "the face publishes its channel");
    let recorded = play_session(log);
    assert_matches_own_golden(&recorded);
    assert!(recorded.contains(FACE_CHANNEL_CONFIG), "the channel is in the same session's record");
}


#[test]
fn every_publish_keeps_its_topic_payload_qos_retain_and_order_when_nothing_is_retained() {
    let settings = HomeAssistantSettingsView {
        expose_input_devices: true,
        retain_discovery: false,
        retain_state: false,
        publish_qos: 0,
        ..enabled_settings()
    };
    assert_matches_golden("ha_wire_unretained", &record_session(settings, spawn_bridge), UNRETAINED_GOLDEN);
}

#[test]
fn hidden_input_devices_are_retracted_and_their_events_publish_nothing() {
    let settings = HomeAssistantSettingsView {
        expose_input_devices: false,
        ..enabled_settings()
    };
    let port = seeded_registry();
    let mut log = WireLog::new(spawn_bridge(StubSettings::new(settings), Arc::clone(&port)), port);
    log.step("a fresh session retracts every input instance", |_| {}, SELECT_STATE);
    log.step("a press publishes nothing ahead of the next commit", |l| {
        l.event(button_press_frame(PANEL, 0));
        l.commit(1, 42);
    }, LAMP_STATE);
    log.step("a changed input device, retracted already, publishes nothing", |l| {
        l.event(registry_event(InputDeviceChangedEvent { adapter_id: 0, short_address: PANEL }));
        l.commit(1, 43);
    }, LAMP_STATE);
    assert_matches_golden("ha_wire_hidden_inputs", &log.finish(), HIDDEN_INPUTS_GOLDEN);
}

#[test]
fn a_second_adapter_announces_and_commits_under_its_own_topics() {
    let port = StubHaReadPort::with_lamp(1);
    port.limit_ids(SMALL_ID_SPAN, SMALL_ID_SPAN);
    port.set_group(group(SMALL_GROUP, "Hall", brightness()));
    port.serve_adapters(&[0, SECOND_ADAPTER]);
    port.set_lamp_state(0, 1, LightSetpoint::from_level(SEEDED_LEVEL, None));
    port.set_lamp_state(SECOND_ADAPTER, 1, LightSetpoint::from_level(SECOND_ADAPTER_SEEDED_LEVEL, None));
    let settings = StubSettings::new(enabled_settings());
    let mut log = WireLog::new(spawn_bridge_for_adapters(settings, Arc::clone(&port), ADAPTER_COUNT), port);
    log.step("a fresh session announces both adapters, then states both", |_| {}, SECOND_ADAPTER_GROUP_STATE);
    log.step("a commit on the second adapter publishes only its own topics", |l| {
        l.commit_setpoint(SECOND_ADAPTER, 1, LightSetpoint::from_level(42, None));
    }, SECOND_ADAPTER_LAMP_STATE);
    assert_matches_golden("ha_wire_two_adapters", &log.finish(), TWO_ADAPTERS_GOLDEN);
}

fn record_session(
    settings: HomeAssistantSettingsView,
    spawn: impl FnOnce(Arc<StubSettings>, Arc<StubHaReadPort>) -> Harness,
) -> String {
    let port = seeded_registry();
    play_session(WireLog::new(spawn(StubSettings::new(settings), Arc::clone(&port)), port))
}

fn play_session(mut log: WireLog) -> String {
    log.step("a fresh session announces everything", |_| {}, SELECT_STATE);
    group_changes(&mut log);
    scene_changes(&mut log);
    lamp_changes(&mut log);
    refused_publishes(&mut log);
    new_lamps(&mut log);
    input_changes(&mut log);
    log.step("a manual republish sends everything again and clears a lamp whose retraction is refused", |l| {
        l.bridge.mock.fail_next_publish_on(PORCH_CONFIG);
        l.manual_republish();
    }, HALL_STATE);
    log.outcome(MANUAL_RUN);
    log.step("a last press closes the log", |l| l.event(button_press_frame(DOORBELL, 0)), DOORBELL_STATE);
    log.finish()
}

fn group_changes(log: &mut WireLog) {
    log.step("a commit publishes the lamp and the group states the broker does not hold", |l| {
        l.port.set_group(HaGroupView { state: lit(HALL_LEVEL), ..group(5, "Hall", brightness()) });
        l.commit(1, HALL_LEVEL);
    }, HALL_STATE);
    log.fenced("a renamed group is announced again", |l| {
        l.port.set_group(group(5, "Hallway", brightness()));
        l.event(registry_event(GroupChangedEvent { adapter_id: 0, group_id: 5 }));
    });
    log.fenced("an unchanged group is not", |l| {
        l.event(registry_event(GroupChangedEvent { adapter_id: 0, group_id: 5 }));
    });
    log.fenced("a deleted group is retracted", |l| {
        l.port.remove_group(6);
        l.event(registry_event(GroupChangedEvent { adapter_id: 0, group_id: 6 }));
    });
    log.fenced("a matrix change retracts only the groups this session announced", |l| {
        l.port.remove_group(8);
        l.event(registry_event(GroupMatrixChangedEvent { adapter_id: 0 }));
    });
}

fn scene_changes(log: &mut WireLog) {
    log.fenced("an added scene announces the select again", |l| {
        l.port.set_scenes(vec![scene(3, "Evening"), scene(NIGHT, "Night")]);
        l.event(registry_event(SceneChangedEvent { adapter_id: 0, scene_id: NIGHT }));
    });
    log.step("a commit while a scene is active names it in the select state", |l| {
        l.port.set_active_scene(Some(NIGHT));
        l.commit(1, 44);
    }, SELECT_STATE);
    log.fenced("the last scene removed retracts the select", |l| {
        l.port.set_scenes(Vec::new());
        l.event(registry_event(SceneChangedEvent { adapter_id: 0, scene_id: 3 }));
    });
    log.step("a commit with no scenes publishes no select", |l| l.commit(1, 43), LAMP_STATE);
}

fn lamp_changes(log: &mut WireLog) {
    log.fenced("a gear change announces its lamps again and marks the groups", |l| {
        l.port.set_lamp(lamp(1, "Lamp 1", tunable(), false));
        l.port.set_group(group(5, "Hallway", tunable()));
        l.event(registry_event(PhysicalDeviceChangedEvent { adapter_id: 0, short_address: BOUND_SHORT }));
    });
    log.step("the next commit announces the marked groups again", |l| l.commit(1, 50), HALL_CONFIG);
    log.step("an absent gear takes its lamps offline", |l| l.event(absence_frame(BOUND_SHORT)), LAMP_AVAILABILITY);
    log.step("a commit from the gear brings its lamp back online", |l| l.commit(1, 60), LAMP_STATE);
    log.fenced("a commit for a lamp that neither exists nor was announced sends nothing for it", |l| {
        l.event(runtime_frame(3, 10));
    });
    log.fenced("a removed lamp is retracted with its retained topics", |l| {
        l.port.remove_lamp(PORCH);
        l.event(registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: PORCH }));
    });
}

fn refused_publishes(log: &mut WireLog) {
    log.fenced("a refused lamp announce is not recorded and holds its state back", |l| {
        l.port.set_lamp(lamp(DESK, "Desk", brightness(), false));
        l.bridge.mock.fail_next_publish_on(DESK_CONFIG);
        l.commit(DESK, 10);
    });
    log.step("the next commit announces the lamp", |l| l.commit(DESK, 11), DESK_STATE);
    log.fenced("a refused lamp retraction still clears the lamp's retained topics", |l| refuse_retraction(l, DESK, DESK_CONFIG));
    log.fenced("the lamp created again in the same session inherits no state", |l| {
        l.port.set_lamp(lamp(DESK, "Desk", brightness(), false));
        l.event(registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: DESK }));
    });
    log.assert_nothing_retained_on(DESK_STATE);
    log.fenced("a second refused retraction of the lamp", |l| refuse_retraction(l, DESK, DESK_CONFIG));
    log.step("a reconnect retracts the lamp again in the fresh session", |l| {
        l.bridge.mock.set_connected(false);
    }, HALL_STATE);
}

fn new_lamps(log: &mut WireLog) {
    log.fenced("a lamp whose config is accepted and availability refused is not recorded", |l| {
        l.port.set_lamp(lamp(SHELF, "Shelf", brightness(), false));
        l.bridge.mock.fail_next_publish_on(SHELF_AVAILABILITY);
        l.event(registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: SHELF }));
    });
    log.step("the next commit announces it again with its availability", |l| l.commit(SHELF, 20), SHELF_STATE);
    log.fenced("a colour lamp is announced with its colour mode", |l| {
        l.port.set_lamp(lamp(STRIP, "Strip", colour(), false));
        l.event(registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: STRIP }));
    });
    log.step("a colour commit publishes its colour", |l| {
        l.commit_setpoint(0, STRIP, LightSetpoint::from_level(120, Some(amber())));
    }, STRIP_STATE);
}

fn amber() -> ColorValue {
    ColorValue { mode: ColorMode::Rgb, r: 255, g: 160, b: 0, ..Default::default() }
}

fn refuse_retraction(log: &mut WireLog, virtual_lamp_id: u8, config: &str) {
    log.port.remove_lamp(virtual_lamp_id);
    log.bridge.mock.fail_next_publish_on(config);
    log.event(registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id }));
}

fn input_changes(log: &mut WireLog) {
    log.step("a press publishes its event", |l| l.event(button_press_frame(PANEL, 0)), PANEL_STATE);
    log.fenced("a renamed input device is announced again", |l| {
        l.port.set_input_device(panel("Hall panel", true));
        l.event(registry_event(InputDeviceChangedEvent { adapter_id: 0, short_address: PANEL }));
    });
    log.fenced("an input device no longer exposed is retracted", |l| {
        l.port.set_input_device(panel("Hall panel", false));
        l.event(registry_event(InputDeviceChangedEvent { adapter_id: 0, short_address: PANEL }));
    });
}

fn seeded_registry() -> Arc<StubHaReadPort> {
    let port = StubHaReadPort::with_lamp(1);
    port.limit_ids(LAMP_IDS, GROUP_IDS);
    port.bind_to_short(BOUND_SHORT);
    port.set_lamp_state(0, 1, LightSetpoint::from_level(SEEDED_LEVEL, None));
    port.set_lamp(lamp(PORCH, "Porch", tunable(), true));
    for (group_id, name) in [(5, "Hall"), (6, "Kitchen"), (8, "Stairs")] {
        port.set_group(group(group_id, name, brightness()));
    }
    port.set_scenes(vec![scene(3, "Evening")]);
    port.set_input_device(panel("Panel 0", true));
    port.set_input_device(input_device(HIDDEN_PANEL, "Hidden", false, &[(0, Some(1))]));
    port.set_input_device(input_device(DOORBELL, "Doorbell", true, &[(0, Some(1))]));
    port
}

fn panel(name: &str, exposed: bool) -> HaInputView {
    let instances = [(0, Some(1)), (1, Some(3)), (2, Some(2)), (3, Some(4)), (4, None)];
    input_device(PANEL, name, exposed, &instances)
}

fn input_device(short_address: u8, name: &str, exposed: bool, instances: &[(u8, Option<u8>)]) -> HaInputView {
    HaInputView {
        short_address,
        name: Some(name.to_string()),
        ha_expose: exposed,
        instances: instances
            .iter()
            .map(|&(instance_number, instance_type)| HaInputInstanceView { instance_number, instance_type, own_switch: false })
            .collect(),
    }
}

fn brightness() -> CapabilityFlagsView {
    CapabilityFlagsView { brightness: true, ..Default::default() }
}

fn tunable() -> CapabilityFlagsView {
    CapabilityFlagsView { brightness: true, cct: true, ..Default::default() }
}

fn colour() -> CapabilityFlagsView {
    CapabilityFlagsView { brightness: true, rgb: true, ..Default::default() }
}

fn lamp(virtual_lamp_id: u8, name: &str, capabilities: CapabilityFlagsView, unreachable: bool) -> HaLampView {
    HaLampView {
        virtual_lamp_id,
        name: name.to_string(),
        ha_entity_enabled: true,
        capabilities,
        color_temperature_range: capabilities
            .cct
            .then_some(ColorTemperatureRangeView { min_kelvin: 2700, max_kelvin: 6500 }),
        unreachable,
    }
}

fn group(group_id: u8, name: &str, capabilities: CapabilityFlagsView) -> HaGroupView {
    HaGroupView {
        group_id,
        name: name.to_string(),
        ha_entity_enabled: true,
        capabilities,
        state: Default::default(),
    }
}

fn lit(level: u8) -> HaGroupStateView {
    HaGroupStateView { commanded: true, any_on: true, brightness: Some(level), ..Default::default() }
}

fn scene(scene_id: u8, name: &str) -> HaSceneView {
    HaSceneView { scene_id, name: name.to_string(), ha_select_enabled: true }
}

struct WireLog {
    bridge: Harness,
    port: Arc<StubHaReadPort>,
    cursor: usize,
    sent: usize,
    text: String,
}

impl WireLog {
    fn new(bridge: Harness, port: Arc<StubHaReadPort>) -> Self {
        Self { bridge, port, cursor: 0, sent: 0, text: String::new() }
    }

    fn event(&mut self, frame: BusFrame) {
        assert_eq!(self.bridge.publisher.try_publish(BusChannel::Events, frame), PublishResult::Queued);
        self.sent += 1;
    }

    fn commit(&mut self, virtual_lamp_id: u8, level: u8) {
        self.commit_setpoint(0, virtual_lamp_id, LightSetpoint::from_level(level, None));
    }

    fn commit_setpoint(&mut self, adapter_id: u8, virtual_lamp_id: u8, setpoint: LightSetpoint) {
        self.port.set_lamp_state(adapter_id, virtual_lamp_id, setpoint.clone());
        self.event(commit_frame(adapter_id, virtual_lamp_id, setpoint));
    }

    fn manual_republish(&mut self) {
        self.bridge.request_republish(MANUAL_RUN);
    }

    fn outcome(&mut self, workflow: u64) {
        let terminal = |payload: &BusEventPayload| {
            matches!(payload, BusEventPayload::OperationWorkerSignalEvent(signal)
                if signal.workflow_correlation_id == workflow
                    && signal.signal != OperationWorkerSignal::WorkerStarted)
        };
        let event = recv_event_matching(&self.bridge.ev_obs_rx, WAIT, terminal);
        let BusEventPayload::OperationWorkerSignalEvent(signal) = &event.payload else {
            unreachable!("the predicate admits only a worker signal");
        };
        let cause = signal.error.as_ref().map_or("", |error| error.message.as_str());
        let _ = writeln!(self.text, "## outcome: {:?} {cause}", signal.signal);
    }

    fn assert_nothing_retained_on(&self, topic: &str) {
        let published = self.bridge.mock.published_on(topic);
        let retained = published.iter().rev().find(|message| message.retain);
        if let Some(message) = retained.filter(|message| !message.payload.is_empty()) {
            panic!("{topic} still holds {}:\n{}", wire_line(message), self.text);
        }
    }

    fn fenced(&mut self, name: &str, act: impl FnOnce(&mut Self)) {
        self.step(name, |l| {
            act(l);
            l.event(button_press_frame(DOORBELL, 0));
        }, DOORBELL_STATE);
    }

    fn stimulate(&mut self, act: impl FnOnce(&mut Self)) {
        let settings = Arc::clone(&self.bridge.settings);
        let parked = settings.park_worker();
        while self.bridge.ev_obs_rx.try_recv().is_ok() {}
        self.sent = 0;
        act(self);
        for _ in 0..self.sent {
            let carried = self.bridge.ev_obs_rx.recv_timeout(WAIT).is_ok();
            assert!(carried, "the bus never carried the step's frames to the worker:\n{}", self.text);
        }
        drop(parked);
    }

    fn reached(&self, barrier: &str) -> bool {
        let mock = Arc::clone(&self.bridge.mock);
        let from = self.cursor;
        !remains_false_for(
            move || mock.published().get(from..).is_some_and(|sent| sent.iter().any(|m| m.topic == barrier)),
            WAIT,
        )
    }

    fn turn_closed(&self, barrier: &str) {
        let turn = self.bridge.settings.turns();
        let settings = Arc::clone(&self.bridge.settings);
        let closed = !remains_false_for(move || settings.turns() > turn, WAIT);
        assert!(closed, "the worker never left the turn that published {barrier}: the run proves nothing\n{}", self.text);
    }

    fn step(&mut self, name: &str, act: impl FnOnce(&mut Self), barrier: &str) {
        self.stimulate(act);
        let reached = self.reached(barrier);
        self.turn_closed(barrier);
        let published = self.bridge.mock.published();
        let _ = writeln!(self.text, "## {name}");
        for message in &published[self.cursor..] {
            let _ = writeln!(self.text, "{}", wire_line(message));
        }
        self.cursor = published.len();
        assert!(reached, "step '{name}' never published on {barrier}:\n{}", self.text);
    }

    fn finish(mut self) -> String {
        let c = &self.bridge.counters;
        let _ = writeln!(
            self.text,
            "## counters: publishes {} refused {} discovery published {} discovery failed {}",
            MqttCounters::load(&c.publishes_total),
            MqttCounters::load(&c.publish_failures_total),
            MqttCounters::load(&c.discovery_published_total),
            MqttCounters::load(&c.discovery_failed_total),
        );
        self.text
    }
}

fn wire_line(message: &PublishedMessage) -> String {
    let qos = match message.qos {
        MqttQos::AtMostOnce => "q0",
        MqttQos::AtLeastOnce => "q1",
    };
    let retain = if message.retain { "retained" } else { "volatile" };
    let payload = String::from_utf8_lossy(&message.payload);
    let payload = if payload.is_empty() { EMPTY_PAYLOAD.into() } else { payload };
    format!("{qos} {retain} {} {payload}", message.topic)
}

fn assert_matches_golden(name: &str, actual: &str, golden: &str) {
    if actual == golden {
        return;
    }
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.actual.txt"));
    std::fs::write(&path, actual).expect("the actual recording is written beside the build");
    let line = actual.lines().zip(golden.lines()).position(|(a, g)| a != g);
    let line = line.unwrap_or_else(|| actual.lines().count().min(golden.lines().count()));
    panic!(
        "the publishes differ from tests/golden/{name}.txt at line {}:\n  expected: {:?}\n  actual:   {:?}\nfull recording: {}",
        line + 1,
        golden.lines().nth(line),
        actual.lines().nth(line),
        path.display(),
    );
}
