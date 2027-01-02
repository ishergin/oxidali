use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cucumber::{given, then, when};
use dali2rust_adapters::{fixed_boot_epoch, ClusterComposition};
use dali2rust_cluster_runtime::frame::{
    cluster_tag, decode, encode, DatagramBuffer, Frame, Header, NodeClaim, NodeFlags, Pulse,
};
use dali2rust_cluster_runtime::presence::PresenceTiming;
use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;
use dali2rust_platform::net::node_name;
use dali2rust_cluster_runtime::relay::{HeardAddress, RelayComposition, RelayTiming};
use dali2rust_test_support::{wait_until, ClusterHub, ClusterHubBinder, HubDatagram, ScriptedFetch};
use serde_json::{json, Value};

use crate::steps::cluster_second_steps::SecondController;
use crate::steps::last_json;
use crate::steps::polling::fetch_json;
use crate::DaliWorld;

const PULSE_PERIOD_MS: u32 = 200;
const OWN_BOOT_EPOCH: u32 = 0x0C1A_0001;
const EPOCHS_APART: u32 = 0x100;
const NEIGHBOUR_BOOT_EPOCH: u32 = 0x0C1A_0002;
const HUB_DEADLINE: Duration = Duration::from_secs(4);
const IMPOSTOR_ADDRESS: [u8; 4] = [10, 0, 0, 99];

pub struct ClusterRig {
    hub: Arc<ClusterHub>,
    mac: [u8; 6],
    address: [u8; 4],
    boots: AtomicU32,
    pulse_period_ms: AtomicU32,
    neighbours: Vec<Neighbour>,
    pub(crate) neighbour_rest: Arc<ScriptedFetch>,
    pub(crate) relay_operation: Option<String>,
    pub(crate) second: Option<SecondController>,
}

impl std::fmt::Debug for ClusterRig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClusterRig").field("address", &self.address).finish_non_exhaustive()
    }
}

impl ClusterRig {
    pub fn composition(&self) -> ClusterComposition {
        self.next_boot_at(self.address)
    }

    pub(crate) const fn address(&self) -> [u8; 4] {
        self.address
    }

    pub(crate) fn next_boot_at(&self, address: [u8; 4]) -> ClusterComposition {
        let boot = self.boots.fetch_add(1, Ordering::Relaxed);
        self.composition_at(address, OWN_BOOT_EPOCH.wrapping_add(boot * EPOCHS_APART))
    }

    pub(crate) fn composition_at(&self, address: [u8; 4], boot_epoch: u32) -> ClusterComposition {
        ClusterComposition {
            binder: Arc::new(ClusterHubBinder::new(Arc::clone(&self.hub), address)),
            timing: PresenceTiming::every_ms(self.pulse_period_ms.load(Ordering::Relaxed)),
            boot_epoch: fixed_boot_epoch(boot_epoch),
            relay: RelayComposition {
                address: Arc::new(HeardAddress::default()),
                fetch: Arc::clone(&self.neighbour_rest) as _,
                timing: RelayTiming::PRODUCTION,
            },
        }
    }

    pub(crate) fn boots_from_now_on_pulse_like_a_real_board(&self) {
        self.pulse_period_ms.store(PresenceTiming::PRODUCTION.pulse_period_ms(), Ordering::Relaxed);
    }

    pub(crate) fn sent_by_us(&self, window: Duration) -> Option<HubDatagram> {
        let deadline = Instant::now() + window;
        loop {
            let left = deadline.checked_duration_since(Instant::now())?;
            let sent = self.hub.next_sent(left)?;
            if sent.source == self.address {
                return Some(sent);
            }
        }
    }

    fn start(&mut self, pulser: Pulser) {
        let (stop, stopped) = mpsc::channel();
        let speaker = pulser.speaker.clone();
        let mut buffer: Box<DatagramBuffer> = Box::new([0; MAX_CLUSTER_DATAGRAM_BYTES]);
        pulser.send(&mut buffer);
        let thread = thread::spawn(move || pulser.run(buffer, &stopped));
        self.neighbours.push(Neighbour { speaker, stop: Some(stop), thread: Some(thread) });
    }

    pub(crate) fn speaker(&self, mac: [u8; 6]) -> &Speaker {
        let neighbour = self.neighbours.iter().find(|neighbour| neighbour.speaker.mac == mac);
        &neighbour.expect("the board pulses").speaker
    }

    pub(crate) fn hub(&self) -> &ClusterHub {
        &self.hub
    }

    pub(crate) const fn mac(&self) -> [u8; 6] {
        self.mac
    }

    pub(crate) fn impostor(&self, node: u8, cluster_name: String) -> Speaker {
        let (hub, source, mac) = (Arc::clone(&self.hub), IMPOSTOR_ADDRESS, self.mac);
        Speaker { hub, source, mac, node, cluster_name, seq: Arc::new(Mutex::new(0)) }
    }
}

#[derive(Clone)]
pub(crate) struct Speaker {
    hub: Arc<ClusterHub>,
    source: [u8; 4],
    mac: [u8; 6],
    node: u8,
    cluster_name: String,
    seq: Arc<Mutex<u32>>,
}

impl Speaker {
    pub(crate) fn take_header(&self) -> Header {
        let mut seq = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        let header = Header {
            cluster_tag: cluster_tag(&self.cluster_name),
            sender_mac: self.mac,
            boot_epoch: NEIGHBOUR_BOOT_EPOCH,
            node_no: self.node,
            seq: *seq,
        };
        *seq = seq.wrapping_add(1);
        header
    }

    pub(crate) fn speak(&self, write: impl FnOnce(&Header) -> Vec<u8>) {
        let header = self.take_header();
        self.hub.inject(self.source, &write(&header));
    }

    pub(crate) fn repeat(&self, bytes: &[u8]) {
        self.hub.inject(self.source, bytes);
    }

    pub(crate) fn lose(&self) {
        let mut seq = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        *seq = seq.wrapping_add(1);
    }

    pub(crate) fn say(&self, buffer: &mut DatagramBuffer, frame: &Frame<'_>) {
        self.speak(|header| {
            let len = encode(header, frame, buffer).expect("the frame fits one datagram");
            buffer.get(..len).expect("the encoded length").to_vec()
        });
    }
}

struct Neighbour {
    speaker: Speaker,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Neighbour {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Pulser {
    speaker: Speaker,
    wire: u8,
    protected: bool,
    installation: String,
    flags: Option<NodeFlags>,
}

impl Pulser {
    fn new(hub: &Arc<ClusterHub>, (source, mac, node): ([u8; 4], [u8; 6], u8), wire: u8, names: [String; 2]) -> Self {
        let [cluster_name, installation] = names;
        let seq = Arc::new(Mutex::new(0));
        let speaker = Speaker { hub: Arc::clone(hub), source, mac, node, cluster_name, seq };
        Self { speaker, wire, protected: true, installation, flags: None }
    }

    fn run(self, mut buffer: Box<DatagramBuffer>, stop: &Receiver<()>) {
        let period = Duration::from_millis(u64::from(PULSE_PERIOD_MS));
        while stop.recv_timeout(period) == Err(RecvTimeoutError::Timeout) {
            self.send(&mut buffer);
        }
    }

    fn send(&self, buffer: &mut DatagramBuffer) {
        let pulse = Pulse {
            cluster_name: &self.speaker.cluster_name,
            installation: &self.installation,
            claim: NodeClaim::Holding,
            wire: self.wire,
            wire_protection: self.protected,
            flags: self.flags,
        };
        self.speaker.say(buffer, &Frame::Pulse(pulse));
    }
}

pub(crate) fn rig(world: &mut DaliWorld) -> &mut ClusterRig {
    world.cluster.as_mut().expect("the controller runs on a cluster hub")
}

pub(crate) fn hardware_address(text: &str) -> [u8; 6] {
    let bytes: Vec<u8> = text.split(':').map(|part| u8::from_str_radix(part, 16).expect("hex")).collect();
    bytes.try_into().expect("six octets")
}

pub(crate) fn ipv4(text: &str) -> [u8; 4] {
    text.parse::<Ipv4Addr>().expect("an IPv4 address").octets()
}

fn holds_node(datagram: &HubDatagram, mac: [u8; 6], node: u8, cluster_name: &str) -> bool {
    let Ok(decoded) = decode(&datagram.bytes) else {
        return false;
    };
    let header = &decoded.header;
    let names = header.sender_mac == mac && header.node_no == node && header.cluster_tag == cluster_tag(cluster_name);
    matches!(decoded.frame, Frame::Pulse(pulse) if names
        && pulse.claim == NodeClaim::Holding
        && pulse.cluster_name == cluster_name)
}

// CLU-015 CLU-016 CLU-017 CLU-018 CLU-019 CLU-020 CLU-021 CLU-022 CLU-023 CLU-024 CLU-025 CLU-026 CLU-027 CLU-057 CLU-058 CLU-059 CLU-060 CLU-061 CLU-062 CLU-063 CLU-064 CLU-065 CLU-066 CLU-067 CLU-068 CLU-069 CLU-070 CLU-071 CLU-072 CLU-073 CLU-074 CLU-075 CLU-076 CLU-077 CLU-078 CLU-079 CLU-080 CLU-081 CLU-082 CLU-083 CLU-084 CLU-085 CLU-086 CLU-087 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-097 CLU-098 CLU-099 CLU-100 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-107 CLU-108 CLU-109 CLU-110 CLU-111 CLU-120 CLU-121 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-146 CLU-147 CLU-170 CLU-171 CLU-172 CLU-173 CLU-174 CLU-175 CLU-176 CLU-177 CLU-178 CLU-179 CLU-180 CLU-181 CLU-185 CLU-186 CLU-187 CLU-200 CLU-201 CLU-202 CLU-203 CLU-204 CLU-205 CLU-206 CLU-207 CLU-208 CLU-209 CLU-210 CLU-211 CLU-220 CLU-221 CLU-222 CLU-223 CLU-224 CLU-225 CLU-226 CLU-227 CLU-228 CLU-229 CLU-230 CLU-240 CLU-241 CLU-242 CLU-243 CLU-244 CLU-245 CLU-246 CLU-247 CLU-248 CLU-249 CLU-250 CLU-251 CLU-252 CLU-260 CLU-262 CLU-263 CLU-264 CLU-265 CLU-266 CLU-267 CLU-268 CLU-269 CLU-270 CLU-271 CLU-272 CLU-273 CLU-274 CLU-275 CLU-276 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-326 CLU-327 CLU-328 CLU-350 CLU-351 CLU-354 CLU-355 CLU-356 CLU-357 CLU-358 CLU-359 MQTT-030 MQTT-035 CLU-360 CLU-361 CLU-363 CLU-364 CLU-365 CLU-366 CLU-367 MQTT-042 MQTT-043 CLU-390 CLU-391 CLU-392 CLU-393 CLU-394 CLU-395 CLU-396 CLU-397 CLU-309 CLU-310 CLU-368 CLU-369 CLU-398 CLU-399 CLU-370 CLU-371 MQTT-044 MQTT-045 MQTT-046 MQTT-047 MQTT-048 MQTT-049 MQTT-050 MQTT-051 MQTT-052 CLU-400 CLU-401 CLU-402 CLU-403 CLU-404 CLU-405 CLU-406 CLU-407 CLU-408 CLU-409 CLU-410 CLU-411 CLU-412 CLU-413 CLU-414 CLU-415 KEYPAD-136 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RULE-117 RULE-118 RULE-119 RULE-120 RULE-121 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 CLU-439 CLU-440 CLU-441 CLU-446 CLU-442 CLU-443 CLU-444 CLU-445 ROOM-055 ROOM-094 CLU-447
#[given(regex = r#"^the controller runs on a cluster hub as board "([0-9a-f:]{17})" at "([0-9.]+)"$"#)]
async fn on_cluster_hub(world: &mut DaliWorld, mac: String, address: String) {
    let (mac, address) = (hardware_address(&mac), ipv4(&address));
    let neighbour_rest = Arc::new(ScriptedFetch::default());
    let hub = Arc::new(ClusterHub::new());
    world.cluster = Some(ClusterRig { hub, mac, address, boots: AtomicU32::new(0), pulse_period_ms: AtomicU32::new(PULSE_PERIOD_MS), neighbours: Vec::new(), neighbour_rest, relay_operation: None, second: None });
    world.run_on_network_link(mac, Some(address), node_name(mac));
}

// CLU-016 CLU-017 CLU-018 CLU-020 CLU-022 CLU-023 CLU-024 CLU-025 CLU-027 CLU-057 CLU-058 CLU-059 CLU-060 CLU-061 CLU-062 CLU-063 CLU-064 CLU-068 CLU-069 CLU-070 CLU-071 CLU-072 CLU-073 CLU-074 CLU-075 CLU-076 CLU-077 CLU-078 CLU-079 CLU-080 CLU-081 CLU-082 CLU-083 CLU-085 CLU-086 CLU-087 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-097 CLU-098 CLU-099 CLU-100 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-109 CLU-110 CLU-111 CLU-120 CLU-121 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-146 CLU-147 CLU-170 CLU-171 CLU-172 CLU-173 CLU-174 CLU-176 CLU-187 CLU-200 CLU-201 CLU-202 CLU-203 CLU-204 CLU-205 CLU-206 CLU-207 CLU-208 CLU-209 CLU-210 CLU-220 CLU-221 CLU-222 CLU-223 CLU-224 CLU-225 CLU-226 CLU-227 CLU-228 CLU-229 CLU-230 CLU-246 CLU-247 CLU-248 CLU-249 CLU-251 CLU-252 CLU-263 CLU-264 CLU-266 CLU-267 CLU-268 CLU-269 CLU-270 CLU-271 CLU-272 CLU-273 CLU-275 CLU-276 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-326 CLU-327 CLU-350 CLU-351 CLU-354 CLU-355 CLU-357 MQTT-030 MQTT-035 CLU-360 CLU-361 CLU-363 CLU-364 CLU-365 CLU-367 MQTT-042 MQTT-043 CLU-390 CLU-391 CLU-392 CLU-394 CLU-309 CLU-310 CLU-369 CLU-398 MQTT-044 MQTT-045 CLU-400 CLU-401 CLU-402 CLU-403 CLU-404 CLU-405 CLU-406 CLU-407 CLU-408 CLU-409 CLU-410 CLU-411 CLU-412 CLU-413 CLU-414 CLU-415 KEYPAD-136 RULE-117 RULE-118 RULE-119 RULE-120 RULE-121 CLU-440 CLU-441 CLU-446 CLU-442 CLU-443 CLU-444 CLU-445 ROOM-055 ROOM-094
#[when(regex = r#"^a board "([0-9a-f:]{17})" at "([0-9.]+)" pulses as node (\d) of cluster "([^"]*)" for installation "([^"]*)"$"#)]
async fn board_pulses(world: &mut DaliWorld, mac: String, source: String, node: u8, name: String, site: String) {
    let rig = rig(world);
    let (mac, source) = (hardware_address(&mac), ipv4(&source));
    let pulser = Pulser::new(&rig.hub, (source, mac, node), node, [name, site]);
    rig.start(pulser);
}

// CLU-356 CLU-358 CLU-359
#[when(regex = r#"^a board "([0-9a-f:]{17})" at "([0-9.]+)" pulses as node (\d) of cluster "([^"]*)" announcing (\{.*\})$"#)]
async fn board_pulses_announcing(world: &mut DaliWorld, mac: String, source: String, node: u8, name: String, flags: String) {
    start_announcing(world, (&mac, &source, node), [name, String::new()], &flags);
}

fn start_announcing(world: &mut DaliWorld, (mac, source, node): (&str, &str, u8), names: [String; 2], flags: &str) {
    let flags: Value = serde_json::from_str(flags).expect("flags as JSON");
    let flag = |name: &str| flags[name].as_bool().expect("a flag is true or false");
    let flags = NodeFlags { cluster_lamps: flag("cluster_lamps"), share_input_events: flag("share_input_events") };
    let rig = rig(world);
    let (mac, source) = (hardware_address(mac), ipv4(source));
    let pulser = Pulser { flags: Some(flags), ..Pulser::new(&rig.hub, (source, mac, node), node, names) };
    rig.start(pulser);
}

// CLU-026 CLU-175 CLU-177 CLU-178 CLU-179 CLU-186 CLU-180 CLU-181 CLU-145
#[when(regex = r#"^a board "([0-9a-f:]{17})" at "([0-9.]+)" pulses as node (\d) on the wire of node (\d) of cluster "([^"]*)" for installation "([^"]*)"$"#)]
async fn board_pulses_on_a_wire(
    world: &mut DaliWorld,
    mac: String,
    source: String,
    node: u8,
    wire: u8,
    name: String,
    site: String,
) {
    let rig = rig(world);
    let (mac, source) = (hardware_address(&mac), ipv4(&source));
    let pulser = Pulser::new(&rig.hub, (source, mac, node), wire, [name, site]);
    rig.start(pulser);
}

// CLU-185
#[when(regex = r#"^a board "([0-9a-f:]{17})" at "([0-9.]+)" pulses as node (\d) on the wire of node (\d) without wire protection of cluster "([^"]*)" for installation "([^"]*)"$"#)]
async fn board_pulses_unprotected(
    world: &mut DaliWorld,
    mac: String,
    source: String,
    node: u8,
    wire: u8,
    name: String,
    site: String,
) {
    let rig = rig(world);
    let (mac, source) = (hardware_address(&mac), ipv4(&source));
    let pulser = Pulser { protected: false, ..Pulser::new(&rig.hub, (source, mac, node), wire, [name, site]) };
    rig.start(pulser);
}

// CLU-019
#[when(regex = r#"^a board at "([0-9.]+)" pulses this controller's hardware address as node (\d) of cluster "([^"]*)"$"#)]
async fn board_pulses_our_address(world: &mut DaliWorld, source: String, node: u8, name: String) {
    let rig = rig(world);
    let (mac, source) = (rig.mac, ipv4(&source));
    let pulser = Pulser::new(&rig.hub, (source, mac, node), node, [name, String::new()]);
    rig.start(pulser);
}

// CLU-020 CLU-071 CLU-120 CLU-185 CLU-140 CLU-141 CLU-142 CLU-143 CLU-146 CLU-203 CLU-204 CLU-205 CLU-209 CLU-249 CLU-228 CLU-361 CLU-369 CLU-309 CLU-310 CLU-400 CLU-401 CLU-402 CLU-403 CLU-404 CLU-405 CLU-406 CLU-407 CLU-411
#[when(regex = r#"^the board "([0-9a-f:]{17})" stops pulsing$"#)]
async fn board_stops(world: &mut DaliWorld, mac: String) {
    let mac = hardware_address(&mac);
    let rig = rig(world);
    let before = rig.neighbours.len();
    rig.neighbours.retain(|neighbour| neighbour.speaker.mac != mac);
    assert!(rig.neighbours.len() < before, "no board {mac:02x?} was pulsing");
}

// CLU-023 CLU-066 CLU-068 CLU-070 CLU-076 CLU-083 CLU-084 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-097 CLU-098 CLU-099 CLU-100 CLU-101 CLU-102 CLU-104 CLU-105 CLU-106 CLU-107 CLU-108 CLU-109 CLU-110 CLU-170 CLU-171 CLU-172 CLU-173 CLU-174 CLU-175 CLU-176 CLU-177 CLU-178 CLU-179 CLU-180 CLU-185 CLU-187 CLU-206 CLU-207 CLU-208 CLU-220 CLU-226 CLU-227 CLU-228 CLU-230 CLU-240 CLU-241 CLU-242 CLU-243 CLU-244 CLU-245 CLU-250 CLU-300 CLU-301 CLU-305 CLU-307 CLU-308 CLU-351 CLU-356 CLU-357 CLU-358 CLU-359 CLU-390 CLU-391 CLU-392 CLU-408 CLU-409 KEYPAD-136 CLU-443 CLU-445 ROOM-055 ROOM-094
#[when("the cluster hub sets aside what this controller has sent so far")]
async fn hub_sets_aside(world: &mut DaliWorld) {
    let hub = &rig(world).hub;
    while hub.next_sent(Duration::ZERO).is_some() {}
}

// CLU-015 CLU-023 CLU-067
#[then(regex = r"^the cluster hub should carry no datagram from this controller within (\d+) ms$")]
async fn hub_silent(world: &mut DaliWorld, window_ms: u64) {
    let sent = rig(world).sent_by_us(Duration::from_millis(window_ms));
    assert!(sent.is_none(), "this controller sent {sent:?}");
}

// CLU-015 CLU-023 CLU-024 CLU-027 CLU-065 CLU-364
#[then(regex = r#"^the cluster hub should carry a pulse from this controller holding node (\d) of cluster "([^"]*)"$"#)]
async fn hub_carries_holding_pulse(world: &mut DaliWorld, node: u8, name: String) {
    let rig = rig(world);
    let mac = rig.mac;
    let deadline = Instant::now() + HUB_DEADLINE;
    let found = std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now())))
        .any(|sent| holds_node(&sent, mac, node, &name));
    assert!(found, "no pulse holding node {node} of {name:?} within {HUB_DEADLINE:?}");
}

fn announces_cluster_lamps(datagram: &HubDatagram, mac: [u8; 6]) -> Option<bool> {
    let decoded = decode(&datagram.bytes).ok()?;
    let Frame::Pulse(pulse) = decoded.frame else {
        return None;
    };
    let flags = pulse.flags.filter(|_| decoded.header.sender_mac == mac)?;
    Some(flags.cluster_lamps)
}

// CLU-390
#[then(regex = r"^the cluster hub should carry a pulse from this controller announcing (a|no) cluster lamp$")]
async fn hub_carries_cluster_lamps_pulse(world: &mut DaliWorld, which: String) {
    let wanted = which == "a";
    let rig = rig(world);
    let mac = rig.mac;
    let deadline = Instant::now() + HUB_DEADLINE;
    let found = std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now())))
        .any(|sent| announces_cluster_lamps(&sent, mac) == Some(wanted));
    assert!(found, "no pulse announcing {which} cluster lamp within {HUB_DEADLINE:?}");
}

// CLU-018 CLU-024
#[then(regex = r"^the cluster hub should carry no pulse from this controller holding node (\d) within (\d+) ms$")]
async fn hub_carries_no_holding_pulse(world: &mut DaliWorld, node: u8, window_ms: u64) {
    let rig = rig(world);
    let mac = rig.mac;
    let deadline = Instant::now() + Duration::from_millis(window_ms);
    let pulses: Vec<HubDatagram> =
        std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now()))).collect();
    assert!(!pulses.is_empty(), "a waiting node still pulses; none arrived to judge");
    let holding = pulses.iter().find(|sent| decode(&sent.bytes).is_ok_and(|decoded| {
        decoded.header.sender_mac == mac
            && decoded.header.node_no == node
            && matches!(decoded.frame, Frame::Pulse(pulse) if pulse.claim == NodeClaim::Holding)
    }));
    assert!(holding.is_none(), "a waiting node claimed its number: {holding:?}");
}

// CLU-022
#[then(regex = r#"^the WebSocket client should receive a cluster status frame showing node (\d) heard from board "([^"]+)"$"#)]
async fn ws_cluster_status(world: &mut DaliWorld, node: u64, board: String) {
    let client = world.ws_clients.last_mut().expect("an open WebSocket connection");
    let frame = client.wait_for(|frame| {
        let row = &frame["payload"]["nodes"][0];
        frame["type"] == "ClusterStatus"
            && frame["channel"] == "cluster"
            && row["node"] == node
            && row["board"] == board.as_str()
            && row["heard"] == Value::Bool(true)
    });
    assert!(frame.is_some(), "no ClusterStatus frame showed node {node} heard from {board}");
}

// CLU-400 CLU-401 CLU-408 CLU-409
#[then(regex = r"^the cluster status should eventually show node (\d) heard$")]
async fn status_shows_node_heard(world: &mut DaliWorld, node: u64) {
    let port = world.server_port();
    let heard = || {
        let rows = fetch_json(port, "/api/v1/cluster/status").and_then(|json| json["nodes"].as_array().cloned());
        rows.unwrap_or_default().iter().any(|row| row["node"] == node && row["heard"] == Value::Bool(true))
    };
    wait_until(heard, HUB_DEADLINE);
    assert!(heard(), "the cluster status never showed node {node} heard");
}

// CLU-046 CLU-052 CLU-065 CLU-084 CLU-107 CLU-262
#[when(regex = r#"^I link "([^"]+)" to the cluster record "([^"]+)" with send (true|false) and accept (true|false)$"#)]
async fn link_part_to_record(world: &mut DaliWorld, part: String, record: String, send: String, accept: String) {
    world.send_http_request("GET", &record, None, "");
    let held = last_json(world);
    let reference = json!({ "number": held["number"], "birth_mark": held["birth_mark"] });
    let body = json!({ "record": reference, "send": send == "true", "accept": accept == "true" }).to_string();
    world.send_http_request("PUT", &part, Some(body.as_bytes()), "application/json");
}
