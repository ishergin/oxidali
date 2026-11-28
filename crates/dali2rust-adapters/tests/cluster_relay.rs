use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use dali2rust_adapters::dali::MockDaliTransport;
use dali2rust_adapters::http::host::{run_blocking, HostServer};
use dali2rust_adapters::BusStackRuntime;
use dali2rust_api::http::router::Router;
use dali2rust_cluster_runtime::relay::{RelayComposition, RelayTiming};
use dali2rust_platform::http_fetch::TcpHttpFetch;
use dali2rust_test_support::{try_wait_until, ClusterHub, NeighbourTable};
use serde_json::{json, Value};

mod cluster_node;

use cluster_node::{stack_relaying, Board};

const PULSE_PERIOD_MS: u32 = 250;
const SETTLE: Duration = Duration::from_secs(10);
const ACCEPTED: u16 = 202;
const OWN: u8 = 0;
const NEIGHBOUR: u8 = 1;

const FIRST: Board = Board { mac: [0x02, 0, 0, 0x0c, 0x0d, 0x01], address: [10, 0, 0, 1], epoch: 31 };
const SECOND: Board = Board { mac: [0x02, 0, 0, 0x0c, 0x0d, 0x02], address: [10, 0, 0, 2], epoch: 32 };

struct Node {
    router: Arc<Router>,
    _runtime: Box<BusStackRuntime>,
}

struct Served {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Served {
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

    fn join(&self, node_number: u8) {
        let body = json!({ "cluster_name": "hall", "node_number": node_number, "enabled": true }).to_string();
        assert_eq!(self.answer("PATCH", "/api/v1/cluster", &body).0, 200);
    }

    fn settled(&self) -> bool {
        self.read("/api/v1/cluster/status")["own"]["block"] == "settled"
    }

    fn relayed(&self, method: &str, path: &str, body: &str) -> Value {
        let (status, answer) = self.answer(method, path, body);
        assert_eq!(status, ACCEPTED, "{method} {path}: {answer}");
        assert_eq!(answer["type"], "cluster_relay");
        answer
    }

    fn ends(&self, accepted: &Value) -> Value {
        let path = format!("/api/v1/operations/{}", accepted["operation_id"].as_str().expect("an operation id"));
        let ended = || !["accepted", "running"].contains(&self.read(&path)["status"].as_str().unwrap_or("accepted"));
        assert!(try_wait_until(ended, SETTLE), "{path}: {}", self.read(&path));
        self.read(&path)
    }
}

fn served(router: &Arc<Router>, ws: Arc<dali2rust_adapters::WsHub>) -> (Served, u16) {
    let server = HostServer::bind("127.0.0.1:0").expect("bind the neighbour's server");
    let port = server.port();
    let stop = Arc::new(AtomicBool::new(false));
    let (router, flag) = (Arc::clone(router), Arc::clone(&stop));
    let thread = std::thread::spawn(move || {
        let _ = run_blocking(&server, router, ws, &flag);
    });
    (Served { stop, thread: Some(thread) }, port)
}

fn relaying_pair() -> (Arc<ClusterHub>, Node, Node, Served) {
    let hub = Arc::new(ClusterHub::new());
    let table = Arc::new(NeighbourTable::default());
    let relay = RelayComposition { address: Arc::clone(&table) as _, fetch: Arc::new(TcpHttpFetch), timing: RelayTiming::PRODUCTION };
    let wire = || Arc::new(Mutex::new(MockDaliTransport::new()));
    let (router, _ws, runtime) = stack_relaying(&hub, &FIRST, PULSE_PERIOD_MS, wire(), relay);
    let first = Node { router: Arc::new(router), _runtime: runtime };
    let (router, ws, runtime) = stack_relaying(&hub, &SECOND, PULSE_PERIOD_MS, wire(), RelayComposition::default());
    let second = Node { router: Arc::new(router), _runtime: runtime };
    let (server, port) = served(&second.router, ws);
    table.set(NEIGHBOUR, &format!("http://127.0.0.1:{port}"));
    first.join(OWN);
    second.join(NEIGHBOUR);
    assert!(try_wait_until(|| first.settled() && second.settled(), SETTLE), "both blocks settled");
    (hub, first, second, server)
}

fn reference(record: &Value) -> Value {
    json!({ "number": record["number"], "birth_mark": record["birth_mark"] })
}

#[test]
fn a_record_in_the_neighbours_block_is_created_there_through_this_node() {
    let (_hub, first, second, _served) = relaying_pair();
    let accepted = first.relayed("POST", "/api/v1/cluster/channels", r#"{"number":17,"name":"Hall"}"#);
    assert_eq!(accepted["node"], NEIGHBOUR);
    let ended = first.ends(&accepted);
    assert_eq!((ended["status"].as_str(), ended["result"]["outcome"].as_str()), (Some("succeeded"), Some("applied")));
    let held = second.read("/api/v1/cluster/channels/17");
    assert_eq!((held["name"].as_str(), held["home_node"].as_u64()), (Some("Hall"), Some(u64::from(NEIGHBOUR))));
    assert_eq!(held["birth_mark"]["nonce"], accepted["nonce"], "the record the relay created");
}

#[test]
fn a_part_on_the_neighbour_written_through_this_node_lands_there_and_shows_in_the_merged_lists() {
    let (_hub, first, second, _served) = relaying_pair();
    let (status, channel) = first.answer("POST", "/api/v1/cluster/channels", r#"{"number":2,"name":"Corridor"}"#);
    assert_eq!(status, 201, "{channel}");
    let part = json!({ "record": reference(&channel), "send": true, "accept": true }).to_string();
    let accepted = first.relayed("PUT", "/api/v1/cluster/nodes/1/channel-parts/0/5", &part);
    let ended = first.ends(&accepted);
    assert_eq!((ended["status"].as_str(), ended["result"]["outcome"].as_str()), (Some("succeeded"), Some("applied")));
    let landed = second.read("/api/v1/cluster/channel-parts/0/5");
    assert_eq!((landed["record"]["number"].as_u64(), landed["send"].as_bool()), (Some(2), Some(true)));
    let merged = || first.read("/api/v1/cluster/nodes/1/channel-parts")["channel_parts"][0]["group"] == 5;
    assert!(try_wait_until(merged, SETTLE), "{}", first.read("/api/v1/cluster/nodes/1/channel-parts"));
    assert_eq!(first.read("/api/v1/stats")["cluster"]["relays_sent_total"], 1);
}

#[test]
fn a_part_on_this_node_through_the_node_route_is_written_here_and_answers_like_the_own_route() {
    let (_hub, first, _second, _served) = relaying_pair();
    let (_, channel) = first.answer("POST", "/api/v1/cluster/channels", r#"{"number":3,"name":"Porch"}"#);
    let part = json!({ "record": reference(&channel), "send": true, "accept": false }).to_string();
    let (status, own) = first.answer("PUT", "/api/v1/cluster/nodes/0/channel-parts/0/6", &part);
    assert_eq!(status, 200, "{own}");
    assert_eq!((own["group"].as_u64(), own["link"].as_str()), (Some(6), Some("live")));
    assert_eq!(first.read("/api/v1/stats")["cluster"]["relays_sent_total"], 0);
}
