use std::sync::Arc;

use dali2rust_bus::{BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator};
use dali2rust_mqtt_runtime::runtime::ClusterHaPorts;
use dali2rust_mqtt_runtime::{spawn_mqtt_worker, MockKeyLights, MockMqttClient, MockRuleTopics, MqttCounters, MqttWorkerPorts};
use dali2rust_registry_runtime::{RegistryApplyWatch, RegistryStore, RegistryWorkerCounters};
use dali2rust_test_support::HeldNight;

const ADAPTERS: u8 = 1;

pub fn bridge_over(
    bridge_rx: BusSubscriberRx,
    publisher: &BusPublisher,
    store: &Arc<RegistryStore>,
    counters: Arc<RegistryWorkerCounters>,
) -> Arc<MockMqttClient> {
    let (mock, bundle) = MockMqttClient::bundle();
    let link = bundle.client.link();
    let ports = MqttWorkerPorts {
        publisher: publisher.clone(),
        bus_id: BusId::default(),
        correlation: Arc::new(CorrelationIdAllocator::new()),
        read_port: Arc::clone(store) as _,
        settings: Arc::clone(store) as _,
        settings_watch: Arc::new(RegistryApplyWatch::new(counters)),
        secret: Arc::clone(store) as _,
        counters: Arc::new(MqttCounters::default()),
        version: "test",
        adapter_count: ADAPTERS,
        role: Arc::clone(store) as _,
        rule_topics: Arc::new(MockRuleTopics::default()),
        key_lights: Arc::new(MockKeyLights::default()),
        rooms: Arc::new(HeldNight::default()),
        night: Arc::new(HeldNight::default()),
        masters: Arc::new(HeldNight::default()),
        cluster: ClusterHaPorts::detached(),
    };
    spawn_mqtt_worker(bridge_rx, bundle.client, bundle.incoming, link, ports);
    mock
}
