use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use cucumber::gherkin::{Feature, Scenario};
use cucumber::World;
use dali2rust_test_support::UnreadableSlices;
use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::{
    build_http_test_stack, BusStackRuntime, DaliRuntimeConfig, DisplayPanel, HttpTestPorts, PollerConfig, RecordingPanel, StaticAsset,
};
use dali2rust_bus::BusConfig;
use dali2rust_platform::cpu_load::CpuLoadPort;
use dali2rust_platform::dali::DaliTransport;
use dali2rust_platform::net::NetworkLink;
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_test_support::{MockNetworkLink, SkippingClock};
use network_time::NetworkTime;

pub mod button_wire;
pub mod held_flash;
pub mod network_time;
pub mod other_controller;
pub(crate) mod served_stack;
pub mod steps;
pub mod ws_client;

pub const WEB_FIXTURE_INDEX_HTML: &[u8] = include_bytes!("../fixtures/web/index.html.gz");
pub const WEB_FIXTURE_APP_JS: &[u8] = include_bytes!("../fixtures/web/app.js.gz");

const WEB_TEST_ASSETS: &[StaticAsset] = &[
    StaticAsset {
        route_path: "/",
        content_type: "text/html",
        gzip_body: WEB_FIXTURE_INDEX_HTML,
    },
    StaticAsset {
        route_path: "/assets/app.js",
        content_type: "application/javascript",
        gzip_body: WEB_FIXTURE_APP_JS,
    },
];

pub(crate) struct KeptAlive {
    _runtime: Box<BusStackRuntime>,
}

pub(crate) fn compose_stack<T: DaliTransport + Send + 'static>(
    transport: Arc<Mutex<T>>,
    (bus_config, runtime_config): (BusConfig, DaliRuntimeConfig),
    slices: Option<Arc<dyn SliceStore>>,
    ports: HttpTestPorts,
) -> served_stack::Composed {
    let (router, ws_hub, runtime) =
        build_http_test_stack("0.1.0-test", transport, bus_config, runtime_config, slices, WEB_TEST_ASSETS, ports);
    (router, ws_hub, KeptAlive { _runtime: runtime })
}

#[derive(Debug, World)]
#[world(init = Self::new)]
pub struct DaliWorld {
    server_port: u16,
    pub(crate) pinned_port: Option<u16>,
    pub(crate) stack: Option<served_stack::ServedStack>,
    last_response: Option<TestResponse>,
    dali_mock: Arc<Mutex<MockDaliTransport>>,
    mock_unblock_flag: Arc<AtomicBool>,
    mock_held_send: Arc<AtomicUsize>,
    mqtt_mock: Arc<dali2rust_mqtt_runtime::MockMqttClient>,
    display_panel: Arc<Mutex<RecordingPanel>>,
    persistence_slices: Option<Arc<UnreadableSlices>>,
    network_link: Option<([u8; 6], Option<[u8; 4]>, String)>,
    cpu_load: Option<Arc<steps::stats_steps::MeteredProcessor>>,
    runtime_config: DaliRuntimeConfig,
    poller_config: PollerConfig,
    pub stored_responses: Vec<TestResponse>,
    pub remembered_u64: Option<u64>,
    pub remembered_json: Option<serde_json::Value>,
    pub remembered_flag: Option<bool>,
    pub firmware_image_url: Option<String>,
    pub remembered_pair: Option<(u64, u64)>,
    pub background_handle: Option<thread::JoinHandle<Option<(TestResponse, Duration)>>>,
    pub ws_clients: Vec<ws_client::WsTestClient>,
    pub kept_body: Vec<u8>,
    pub kept_slices: Vec<(String, Vec<u8>)>,
    pub peer: Option<dali2rust_test_support::FakePeerController>,
    pub cluster: Option<steps::cluster_steps::ClusterRig>,
    pub button_storage: held_flash::ButtonStorage,
    pub clock: Arc<SkippingClock>,
    pub network_time: Arc<NetworkTime>,
    pub button: Option<steps::button_steps::ButtonRig>,
    pub button_wire: Option<Arc<Mutex<button_wire::ButtonWire>>>,
    pub others: BTreeMap<String, other_controller::OtherController>,
    pub(crate) turned_away: Option<other_controller::Face>,
    pub keypads: Vec<steps::keypad_steps::Keypad>,
    last_request_elapsed: Option<Duration>,
}

#[derive(Debug, Clone)]
pub struct TestResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: String,
    pub content_encoding: String,
    pub headers: Vec<(String, String)>,
}

impl DaliWorld {
    fn new() -> Self {
        let mut world = Self::without_a_server();
        world.start_test_server();
        world
    }

    fn without_a_server() -> Self {
        let dali_mock = MockDaliTransport::new();
        let (mock_unblock_flag, mock_held_send) = (dali_mock.get_unblock_flag(), dali_mock.held_send());
        Self {
            server_port: 0,
            pinned_port: None,
            stack: None,
            last_response: None,
            last_request_elapsed: None,
            dali_mock: Arc::new(Mutex::new(dali_mock)),
            mock_unblock_flag,
            mock_held_send,
            mqtt_mock: dali2rust_mqtt_runtime::MockMqttClient::bundle().0,
            display_panel: Arc::new(Mutex::new(RecordingPanel::default())),
            persistence_slices: None,
            network_link: None,
            cpu_load: None,
            runtime_config: DaliRuntimeConfig::default(),
            poller_config: PollerConfig::default(),
            stored_responses: Vec::new(),
            remembered_u64: None,
            remembered_json: None,
            remembered_flag: None,
            firmware_image_url: None,
            remembered_pair: None,
            background_handle: None,
            ws_clients: Vec::new(),
            kept_body: Vec::new(),
            kept_slices: Vec::new(),
            peer: None,
            cluster: None,
            button_storage: held_flash::ButtonStorage::default(),
            clock: Arc::default(),
            network_time: Arc::default(),
            button: None,
            button_wire: None,
            others: BTreeMap::new(),
            turned_away: None,
            keypads: Vec::new(),
        }
    }

    fn start_test_server(&mut self) {
        self.launch_server(BusConfig::default(), self.runtime_config);
    }

    fn launch_server(&mut self, bus_config: BusConfig, runtime_config: DaliRuntimeConfig) {
        let composed = match self.button_wire.clone() {
            Some(wire) => self.compose(button_wire::ControllerSeat::first(wire), bus_config, runtime_config),
            None => self.compose(self.dali_mock.clone(), bus_config, runtime_config),
        };
        let stack = served_stack::ServedStack::serve(self.pinned_port, composed);
        self.server_port = stack.port();
        self.stack = Some(stack);
    }

    fn compose<T: DaliTransport + Send + 'static>(
        &mut self,
        transport: Arc<Mutex<T>>,
        bus_config: BusConfig,
        runtime_config: DaliRuntimeConfig,
    ) -> served_stack::Composed {
        compose_stack(transport, (bus_config, runtime_config), self.persistence_slices_api(), self.test_ports())
    }

    pub fn peer(&self) -> &dali2rust_test_support::FakePeerController {
        self.peer.as_ref().expect("a peer controller is listening")
    }

    pub fn persistence_slices(&self) -> &UnreadableSlices {
        self.persistence_slices.as_deref().expect("in-memory slice persistence is enabled")
    }

    fn persistence_slices_api(&self) -> Option<Arc<dyn SliceStore>> {
        self.persistence_slices
            .as_ref()
            .map(|fs| Arc::clone(fs) as Arc<dyn SliceStore>)
    }

    fn reset_mock_transport(&mut self) {
        if let Some(wire) = &self.button_wire {
            wire.lock().expect("the button bus").meet_new_controller();
        }
        let mock = MockDaliTransport::new();
        self.keypads.iter().for_each(|keypad| keypad.answer_on(&mock));
        self.mock_unblock_flag = mock.get_unblock_flag();
        self.mock_held_send = mock.held_send();
        self.dali_mock = Arc::new(Mutex::new(mock));
    }

    pub fn stop_server(&mut self) {
        for client in &mut self.ws_clients {
            client.close();
        }
        self.ws_clients.clear();
        self.release_held_send();
        self.button_storage.leave_the_controller();
        self.stack = None;
    }

    pub fn restart_server_with_config(&mut self, bus_config: BusConfig) {
        self.restart_server_with_configs(bus_config, self.runtime_config);
    }

    pub fn restart_server_with_configs(
        &mut self,
        bus_config: BusConfig,
        runtime_config: DaliRuntimeConfig,
    ) {
        self.stop_server();
        self.runtime_config = runtime_config;
        self.reset_mock_transport();
        self.launch_server(bus_config, runtime_config);
    }

    pub fn restart_server(&mut self) {
        self.restart_server_with_config(BusConfig::default());
    }

    pub fn restart_server_with_probe_period(&mut self, probe_period: Duration) {
        self.poller_config = PollerConfig { probe_period, ..PollerConfig::default() };
        self.restart_server();
    }

    pub fn run_on_network_link(&mut self, mac: [u8; 6], ipv4: Option<[u8; 4]>, hostname: String) {
        self.network_link = Some((mac, ipv4, hostname));
        self.restart_server();
    }

    pub fn run_on_processor(&mut self, load: Arc<steps::stats_steps::MeteredProcessor>) {
        self.cpu_load = Some(load);
        self.restart_server();
    }

    fn test_ports(&mut self) -> HttpTestPorts {
        let (mqtt_mock, mqtt_bundle) = dali2rust_mqtt_runtime::MockMqttClient::bundle();
        self.mqtt_mock = mqtt_mock;
        let network_link = self.network_link.as_ref().map(|(mac, ipv4, hostname)| {
            Arc::new(MockNetworkLink::new(*mac, *ipv4, hostname)) as Arc<dyn NetworkLink>
        });
        self.display_panel = Arc::new(Mutex::new(RecordingPanel::default()));
        let display_panel: Arc<Mutex<dyn DisplayPanel>> = self.display_panel.clone();
        HttpTestPorts {
            mqtt_client: Some(mqtt_bundle),
            network_link,
            cpu_load: self.cpu_load.clone().map(|load| load as Arc<dyn CpuLoadPort>),
            poller_config: self.poller_config,
            display_panel: Some(display_panel),
            button_flash: Some(self.button_storage.flash()),
            clock: Some(Arc::clone(&self.clock) as _),
            wall_clock: Some(self.network_time.read_by(&self.clock)),
            cluster: self.cluster.as_ref().map(steps::cluster_steps::ClusterRig::composition),
        }
    }

    pub fn display_panel(&self) -> &Arc<Mutex<RecordingPanel>> {
        &self.display_panel
    }

    pub fn enable_in_memory_persistence(&mut self) {
        if self.persistence_slices.is_none() {
            self.persistence_slices = Some(Arc::new(UnreadableSlices::default()));
        }
    }

    pub fn start_on_a_blank_board(&mut self) {
        self.persistence_slices = Some(Arc::new(UnreadableSlices::default()));
        self.restart_server();
    }

    pub fn send_http_request_raw(
        port: u16,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        content_type: &str,
    ) -> TestResponse {
        Self::send_http_request_with_headers(port, method, path, body, content_type, "127.0.0.1", "")
    }

    fn send_http_request_with_headers(
        port: u16,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        content_type: &str,
        host: &str,
        extra_headers: &str,
    ) -> TestResponse {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("tcp connect");
        let body_content = body.map(|b| b.to_vec()).unwrap_or_default();
        let content_length = body_content.len();

        let req = if content_length > 0 {
            format!(
                "{method} {path} HTTP/1.1\r\n\
                 Host: {host}\r\n\
                 {extra_headers}\
                 Content-Type: {content_type}\r\n\
                 Content-Length: {content_length}\r\n\
                 Connection: close\r\n\r\n"
            )
        } else {
            format!(
                "{method} {path} HTTP/1.1\r\n\
                 Host: {host}\r\n\
                 {extra_headers}\
                 Connection: close\r\n\r\n"
            )
        };

        stream.write_all(req.as_bytes()).expect("write request");
        if content_length > 0 {
            stream.write_all(&body_content).expect("write body");
        }
        Self::read_test_response(stream)
    }

    pub fn send_http_request_from_origin(&mut self, method: &str, path: &str, body: Option<&[u8]>, origin: &str) {
        let origin_header = format!("Origin: {origin}\r\n");
        let response = Self::send_http_request_with_headers(
            self.server_port,
            method,
            path,
            body,
            "application/json",
            "127.0.0.1",
            &origin_header,
        );
        self.last_response = Some(response);
    }

    pub fn send_declared_body(&mut self, path: &str, declared: usize, carried: usize) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.server_port)).expect("tcp connect");
        let head = format!(
            "POST {path} HTTP/1.1\r\n\
             Host: 127.0.0.1\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {declared}\r\n\
             Connection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).expect("write request");
        stream.write_all(&vec![b' '; carried]).expect("write body");
        stream.shutdown(std::net::Shutdown::Write).expect("half-close");
        self.last_response = Some(Self::read_test_response(stream));
    }

    fn read_test_response(mut stream: TcpStream) -> TestResponse {
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).expect("read response");
        let s = String::from_utf8_lossy(&buf);

        let sep = s
            .find("\r\n\r\n")
            .expect("response should have header/body separator");
        let header_part = &s[..sep];
        let body_part = &buf[sep + 4..];

        let status: u16 = header_part
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        let header_value = |name: &str| {
            header_part
                .lines()
                .find(|l| l.to_lowercase().starts_with(name))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
                .unwrap_or_default()
        };
        let content_type_resp = header_value("content-type:");
        let content_encoding_resp = header_value("content-encoding:");

        let headers = header_part
            .lines()
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_lowercase(), value.trim().to_string()))
            .collect();
        TestResponse {
            status,
            body: body_part.to_vec(),
            content_type: content_type_resp,
            content_encoding: content_encoding_resp,
            headers,
        }
    }

    pub fn send_http_request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        content_type: &str,
    ) {
        let started = Instant::now();
        let response =
            Self::send_http_request_raw(self.server_port, method, path, body, content_type);
        self.last_request_elapsed = Some(started.elapsed());
        self.last_response = Some(response);
    }

    pub fn send_http_request_background(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        content_type: &str,
    ) {
        let port = self.server_port;
        let method = method.to_string();
        let path = path.to_string();
        let body = body.map(|b| b.to_vec());
        let content_type = content_type.to_string();

        if let Some(h) = self.background_handle.take() {
            let _ = h.join();
        }
        self.background_handle = Some(thread::spawn(move || {
            let started = Instant::now();
            let response =
                Self::send_http_request_raw(port, &method, &path, body.as_deref(), &content_type);
            Some((response, started.elapsed()))
        }));
    }

    pub fn drain_background(&mut self) {
        if let Some(h) = self.background_handle.take() {
            if let Ok(Some((response, elapsed))) = h.join() {
                self.last_request_elapsed = Some(elapsed);
                self.last_response = Some(response);
            }
        }
    }

    pub fn last_response(&self) -> Option<&TestResponse> {
        self.last_response.as_ref()
    }

    pub fn last_request_elapsed(&self) -> Option<Duration> {
        self.last_request_elapsed
    }

    pub fn dali_mock(&self) -> &Arc<Mutex<MockDaliTransport>> {
        &self.dali_mock
    }

    pub fn held_send(&self) -> &Arc<AtomicUsize> {
        &self.mock_held_send
    }

    pub fn release_held_send(&self) {
        self.mock_unblock_flag.store(false, Ordering::Release);
    }

    pub fn mqtt_mock(&self) -> &Arc<dali2rust_mqtt_runtime::MockMqttClient> {
        &self.mqtt_mock
    }

    pub fn server_port(&self) -> u16 {
        self.server_port
    }
}

impl Drop for DaliWorld {
    fn drop(&mut self) {
        self.stop_server();
        if let Some(h) = self.background_handle.take() {
            let _ = h.join();
        }
    }
}

const STAGE_TAG_PREFIX: &str = "stage-";

fn stage_of<'a>(feature: &'a Feature, scenario: &'a Scenario) -> Option<&'a str> {
    let own = |tags: &'a [String]| tags.iter().find_map(|t| t.strip_prefix(STAGE_TAG_PREFIX));
    own(&scenario.tags).or_else(|| own(&feature.tags))
}

fn features_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("features")
}

fn feature_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).expect("features directory");
    for path in entries.map(|entry| entry.expect("features entry").path()) {
        if path.is_dir() {
            feature_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "feature") {
            out.push(path);
        }
    }
}

fn scenario_count(path: &Path) -> usize {
    let text = std::fs::read_to_string(path).expect("feature file");
    text.lines().filter(|line| line.trim_start().starts_with("Scenario")).count()
}

fn shard_table(shards: usize) -> HashMap<PathBuf, usize> {
    let mut files = Vec::new();
    feature_files(&features_dir(), &mut files);
    let mut weighted: Vec<(usize, PathBuf)> = files.into_iter().map(|p| (scenario_count(&p), p)).collect();
    weighted.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut load = vec![0usize; shards];
    let mut table = HashMap::new();
    for (count, path) in weighted {
        let lightest = (0..shards).min_by_key(|&shard| load[shard]).unwrap_or(0);
        load[lightest] += count;
        table.insert(path, lightest);
    }
    table
}

fn in_shard(feature: &Feature) -> bool {
    static TABLE: OnceLock<Option<(usize, HashMap<PathBuf, usize>)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let spec = std::env::var("BDD_SHARD").ok()?;
        let (index, count) = spec.split_once('/').expect("BDD_SHARD is <index>/<count>");
        let count: usize = count.parse().expect("BDD_SHARD count");
        Some((index.parse().expect("BDD_SHARD index"), shard_table(count.max(1))))
    });
    let Some((index, table)) = table else {
        return true;
    };
    let path = feature.path.as_ref().expect("a parsed feature has a path");
    let shard = table.get(path).unwrap_or_else(|| panic!("{} is not in the shard table", path.display()));
    shard == index
}

fn selected(feature: &Feature, scenario: &Scenario) -> bool {
    let has_wip = feature.tags.iter().chain(&scenario.tags).any(|t| t == "wip");
    let features_ok = std::env::var("ONLY_FEATURES").ok().is_none_or(|pat| {
        feature
            .path
            .as_ref()
            .is_some_and(|p| p.to_string_lossy().contains(pat.as_str()))
    });
    let stage_ok = std::env::var("ONLY_STAGE")
        .ok()
        .is_none_or(|stage| stage_of(feature, scenario) == Some(stage.as_str()));
    !has_wip && features_ok && stage_ok && in_shard(feature)
}

fn main() {
    futures::executor::block_on(
        DaliWorld::cucumber()
            .max_concurrent_scenarios(1)
            .fail_on_skipped()
            .filter_run_and_exit(features_dir(), |feature, _, scenario| selected(feature, scenario)),
    );
}
