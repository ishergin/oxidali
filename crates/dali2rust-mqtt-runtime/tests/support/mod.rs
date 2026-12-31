use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use dali2rust_test_support::{wait_until, ActiveRole, HeldNight};
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, CorrelationIdAllocator,
    PublishResult,
};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterPlacementEntity, HaHome, HomeAssistantDiscoveryPublishCommand, IdSet, LightSetpoint, Origin,
    RuntimeObservation, RuntimeSource,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    CapabilityFlagsView, ClusterIdentity, HaGroupView, HaInputInstanceView, HaInputReading, HaInputView, HaLampView,
    HaPlacementView, HaPublishReadPort, HaSceneView, HomeAssistantSecretReadPort,
    HomeAssistantSettingsReadPort, HomeAssistantSettingsView, RuntimeStateGroup, RuntimeStatesReadPort,
};
pub mod cluster;

use dali2rust_mqtt_runtime::ClusterHaPorts;
use dali2rust_mqtt_runtime::{
    spawn_mqtt_worker, MockMqttClient, MockKeyLights, MockRuleTopics, MqttCounters, MqttWorkerPorts,
    MQTT_WORKER_HANDLED_COMMANDS, MQTT_WORKER_HANDLED_EVENTS,
};

pub struct StubSettings {
    view: Mutex<HomeAssistantSettingsView>,
    reads_begun: AtomicU32,
    reads_done: AtomicU32,
}

const PARK_WAIT: Duration = Duration::from_secs(8);
#[allow(dead_code, reason = "one binary per test file; not every file needs the worker's pause over")]
const IDLE_TURNS: u32 = 2;
const BOOT_READING_MS: u32 = 0;

#[allow(dead_code, reason = "one binary per test file; not every file stamps an input event")]
pub fn event_stamp() -> u32 {
    wait_until(|| dali2rust_platform::liveness::monotonic_ms() > BOOT_READING_MS, PARK_WAIT);
    dali2rust_platform::liveness::monotonic_ms()
}

impl StubSettings {
    pub fn new(view: HomeAssistantSettingsView) -> Arc<Self> {
        Arc::new(Self { view: Mutex::new(view), reads_begun: AtomicU32::new(0), reads_done: AtomicU32::new(0) })
    }

    #[allow(dead_code, reason = "one binary per test file; not every file flips settings")]
    pub fn set(&self, view: HomeAssistantSettingsView) {
        *self.view.lock().unwrap() = view;
    }

    #[allow(dead_code, reason = "one binary per test file; only the wire-order file counts the worker's turns")]
    pub fn turns(&self) -> u32 {
        self.reads_done.load(Ordering::Acquire)
    }

    #[allow(dead_code, reason = "one binary per test file; not every file parks the worker")]
    pub fn park_worker(&self) -> MutexGuard<'_, HomeAssistantSettingsView> {
        let held = self.view.lock().unwrap();
        let reading = || self.reads_begun.load(Ordering::Acquire) > self.reads_done.load(Ordering::Acquire);
        wait_until(reading, PARK_WAIT);
        held
    }
}

impl HomeAssistantSettingsReadPort for StubSettings {
    fn home_assistant_settings_view(&self) -> HomeAssistantSettingsView {
        self.reads_begun.fetch_add(1, Ordering::AcqRel);
        let view = self.view.lock().unwrap();
        self.reads_done.fetch_add(1, Ordering::AcqRel);
        view.clone()
    }
}

struct StubSettingsWatch(AtomicU32);

impl dali2rust_domain::registry::HomeAssistantSettingsApplyWatchPort for StubSettingsWatch {
    fn home_assistant_settings_applied_load(&self) -> u32 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }
}

struct StubSecret;

impl HomeAssistantSecretReadPort for StubSecret {
    fn home_assistant_broker_password(&self) -> String {
        String::new()
    }
}

pub struct StubHaReadPort {
    lamps: Mutex<Vec<HaLampView>>,
    groups: Mutex<Vec<HaGroupView>>,
    scenes: Mutex<Vec<HaSceneView>>,
    binding_short: Mutex<Option<u8>>,
    inputs: Mutex<Vec<HaInputView>>,
    retracted_inputs: Mutex<Vec<HaInputView>>,
    id_spans: Mutex<(u8, u8)>,
    active_scene: Mutex<Option<u8>>,
    served_adapters: Mutex<Vec<u8>>,
    placements: Mutex<Vec<((u8, ClusterPlacementEntity), HaPlacementView)>>,
    held: Mutex<bool>,
    lamp_states: Mutex<Vec<((u8, u8), LightSetpoint)>>,
    input_readings: Mutex<Vec<((u8, u8), HaInputReading)>>,
    absent: Mutex<IdSet>,
}

const LAMP_ID_SPAN: u8 = 64;
const GROUP_ID_SPAN: u8 = 16;

pub fn dimmable_lamp(virtual_lamp_id: u8) -> HaLampView {
    HaLampView {
        virtual_lamp_id,
        name: format!("Lamp {virtual_lamp_id}"),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
        color_temperature_range: None,
        unreachable: false,
    }
}

impl StubHaReadPort {
    pub fn with_lamp(virtual_lamp_id: u8) -> Arc<Self> {
        Arc::new(Self {
            lamps: Mutex::new(vec![dimmable_lamp(virtual_lamp_id)]),
            groups: Mutex::new(Vec::new()),
            scenes: Mutex::new(Vec::new()),
            binding_short: Mutex::new(None),
            inputs: Mutex::new(Vec::new()),
            retracted_inputs: Mutex::new(Vec::new()),
            id_spans: Mutex::new((LAMP_ID_SPAN, GROUP_ID_SPAN)),
            active_scene: Mutex::new(None),
            served_adapters: Mutex::new(vec![0]),
            placements: Mutex::new(Vec::new()),
            held: Mutex::new(false),
            lamp_states: Mutex::new(Vec::new()),
            input_readings: Mutex::new(Vec::new()),
            absent: Mutex::new(IdSet::EMPTY),
        })
    }

    fn placement_slot<T>(&self, key: (u8, ClusterPlacementEntity), edit: impl FnOnce(&mut HaPlacementView) -> T) -> T {
        let mut placements = self.placements.lock().unwrap();
        let at = placements.iter().position(|(held, _)| *held == key).unwrap_or_else(|| {
            placements.push((key, HaPlacementView::on_controller()));
            placements.len() - 1
        });
        edit(&mut placements[at].1)
    }

    #[allow(dead_code, reason = "one binary per test file; only the placement files place entities")]
    pub fn place(&self, adapter_id: u8, entity: ClusterPlacementEntity, wanted: Option<ClusterIdentity>) {
        self.placement_slot((adapter_id, entity), |view| view.wanted = wanted);
    }

    pub fn record_delivered(&self, adapter_id: u8, entity: ClusterPlacementEntity, delivered: Option<HaHome>) {
        self.placement_slot((adapter_id, entity), |view| view.delivered = delivered);
    }

    #[allow(dead_code, reason = "one binary per test file; only the session-state file holds one entity")]
    pub fn hold_entity(&self, adapter_id: u8, entity: ClusterPlacementEntity) {
        self.placement_slot((adapter_id, entity), |view| view.held = true);
    }

    #[allow(dead_code, reason = "one binary per test file; only the placement files hold slices")]
    pub fn hold_placement(&self, held: bool) {
        *self.held.lock().unwrap() = held;
    }

    #[allow(dead_code, reason = "one binary per test file; not every file recalls scenes")]
    pub fn set_active_scene(&self, scene_id: Option<u8>) {
        *self.active_scene.lock().unwrap() = scene_id;
    }

    #[allow(dead_code, reason = "one binary per test file; not every file runs two adapters")]
    pub fn serve_adapters(&self, adapter_ids: &[u8]) {
        *self.served_adapters.lock().unwrap() = adapter_ids.to_vec();
    }

    fn serves(&self, adapter_id: u8) -> bool {
        self.served_adapters.lock().unwrap().contains(&adapter_id)
    }

    #[allow(dead_code, reason = "one binary per test file; not every file narrows the id space")]
    pub fn limit_ids(&self, lamps: u8, groups: u8) {
        *self.id_spans.lock().unwrap() = (lamps, groups);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file reshapes lamps")]
    pub fn set_lamp(&self, lamp: HaLampView) {
        let mut lamps = self.lamps.lock().unwrap();
        lamps.retain(|l| l.virtual_lamp_id != lamp.virtual_lamp_id);
        lamps.push(lamp);
        lamps.sort_by_key(|l| l.virtual_lamp_id);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file holds a lamp state")]
    pub fn set_lamp_state(&self, adapter_id: u8, virtual_lamp_id: u8, setpoint: LightSetpoint) {
        let mut states = self.lamp_states.lock().unwrap();
        states.retain(|(key, _)| *key != (adapter_id, virtual_lamp_id));
        states.push(((adapter_id, virtual_lamp_id), setpoint));
    }

    #[allow(dead_code, reason = "one binary per test file; not every file holds a sensor reading")]
    pub fn set_input_reading(&self, short_address: u8, instance_number: u8, value: u16) {
        let reading = HaInputReading { value, at_mono_ms: BOOT_READING_MS };
        self.set_input_reading_at(short_address, instance_number, reading);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file holds a sensor reading")]
    pub fn set_input_reading_at(&self, short_address: u8, instance_number: u8, reading: HaInputReading) {
        let mut readings = self.input_readings.lock().unwrap();
        readings.retain(|(key, _)| *key != (short_address, instance_number));
        readings.push(((short_address, instance_number), reading));
    }

    #[allow(dead_code, reason = "one binary per test file; not every file removes lamps")]
    pub fn remove_lamp(&self, virtual_lamp_id: u8) {
        self.lamps.lock().unwrap().retain(|l| l.virtual_lamp_id != virtual_lamp_id);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file removes groups")]
    pub fn remove_group(&self, group_id: u8) {
        self.groups.lock().unwrap().retain(|g| g.group_id != group_id);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file uses inputs")]
    pub fn set_input_device(&self, view: HaInputView) {
        let mut inputs = self.inputs.lock().unwrap();
        inputs.retain(|v| v.short_address != view.short_address);
        inputs.push(view);
        inputs.sort_by_key(|v| v.short_address);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file removes inputs")]
    pub fn remove_input_device(&self, short_address: u8) {
        let mut inputs = self.inputs.lock().unwrap();
        let Some(at) = inputs.iter().position(|v| v.short_address == short_address) else {
            return;
        };
        let removed = inputs.remove(at);
        self.retracted_inputs.lock().unwrap().push(HaInputView {
            name: None,
            ha_expose: false,
            ..removed
        });
    }

    #[allow(dead_code, reason = "one binary per test file")]
    pub fn bind_to_short(&self, short_address: u8) {
        *self.binding_short.lock().unwrap() = Some(short_address);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file uses inputs")]
    pub fn set_button_device(&self, short_address: u8, instances: u8) {
        self.set_input_device(HaInputView {
            short_address,
            name: Some(format!("Panel {short_address}")),
            ha_expose: true,
            instances: (0..instances)
                .map(|instance_number| HaInputInstanceView {
                    instance_number,
                    instance_type: Some(1),
                    own_switch: false,
                })
                .collect(),
        });
    }

    #[allow(dead_code, reason = "one binary per test file; not every file uses groups")]
    pub fn set_group(&self, group: HaGroupView) {
        let mut groups = self.groups.lock().unwrap();
        groups.retain(|g| g.group_id != group.group_id);
        groups.push(group);
        groups.sort_by_key(|g| g.group_id);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file uses scenes")]
    pub fn set_scenes(&self, scenes: Vec<HaSceneView>) {
        *self.scenes.lock().unwrap() = scenes;
    }
}

impl HaPublishReadPort for StubHaReadPort {
    fn ha_input_views(&self, adapter_id: u8) -> Vec<HaInputView> {
        if self.serves(adapter_id) {
            self.inputs.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }

    fn ha_input_view(&self, adapter_id: u8, short_address: u8) -> Option<HaInputView> {
        self.ha_input_views(adapter_id)
            .into_iter()
            .find(|v| v.short_address == short_address)
    }

    fn ha_lamp_views(&self, adapter_id: u8) -> Vec<HaLampView> {
        if self.serves(adapter_id) {
            self.lamps.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }

    fn ha_group_views(&self, adapter_id: u8) -> Vec<HaGroupView> {
        if self.serves(adapter_id) {
            self.groups.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }

    fn ha_group_view(&self, adapter_id: u8, group_id: u8) -> Option<HaGroupView> {
        self.ha_group_views(adapter_id)
            .into_iter()
            .find(|g| g.group_id == group_id)
    }

    fn ha_scene_views(&self, adapter_id: u8) -> Vec<HaSceneView> {
        if self.serves(adapter_id) {
            self.scenes.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }

    fn ha_lamp_view(&self, adapter_id: u8, virtual_lamp_id: u8) -> Option<HaLampView> {
        self.ha_lamp_views(adapter_id)
            .into_iter()
            .find(|l| l.virtual_lamp_id == virtual_lamp_id)
    }

    fn ha_lamp_state(&self, adapter_id: u8, virtual_lamp_id: u8) -> Option<LightSetpoint> {
        self.ha_lamp_view(adapter_id, virtual_lamp_id)?;
        let states = self.lamp_states.lock().unwrap();
        states.iter().find(|(key, _)| *key == (adapter_id, virtual_lamp_id)).map(|(_, setpoint)| setpoint.clone())
    }

    fn ha_input_state(&self, adapter_id: u8, short_address: u8, instance_number: u8) -> Option<HaInputReading> {
        self.ha_input_view(adapter_id, short_address)?;
        let readings = self.input_readings.lock().unwrap();
        readings.iter().find(|(key, _)| *key == (short_address, instance_number)).map(|(_, value)| *value)
    }

    fn ha_lamp_ids_for_short(&self, adapter_id: u8, short_address: u8) -> Vec<u8> {
        if *self.binding_short.lock().unwrap() != Some(short_address) {
            return Vec::new();
        }
        self.ha_lamp_views(adapter_id)
            .into_iter()
            .map(|l| l.virtual_lamp_id)
            .collect()
    }

    fn ha_retracted_lamp_ids(&self, adapter_id: u8) -> Vec<u8> {
        let exposed: Vec<u8> = self
            .ha_lamp_views(adapter_id)
            .into_iter()
            .map(|l| l.virtual_lamp_id)
            .collect();
        let span = self.id_spans.lock().unwrap().0;
        (0..span).filter(|id| !exposed.contains(id)).collect()
    }

    fn ha_retracted_group_ids(&self, adapter_id: u8) -> Vec<u8> {
        let exposed: Vec<u8> = self
            .ha_group_views(adapter_id)
            .into_iter()
            .map(|g| g.group_id)
            .collect();
        let span = self.id_spans.lock().unwrap().1;
        (0..span).filter(|id| !exposed.contains(id)).collect()
    }

    fn ha_retracted_input_views(&self, adapter_id: u8) -> Vec<HaInputView> {
        if self.serves(adapter_id) {
            self.retracted_inputs.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }

    fn ha_active_scene(&self, adapter_id: u8) -> Option<u8> {
        (*self.active_scene.lock().unwrap()).filter(|_| self.serves(adapter_id))
    }

    fn ha_placement(&self, adapter_id: u8, entity: ClusterPlacementEntity) -> HaPlacementView {
        let held = *self.held.lock().unwrap();
        let view = self.placement_slot((adapter_id, entity), |view| view.clone());
        HaPlacementView { held: held || view.held, ..view }
    }
}

pub fn enabled_settings() -> HomeAssistantSettingsView {
    HomeAssistantSettingsView {
        enabled: true,
        broker_host: "broker.test".to_string(),
        broker_port: 1883,
        discovery_prefix: "homeassistant".to_string(),
        state_topic_prefix: "dali".to_string(),
        controller_id: "ctl1".to_string(),
        publish_qos: 1,
        retain_state: true,
        retain_discovery: true,
        ..Default::default()
    }
}

pub struct Harness {
    pub mock: Arc<MockMqttClient>,
    #[allow(dead_code, reason = "not every test file publishes on the bus")]
    pub publisher: BusPublisher,
    pub counters: Arc<MqttCounters>,
    #[allow(dead_code, reason = "one binary per test file; not every file names rule topics")]
    pub rule_topics: Arc<MockRuleTopics>,
    #[allow(dead_code, reason = "one binary per test file; only the key switches light a key")]
    pub key_lights: Arc<MockKeyLights>,
    #[allow(dead_code, reason = "one binary per test file; only the switch of the night turns it")]
    pub night: Arc<HeldNight>,
    #[allow(dead_code, reason = "holds the settings port so a test can flip it live")]
    pub settings: Arc<StubSettings>,
    #[allow(dead_code, reason = "one binary per test file; not every file feeds commits")]
    pub port: Arc<StubHaReadPort>,
    #[allow(dead_code, reason = "not every test file asserts on published commands")]
    pub cmd_rx: std::sync::mpsc::Receiver<BusFrame>,
    #[allow(dead_code, reason = "not every test file asserts on published events")]
    pub ev_obs_rx: std::sync::mpsc::Receiver<BusFrame>,
    _host: BusHost,
    _worker: std::thread::JoinHandle<()>,
}

impl Harness {
    #[allow(dead_code, reason = "one binary per test file; one file stops the bus")]
    pub fn stop_bus(self) -> (Arc<MockMqttClient>, std::thread::JoinHandle<()>) {
        let Self { mock, _host, _worker, .. } = self;
        drop(_host);
        (mock, _worker)
    }

    #[allow(dead_code, reason = "one binary per test file; not every file asks for a republish")]
    pub fn request_republish(&self, workflow: u64) {
        let envelope = dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            workflow,
            BusId::default().0,
            Some(Origin::Api),
            HomeAssistantDiscoveryPublishCommand {},
        );
        let queued = self.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope));
        assert_eq!(queued, PublishResult::Queued);
    }
}

#[allow(dead_code, reason = "one binary per test file; the face's file spawns in a cluster")]
pub fn spawn_bridge(settings: Arc<StubSettings>, read_port: Arc<StubHaReadPort>) -> Harness {
    spawn_bridge_with_config(settings, read_port, BusConfig::default())
}

#[allow(dead_code, reason = "one binary per test file; not every file shapes the bus")]
pub fn spawn_bridge_with_config(
    settings: Arc<StubSettings>,
    read_port: Arc<StubHaReadPort>,
    config: BusConfig,
) -> Harness {
    spawn_bridge_on(settings, read_port, config, 1, (ClusterHaPorts::detached(), HeldNight::default()))
}

#[allow(dead_code, reason = "one binary per test file; only the face's file joins a cluster")]
pub fn spawn_bridge_in_cluster(
    settings: Arc<StubSettings>,
    read_port: Arc<StubHaReadPort>,
    cluster: ClusterHaPorts,
) -> Harness {
    spawn_bridge_on(settings, read_port, BusConfig::default(), 1, (cluster, HeldNight::default()))
}

#[allow(dead_code, reason = "one binary per test file; not every file runs two adapters")]
pub fn spawn_bridge_for_adapters(
    settings: Arc<StubSettings>,
    read_port: Arc<StubHaReadPort>,
    adapter_count: u8,
) -> Harness {
    spawn_bridge_on(settings, read_port, BusConfig::default(), adapter_count, (ClusterHaPorts::detached(), HeldNight::default()))
}

#[allow(dead_code, reason = "one binary per test file; only the switch of the night has rooms")]
pub fn spawn_bridge_at_night(settings: Arc<StubSettings>, read_port: Arc<StubHaReadPort>, night: HeldNight) -> Harness {
    spawn_bridge_at_night_in_cluster(settings, read_port, (ClusterHaPorts::detached(), night))
}

#[allow(dead_code, reason = "one binary per test file; only the switch of the night has rooms")]
pub fn spawn_bridge_at_night_in_cluster(
    settings: Arc<StubSettings>,
    read_port: Arc<StubHaReadPort>,
    seams: (ClusterHaPorts, HeldNight),
) -> Harness {
    spawn_bridge_on(settings, read_port, BusConfig::default(), 1, seams)
}

fn spawn_bridge_on(
    settings: Arc<StubSettings>,
    read_port: Arc<StubHaReadPort>,
    config: BusConfig,
    adapter_count: u8,
    (cluster, night): (ClusterHaPorts, HeldNight),
) -> Harness {
    let (host, publisher, (ev_rx, cmd_rx, ev_obs_rx)) = BusHost::spawn(config, |reg| {
        (
            reg.subscribe_commands_and_events(
                64,
                MQTT_WORKER_HANDLED_COMMANDS,
                MQTT_WORKER_HANDLED_EVENTS,
            ),
            reg.subscribe_commands(64, dali2rust_contracts::msg::COMMAND_VARIANT_NAMES),
            reg.subscribe_events(64, dali2rust_contracts::msg::EVENT_VARIANT_NAMES),
        )
    });
    let cmd_rx = relay_ledger(cmd_rx, Arc::clone(&read_port));
    let (mock, bundle) = MockMqttClient::bundle();
    let link = bundle.client.link();
    let counters = Arc::new(MqttCounters::default());
    let rule_topics = Arc::new(MockRuleTopics::default());
    let key_lights = Arc::new(MockKeyLights::default());
    let night = Arc::new(night);
    let worker = spawn_mqtt_worker(
        ev_rx,
        bundle.client,
        bundle.incoming,
        link,
        MqttWorkerPorts {
            publisher: publisher.clone(),
            bus_id: BusId::default(),
            correlation: Arc::new(CorrelationIdAllocator::new()),
            read_port: Arc::clone(&read_port) as _,
            settings: Arc::clone(&settings) as Arc<dyn HaSettingsPortAlias>,
            settings_watch: Arc::new(StubSettingsWatch(AtomicU32::new(0))),
            secret: Arc::new(StubSecret),
            counters: Arc::clone(&counters),
            version: "test",
            adapter_count,
            role: Arc::new(ActiveRole),
            rule_topics: Arc::clone(&rule_topics) as _,
            key_lights: Arc::clone(&key_lights) as _,
            rooms: Arc::clone(&night) as _,
            night: Arc::clone(&night) as _,
            masters: Arc::clone(&night) as _,
            cluster,
        },
    );
    Harness {
        mock,
        publisher,
        counters,
        rule_topics,
        key_lights,
        night,
        settings,
        port: read_port,
        cmd_rx,
        ev_obs_rx,
        _host: host,
        _worker: worker,
    }
}

fn relay_ledger(bus: std::sync::mpsc::Receiver<BusFrame>, port: Arc<StubHaReadPort>) -> std::sync::mpsc::Receiver<BusFrame> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(frame) = bus.recv() {
            if let BusFrame::Command(command) = &frame {
                if let BusCommandPayload::HomeAssistantDeviceMovedCommand(moved) = &command.payload {
                    port.record_delivered(moved.adapter_id, moved.entity, moved.home);
                }
            }
            let _ = tx.send(frame);
        }
    });
    rx
}

impl Harness {
    #[allow(dead_code, reason = "one binary per test file; not every file feeds events")]
    pub fn publish(&self, payload: impl Into<BusEventPayload>) {
        self.send(registry_event(payload));
    }

    #[allow(dead_code, reason = "one binary per test file; not every file feeds events")]
    pub fn send(&self, frame: BusFrame) {
        assert_eq!(self.publisher.try_publish(BusChannel::Events, frame), PublishResult::Queued);
    }

    #[allow(dead_code, reason = "one binary per test file; not every file parks the worker")]
    pub fn carried(&self, events: usize) {
        for _ in 0..events {
            assert!(self.ev_obs_rx.recv_timeout(PARK_WAIT).is_ok(), "the bus never carried the events to the worker");
        }
    }

    #[allow(dead_code, reason = "one binary per test file; not every file needs the worker's pause over")]
    pub fn settle(&self) {
        let turn = self.settings.turns();
        wait_until(|| self.settings.turns() > turn.wrapping_add(IDLE_TURNS), PARK_WAIT);
        while self.ev_obs_rx.try_recv().is_ok() {}
    }
}

#[allow(dead_code, reason = "one binary per test file; not every file feeds events")]
pub fn registry_event(payload: impl Into<BusEventPayload>) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        0,
        0,
        BusId::default().0,
        Some(Origin::Internal),
        payload,
    ))
}

use dali2rust_domain::registry::HomeAssistantSettingsReadPort as HaSettingsPortAlias;

#[allow(dead_code, reason = "one binary per test file; not every file feeds presses")]
pub fn button_press_frame(short_address: u8, instance_number: u8) -> BusFrame {
    registry_event(dali2rust_contracts::msg::DaliInputEventObservedEvent {
        registry_adapter_id: 0,
        scheme: 2,
        short_address: Some(short_address),
        device_group: None,
        instance_group: None,
        instance_number: Some(instance_number),
        instance_type: Some(1),
        event_info: 0x002,
        typed: dali2rust_contracts::msg::InputEventKind::Button,
        typed_value: 0x002,
        observed_at_ms: 1,
        observed_at_mono_ms: 1,
        heard_passive: false,
    })
}

fn commit_event(adapter_id: u8, lamps: IdSet, shorts: IdSet, group: &RuntimeStateGroup) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        0,
        0,
        BusId::default().0,
        Some(Origin::Internal),
        dali2rust_contracts::msg::RuntimeStateChangedEvent {
            adapter_id,
            virtual_lamps: lamps,
            short_addresses: shorts,
            commit_dimensions: group.setpoint.dimensions(),
            state_setpoint: group.setpoint.clone(),
            state_observation: group.observation.clone(),
            commit_source: RuntimeSource::Api,
            commit_holds_hcl: true,
        },
    ))
}

impl StubHaReadPort {
    #[allow(dead_code, reason = "one binary per test file; not every file feeds commits")]
    pub fn runtime_frame(&self, virtual_lamp_id: u8, level: u8) -> BusFrame {
        self.commit_frame(0, virtual_lamp_id, LightSetpoint::from_level(level, None))
    }

    #[allow(dead_code, reason = "one binary per test file; not every file feeds commits")]
    pub fn commit_frame(&self, adapter_id: u8, virtual_lamp_id: u8, setpoint: LightSetpoint) -> BusFrame {
        self.set_lamp_state(adapter_id, virtual_lamp_id, setpoint);
        self.commit_of(adapter_id, IdSet::one(virtual_lamp_id))
    }

    #[allow(dead_code, reason = "one binary per test file")]
    pub fn absence_frame(&self, short_address: u8) -> BusFrame {
        self.absent.lock().unwrap().insert(short_address);
        self.commit_of(0, IdSet::one(short_address))
    }

    #[allow(dead_code, reason = "one binary per test file; only the pace file commits many lamps at once")]
    pub fn commit_of(&self, adapter_id: u8, shorts: IdSet) -> BusFrame {
        let states = self.runtime_states(adapter_id, shorts);
        let lamps = states.iter().fold(IdSet::EMPTY, |lamps, state| lamps.union(state.virtual_lamps));
        commit_event(adapter_id, lamps, shorts, states.first().expect("a short address was committed"))
    }

    fn bound_state(&self, adapter_id: u8, short_address: u8) -> RuntimeStateGroup {
        let bound = *self.binding_short.lock().unwrap() == Some(short_address);
        let lamps = if bound { self.ha_lamp_ids_for_short(adapter_id, short_address) } else { vec![short_address] };
        let states = self.lamp_states.lock().unwrap();
        let of_the_lamp = states.iter().find(|(key, _)| *key == (adapter_id, short_address));
        let observation = match self.absent.lock().unwrap().contains(short_address) {
            true => RuntimeObservation::device_absent(RuntimeSource::Poller),
            false => RuntimeObservation::default(),
        };
        RuntimeStateGroup {
            virtual_lamps: lamps.into_iter().collect(),
            short_addresses: IdSet::one(short_address),
            setpoint: of_the_lamp.map(|(_, setpoint)| setpoint.clone()).unwrap_or_default(),
            observation,
        }
    }
}

impl RuntimeStatesReadPort for StubHaReadPort {
    fn runtime_states(&self, adapter_id: u8, short_addresses: IdSet) -> Vec<RuntimeStateGroup> {
        short_addresses.iter().map(|short| self.bound_state(adapter_id, short)).collect()
    }
}
