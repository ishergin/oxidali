use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::host_node::{HostOptions, CLUSTER_PEER_PORT_ENV, NEIGHBOUR_HTTP_PORT_ENV, NODE_MAC_ENV};
use dali2rust_adapters::http::host::{run_blocking, HostServer};
use dali2rust_adapters::{build_router_with_bus_and_transport, BusStackRuntime, HardwareDisplay, StackOptions};
use dali2rust_api::http::router::Router;
use dali2rust_test_support::try_wait_until;
use serde_json::{json, Value};

const SETTLE: Duration = Duration::from_secs(30);
const ACCEPTED: u16 = 202;
const OK: u16 = 200;
const OWN: u8 = 0;
const NEIGHBOUR: u8 = 1;
const NEIGHBOURS_RECORD: &str = "/api/v1/cluster/channels/17";

struct Ports {
    http: u16,
    cluster: u16,
}

struct Node {
    router: Arc<Router>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    _runtime: Box<BusStackRuntime>,
}

impl Drop for Node {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Node {
    fn answer(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let response = self.router.dispatch(method, path, body.as_bytes());
        let status = response.status;
        (status, serde_json::from_slice(&response.into_body_bytes()).unwrap_or(Value::Null))
    }

    fn read(&self, path: &str) -> Value {
        self.answer("GET", path, "").1
    }

    fn join(&self, node_number: u8, port: u16) {
        let body = json!({ "cluster_name": "hall", "node_number": node_number, "port": port, "enabled": true });
        let (status, answer) = self.answer("PATCH", "/api/v1/cluster", &body.to_string());
        assert_eq!(status, OK, "{answer}");
    }

    fn heard(&self, other: u8) -> Value {
        let status = self.read("/api/v1/cluster/status");
        status["nodes"].as_array().into_iter().flatten().find(|node| node["node"] == other).cloned().unwrap_or(Value::Null)
    }

    fn settled_hearing(&self, other: u8) -> bool {
        self.read("/api/v1/cluster/status")["own"]["block"] == "settled" && self.heard(other)["heard"] == true
    }
}

fn two_free_udp_ports() -> [u16; 2] {
    let held = [0, 1].map(|_| UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).expect("bind"));
    held.each_ref().map(|socket| socket.local_addr().expect("addr").port())
}

fn host_options(index: u8, peer: &Ports) -> HostOptions {
    let env = HashMap::from([
        (NODE_MAC_ENV, index.to_string()),
        (CLUSTER_PEER_PORT_ENV, peer.cluster.to_string()),
        (NEIGHBOUR_HTTP_PORT_ENV, peer.http.to_string()),
    ]);
    HostOptions::from_lookup(|key| env.get(key).cloned()).expect("the dev server's options")
}

fn started(server: HostServer, host: &HostOptions) -> Node {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let options = host.apply(StackOptions::default());
    let (router, ws, runtime) = build_router_with_bus_and_transport("0.1.0-test", transport, HardwareDisplay::none(), options);
    let router = Arc::new(router);
    let stop = Arc::new(AtomicBool::new(false));
    let (served, flag) = (Arc::clone(&router), Arc::clone(&stop));
    let thread = std::thread::spawn(move || {
        let _ = run_blocking(&server, served, ws, &flag);
    });
    Node { router, stop, thread: Some(thread), _runtime: runtime }
}

fn two_host_nodes() -> (Node, Node, [Ports; 2]) {
    let servers = [HostServer::bind("127.0.0.1:0").expect("bind"), HostServer::bind("127.0.0.1:0").expect("bind")];
    let cluster = two_free_udp_ports();
    let ports = [0, 1].map(|index| Ports { http: servers[index].port(), cluster: cluster[index] });
    let [first_server, second_server] = servers;
    let first = started(first_server, &host_options(OWN, &ports[1]));
    let second = started(second_server, &host_options(NEIGHBOUR, &ports[0]));
    (first, second, ports)
}

#[test]
fn two_host_dev_server_nodes_on_loopback_hear_each_other_settle_and_relay_a_write_over_http() {
    let (first, second, ports) = two_host_nodes();
    first.join(OWN, ports[0].cluster);
    second.join(NEIGHBOUR, ports[1].cluster);
    let settled = || first.settled_hearing(NEIGHBOUR) && second.settled_hearing(OWN);
    assert!(try_wait_until(settled, SETTLE), "{} / {}", first.read("/api/v1/cluster/status"), second.read("/api/v1/cluster/status"));
    assert_eq!((first.heard(NEIGHBOUR)["address"].as_str(), second.heard(OWN)["address"].as_str()), (Some("127.0.0.1"), Some("127.0.0.1")));
    let (status, accepted) = first.answer("POST", "/api/v1/cluster/channels", r#"{"number":17,"name":"Porch"}"#);
    assert_eq!((status, accepted["type"].as_str()), (ACCEPTED, Some("cluster_relay")), "{accepted}");
    let path = format!("/api/v1/operations/{}", accepted["operation_id"].as_str().expect("an operation id"));
    let ended = || !["accepted", "running"].contains(&first.read(&path)["status"].as_str().unwrap_or("accepted"));
    assert!(try_wait_until(ended, SETTLE), "{}", first.read(&path));
    assert_eq!(first.read(&path)["result"]["outcome"], "applied", "{}", first.read(&path));
    let held = second.read(NEIGHBOURS_RECORD);
    assert_eq!((held["name"].as_str(), held["source"].as_str()), (Some("Porch"), Some("own")), "{held}");
}
