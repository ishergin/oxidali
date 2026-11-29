use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::BusStackRuntime;
use dali2rust_api::http::router::Router;
use dali2rust_gear_model::GearSpec;
use dali2rust_test_support::{try_wait_until, ClusterHub};
use serde_json::{json, Value};

mod cluster_node;

use cluster_node::{stack_on, Board};

const PULSE_PERIOD_MS: u32 = 250;
const SETTLE: Duration = Duration::from_secs(10);
const OK: u16 = 200;
const CREATED: u16 = 201;
const ACCEPTED: u16 = 202;
const FIRST_SHORT: u8 = 0;
const SECOND_SHORT: u8 = 1;
const FIRST_CHANNEL: u8 = 2;
const SECOND_CHANNEL: u8 = 17;
const FIRST_GROUP: u8 = 0;
const SECOND_GROUP: u8 = 1;
const GROUP_0_PRESENT: u16 = 0x8191;
const GROUP_1_PRESENT: u16 = 0x8391;
const BROADCAST_PRESENT: u16 = 0xFF91;
const ADD_SHORT_0_TO_GROUP_0: u16 = 0x0160;
const ADD_SHORT_1_TO_GROUP_0: u16 = 0x0360;
const ADD_SHORT_1_TO_GROUP_1: u16 = 0x0361;
const QUERY_GROUPS_LOW_OF_SHORT_0: u16 = 0x01C0;
const QUERY_GROUPS_HIGH_OF_SHORT_0: u16 = 0x01C1;
const QUERY_GROUPS_LOW_OF_SHORT_1: u16 = 0x03C0;
const QUERY_GROUPS_HIGH_OF_SHORT_1: u16 = 0x03C1;

const FIRST: Board = Board { mac: [0x02, 0, 0, 0x0f, 0x0e, 0x01], address: [10, 0, 3, 1], epoch: 51 };
const SECOND: Board = Board { mac: [0x02, 0, 0, 0x0f, 0x0e, 0x02], address: [10, 0, 3, 2], epoch: 52 };

type Wire = Arc<Mutex<SimDaliTransport>>;

struct Node {
    router: Router,
    _runtime: Box<BusStackRuntime>,
}

impl Node {
    fn send(&self, method: &str, path: &str, body: &str) -> Value {
        let response = self.router.dispatch(method, path, body.as_bytes());
        let status = response.status;
        let answer = serde_json::from_slice(&response.into_body_bytes()).unwrap_or(Value::Null);
        assert!([OK, CREATED, ACCEPTED].contains(&status), "{method} {path} answered {status}: {answer}");
        answer
    }

    fn read(&self, path: &str) -> Value {
        let response = self.router.dispatch("GET", path, &[]);
        serde_json::from_slice(&response.into_body_bytes()).unwrap_or(Value::Null)
    }

    fn wait(&self, path: &str, pointer: &str, wanted: &Value) {
        let holds = || self.read(path).pointer(pointer) == Some(wanted);
        assert!(try_wait_until(holds, SETTLE), "{path}{pointer} never read {wanted}: {}", self.read(path));
    }

    fn bind_lamp_1_to(&self, short: u8) {
        self.send("POST", "/api/v1/adapters/0/discovery-runs", r#"{"mode":"scan_known_short_addresses"}"#);
        let device = format!("/api/v1/adapters/0/physical-devices/{short}");
        self.wait(&device, "/short_address", &json!(short));
        self.send("PUT", "/api/v1/adapters/0/virtual-lamps/1/binding", &json!({ "physical_short_address": short }).to_string());
    }

    fn channel(&self, number: u8, name: &str) -> Value {
        self.send("POST", "/api/v1/cluster/channels", &json!({ "number": number, "name": name }).to_string());
        self.read(&format!("/api/v1/cluster/channels/{number}"))
    }

    fn join(&self, settings: &Value) {
        self.send("PATCH", "/api/v1/cluster", &settings.to_string());
    }

    fn settled(&self) -> bool {
        self.read("/api/v1/cluster/status")["own"]["block"] == "settled"
    }

    fn batch(&self, path: &str, channel: &Value) {
        let body = json!({ "channels": [{ "number": channel["number"], "birth_mark": channel["birth_mark"], "virtual_lamps": [1] }] });
        let accepted = self.send("PUT", path, &body.to_string());
        let operation = format!("/api/v1/operations/{}", accepted["operation_id"].as_str().expect("an operation id"));
        self.wait(&operation, "/status", &json!("succeeded"));
    }
}

fn shared_wire() -> Wire {
    let gears = vec![GearSpec::dt6(Some(FIRST_SHORT), 0x0001_0203), GearSpec::dt6(Some(SECOND_SHORT), 0x0004_0506)];
    Arc::new(Mutex::new(SimDaliTransport::new(gears)))
}

fn sent_after(wire: &Wire, mark: usize) -> Vec<u16> {
    wire.lock().expect("the shared wire").sent_frames().split_off(mark)
}

fn sent(wire: &Wire) -> usize {
    wire.lock().expect("the shared wire").sent_frames().len()
}

fn groups_of(wire: &Wire) -> Vec<u16> {
    wire.lock().expect("the shared wire").fleet().gears().iter().map(|gear| gear.groups).collect()
}

fn pair_on_one_wire() -> (Arc<ClusterHub>, Wire, Node, Node) {
    let (hub, wire) = (Arc::new(ClusterHub::new()), shared_wire());
    let node = |board: &Board| {
        let (router, runtime) = stack_on(&hub, board, PULSE_PERIOD_MS, Arc::clone(&wire));
        Node { router, _runtime: runtime }
    };
    let (first, second) = (node(&FIRST), node(&SECOND));
    first.bind_lamp_1_to(FIRST_SHORT);
    second.bind_lamp_1_to(SECOND_SHORT);
    first.join(&json!({ "cluster_name": "hall", "node_number": 0, "enabled": true }));
    second.join(&json!({ "cluster_name": "hall", "node_number": 1, "enabled": true, "wire_same_as": 0 }));
    assert!(try_wait_until(|| first.settled() && second.settled(), SETTLE), "both blocks settled");
    (hub, wire, first, second)
}

fn taken_by_first(first: &Node, second: &Node) -> Value {
    let channel = first.channel(FIRST_CHANNEL, "Hall");
    first.batch("/api/v1/cluster/channel-lamps", &channel);
    let path = "/api/v1/cluster/nodes/0/channel-parts";
    let shown = || second.read(path)["channel_parts"][0]["taken"] == true;
    assert!(try_wait_until(shown, SETTLE), "{path}: {}", second.read(path));
    channel
}

#[test]
fn the_neighbour_on_the_same_wire_writes_its_lamp_into_the_group_already_taken_without_a_probe() {
    let (_hub, wire, first, second) = pair_on_one_wire();
    let mark = sent(&wire);
    let channel = taken_by_first(&first, &second);
    let take = [GROUP_0_PRESENT, BROADCAST_PRESENT, ADD_SHORT_0_TO_GROUP_0, ADD_SHORT_0_TO_GROUP_0];
    let read_back = [QUERY_GROUPS_LOW_OF_SHORT_0, QUERY_GROUPS_HIGH_OF_SHORT_0];
    assert_eq!(sent_after(&wire, mark), [take.as_slice(), read_back.as_slice()].concat(), "the first node probes, takes and writes");
    let mark = sent(&wire);
    second.batch("/api/v1/cluster/channel-lamps", &channel);
    let write = [ADD_SHORT_1_TO_GROUP_0, ADD_SHORT_1_TO_GROUP_0, QUERY_GROUPS_LOW_OF_SHORT_1, QUERY_GROUPS_HIGH_OF_SHORT_1];
    assert_eq!(sent_after(&wire, mark), write, "the neighbour reuses the announced group and probes nothing");
    assert_eq!(groups_of(&wire), [1 << FIRST_GROUP, 1 << FIRST_GROUP], "each node wrote its own lamp");
    let part = second.read("/api/v1/cluster/channel-parts/0/0");
    assert_eq!((part["taken"].as_bool(), part["lamps"][0]["mark"].as_str()), (Some(true), Some("written")), "{part}");
}

#[test]
fn a_new_part_on_the_neighbour_skips_the_group_the_first_node_announced_as_occupied() {
    let (_hub, wire, first, second) = pair_on_one_wire();
    taken_by_first(&first, &second);
    let map = "/api/v1/cluster/nodes/0/group-map";
    second.wait(map, "/adapters/0/occupied", &json!([FIRST_GROUP]));
    let other = second.channel(SECOND_CHANNEL, "Porch");
    let mark = sent(&wire);
    second.batch("/api/v1/cluster/channel-lamps", &other);
    let take = [GROUP_1_PRESENT, BROADCAST_PRESENT, ADD_SHORT_1_TO_GROUP_1, ADD_SHORT_1_TO_GROUP_1];
    let read_back = [QUERY_GROUPS_LOW_OF_SHORT_1, QUERY_GROUPS_HIGH_OF_SHORT_1];
    assert_eq!(sent_after(&wire, mark), [take.as_slice(), read_back.as_slice()].concat(), "group 0 is never probed");
    assert_eq!(groups_of(&wire), [1 << FIRST_GROUP, 1 << SECOND_GROUP]);
    let part = second.read("/api/v1/cluster/channel-parts/0/1");
    assert_eq!(part["record"]["number"], SECOND_CHANNEL, "{part}");
}
