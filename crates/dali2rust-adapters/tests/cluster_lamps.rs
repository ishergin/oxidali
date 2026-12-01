use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::BusStackRuntime;
use dali2rust_api::http::router::Router;
use dali2rust_cluster_runtime::frame::{
    cluster_tag, decode, encode, DatagramBuffer, Frame, Header, Hello, NodeClaim, Pulse, StateElement,
};
use dali2rust_cluster_runtime::presence::PresenceTiming;
use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;
use dali2rust_gear_model::GearSpec;
use dali2rust_test_support::{try_wait_until, ClusterHub, HubDatagram};
use serde_json::{json, Value};

mod cluster_node;

use cluster_node::{stack_on, wait_within, Board, SCAN_PATIENCE};

const PULSE_PERIOD_MS: u32 = 250;
const SETTLE: Duration = Duration::from_secs(10);
const OK: u16 = 200;
const CREATED: u16 = 201;
const ACCEPTED: u16 = 202;
const GROUP: u8 = 5;
const LAMP: u8 = 1;
const SHORT: u8 = 0;
const LEVEL: u64 = 180;
const PAGE_GAP: Duration = Duration::from_millis(10);
const CLOCK_GRAIN: Duration = Duration::from_millis(1);
const COALESCE: Duration = Duration::from_millis(PULSE_PERIOD_MS as u64 / 8);
const BURST_COMMANDS: u8 = 5;
const QUIET_PULSES: u32 = 2;
const REFRESH_QUIET: Duration = Duration::from_millis(TIMING.info_refresh_quiet_ms() as u64);
const TIMING: PresenceTiming = PresenceTiming::every_ms(PULSE_PERIOD_MS);
const STALL: Duration = Duration::from_millis(8);
const WATCH: Duration = Duration::from_secs(2);
const HELLO_EVERY: Duration = Duration::from_millis(100);
const NEIGHBOUR: Board = Board { mac: [0x02, 0, 0, 0x0e, 0x0f, 0x09], address: [10, 0, 2, 9], epoch: 49 };
const NEIGHBOUR_NODE: u8 = 1;
const SECOND_NODE: u8 = 1;
const DAPC_SHORT_0_AT_LEVEL: u16 = 0x00B4;

struct Node {
    router: Router,
    wire: Arc<Mutex<SimDaliTransport>>,
    _runtime: Box<BusStackRuntime>,
}


const FIRST: Board = Board { mac: [0x02, 0, 0, 0x0e, 0x0f, 0x01], address: [10, 0, 2, 1], epoch: 41 };
const SECOND: Board = Board { mac: [0x02, 0, 0, 0x0e, 0x0f, 0x02], address: [10, 0, 2, 2], epoch: 42 };

fn wire_with_a_lamp_in_group_5(random_address: u32) -> SimDaliTransport {
    let mut sim = SimDaliTransport::new(vec![GearSpec::dt6(Some(SHORT), random_address)]);
    for gear in sim.fleet_mut().gears_mut() {
        gear.groups = 1 << GROUP;
    }
    sim
}

fn node_on(hub: &Arc<ClusterHub>, board: &Board) -> Node {
    let wire = Arc::new(Mutex::new(wire_with_a_lamp_in_group_5(board.epoch)));
    let (router, runtime) = stack_on(hub, board, PULSE_PERIOD_MS, Arc::clone(&wire));
    Node { router, wire, _runtime: runtime }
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
        wait_within(&self.router, path, pointer, wanted, SETTLE);
    }

    fn commission_lamp_1_in_group_5(&self) {
        self.send("POST", "/api/v1/adapters/0/discovery-runs", r#"{"mode":"scan_known_short_addresses"}"#);
        wait_within(&self.router, "/api/v1/adapters/0/physical-devices/0", "/short_address", &json!(SHORT), SCAN_PATIENCE);
        self.send("PUT", "/api/v1/adapters/0/virtual-lamps/1/binding", &json!({ "physical_short_address": SHORT }).to_string());
        let reads = r#"{"attribute_groups":["groups"],"memory_banks":"none"}"#;
        self.send("POST", "/api/v1/adapters/0/physical-devices/0/attribute-reads", reads);
        self.wait("/api/v1/adapters/0/physical-devices/0/attributes", "/attributes/groups/membership/value", &json!(1 << GROUP));
    }

    fn light(&self, level: u8) {
        self.send("PUT", "/api/v1/adapters/0/virtual-lamps/1/target-state", &json!({ "power": "on", "level": level }).to_string());
    }

    fn join(&self, node_number: u8) {
        self.send("PATCH", "/api/v1/cluster", &json!({ "cluster_name": "hall", "node_number": node_number, "enabled": true }).to_string());
    }

    fn frames_after(&self, mark: usize) -> Vec<u16> {
        self.wire.lock().expect("the simulated wire").sent_frames().split_off(mark)
    }

    fn hears_cluster_lamps(&self, node: u8) -> bool {
        let nodes = self.read("/api/v1/cluster/status")["nodes"].as_array().cloned().unwrap_or_default();
        nodes.iter().any(|heard| heard["node"] == node && heard["cluster_lamps"] == true)
    }

    fn running(&self) -> bool {
        self.read("/api/v1/cluster/status")["own"]["state"] == "running"
    }

    fn settled(&self) -> bool {
        self.read("/api/v1/cluster/status")["own"]["block"] == "settled"
    }

    fn part(&self, reference: &Value, accept: bool) {
        let part = json!({ "record": reference, "send": true, "accept": accept }).to_string();
        self.send("PUT", "/api/v1/cluster/channel-parts/0/5", &part);
    }

    fn link(&self, accept: bool) {
        let record = "/api/v1/cluster/channels/2";
        assert!(try_wait_until(|| self.read(record)["source"] == "cached", SETTLE), "{record}: {}", self.read(record));
        let held = self.read(record);
        self.part(&json!({ "number": held["number"], "birth_mark": held["birth_mark"] }), accept);
    }
}

fn running_pair() -> (Arc<ClusterHub>, Node, Node) {
    let hub = Arc::new(ClusterHub::new());
    let (first, second) = (node_on(&hub, &FIRST), node_on(&hub, &SECOND));
    first.commission_lamp_1_in_group_5();
    second.commission_lamp_1_in_group_5();
    first.join(0);
    second.join(1);
    assert!(try_wait_until(|| first.settled() && second.settled(), SETTLE), "both blocks settled");
    (hub, first, second)
}

fn neighbour_datagram(seq: u32, frame: &Frame<'_>) -> Vec<u8> {
    let header = Header {
        cluster_tag: cluster_tag("hall"),
        sender_mac: NEIGHBOUR.mac,
        boot_epoch: NEIGHBOUR.epoch,
        node_no: NEIGHBOUR_NODE,
        seq,
    };
    let mut buffer: DatagramBuffer = [0; MAX_CLUSTER_DATAGRAM_BYTES];
    let len = encode(&header, frame, &mut buffer).expect("encode");
    buffer[..len].to_vec()
}

fn neighbour_greets_until_stopped(hub: &ClusterHub, stop: &Receiver<()>) {
    let pulse = Pulse { cluster_name: "hall", installation: "site-n", claim: NodeClaim::Holding, wire: NEIGHBOUR_NODE, wire_protection: false, flags: None };
    for seq in (1_u32..).step_by(2) {
        hub.inject(NEIGHBOUR.address, &neighbour_datagram(seq, &Frame::Pulse(pulse)));
        hub.inject(NEIGHBOUR.address, &neighbour_datagram(seq + 1, &Frame::Hello(Hello { ha_face: false })));
        if stop.recv_timeout(HELLO_EVERY) != Err(RecvTimeoutError::Timeout) {
            return;
        }
    }
}

fn is_announced_page(datagram: &HubDatagram) -> bool {
    let frame = decode(&datagram.bytes).map(|decoded| decoded.frame);
    matches!(frame, Ok(Frame::ChannelSceneInfo(_) | Frame::LampState(_) | Frame::LampInfo(_) | Frame::InputInfo(_)))
}

fn is_input_page(datagram: &HubDatagram) -> bool {
    decode(&datagram.bytes).is_ok_and(|decoded| matches!(decoded.frame, Frame::InputInfo(_)))
}

fn announced_by(hub: &ClusterHub, board: &Board, window: Duration) -> (Vec<Instant>, usize) {
    let deadline = Instant::now() + window;
    let (mut sent, mut inputs) = (Vec::new(), 0);
    while let Some(datagram) = hub.next_sent(deadline.saturating_duration_since(Instant::now())) {
        if datagram.source == board.address && is_announced_page(&datagram) {
            sent.push(datagram.at);
            inputs += usize::from(is_input_page(&datagram));
        }
    }
    (sent, inputs)
}

fn pulse_then_state_sets_until_level(hub: &ClusterHub, board: &Board, since: Instant, level: u8) -> (Instant, Vec<Instant>) {
    let deadline = Instant::now() + SETTLE;
    let mut pulse = None;
    let mut sent = Vec::new();
    while let Some(datagram) = hub.next_sent(deadline.saturating_duration_since(Instant::now())) {
        if datagram.source != board.address || datagram.at < since {
            continue;
        }
        if is_pulse(&datagram) {
            pulse.get_or_insert(datagram.at);
        }
        if !is_state_page(&datagram) {
            continue;
        }
        sent.push(datagram.at);
        if lamp_level(&datagram) == Some(level) {
            return (pulse.expect("the held pulse left before the burst's sets"), sent);
        }
    }
    panic!("no state set announced level {level}: {} sets", sent.len());
}

fn first_state_set(hub: &ClusterHub, board: &Board) -> Instant {
    let deadline = Instant::now() + SETTLE;
    std::iter::from_fn(|| hub.next_sent(deadline.saturating_duration_since(Instant::now())))
        .find(|datagram| datagram.source == board.address && is_state_page(datagram))
        .map(|datagram| datagram.at)
        .expect("the node announces its lamps' state")
}

fn is_pulse(datagram: &HubDatagram) -> bool {
    decode(&datagram.bytes).is_ok_and(|decoded| matches!(decoded.frame, Frame::Pulse(_)))
}

fn lamp_level(datagram: &HubDatagram) -> Option<u8> {
    let Ok(Frame::LampState(page)) = decode(&datagram.bytes).map(|decoded| decoded.frame) else {
        return None;
    };
    page.elements().find_map(|element| match element {
        StateElement::Lamp(state) if state.lamp == LAMP => state.level,
        StateElement::Lamp(_) | StateElement::Part(_) => None,
    })
}

fn is_state_page(datagram: &HubDatagram) -> bool {
    decode(&datagram.bytes).is_ok_and(|decoded| matches!(decoded.frame, Frame::LampState(_)))
}

fn gaps(sent: &[Instant]) -> Vec<Duration> {
    sent.windows(2).map(|pair| pair[1].saturating_duration_since(pair[0])).collect()
}

#[test]
fn a_lamp_lit_on_one_node_shows_on_the_other_with_its_level_and_source() {
    let (_hub, first, second) = running_pair();
    first.send("PUT", "/api/v1/adapters/0/virtual-lamps/1/target-state", &json!({ "power": "on", "level": LEVEL }).to_string());
    let path = format!("/api/v1/cluster/nodes/0/lamps/{LAMP}");
    second.wait(&path, "/state/level", &json!(LEVEL));
    let lamp = second.read(&path);
    assert_eq!(lamp["state"]["power"], "on", "{lamp}");
    assert_eq!(lamp["source"], "cached", "{lamp}");
    assert_eq!(lamp["cluster_address"], json!({ "node": 0, "adapter": 0, "lamp": LAMP }), "{lamp}");
    let own = first.read(&path);
    assert_eq!((own["source"].clone(), own["state"]["level"].clone()), (json!("own"), json!(LEVEL)), "{own}");
}

#[test]
fn a_node_s_announced_pages_go_out_a_page_gap_apart_across_info_lamps_and_inputs() {
    let hub = Arc::new(ClusterHub::new());
    let first = node_on(&hub, &FIRST);
    first.commission_lamp_1_in_group_5();
    first.send("POST", "/api/v1/cluster/channels", r#"{"number":2,"name":"Corridor"}"#);
    first.join(0);
    assert!(try_wait_until(|| first.running(), SETTLE), "the node runs");
    let watch_until = Instant::now() + WATCH;
    let (stop, stopped) = mpsc::channel();
    let neighbour = std::thread::spawn({
        let hub = Arc::clone(&hub);
        move || neighbour_greets_until_stopped(&hub, &stopped)
    });
    let levels = [LEVEL, LEVEL / 2].into_iter().cycle();
    for level in levels.take_while(|_| Instant::now() < watch_until) {
        first.send("PUT", "/api/v1/adapters/0/virtual-lamps/1/target-state", &json!({ "power": "on", "level": level }).to_string());
    }
    drop(stop);
    neighbour.join().expect("the neighbour greets");
    let (sent, inputs) = announced_by(&hub, &FIRST, CLOCK_GRAIN);
    assert!(sent.len() >= 2, "both the info set and the lamp sets went out: {}", sent.len());
    assert!(inputs >= 1, "the input set went out among them");
    let gaps = gaps(&sent);
    assert!(gaps.iter().all(|gap| *gap + CLOCK_GRAIN >= PAGE_GAP), "pages closer than the page gap: {gaps:?}");
}

#[test]
fn a_page_held_up_on_its_way_out_keeps_the_next_one_a_page_gap_behind_it() {
    let hub = Arc::new(ClusterHub::new());
    let mut pages = 0_u32;
    hub.stall_sends(move |bytes| {
        let page = is_announced_page(&HubDatagram { source: [0; 4], bytes: bytes.to_vec(), at: Instant::now() });
        pages += u32::from(page);
        (page && pages % 2 == 1).then_some(STALL)
    });
    let first = node_on(&hub, &FIRST);
    first.commission_lamp_1_in_group_5();
    first.send("POST", "/api/v1/cluster/channels", r#"{"number":2,"name":"Corridor"}"#);
    first.join(0);
    assert!(try_wait_until(|| first.running(), SETTLE), "the node runs");
    let watch_until = Instant::now() + WATCH;
    let levels = [LEVEL, LEVEL / 2].into_iter().cycle();
    for level in levels.take_while(|_| Instant::now() < watch_until) {
        first.send("PUT", "/api/v1/adapters/0/virtual-lamps/1/target-state", &json!({ "power": "on", "level": level }).to_string());
    }
    let (sent, _) = announced_by(&hub, &FIRST, CLOCK_GRAIN);
    assert!(sent.len() >= 4, "pages went out behind stalled ones: {}", sent.len());
    let gaps = gaps(&sent);
    assert!(gaps.iter().all(|gap| *gap + CLOCK_GRAIN >= PAGE_GAP), "a page left closer than the page gap behind a stalled one: {gaps:?}");
}

#[test]
fn a_burst_of_commands_goes_out_as_state_sets_a_coalescing_window_apart() {
    let hub = Arc::new(ClusterHub::new());
    let first = node_on(&hub, &FIRST);
    first.commission_lamp_1_in_group_5();
    first.join(0);
    let announced = first_state_set(&hub, &FIRST);
    let mut pulses = 0_u32;
    let quiet = hub.hold_next_send(move |sent| {
        pulses += u32::from(sent.source == FIRST.address && is_pulse(sent));
        pulses == QUIET_PULSES
    });
    assert!(quiet.wait_held(SETTLE).is_some(), "the quiet node's pulse is held on its way out");
    let since = Instant::now();
    for level in 1..=BURST_COMMANDS {
        first.light(level);
    }
    let burst = hub.hold_next_send(|sent| sent.source == FIRST.address && is_state_page(sent));
    quiet.release();
    let composed = burst.wait_held(SETTLE).expect("the burst's set is held on its way out");
    first.light(BURST_COMMANDS + 1);
    burst.release();
    let (taken, sent) = pulse_then_state_sets_until_level(&hub, &FIRST, since, BURST_COMMANDS + 1);
    assert!(composed < announced + REFRESH_QUIET, "a periodic refresh could not force the burst's set");
    assert_eq!(sent.len(), 2, "the burst's commands in one set, the one lit while it waited in the next: {sent:?}");
    let waited = composed.saturating_duration_since(taken);
    assert!(waited + CLOCK_GRAIN >= COALESCE, "the burst went out {waited:?} after it was taken, inside the coalescing window");
    let gaps = gaps(&sent);
    let held_back = PAGE_GAP + CLOCK_GRAIN;
    assert!(!gaps.is_empty() && gaps.iter().all(|gap| *gap + held_back >= COALESCE), "sets closer than the coalescing window: {gaps:?}");
}

#[test]
fn a_channel_with_parts_on_both_nodes_is_on_when_one_node_s_member_is_lit() {
    let (_hub, first, second) = running_pair();
    let channel = first.send("POST", "/api/v1/cluster/channels", r#"{"number":2,"name":"Corridor"}"#);
    first.part(&json!({ "number": channel["number"], "birth_mark": channel["birth_mark"] }), false);
    second.link(true);
    second.send("PUT", "/api/v1/adapters/0/groups/5/target-state", r#"{"power":"on","level":200}"#);
    first.wait("/api/v1/cluster/channels/2", "/state/on", &json!(true));
    let state = first.read("/api/v1/cluster/channels/2")["state"].clone();
    assert_eq!((state["lit"].clone(), state["members"].clone()), (json!(1), json!(2)), "{state}");
    let parts = first.read("/api/v1/cluster/channels/2");
    let lit_parts = parts["parts"].as_array().cloned().unwrap_or_default();
    let on_parts: Vec<&Value> = lit_parts.iter().filter(|part| part["state"]["on"] == json!(true)).collect();
    assert_eq!(on_parts.len(), 1, "only the second node's part is on: {parts}");
    assert_eq!(on_parts.first().map(|part| part["node"].clone()), Some(json!(1)), "{parts}");
}

#[test]
fn a_lamp_command_put_on_one_node_lights_the_lamp_on_its_owner_s_wire_only_and_comes_back_as_its_state() {
    let (_hub, first, second) = running_pair();
    second.send("PATCH", &format!("/api/v1/adapters/0/virtual-lamps/{LAMP}"), r#"{"cluster_lamp":true}"#);
    let path = format!("/api/v1/cluster/nodes/{SECOND_NODE}/lamps/{LAMP}");
    first.wait(&path, "/source", &json!("cached"));
    first.wait(&path, "/shared", &json!(true));
    assert!(try_wait_until(|| first.hears_cluster_lamps(SECOND_NODE), SETTLE), "{}", first.read("/api/v1/cluster/status"));
    let marks = (first.frames_after(0).len(), second.frames_after(0).len());
    let answer = first.send("PUT", &format!("{path}/target-state"), &json!({ "power": "on", "level": LEVEL }).to_string());
    assert_eq!(answer["status"], "sent", "{answer}");
    let reached = || second.frames_after(marks.1) == [DAPC_SHORT_0_AT_LEVEL];
    assert!(try_wait_until(reached, SETTLE), "the owner's wire: {:04X?}", second.frames_after(marks.1));
    first.wait(&path, "/state/level", &json!(LEVEL));
    first.wait(&path, "/state/value_source", &json!("cluster"));
    assert_eq!(first.frames_after(marks.0), Vec::<u16>::new(), "the sender's own wire stays quiet");
    let own = second.read(&format!("/api/v1/cluster/nodes/{SECOND_NODE}/lamps/{LAMP}"));
    assert_eq!((own["source"].clone(), own["state"]["value_source"].clone()), (json!("own"), json!("cluster")), "{own}");
}
