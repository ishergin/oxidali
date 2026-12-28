use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, CorrelationIdAllocator};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    fixed_text_32, fixed_text_64, BusCommandPayload, ClusterPlacementEntity as Placed, ClusterPlacementSetting,
    ClusterPlacementUpdateCommand, ClusterSettingsCommitCommand, ClusterSettingsField, ClusterSettingsUpdateCommand,
    ClusterTextField, ClusterTextUpdateCommand, HaHome, RegistrySliceReloadCommand,
};
use dali2rust_domain::registry::{cluster_tag, HaPlacementReadPort, HaPublishReadPort, HomeAssistantSettingsReadPort};
use dali2rust_mqtt_runtime::{
    spawn_mqtt_worker, MockMqttClient, MockKeyLights, MockRuleTopics, MqttCounters, MqttWorkerPorts,
    MQTT_WORKER_HANDLED_COMMANDS, MQTT_WORKER_HANDLED_EVENTS,
};
use dali2rust_platform::liveness::LivenessBeat;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_registry_runtime::{
    encode_persistence_blob, spawn_registry_worker, PersistableHomeAssistantSettingsSlice,
    PersistableRedundancySettingsSlice, PersistenceEnvelope, RegistryApplyWatch, RegistryStore,
    RegistryWorkerCounters, SlicePersistence, StagedSlice, HOME_ASSISTANT_SETTINGS_SLICE_VERSION,
    REDUNDANCY_SETTINGS_SLICE_VERSION, REGISTRY_EVENTS_HANDLED_EVENTS, REGISTRY_WORKER_HANDLED_COMMANDS,
};
use dali2rust_test_support::{publish_queued, temp_slice_store, wait_until, write_slice};

const ADAPTERS: u8 = 1;
const WAIT: Duration = Duration::from_secs(6);
const LIVENESS_BUDGET_MS: u32 = 60_000;
const CLUSTER: &str = "hall";
const IMPORT_PASS: u64 = dali2rust_contracts::CORRELATION_NONE;
const SERIES: u64 = 77;

struct Stack {
    mock: Option<Arc<MockMqttClient>>,
    publisher: BusPublisher,
    store: Arc<RegistryStore>,
    _host: BusHost,
}

fn registry_on(slices: &Arc<dyn SliceStore>) -> (BusHost, BusPublisher, Arc<RegistryStore>, Arc<RegistryWorkerCounters>, dali2rust_bus::BusSubscriberRx) {
    let (host, publisher, (registry_rx, bridge_rx)) = BusHost::spawn(BusConfig::default(), |reg| {
        (
            reg.subscribe_commands_and_events(64, REGISTRY_WORKER_HANDLED_COMMANDS, REGISTRY_EVENTS_HANDLED_EVENTS),
            reg.subscribe_commands_and_events(64, MQTT_WORKER_HANDLED_COMMANDS, MQTT_WORKER_HANDLED_EVENTS),
        )
    });
    let store = Arc::new(RegistryStore::with_adapter_count(ADAPTERS));
    store.hydrate_from_store(slices.as_ref(), ADAPTERS);
    let counters = Arc::new(RegistryWorkerCounters::default());
    spawn_registry_worker(
        registry_rx,
        publisher.clone(),
        BusId::default(),
        ADAPTERS,
        Arc::clone(&store),
        Arc::clone(&counters),
        Some(SlicePersistence::registry_owned_only(Arc::clone(slices))),
        Arc::new(LivenessBeat::new("test", LIVENESS_BUDGET_MS)),
    );
    (host, publisher, store, counters, bridge_rx)
}

fn start(slices: &Arc<dyn SliceStore>, bridge: bool) -> Stack {
    let (host, publisher, store, counters, bridge_rx) = registry_on(slices);
    if !bridge {
        return Stack { mock: None, publisher, store, _host: host };
    }
    let (mock, bundle) = MockMqttClient::bundle();
    let link = bundle.client.link();
    spawn_mqtt_worker(
        bridge_rx,
        bundle.client,
        bundle.incoming,
        link,
        MqttWorkerPorts {
            publisher: publisher.clone(),
            bus_id: BusId::default(),
            correlation: Arc::new(CorrelationIdAllocator::new()),
            read_port: Arc::clone(&store) as _,
            settings: Arc::clone(&store) as _,
            settings_watch: Arc::new(RegistryApplyWatch::new(counters)),
            secret: Arc::clone(&store) as _,
            counters: Arc::new(MqttCounters::default()),
            version: "test",
            adapter_count: ADAPTERS,
            role: Arc::clone(&store) as _,
            rule_topics: Arc::new(MockRuleTopics::default()),
            key_lights: Arc::new(MockKeyLights::default()),
            cluster: dali2rust_mqtt_runtime::runtime::ClusterHaPorts::detached(),
        },
    );
    Stack { mock: Some(mock), publisher, store, _host: host }
}

fn settings(controller_id: &str) -> PersistableHomeAssistantSettingsSlice {
    PersistableHomeAssistantSettingsSlice {
        enabled: true,
        broker_host: "broker.test".to_string(),
        broker_port: 1883,
        broker_username: String::new(),
        broker_password: String::new(),
        discovery_prefix: "homeassistant".to_string(),
        state_topic_prefix: "dali".to_string(),
        controller_id: controller_id.to_string(),
        publish_qos: 1,
        retain_state: true,
        retain_discovery: true,
        expose_input_devices: false,
        show_cluster: false,
    }
}

fn settings_bytes(controller_id: &str) -> Vec<u8> {
    let envelope = PersistenceEnvelope::new(HOME_ASSISTANT_SETTINGS_SLICE_VERSION, settings(controller_id));
    encode_persistence_blob(&envelope).expect("encode home assistant slice")
}

fn redundancy_bytes() -> Vec<u8> {
    let slice = PersistableRedundancySettingsSlice {
        enabled: true,
        standby_role: false,
        probe_interval_ms: 1_000,
        takeover_after_missed: 3,
        boot_listen_ms: 0,
        peer_device_short_address: None,
        peer_url: String::new(),
        confirmed_groups: Vec::new(),
        joined_groups: 0,
    };
    encode_persistence_blob(&PersistenceEnvelope::new(REDUNDANCY_SETTINGS_SLICE_VERSION, slice)).expect("encode redundancy slice")
}

fn fresh_slices(label: &str) -> Arc<dyn SliceStore> {
    let slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store(label));
    write_slice(slices.as_ref(), SliceKey::HomeAssistantSettings, &settings_bytes("ctl1"));
    slices
}

fn scenes(controller_id: &str) -> String {
    format!("homeassistant/select/{controller_id}/a0_scene_select/config")
}

fn send(stack: &Stack, payload: impl Into<BusCommandPayload>) {
    let envelope = command_envelope(0, IMPORT_PASS, BusId::default().0, None, payload);
    publish_queued(&stack.publisher, BusChannel::Commands, BusFrame::command(envelope));
}

fn join_cluster(stack: &Stack) {
    let mut settings = ClusterSettingsUpdateCommand {
        series: SERIES,
        patch_mask: 0,
        enabled: true,
        node_number: 0,
        port: 0,
        wire_same_as: None,
        forwarding: Default::default(),
        accept_all_lamps: false,
        send_all_lamps: false,
        wire_protection: false,
        share_input_events: false,
        leaves_contested_number: false,
    };
    settings.patch(ClusterSettingsField::Enabled);
    settings.patch(ClusterSettingsField::NodeNumber);
    send(stack, settings);
    send(stack, ClusterTextUpdateCommand { series: SERIES, field: ClusterTextField::ClusterName, text: fixed_text_64(CLUSTER) });
    send(stack, ClusterSettingsCommitCommand { series: SERIES, frames: 2 });
    wait_until(|| stack.store.ha_cluster_device().is_some_and(|device| device.name == CLUSTER), WAIT);
}

trait Delivered {
    fn delivered(&self) -> Option<HaHome>;
}

impl Delivered for RegistryStore {
    fn delivered(&self) -> Option<HaHome> {
        self.ha_placement(0, Placed::SceneSelect).delivered
    }
}

fn place_on_cluster(stack: &Stack, on: bool) {
    send(stack, ClusterPlacementUpdateCommand { adapter_id: 0, entity: Placed::SceneSelect, setting: ClusterPlacementSetting::HaDevice, on });
    wait_until(|| stack.store.ha_placement(0, Placed::SceneSelect).wanted.is_some() == on, WAIT);
}

fn import_controller_id(stack: &Stack, controller_id: &str) {
    let staged = vec![StagedSlice { key: SliceKey::HomeAssistantSettings, bytes: settings_bytes(controller_id) }];
    stack.store.stage_import(IMPORT_PASS, staged).expect("stage");
    send(stack, RegistrySliceReloadCommand { slice_name: fixed_text_32("home_assistant_settings") });
    wait_until(|| stack.store.home_assistant_settings_view().controller_id == controller_id, WAIT);
}

fn stored(slices: &Arc<dyn SliceStore>, check: impl Fn(&RegistryStore) -> bool) {
    wait_until(
        || {
            let restarted = RegistryStore::with_adapter_count(ADAPTERS);
            restarted.hydrate_from_store(slices.as_ref(), ADAPTERS);
            check(&restarted)
        },
        WAIT,
    );
}

fn mock(stack: &Stack) -> &Arc<MockMqttClient> {
    stack.mock.as_ref().expect("a stack with its bridge")
}

fn first_publish_since(stack: &Stack, topic: &str, noted: usize) -> Vec<u8> {
    wait_until(|| mock(stack).published_on(topic).len() > noted, WAIT);
    mock(stack).published_on(topic)[noted].payload.clone()
}

fn configured_since(stack: &Stack, topic: &str, noted: usize) {
    wait_until(|| mock(stack).published_on(topic).iter().skip(noted).any(|message| !message.payload.is_empty()), WAIT);
}

fn cluster() -> HaHome {
    HaHome::Cluster { tag: cluster_tag(CLUSTER) }
}

fn delivered_under_the_controller(label: &str) -> Arc<dyn SliceStore> {
    let slices = fresh_slices(label);
    let stack = start(&slices, true);
    assert_eq!(first_publish_since(&stack, &scenes("ctl1"), 0), Vec::<u8>::new(), "no record: the first start moves it");
    wait_until(|| stack.store.delivered() == Some(HaHome::Controller), WAIT);
    stored(&slices, |restarted| restarted.delivered() == Some(HaHome::Controller));
    slices
}

#[test]
fn a_move_proven_by_the_bridge_is_recorded_and_a_restart_announces_it_without_a_retraction() {
    let slices = delivered_under_the_controller("ha-ledger-kept");
    let stack = start(&slices, true);
    assert_ne!(first_publish_since(&stack, &scenes("ctl1"), 0), Vec::<u8>::new(), "delivered where it is wanted");
}

#[test]
fn a_device_changed_while_the_bridge_was_off_moves_the_entity_on_the_next_start() {
    let slices = delivered_under_the_controller("ha-ledger-changed");
    let offline = start(&slices, false);
    join_cluster(&offline);
    place_on_cluster(&offline, true);
    drop(offline);
    stored(&slices, |restarted| restarted.ha_placement(0, Placed::SceneSelect).wanted.is_some());
    let stack = start(&slices, true);
    assert_eq!(first_publish_since(&stack, &scenes("ctl1"), 0), Vec::<u8>::new());
    configured_since(&stack, &scenes("ctl1"), 1);
    wait_until(|| stack.store.delivered() == Some(cluster()), WAIT);
}

#[test]
fn a_unit_of_a_redundant_pair_moves_every_entity_on_its_start() {
    let slices = delivered_under_the_controller("ha-ledger-paired");
    write_slice(slices.as_ref(), SliceKey::RedundancySettings, &redundancy_bytes());
    let stack = start(&slices, true);
    assert_eq!(first_publish_since(&stack, &scenes("ctl1"), 0), Vec::<u8>::new(), "the peer may have moved it meanwhile");
}

#[test]
fn a_controller_id_changed_and_changed_back_moves_the_entity_under_the_first_one_again() {
    let slices = delivered_under_the_controller("ha-ledger-identity");
    let stack = start(&slices, true);
    configured_since(&stack, &scenes("ctl1"), 0);
    join_cluster(&stack);
    import_controller_id(&stack, "ctl2");
    configured_since(&stack, &scenes("ctl2"), 0);
    place_on_cluster(&stack, true);
    wait_until(|| stack.store.delivered() == Some(cluster()), WAIT);
    let noted = mock(&stack).published_on(&scenes("ctl1")).len();
    import_controller_id(&stack, "ctl1");
    assert_eq!(first_publish_since(&stack, &scenes("ctl1"), noted), Vec::<u8>::new(), "ctl1's broker still holds its config under the controller");
    configured_since(&stack, &scenes("ctl1"), noted + 1);
}
