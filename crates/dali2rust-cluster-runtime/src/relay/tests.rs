use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId};
use dali2rust_contracts::msg::{
    fixed_text_32, BusEventPayload, ClusterBirthMark, ClusterPartLink, ClusterRecordKind, ClusterRecordRef,
    ClusterRelayOutcome, ClusterRelayOutcomeEvent, FixedText64,
};
use dali2rust_domain::cluster_relay::{
    ClusterRelayPort, RelayAdmission, RelayBytes, RelayExpect, RelayJob, RelayMethod, RelayRefusal,
};
use dali2rust_platform::http_fetch::{FetchBounds, FetchError, FetchRequest, FetchResponse, HttpFetch};
use dali2rust_test_support::wait_until;

use super::*;
use crate::presence::{OwnFaults, OwnMode, WireOwner};
use crate::runtime::{NodeView, OwnStatus, PresenceGlance};

const WAIT: Duration = Duration::from_secs(3);
const QUIET: Duration = Duration::from_millis(300);
const NEIGHBOUR: u8 = 1;
const OTHER: u8 = 2;
const SETTLE_MS: u32 = 100;
const JUDGE_EVERY_MS: u32 = 20;
const QUEUE_DEPTH: usize = 2;
const BOUNDS: FetchBounds = FetchBounds { connect: Duration::from_millis(50), deadline: Duration::from_millis(200) };

struct Presence {
    standby: AtomicBool,
    live: [AtomicBool; 8],
}

impl Presence {
    fn new() -> Self {
        let presence = Self { standby: AtomicBool::new(false), live: Default::default() };
        presence.live[usize::from(NEIGHBOUR)].store(true, SeqCst);
        presence.live[usize::from(OTHER)].store(true, SeqCst);
        presence
    }
}

impl ClusterPresenceReadPort for Presence {
    fn own_status(&self) -> OwnStatus {
        let mode = if self.standby.load(SeqCst) { OwnMode::Standby } else { OwnMode::Running };
        OwnStatus {
            mode,
            node: 0,
            wire: 0,
            mac: None,
            boot_epoch: None,
            wire_owner: WireOwner::Nobody,
            faults: OwnFaults::default(),
            held_by: None,
            yields_number: false,
            block: crate::runtime::BlockState::Settled,
            face: dali2rust_domain::registry::ClusterFace::Off,
        }
    }

    fn glance(&self) -> PresenceGlance {
        unreachable!("the relay reads no glance")
    }

    fn heard_node(&self, node: u8) -> Option<NodeView> {
        let live = self.live.get(usize::from(node))?.load(SeqCst);
        Some(NodeView {
            node,
            mac: [0; 6],
            source: [10, 0, 0, node],
            installation: fixed_text_32(""),
            wire: node,
            wire_protection: false,
            ha_face: None,
            flags: None,
            live,
            age_ms: 0,
            sequence_gaps: 0,
            split: false,
            settled_for_ms: None,
        })
    }

    fn ignored_board(&self, _index: usize) -> Option<crate::runtime::IgnoredView> {
        None
    }

    fn neighbour_names_wire(&self, _node: u8, _wire: u8) -> bool {
        false
    }
}

#[derive(Default)]
struct Shown {
    judgement: Mutex<Option<ShownJudgement>>,
}

impl ShownSets for Shown {
    fn judge_shown(&self, _node: u8, _expect: &RelayExpect, _now_ms: u32) -> Option<ShownJudgement> {
        *self.judgement.lock().expect("shown")
    }
}

type Answer = Result<FetchResponse, FetchError>;

type Call = (String, String, String, Vec<u8>);

struct Fetch {
    answer: Mutex<Answer>,
    held: AtomicBool,
    inside: AtomicUsize,
    overlapped: AtomicBool,
    panics: AtomicBool,
    seen: Mutex<Vec<Call>>,
}

impl Fetch {
    fn answering(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(answer),
            held: AtomicBool::new(false),
            inside: AtomicUsize::new(0),
            overlapped: AtomicBool::new(false),
            panics: AtomicBool::new(false),
            seen: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> usize {
        self.seen.lock().expect("seen").len()
    }
}

impl HttpFetch for Fetch {
    fn exchange(&self, base: &str, request: &FetchRequest<'_>) -> Answer {
        if self.inside.fetch_add(1, SeqCst) > 0 {
            self.overlapped.store(true, SeqCst);
        }
        let call = (base.to_owned(), request.method.to_owned(), request.path.to_owned(), request.body.to_vec());
        self.seen.lock().expect("seen").push(call);
        while self.held.load(SeqCst) {
            // sleep-ok: the fake neighbour holds its answer until the test releases it
            std::thread::sleep(Duration::from_millis(5));
        }
        if self.panics.swap(false, SeqCst) {
            self.inside.fetch_sub(1, SeqCst);
            panic!("the exchange failed");
        }
        self.inside.fetch_sub(1, SeqCst);
        self.answer.lock().expect("answer").clone()
    }
}

struct Rig {
    relay: ClusterRelay,
    presence: Arc<Presence>,
    shown: Arc<Shown>,
    fetch: Arc<Fetch>,
    counters: Arc<ClusterCounters>,
    events: Receiver<BusFrame>,
    _host: BusHost,
}

fn rig(answer: Answer) -> Rig {
    rig_with(answer, PRODUCTION_UNKNOWN_TTL_MS)
}

fn rig_with(answer: Answer, unknown_ttl_ms: u32) -> Rig {
    let (host, publisher, events) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_events(32, CLUSTER_RELAY_REQUIRED_EVENTS));
    let (presence, shown, fetch) = (Arc::new(Presence::new()), Arc::new(Shown::default()), Fetch::answering(answer));
    let counters = Arc::new(ClusterCounters::default());
    let timing = RelayTiming {
        bounds: BOUNDS,
        settle_ms: SETTLE_MS,
        judge_every_ms: JUDGE_EVERY_MS,
        queue_depth: QUEUE_DEPTH,
        open_capacity: PRODUCTION_OPEN_CAPACITY,
        unknown_ttl_ms,
    };
    let composition = RelayComposition { address: Arc::new(HeardAddress::default()), fetch: Arc::clone(&fetch) as _, timing };
    let ports = RelayPorts {
        publisher,
        bus_id: BusId::default(),
        presence: Arc::clone(&presence) as _,
        shown: Arc::clone(&shown) as _,
        composition,
        counters: Arc::clone(&counters),
    };
    Rig { relay: ClusterRelay::new(ports), presence, shown, fetch, counters, events, _host: host }
}

fn job(node: u8, workflow: u64) -> RelayJob {
    let path = format!("/api/v1/cluster/channel-parts/0/{workflow}?relayed=1");
    let body = br#"{"channel":17,"send":true,"accept":true,"revision":0}"#;
    RelayJob {
        workflow,
        key: dali2rust_domain::cluster_relay::relay_key(node, RelayMethod::Put, path.as_bytes(), body),
        node,
        method: RelayMethod::Put,
        path: RelayBytes::copied(path.as_bytes()).expect("path"),
        body: RelayBytes::copied(body).expect("body"),
        expect: RelayExpect::Part {
            kind: ClusterRecordKind::Channel,
            adapter: 0,
            local: u8::try_from(workflow).expect("a group"),
            link: Some(ClusterPartLink {
                record: ClusterRecordRef { number: 17, mark: ClusterBirthMark { generation: 1, nonce: 7 } },
                send: true,
                accept: true,
            }),
        },
    }
}

fn ok(status: u16, body: &str) -> Answer {
    Ok(FetchResponse { status, body: body.as_bytes().to_vec() })
}

impl Rig {
    fn admit(&self, job: RelayJob) -> (Result<RelayAdmission, RelayRefusal>, u32) {
        let begun = AtomicU32::new(0);
        let answer = self.relay.admit(job, &mut || {
            begun.fetch_add(1, SeqCst);
            true
        });
        (answer, begun.load(SeqCst))
    }

    fn queued(&self, job: RelayJob) {
        assert_eq!(self.admit(job).0, Ok(RelayAdmission::Queued));
    }

    fn outcome(&self, within: Duration) -> Option<ClusterRelayOutcomeEvent> {
        match self.events.recv_timeout(within).ok()? {
            BusFrame::Event(envelope) => match &envelope.payload {
                BusEventPayload::ClusterRelayOutcomeEvent(event) => Some(event.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    fn outcomes_until_end(&self) -> Vec<ClusterRelayOutcome> {
        let mut seen = Vec::new();
        while let Some(event) = self.outcome(WAIT) {
            seen.push(event.outcome);
            if event.outcome.ends() || event.outcome == ClusterRelayOutcome::Unknown {
                break;
            }
        }
        seen
    }
}

#[test]
fn a_relay_is_sent_to_the_neighbours_own_route_and_ends_applied_on_a_success() {
    let rig = rig(ok(200, "{}"));
    let (answer, begun) = rig.admit(job(NEIGHBOUR, 1));
    assert_eq!((answer, begun), (Ok(RelayAdmission::Queued), 1));
    assert_eq!(rig.outcomes_until_end(), [ClusterRelayOutcome::Sent, ClusterRelayOutcome::Applied]);
    let seen = rig.fetch.seen.lock().expect("seen").clone();
    let (base, method, path, body) = seen.first().cloned().expect("one exchange");
    assert_eq!((base.as_str(), method.as_str()), ("http://10.0.0.1:80", "PUT"));
    assert_eq!(path, "/api/v1/cluster/channel-parts/0/1?relayed=1");
    assert_eq!(body, br#"{"channel":17,"send":true,"accept":true,"revision":0}"#.to_vec());
    assert_eq!(rig.counters.relays_sent_total.load(SeqCst), 1);
}

#[test]
fn a_neighbours_refusal_is_kept_word_for_word() {
    let rig = rig(ok(409, r#"{"error":"conflict","message":"cluster_part_taken"}"#));
    rig.queued(job(NEIGHBOUR, 1));
    assert_eq!(rig.outcome(WAIT).map(|event| event.outcome), Some(ClusterRelayOutcome::Sent));
    let event = rig.outcome(WAIT).expect("the refusal");
    assert_eq!((event.outcome, event.status), (ClusterRelayOutcome::Refused, 409));
    assert_eq!((event.error.as_str(), event.message.as_str()), ("conflict", "cluster_part_taken"));
    assert_eq!(rig.counters.relays_refused_total.load(SeqCst), 1);
}

#[test]
fn a_silent_neighbour_is_refused_at_once_and_no_operation_begins() {
    let rig = rig(ok(200, "{}"));
    rig.presence.live[usize::from(NEIGHBOUR)].store(false, SeqCst);
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)), (Err(RelayRefusal::Silent), 0));
    assert!(rig.outcome(QUIET).is_none());
    assert_eq!(rig.fetch.calls(), 0);
}

#[test]
fn the_standby_relays_nothing() {
    let rig = rig(ok(200, "{}"));
    rig.presence.standby.store(true, SeqCst);
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)), (Err(RelayRefusal::Standby), 0));
    assert_eq!(rig.fetch.calls(), 0);
}

#[test]
fn a_neighbour_that_falls_silent_after_admission_is_unreachable_and_never_sent() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    rig.queued(job(OTHER, 1));
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    rig.queued(job(NEIGHBOUR, 2));
    rig.presence.live[usize::from(NEIGHBOUR)].store(false, SeqCst);
    rig.fetch.held.store(false, SeqCst);
    let mut ended = Vec::new();
    while let Some(event) = rig.outcome(WAIT) {
        ended.push((event.workflow_correlation_id, event.outcome, event.error.as_str().to_owned()));
        if event.workflow_correlation_id == 2 {
            break;
        }
    }
    assert_eq!(ended.last(), Some(&(2, ClusterRelayOutcome::Unreachable, "cluster_node_silent".to_owned())));
    assert_eq!(rig.fetch.calls(), 1);
}

#[test]
fn neighbours_are_served_one_after_another_in_the_order_admitted() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    rig.queued(job(NEIGHBOUR, 1));
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    rig.queued(job(OTHER, 2));
    rig.queued(job(NEIGHBOUR, 3));
    rig.fetch.held.store(false, SeqCst);
    wait_until(|| rig.fetch.calls() == 3, WAIT);
    let bases: Vec<String> = rig.fetch.seen.lock().expect("seen").iter().map(|call| call.2.clone()).collect();
    assert_eq!(bases, ["/api/v1/cluster/channel-parts/0/1?relayed=1", "/api/v1/cluster/channel-parts/0/2?relayed=1", "/api/v1/cluster/channel-parts/0/3?relayed=1"]);
    assert!(!rig.fetch.overlapped.load(SeqCst), "two exchanges were open at once");
}

#[test]
fn a_full_queue_refuses_the_next_relay_before_it_begins() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    rig.queued(job(NEIGHBOUR, 1));
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    for workflow in 2..2 + u64::try_from(QUEUE_DEPTH).expect("depth") {
        assert_eq!(rig.admit(job(NEIGHBOUR, workflow)).0, Ok(RelayAdmission::Queued));
    }
    assert_eq!(rig.admit(job(NEIGHBOUR, 9)), (Err(RelayRefusal::Busy), 0));
    rig.fetch.held.store(false, SeqCst);
}

#[test]
fn a_repeat_of_an_open_relay_is_the_same_operation_and_writes_nothing_twice() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)), (Ok(RelayAdmission::Queued), 1));
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)), (Ok(RelayAdmission::AlreadyOpen), 0));
    rig.fetch.held.store(false, SeqCst);
    assert_eq!(rig.outcomes_until_end(), [ClusterRelayOutcome::Sent, ClusterRelayOutcome::Applied]);
    assert!(rig.outcome(QUIET).is_none());
    assert_eq!(rig.fetch.calls(), 1);
}

#[test]
fn a_full_bus_ingress_refuses_the_relay_and_queues_nothing() {
    let rig = rig(ok(200, "{}"));
    assert_eq!(rig.relay.admit(job(NEIGHBOUR, 1), &mut || false), Err(RelayRefusal::IngressFull));
    assert!(rig.outcome(QUIET).is_none());
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)).0, Ok(RelayAdmission::Queued));
}

#[test]
fn an_unanswered_relay_stays_unknown_until_a_set_shows_the_change_and_ends_without_its_cause() {
    let rig = rig(Err(FetchError::Deadline));
    rig.queued(job(NEIGHBOUR, 1));
    assert_eq!(rig.outcomes_until_end(), [ClusterRelayOutcome::Sent, ClusterRelayOutcome::Unknown]);
    wait_until(|| rig.counters.relays_unknown_open.load(SeqCst) == 1, WAIT);
    assert!(rig.outcome(QUIET).is_none(), "an unknown ended with no set to judge it by");
    *rig.shown.judgement.lock().expect("shown") = Some(ShownJudgement { holds: true, opened_age_ms: 0 });
    let event = rig.outcome(WAIT).expect("the judgement");
    assert_eq!((event.outcome, event.error.as_str()), (ClusterRelayOutcome::Applied, ""));
    wait_until(|| rig.counters.relays_unknown_open.load(SeqCst) == 0, WAIT);
}

#[test]
fn a_set_that_holds_the_change_but_opened_before_the_send_proves_nothing() {
    let rig = rig(Err(FetchError::Deadline));
    rig.queued(job(NEIGHBOUR, 1));
    rig.outcomes_until_end();
    *rig.shown.judgement.lock().expect("shown") = Some(ShownJudgement { holds: true, opened_age_ms: u32::MAX / 2 });
    assert!(rig.outcome(Duration::from_millis(u64::from(JUDGE_EVERY_MS) * 3)).is_none(), "a set from before the write proved it");
    *rig.shown.judgement.lock().expect("shown") = Some(ShownJudgement { holds: true, opened_age_ms: 0 });
    assert_eq!(rig.outcome(WAIT).expect("the judgement").outcome, ClusterRelayOutcome::Applied);
}

#[test]
fn another_write_to_a_target_with_one_open_is_refused_naming_it_and_an_ended_one_is_sent_again() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    let first = job(NEIGHBOUR, 1);
    let open = first.key;
    rig.queued(first);
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)), (Ok(RelayAdmission::AlreadyOpen), 0));
    let other_body = RelayJob { key: open ^ 1, ..job(NEIGHBOUR, 1) };
    assert_eq!(rig.admit(other_body), (Err(RelayRefusal::Pending { key: open }), 0));
    rig.queued(job(OTHER, 1));
    rig.fetch.held.store(false, SeqCst);
    wait_until(|| rig.fetch.calls() == 2, WAIT);
    wait_until(|| rig.admit(job(NEIGHBOUR, 1)).0 == Ok(RelayAdmission::Queued), WAIT);
    wait_until(|| rig.fetch.calls() == 3, WAIT);
}

#[test]
fn a_relay_whose_exchange_panics_frees_its_key_and_the_next_admission_serves_it_again() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.panics.store(true, SeqCst);
    rig.queued(job(NEIGHBOUR, 1));
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    wait_until(|| rig.admit(job(NEIGHBOUR, 1)).0 == Ok(RelayAdmission::Queued), WAIT);
    wait_until(|| rig.fetch.calls() == 2, WAIT);
}

#[test]
fn a_relay_whose_runner_died_with_a_full_queue_starts_again_at_the_next_admission() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    rig.fetch.panics.store(true, SeqCst);
    rig.queued(job(NEIGHBOUR, 1));
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    let depth = u64::try_from(QUEUE_DEPTH).expect("depth");
    for workflow in 2..2 + depth {
        rig.queued(job(NEIGHBOUR, workflow));
    }
    rig.fetch.held.store(false, SeqCst);
    let served = |calls: usize| {
        let _ = rig.admit(job(NEIGHBOUR, 50));
        rig.fetch.calls() >= calls
    };
    wait_until(|| served(1 + usize::try_from(depth).expect("depth")), WAIT);
}

#[test]
fn a_set_without_the_change_ends_an_unknown_as_not_applied_only_once_it_opened_after_the_settle_time() {
    let rig = rig(Err(FetchError::Deadline));
    rig.queued(job(NEIGHBOUR, 1));
    rig.outcomes_until_end();
    let opened_before = Some(ShownJudgement { holds: false, opened_age_ms: u32::MAX / 2 });
    *rig.shown.judgement.lock().expect("shown") = opened_before;
    assert!(rig.outcome(Duration::from_millis(u64::from(SETTLE_MS) * 3)).is_none(), "a set older than the write judged it");
    *rig.shown.judgement.lock().expect("shown") = Some(ShownJudgement { holds: false, opened_age_ms: 0 });
    let event = rig.outcome(WAIT).expect("the judgement");
    assert_eq!(event.outcome, ClusterRelayOutcome::NotApplied);
}

#[test]
fn an_unknown_no_set_resolves_is_dropped_at_its_lifetime_and_its_key_freed() {
    let rig = rig_with(Err(FetchError::Deadline), SETTLE_MS);
    rig.queued(job(NEIGHBOUR, 1));
    rig.outcomes_until_end();
    wait_until(|| rig.counters.relays_unknown_open.load(SeqCst) == 0, WAIT);
    assert!(rig.outcome(QUIET).is_none(), "the lifetime ended with a made-up outcome");
    assert_eq!(rig.admit(job(NEIGHBOUR, 1)).0, Ok(RelayAdmission::Queued));
}

#[test]
fn an_answer_is_judged_by_its_status_and_a_failure_by_whether_it_reached_the_neighbour() {
    let expect = job(NEIGHBOUR, 1).expect;
    let outcome = |answer: Answer| {
        let verdict = classify(&expect, answer);
        (verdict.outcome, verdict.error)
    };
    let unknown = ClusterRelayOutcome::Unknown;
    assert_eq!(outcome(ok(204, "")), (ClusterRelayOutcome::Applied, String::new()));
    assert_eq!(outcome(ok(202, "{}")), (unknown, "accepted".to_owned()));
    assert_eq!(outcome(ok(503, r#"{"error":"commands_ingress_overload"}"#)), (unknown, "commands_ingress_overload".to_owned()));
    assert_eq!(outcome(ok(404, "not json")), (ClusterRelayOutcome::Refused, String::new()));
    assert_eq!(outcome(Err(FetchError::NoSocket)), (ClusterRelayOutcome::Unreachable, "no_socket".to_owned()));
    assert_eq!(outcome(Err(FetchError::Connect("refused".into()))), (ClusterRelayOutcome::Unreachable, "connect_failed".to_owned()));
    assert_eq!(outcome(Err(FetchError::Deadline)), (unknown, "deadline".to_owned()));
    assert_eq!(outcome(Err(FetchError::Transport("reset".into()))), (unknown, "transport".to_owned()));
}

#[test]
fn a_create_the_neighbour_already_holds_by_its_nonce_is_applied_and_any_other_refusal_is_not() {
    let created = RelayExpect::Created { kind: ClusterRecordKind::Channel, number: 17, nonce: 7 };
    let taken = ok(409, r#"{"error":"conflict","message":"cluster_nonce_taken"}"#);
    assert_eq!(classify(&created, taken.clone()).outcome, ClusterRelayOutcome::Applied);
    assert_eq!(classify(&job(NEIGHBOUR, 1).expect, taken).outcome, ClusterRelayOutcome::Refused);
    let number_taken = ok(409, r#"{"error":"conflict","message":"cluster_number_taken"}"#);
    assert_eq!(classify(&created, number_taken).outcome, ClusterRelayOutcome::Refused);
    let renamed = RelayExpect::Renamed { kind: ClusterRecordKind::Channel, number: 17, name: FixedText64::default() };
    assert_eq!(classify(&renamed, ok(200, "{}")).outcome, ClusterRelayOutcome::Applied);
}

#[test]
fn a_relay_queued_before_the_node_turned_standby_is_never_sent() {
    let rig = rig(ok(200, "{}"));
    rig.fetch.held.store(true, SeqCst);
    rig.queued(job(OTHER, 1));
    wait_until(|| rig.fetch.calls() == 1, WAIT);
    rig.queued(job(NEIGHBOUR, 2));
    rig.presence.standby.store(true, SeqCst);
    rig.fetch.held.store(false, SeqCst);
    let ended = std::iter::from_fn(|| rig.outcome(WAIT)).find(|event| event.workflow_correlation_id == 2);
    let ended = ended.map(|event| (event.outcome, event.error.as_str().to_owned()));
    assert_eq!(ended, Some((ClusterRelayOutcome::Unreachable, "controller_passive".to_owned())));
    assert_eq!(rig.fetch.calls(), 1);
}
