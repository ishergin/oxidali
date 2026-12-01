use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::http::host::{run_blocking, HostServer};
use dali2rust_adapters::{build_http_test_stack, DaliRuntimeConfig, HttpTestPorts, PollerConfig};
use dali2rust_api::ha::face::cluster_id;
use dali2rust_bus::BusConfig;
use dali2rust_cluster_runtime::frame::cluster_tag;
use dali2rust_mqtt_runtime::{MockMqttClient, PublishedMessage};
use dali2rust_platform::net::{node_name, NetworkLink};
use dali2rust_test_support::{try_wait_until, wait_for_tcp_ready, wait_until, MockNetworkLink};

use crate::steps::cluster_steps::{hardware_address, ipv4, rig, ClusterRig};
use crate::steps::polling::fetch_json;
use crate::{DaliWorld, StackKeepAlive};

const SECOND_BOOT_EPOCH: u32 = 0x0C1A_0003;
const SERVER_READY: Duration = Duration::from_secs(2);
const SECOND_DEADLINE: Duration = Duration::from_secs(4);
const FACE_DEADLINE: Duration = Duration::from_secs(12);

pub(crate) struct SecondController {
    port: u16,
    address: [u8; 4],
    stop: Arc<AtomicBool>,
    server: Option<JoinHandle<()>>,
    mqtt: Arc<MockMqttClient>,
    stack: Option<StackKeepAlive>,
}

impl SecondController {
    fn ports(rig: &ClusterRig, mac: [u8; 6], address: [u8; 4]) -> (Arc<MockMqttClient>, HttpTestPorts) {
        let (mqtt, bundle) = MockMqttClient::bundle();
        let link = Arc::new(MockNetworkLink::new(mac, Some(address), &node_name(mac))) as Arc<dyn NetworkLink>;
        let ports = HttpTestPorts {
            mqtt_client: Some(bundle),
            network_link: Some(link),
            poller_config: PollerConfig::default(),
            display_panel: None,
            cluster: Some(rig.composition_at(address, SECOND_BOOT_EPOCH)),
        };
        (mqtt, ports)
    }

    fn launch(rig: &ClusterRig, mac: [u8; 6], address: [u8; 4]) -> Self {
        let (mqtt, ports) = Self::ports(rig, mac, address);
        let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
        let config = (BusConfig::default(), DaliRuntimeConfig::default());
        let (router, ws_hub, runtime) =
            build_http_test_stack("0.1.0-test", transport, config.0, config.1, None, crate::WEB_TEST_ASSETS, ports);
        let server = HostServer::bind("127.0.0.1:0").expect("bind the second controller's server");
        let (port, stop) = (server.port(), Arc::new(AtomicBool::new(false)));
        let stopping = Arc::clone(&stop);
        let router = Arc::new(router);
        let thread = thread::spawn(move || {
            let _ = run_blocking(&server, router, ws_hub, &stopping);
        });
        wait_for_tcp_ready(port, SERVER_READY);
        Self { port, address, stop, server: Some(thread), mqtt, stack: Some(StackKeepAlive::new(runtime)) }
    }

    fn send_ok(&self, method: &str, path: &str, body: &str) {
        let response = DaliWorld::send_http_request_raw(self.port, method, path, Some(body.as_bytes()), "application/json");
        assert_eq!(response.status, 200, "{method} {path} on the second controller: {}", String::from_utf8_lossy(&response.body));
    }
}

impl std::fmt::Debug for SecondController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecondController").field("port", &self.port).finish_non_exhaustive()
    }
}

impl Drop for SecondController {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        self.stack = None;
    }
}

fn second(world: &mut DaliWorld) -> &SecondController {
    rig(world).second.as_ref().expect("a second controller runs on the hub")
}

fn is_cluster_config(topic: &str, cluster: &str) -> bool {
    let parts: Vec<&str> = topic.split('/').collect();
    matches!(parts.as_slice(), [_, _, owner, _, "config"] if *owner == cluster)
}

fn cluster_of(name: &str) -> String {
    cluster_id(cluster_tag(name))
}

fn last_payloads(published: &[PublishedMessage], keep: impl Fn(&str) -> bool) -> BTreeMap<String, (Vec<u8>, bool)> {
    let kept = published.iter().filter(|message| keep(&message.topic));
    kept.map(|message| (message.topic.clone(), (message.payload.clone(), message.retain))).collect()
}

fn shown_configs(mqtt: &MockMqttClient, cluster: &str) -> usize {
    let configs = last_payloads(&mqtt.published(), |topic| is_cluster_config(topic, cluster));
    configs.values().filter(|(payload, _)| !payload.is_empty()).count()
}

// CLU-368 CLU-370 CLU-371
#[given(regex = r#"^a second controller runs on the cluster hub as board "([0-9a-f:]{17})" at "([0-9.]+)" with controller id "([^"]*)"$"#)]
async fn second_controller_runs(world: &mut DaliWorld, mac: String, address: String, controller_id: String) {
    let rig = rig(world);
    let second = SecondController::launch(rig, hardware_address(&mac), ipv4(&address));
    let bridge = format!(r#"{{"enabled":true,"broker_host":"broker.test","controller_id":"{controller_id}"}}"#);
    second.send_ok("PATCH", "/api/v1/settings/home-assistant", &bridge);
    rig.second = Some(second);
}

// CLU-368 CLU-370 CLU-371
#[when(regex = r#"^I PATCH JSON (.+?) to "([^"]+)" on the second controller$"#)]
async fn patch_on_second(world: &mut DaliWorld, body: String, path: String) {
    second(world).send_ok("PATCH", &path, &body);
}

// CLU-368
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" on the second controller should eventually be "([^"]*)"$"#)]
async fn second_pointer_eventually(world: &mut DaliWorld, pointer: String, path: String, expected: String) {
    let port = second(world).port;
    let read = || fetch_json(port, &path).and_then(|json| json.pointer(&pointer).cloned());
    let text = |value: serde_json::Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    wait_until(|| read().map(text).as_deref() == Some(expected.as_str()), SECOND_DEADLINE);
    assert_eq!(read().map(text).as_deref(), Some(expected.as_str()), "{path}{pointer} on the second controller");
}

// CLU-368 MQTT-042 CLU-370 CLU-371 MQTT-044 MQTT-045
#[then(regex = r#"^(this|the second) controller should eventually publish (\d+) discovery configs? of cluster "([^"]*)"$"#)]
async fn publishes_configs(world: &mut DaliWorld, controller: String, count: usize, name: String) {
    let mqtt = if controller == "this" { Arc::clone(world.mqtt_mock()) } else { Arc::clone(&second(world).mqtt) };
    let cluster = cluster_of(&name);
    let shown = try_wait_until(|| shown_configs(&mqtt, &cluster) == count, FACE_DEADLINE);
    let topics: Vec<String> = mqtt.published().into_iter().map(|message| message.topic).filter(|topic| topic.contains(&cluster)).collect();
    assert!(shown, "{count} configs of {cluster}; published {topics:?}");
}

// CLU-368 CLU-370 CLU-371
#[when("the second controller falls silent on the cluster hub")]
async fn second_falls_silent(world: &mut DaliWorld) {
    let address = second(world).address;
    rig(world).hub().lose_sends(move |datagram| datagram.source == address);
}

// CLU-368
#[then(regex = r#"^this controller should eventually publish every topic of cluster "([^"]*)" with the bytes the second controller published there$"#)]
async fn takes_over_byte_for_byte(world: &mut DaliWorld, name: String) {
    let marker = format!("/{}/", cluster_of(&name));
    let theirs = last_payloads(&second(world).mqtt.published(), |topic| topic.contains(&marker));
    assert!(!theirs.is_empty(), "the second controller published nothing of {marker}");
    let mqtt = Arc::clone(world.mqtt_mock());
    let ours = || last_payloads(&mqtt.published(), |topic| topic.contains(&marker));
    try_wait_until(|| ours() == theirs, FACE_DEADLINE);
    assert_eq!(ours(), theirs, "this controller's publishes of {marker} differ from the second controller's");
}

// CLU-370 CLU-371
#[when("the second controller loses its broker")]
async fn second_loses_broker(world: &mut DaliWorld) {
    let mqtt = &second(world).mqtt;
    mqtt.fail_next_connects(u32::MAX);
    mqtt.set_connected(false);
}

// CLU-370 CLU-371
#[then(regex = r#"^the second controller should have published (\d+) times? on discovery configs of cluster "([^"]*)"$"#)]
async fn second_config_publishes(world: &mut DaliWorld, count: usize, name: String) {
    let cluster = cluster_of(&name);
    let published = second(world).mqtt.published();
    let configs: Vec<&PublishedMessage> = published.iter().filter(|message| is_cluster_config(&message.topic, &cluster)).collect();
    assert_eq!(configs.len(), count, "the second controller's publishes on the configs of {cluster}: {configs:?}");
}

fn retained_configs(mqtt: &MockMqttClient, cluster: &str) -> BTreeMap<String, (Vec<u8>, bool)> {
    let retained: Vec<PublishedMessage> = mqtt.published().into_iter().filter(|message| message.retain).collect();
    last_payloads(&retained, |topic| is_cluster_config(topic, cluster))
}

fn broker_configs(theirs: &MockMqttClient, ours: &MockMqttClient, cluster: &str) -> BTreeMap<String, (Vec<u8>, bool)> {
    let mut held = retained_configs(theirs, cluster);
    held.extend(retained_configs(ours, cluster));
    held.retain(|_, (payload, _)| !payload.is_empty());
    held
}

// CLU-370 CLU-371
#[then(regex = r#"^the broker shared with the second controller should eventually hold (\d+) discovery configs? of cluster "([^"]*)"$"#)]
async fn shared_broker_configs(world: &mut DaliWorld, count: usize, name: String) {
    let cluster = cluster_of(&name);
    let (theirs, ours) = (Arc::clone(&second(world).mqtt), Arc::clone(world.mqtt_mock()));
    let held = try_wait_until(|| broker_configs(&theirs, &ours, &cluster).len() == count, FACE_DEADLINE);
    assert!(held, "the broker holds {count} configs of {cluster}; it holds {:?}", broker_configs(&theirs, &ours, &cluster).keys().collect::<Vec<_>>());
}

// MQTT-042
#[then(regex = r#"^MQTT should have no discovery config of cluster "([^"]*)" but the retracted scene select$"#)]
async fn no_cluster_config(world: &mut DaliWorld, name: String) {
    let cluster = cluster_of(&name);
    let select = format!("/select/{cluster}/scene_select/config");
    let published = world.mqtt_mock().published();
    let configs: Vec<&PublishedMessage> = published.iter().filter(|message| is_cluster_config(&message.topic, &cluster)).collect();
    let retraction = |message: &&PublishedMessage| message.topic.ends_with(&select) && message.payload.is_empty() && message.retain;
    assert!(configs.iter().all(retraction), "a cluster without channels or scenes published {configs:?}");
}
