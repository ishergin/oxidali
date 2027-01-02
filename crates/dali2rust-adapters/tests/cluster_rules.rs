use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::MockDaliTransport;
use dali2rust_adapters::BusStackRuntime;
use dali2rust_api::http::router::Router;
use dali2rust_cluster_runtime::frame::{decode, Command, Frame, SourceClass};
use dali2rust_cluster_runtime::presence::PresenceTiming;
use dali2rust_cluster_runtime::relay::RelayComposition;
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_rules_runtime::{CLUSTER_ANSWER_WINDOW_MS, MAX_CHAIN_DEPTH};
use dali2rust_test_support::{try_wait_until, ClusterHub, UnreadableSlices};
use serde_json::{json, Value};

mod cluster_node;

use cluster_node::{stack_on, stack_storing, Board};

const PULSE_PERIOD_MS: u32 = 250;
const NEVER_DONE_LISTENING_MS: u32 = 600_000;
const BOARD_PULSE_MS: u32 = PresenceTiming::PRODUCTION.pulse_period_ms();
const SETTLE: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(1500);
const OK: u16 = 200;
const CREATED: u16 = 201;
const ACCEPTED: u16 = 202;
const CONFLICT: u16 = 409;
const PRESS: [u8; 3] = [0x06, 0x80, 0x01];
const OTHER_PRESS: [u8; 3] = [0x08, 0x80, 0x01];
const GROUP_5_DAPC_200: u16 = 0x8AC8;
const GROUP_5_DAPC_80: u16 = 0x8A50;
const GROUP_5_STEP_UP: u16 = 0x8B03;
const BROADCAST_RECALL_SCENE_6: u16 = 0xFF16;
const BROADCAST_RECALL_SCENE_7: u16 = 0xFF17;
const FIRST_RECALLS: usize = 2;
const SECOND_RECALLS: usize = 3;
const COPIES: usize = 2;
const NEW_NAME: &str = "attic";
const NEW_PORT: u16 = 47_123;

struct Node {
    router: Router,
    wire: Arc<Mutex<MockDaliTransport>>,
    _runtime: Box<BusStackRuntime>,
}

const FIRST: Board = Board { mac: [0x02, 0, 0, 0x0c, 0x0d, 0x01], address: [10, 0, 3, 1], epoch: 51 };
const FIRST_AGAIN: Board = Board { epoch: 53, ..FIRST };
const SECOND: Board = Board { mac: [0x02, 0, 0, 0x0c, 0x0d, 0x02], address: [10, 0, 3, 2], epoch: 52 };

fn node_on(hub: &Arc<ClusterHub>, board: &Board) -> Node {
    let wire = Arc::new(Mutex::new(MockDaliTransport::new()));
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

    fn join(&self, node_number: u8) {
        let settings = json!({ "cluster_name": "hall", "node_number": node_number, "enabled": true });
        self.send("PATCH", "/api/v1/cluster", &settings.to_string());
    }

    fn running(&self) -> bool {
        let own = &self.read("/api/v1/cluster/status")["own"];
        own["state"] == "running" && own["block"] == "settled"
    }

    fn own_part(&self, part: &str, created: &Value) {
        let reference = json!({ "number": created["number"], "birth_mark": created["birth_mark"] });
        self.send("PUT", part, &json!({ "record": reference, "send": true, "accept": true }).to_string());
    }

    fn knows(&self, record: &str) {
        assert!(try_wait_until(|| self.read(record)["source"] == "cached", SETTLE), "{record}: {}", self.read(record));
    }

    fn load_rules(&self, source: &str) {
        self.send("PUT", "/api/v1/rules", &json!({ "base_revision": 0, "source": source }).to_string());
        let loaded = || self.read("/api/v1/rules?format=json")["revision"] == 1;
        assert!(try_wait_until(loaded, SETTLE), "{}", self.read("/api/v1/rules?format=json"));
    }

    fn observe(&self, bytes: [u8; 3]) {
        let wire = self.wire.lock().expect("the mock transport");
        assert!(wire.inject_observed_frame(bytes, ObservedRawFrameKind::Forward24), "the sniffer seam is attached");
    }

    fn sent_frames(&self) -> Vec<u16> {
        self.wire.lock().expect("the mock transport").sent_frames()
    }

    fn rules_stat(&self, counter: &str) -> u64 {
        self.read("/api/v1/stats")["rules"][counter].as_u64().unwrap_or(u64::MAX)
    }
}

fn running_pair() -> (Arc<ClusterHub>, Node, Node) {
    let hub = Arc::new(ClusterHub::new());
    let (first, second) = (node_on(&hub, &FIRST), node_on(&hub, &SECOND));
    first.join(0);
    second.join(1);
    assert!(try_wait_until(|| first.running() && second.running(), SETTLE), "both nodes run");
    (hub, first, second)
}

fn commands_by(hub: &ClusterHub, window: Duration) -> (Vec<Command>, Vec<Command>) {
    let deadline = Instant::now() + window;
    let (mut first, mut second) = (Vec::new(), Vec::new());
    while let Some(sent) = hub.next_sent(deadline.saturating_duration_since(Instant::now())) {
        let Ok(Frame::Command(command)) = decode(&sent.bytes).map(|decoded| decoded.frame) else {
            continue;
        };
        match sent.source {
            source if source == FIRST.address => first.push(command),
            source if source == SECOND.address => second.push(command),
            _ => {}
        }
    }
    (first, second)
}

fn depths(commands: &[Command]) -> Vec<u8> {
    commands.chunks(COPIES).map(|pair| pair[0].chain_depth).collect()
}

fn drain(hub: &ClusterHub) {
    while hub.next_sent(Duration::ZERO).is_some() {}
}

#[test]
fn a_button_on_one_node_switches_a_channel_that_only_the_other_node_holds() {
    let (hub, first, second) = running_pair();
    let channel = second.send("POST", "/api/v1/cluster/channels", r#"{"number":18,"name":"Porch"}"#);
    second.own_part("/api/v1/cluster/channel-parts/0/5", &channel);
    first.knows("/api/v1/cluster/channels/18");
    first.load_rules(
        "rule \"porch\" cooldown 0ms {\n  when input(dev=3, inst=0) is any_event\n  do cluster.channel(18).on(level=200)\n}\n",
    );
    drain(&hub);
    first.observe(PRESS);
    let reached = || second.sent_frames() == [GROUP_5_DAPC_200];
    assert!(try_wait_until(reached, SETTLE), "the second node's wire: {:04X?}", second.sent_frames());
    let (sent, answered) = commands_by(&hub, QUIET);
    assert_eq!(sent.len(), COPIES, "one command, twice: {sent:?}");
    assert!(sent.iter().all(|command| command.source == SourceClass::Rules), "{sent:?}");
    assert_eq!(answered, Vec::new(), "the executing node sends nothing back");
    assert_eq!(first.sent_frames(), Vec::<u16>::new(), "the first node holds no part of the channel");
    assert_eq!(first.rules_stat("cluster_commands_published"), 1);
}

#[test]
fn two_rules_answering_each_other_across_nodes_stop_at_the_chain_depth() {
    let (hub, first, second) = running_pair();
    let first_scene = first.send("POST", "/api/v1/cluster/scenes", r#"{"number":3,"name":"Evening"}"#);
    first.own_part("/api/v1/cluster/scene-parts/0/6", &first_scene);
    let second_scene = second.send("POST", "/api/v1/cluster/scenes", r#"{"number":19,"name":"Night"}"#);
    second.own_part("/api/v1/cluster/scene-parts/0/7", &second_scene);
    first.knows("/api/v1/cluster/scenes/19");
    second.knows("/api/v1/cluster/scenes/3");
    first.load_rules(concat!(
        "rule \"kick\" {\n  when http trigger\n  do cluster.scene(19).recall()\n}\n",
        "rule \"answer\" cooldown 0ms {\n  when cluster.scene(3) recalled\n  do cluster.scene(19).recall()\n}\n",
    ));
    second.load_rules("rule \"answer\" cooldown 0ms {\n  when cluster.scene(19) recalled\n  do cluster.scene(3).recall()\n}\n");
    drain(&hub);
    first.send("POST", "/api/v1/rules/kick/run", "{}");
    let cut = || second.rules_stat("chain_depth_exceeded") == 1;
    assert!(try_wait_until(cut, SETTLE), "the second node's rules: {}", second.read("/api/v1/stats")["rules"]);
    let (from_first, from_second) = commands_by(&hub, QUIET);
    let last = u8::try_from(MAX_CHAIN_DEPTH).expect("a small depth");
    assert_eq!(depths(&from_first), [0, 2, last], "the first node's commands: {from_first:?}");
    assert_eq!(depths(&from_second), [1, 3], "the second node's commands: {from_second:?}");
    assert_eq!(first.sent_frames(), [BROADCAST_RECALL_SCENE_6; FIRST_RECALLS], "the first node's wire");
    assert_eq!(second.sent_frames(), [BROADCAST_RECALL_SCENE_7; SECOND_RECALLS], "the second node's wire");
    assert_eq!(first.rules_stat("chain_depth_exceeded"), 0);
}

struct Restarted {
    hub: Arc<ClusterHub>,
    slices: Arc<dyn SliceStore>,
    second: Node,
}

impl Restarted {
    fn after_a_shared_channel_and_these_rules(source: &str) -> Self {
        let (hub, slices) = (Arc::new(ClusterHub::new()), Arc::new(UnreadableSlices::default()) as Arc<dyn SliceStore>);
        let first = node_storing(&hub, (&FIRST, &slices), PULSE_PERIOD_MS);
        let second = node_on(&hub, &SECOND);
        first.join(0);
        second.join(1);
        assert!(try_wait_until(|| first.running() && second.running(), SETTLE), "both nodes run");
        let channel = first.send("POST", "/api/v1/cluster/channels", r#"{"number":2,"name":"Corridor"}"#);
        first.own_part("/api/v1/cluster/channel-parts/0/5", &channel);
        second.knows("/api/v1/cluster/channels/2");
        second.own_part("/api/v1/cluster/channel-parts/0/5", &channel);
        first.load_rules(source);
        drop(first);
        drain(&hub);
        Self { hub, slices, second }
    }

    fn first_pulsing_every(&self, period_ms: u32) -> Node {
        let first = node_storing(&self.hub, (&FIRST_AGAIN, &self.slices), period_ms);
        let listens = || first.read("/api/v1/cluster/status")["own"]["state"] == "listening";
        assert!(try_wait_until(listens, SETTLE), "{}", first.read("/api/v1/cluster/status"));
        first
    }
}

fn node_storing(hub: &Arc<ClusterHub>, (board, slices): (&Board, &Arc<dyn SliceStore>), period_ms: u32) -> Node {
    let wire = Arc::new(Mutex::new(MockDaliTransport::new()));
    let kept = (RelayComposition::default(), Some(Arc::clone(slices)));
    let (router, _hub, runtime) = stack_storing(hub, board, period_ms, Arc::clone(&wire), kept);
    Node { router, wire, _runtime: runtime }
}

const TWO_KEYS: &str = concat!(
    "rule \"bright\" cooldown 0ms {\n  when input(dev=3, inst=0) is any_event\n  do cluster.channel(2).on(level=200)\n}\n",
    "rule \"dim\" cooldown 0ms {\n  when input(dev=4, inst=0) is any_event\n  do cluster.channel(2).on(level=80)\n}\n",
);

#[test]
fn a_node_that_still_listens_runs_its_own_part_of_a_channel_at_once() {
    let cluster = Restarted::after_a_shared_channel_and_these_rules(TWO_KEYS);
    let first = cluster.first_pulsing_every(NEVER_DONE_LISTENING_MS);
    first.observe(PRESS);
    assert!(try_wait_until(|| first.sent_frames() == [GROUP_5_DAPC_200], SETTLE), "{:04X?}", first.sent_frames());
    first.observe(OTHER_PRESS);
    let both = || first.sent_frames() == [GROUP_5_DAPC_200, GROUP_5_DAPC_80];
    assert!(try_wait_until(both, SETTLE), "{:04X?}", first.sent_frames());
    let (sent, _) = commands_by(&cluster.hub, QUIET);
    assert_eq!(sent, Vec::new(), "a listening node says nothing");
    let refused = first.router.dispatch("PUT", "/api/v1/cluster/channels/2/target-state", br#"{"power":"off"}"#);
    assert_eq!(refused.status, CONFLICT, "a request is told that the cluster does not run yet");
    assert_eq!(first.sent_frames(), [GROUP_5_DAPC_200, GROUP_5_DAPC_80], "and does nothing here either");
}

#[test]
fn the_neighbour_hears_the_last_command_of_a_listening_node_once_it_runs() {
    let cluster = Restarted::after_a_shared_channel_and_these_rules(TWO_KEYS);
    let first = cluster.first_pulsing_every(BOARD_PULSE_MS);
    first.observe(PRESS);
    assert!(try_wait_until(|| first.sent_frames() == [GROUP_5_DAPC_200], SETTLE), "{:04X?}", first.sent_frames());
    first.observe(OTHER_PRESS);
    let second = &cluster.second;
    let followed = || second.sent_frames().last() == Some(&GROUP_5_DAPC_80);
    assert!(try_wait_until(followed, SETTLE), "the second node's wire: {:04X?}", second.sent_frames());
    let _ = commands_by(&cluster.hub, QUIET);
    assert_eq!(first.sent_frames(), [GROUP_5_DAPC_200, GROUP_5_DAPC_80], "our own part ran each press once");
}

fn lets_go_of_what_it_kept_when(settings: &Value) {
    let cluster = Restarted::after_a_shared_channel_and_these_rules(TWO_KEYS);
    let first = cluster.first_pulsing_every(BOARD_PULSE_MS);
    first.observe(PRESS);
    assert!(try_wait_until(|| first.sent_frames() == [GROUP_5_DAPC_200], SETTLE), "{:04X?}", first.sent_frames());
    first.send("PATCH", "/api/v1/cluster", &settings.to_string());
    let runs = || first.read("/api/v1/cluster/status")["own"]["state"] == "running";
    assert!(try_wait_until(runs, SETTLE), "{}", first.read("/api/v1/cluster/status"));
    let (sent, _) = commands_by(&cluster.hub, QUIET);
    assert_eq!(sent, Vec::new(), "a command kept for one cluster never leaves in another");
}

#[test]
fn a_listening_node_that_joins_another_cluster_lets_go_of_what_it_kept() {
    lets_go_of_what_it_kept_when(&json!({ "cluster_name": NEW_NAME }));
}

#[test]
fn a_listening_node_that_joins_another_cluster_on_another_port_lets_go_of_what_it_kept() {
    lets_go_of_what_it_kept_when(&json!({ "cluster_name": NEW_NAME, "port": NEW_PORT }));
}

#[test]
fn a_rule_still_waits_for_its_answer_when_a_board_ends_listening() {
    assert!(CLUSTER_ANSWER_WINDOW_MS > u64::from(PresenceTiming::PRODUCTION.listen_ms()));
}

#[test]
fn a_step_of_a_listening_node_runs_here_and_never_leaves_late() {
    let source = "rule \"up\" cooldown 0ms {\n  when input(dev=3, inst=0) is any_event\n  do cluster.channel(2).step_up()\n}\n";
    let cluster = Restarted::after_a_shared_channel_and_these_rules(source);
    let first = cluster.first_pulsing_every(BOARD_PULSE_MS);
    first.observe(PRESS);
    let counted = || first.read("/api/v1/stats")["cluster"]["relative_verbs_dropped_total"] == 1;
    assert!(try_wait_until(counted, SETTLE), "{}", first.read("/api/v1/stats")["cluster"]);
    assert!(try_wait_until(|| first.sent_frames() == [GROUP_5_STEP_UP], SETTLE), "{:04X?}", first.sent_frames());
    let ran = first.read("/api/v1/rules?format=json")["rules"]["rules"][0]["runtime"].clone();
    assert_eq!((&ran["fire_count"], &ran["last_error"]), (&json!(1), &Value::Null), "the step ran: {ran}");
    assert!(try_wait_until(|| first.running(), SETTLE), "{}", first.read("/api/v1/cluster/status"));
    let (sent, _) = commands_by(&cluster.hub, QUIET);
    assert_eq!(sent, Vec::new(), "the step does not leave late");
    assert_eq!(first.sent_frames(), [GROUP_5_STEP_UP], "and runs here once");
}
