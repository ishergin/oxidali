use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId};
use dali2rust_domain::registry::{
    DaliSettingsReadPort, DaliSettingsView, RedundancySettingsReadPort, RedundancySettingsView,
};
use dali2rust_platform::http_fetch::{FetchError, FetchRequest, FetchResponse, HttpFetch};
use dali2rust_redundancy_runtime::{
    run_pass, take_offers, Offering, PassOutcome, PersistedConfigMark, PulledSlice, ReplicationCounters, ReplicationDeps,
    ReplicationLedger, ReplicationSink, SliceDigest, OFFERS_UNTIL_WITHDRAWN,
    OFFER_INTERVAL_MS, REFUSAL_STRIKES, REFUSED_RETRY_PASSES,
};

struct FakeSettings {
    enabled: AtomicBool,
    active: AtomicBool,
    primary: AtomicBool,
    peer_url: String,
}

impl RedundancySettingsReadPort for FakeSettings {
    fn redundancy_settings_view(&self) -> RedundancySettingsView {
        RedundancySettingsView {
            enabled: self.enabled.load(Ordering::Relaxed),
            standby_role: !self.primary.load(Ordering::Relaxed),
            probe_interval_ms: 250,
            takeover_after_missed: 2,
            boot_listen_ms: 0,
            peer_device_short_address: None,
            peer_url: self.peer_url.clone(),
        }
    }
}

impl DaliSettingsReadPort for FakeSettings {
    fn dali_settings_view(&self) -> DaliSettingsView {
        DaliSettingsView { application_active: self.active.load(Ordering::Relaxed), ..DaliSettingsView::default() }
    }
}

struct FakePeer {
    manifest: Mutex<String>,
    bodies: Vec<(String, Vec<u8>)>,
    asked: Mutex<Vec<String>>,
    unreachable: AtomicBool,
    health: Mutex<Option<Vec<u8>>>,
}

impl HttpFetch for FakePeer {
    fn exchange(&self, _base: &str, request: &FetchRequest<'_>) -> Result<FetchResponse, FetchError> {
        let path = request.path;
        if request.method == "POST" {
            self.asked.lock().unwrap().push(format!("POST {path}"));
            return Ok(FetchResponse { status: 204, body: Vec::new() });
        }
        self.asked.lock().unwrap().push(path.to_string());
        if self.unreachable.load(Ordering::Relaxed) {
            return Err(FetchError::Connect("peer down".to_string()));
        }
        if let Some(body) = self.health.lock().unwrap().clone().filter(|_| path == "/api/v1/health") {
            return Ok(FetchResponse { status: 200, body });
        }
        if path == "/api/v1/config/slices" {
            return Ok(FetchResponse { status: 200, body: self.manifest.lock().unwrap().clone().into_bytes() });
        }
        Ok(self
            .bodies
            .iter()
            .find(|(p, _)| p == path)
            .map_or(FetchResponse { status: 404, body: Vec::new() }, |(_, b)| FetchResponse {
                status: 200,
                body: b.clone(),
            }))
    }
}

struct FakeSink {
    local: Mutex<Vec<SliceDigest>>,
    refuse: Vec<&'static str>,
    busy: AtomicBool,
    paired: AtomicBool,
    written: Mutex<Vec<(String, usize)>>,
}

impl ReplicationSink for FakeSink {
    fn local_digests(&self) -> Vec<SliceDigest> {
        self.local.lock().unwrap().clone()
    }

    fn accepts(&self, name: &str) -> bool {
        !self.refuse.contains(&name)
    }

    fn family(&self, name: &str) -> String {
        name.split("_b").next().unwrap_or(name).to_string()
    }

    fn stage(&self, pulled: Vec<PulledSlice>) -> bool {
        if self.busy.load(Ordering::Relaxed) {
            return false;
        }
        let mut written = self.written.lock().unwrap();
        written.extend(pulled.into_iter().map(|slice| (slice.name, slice.bytes.len())));
        true
    }

    fn discard_staged(&self) {
        self.written.lock().unwrap().clear();
    }

    fn paired_before(&self) -> bool {
        self.paired.load(Ordering::Relaxed)
    }
}

struct Rig {
    deps: ReplicationDeps,
    peer: Arc<FakePeer>,
    sink: Arc<FakeSink>,
    settings: Arc<FakeSettings>,
    cmd_rx: dali2rust_bus::BusSubscriberRx,
    _host: BusHost,
}

const WATCHED: &[&str] = &["RegistrySliceReloadCommand"];

fn rig(local: Vec<SliceDigest>, refuse: Vec<&'static str>) -> Rig {
    let manifest = r#"[
            {"name":"physical_devices_a0","bytes":9,"crc32":1},
            {"name":"virtual_lamps_a0","bytes":5,"crc32":2},
            {"name":"poller_settings","bytes":4,"crc32":3}
        ]"#;
    let bodies = [
        ("physical_devices_a0", &b"physdevs!"[..]),
        ("virtual_lamps_a0", &b"vlamp"[..]),
        ("poller_settings", &b"poll"[..]),
    ];
    rig_serving(local, refuse, manifest, &bodies)
}

fn rig_serving(
    local: Vec<SliceDigest>,
    refuse: Vec<&'static str>,
    manifest: &str,
    bodies: &[(&str, &[u8])],
) -> Rig {
    let (host, publisher, cmd_rx) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(64, WATCHED));
    let peer = Arc::new(FakePeer {
        manifest: Mutex::new(manifest.to_string()),
        bodies: bodies
            .iter()
            .map(|(name, body)| (format!("/api/v1/config/slices/{name}"), body.to_vec()))
            .collect(),
        asked: Mutex::new(Vec::new()),
        unreachable: AtomicBool::new(false),
        health: Mutex::new(None),
    });
    let sink = Arc::new(FakeSink {
        local: Mutex::new(local),
        refuse,
        busy: AtomicBool::new(false),
        paired: AtomicBool::new(false),
        written: Mutex::new(Vec::new()),
    });
    let settings = Arc::new(FakeSettings {
        enabled: AtomicBool::new(true),
        active: AtomicBool::new(false),
        primary: AtomicBool::new(false),
        peer_url: "http://peer".to_string(),
    });
    Rig {
        deps: ReplicationDeps {
            publisher,
            bus_id: BusId(1),
            fetch: Arc::clone(&peer) as Arc<dyn HttpFetch>,
            sink: Arc::clone(&sink) as Arc<dyn ReplicationSink>,
            redundancy: Arc::clone(&settings) as Arc<dyn RedundancySettingsReadPort>,
            dali: Arc::clone(&settings) as Arc<dyn DaliSettingsReadPort>,
            counters: Arc::new(ReplicationCounters::default()),
            persisted: Arc::new(PersistedConfigMark::default()),
            ledger: ReplicationLedger::default(),
        },
        peer,
        sink,
        settings,
        cmd_rx,
        _host: host,
    }
}

fn digest(name: &str, bytes: usize, crc: u32) -> SliceDigest {
    SliceDigest {
        name: name.to_string(),
        bytes: Some(bytes),
        crc32: crc,
    }
}

fn drain_reloads(rig: &Rig, want: usize) -> usize {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let floor = std::time::Instant::now() + std::time::Duration::from_millis(200);
    let mut n = 0;
    while (n < want || std::time::Instant::now() < floor)
        && std::time::Instant::now() < deadline
    {
        while let Ok(BusFrame::Command(ce)) = rig.cmd_rx.try_recv() {
            if matches!(
                ce.payload,
                dali2rust_contracts::msg::BusCommandPayload::RegistrySliceReloadCommand(_)
            ) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn an_empty_standby_pulls_every_slice_in_the_peers_order() {
    let rig = rig(Vec::new(), Vec::new());
    let outcome = run_pass(&rig.deps);
    assert!(matches!(outcome, PassOutcome::Pulled(ref v) if v.len() == 3));
    let written: Vec<String> = rig
        .sink
        .written
        .lock()
        .unwrap()
        .iter()
        .map(|(n, _)| n.clone())
        .collect();
    assert_eq!(
        written,
        vec!["physical_devices_a0", "virtual_lamps_a0", "poller_settings"]
    );
    assert_eq!(rig.deps.counters.slices_pulled.load(Ordering::Relaxed), 0, "handed over is not landed");
}

#[test]
fn three_pulled_slices_ask_for_exactly_one_reload() {
    let rig = rig(Vec::new(), Vec::new());
    run_pass(&rig.deps);
    assert_eq!(drain_reloads(&rig, 1), 1);
}

#[test]
fn a_matching_standby_fetches_no_bodies_and_asks_for_no_reload() {
    let rig = rig(
        vec![
            digest("physical_devices_a0", 9, 1),
            digest("virtual_lamps_a0", 5, 2),
            digest("poller_settings", 4, 3),
        ],
        Vec::new(),
    );
    assert!(matches!(run_pass(&rig.deps), PassOutcome::UpToDate));
    assert_eq!(*rig.peer.asked.lock().unwrap(), ["/api/v1/config/slices", "/api/v1/health"]);
    assert_eq!(drain_reloads(&rig, 0), 0);
}

#[test]
fn a_refused_slice_does_not_hold_back_the_others() {
    let rig = rig(Vec::new(), vec!["virtual_lamps_a0"]);
    let outcome = run_pass(&rig.deps);
    assert!(matches!(outcome, PassOutcome::Pulled(ref v) if v.len() == 2));
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 1);
    assert_eq!(
        *rig.peer.asked.lock().unwrap(),
        [
            "/api/v1/config/slices",
            "/api/v1/config/slices/physical_devices_a0",
            "/api/v1/config/slices/poller_settings",
            "/api/v1/health",
        ],
        "a slice this build refuses is not fetched"
    );
}

#[test]
fn a_pass_holds_the_version_the_peer_reports_and_forgets_it_when_the_peer_stops_saying() {
    let health: &[u8] = br#"{"status":"ok","version":"0.1.9+peer"}"#;
    let rig = rig_serving(Vec::new(), Vec::new(), "[]", &[]);
    run_pass(&rig.deps);
    assert_eq!(rig.deps.counters.peer_version.get(), None);
    *rig.peer.health.lock().unwrap() = Some(health.to_vec());
    run_pass(&rig.deps);
    assert_eq!(rig.deps.counters.peer_version.get(), Some("0.1.9+peer".to_string()));
    *rig.peer.health.lock().unwrap() = None;
    run_pass(&rig.deps);
    assert_eq!(rig.deps.counters.peer_version.get(), None);
}

#[test]
fn a_node_that_stops_pulling_or_loses_its_peer_shows_no_peer_version() {
    let rig = rig_serving(Vec::new(), Vec::new(), "[]", &[]);
    *rig.peer.health.lock().unwrap() = Some(br#"{"version":"0.1.9+peer"}"#.to_vec());
    run_pass(&rig.deps);
    assert_eq!(rig.deps.counters.peer_version.get(), Some("0.1.9+peer".to_string()));
    rig.peer.unreachable.store(true, Ordering::Relaxed);
    assert!(matches!(run_pass(&rig.deps), PassOutcome::PeerUnreachable(_)));
    assert_eq!(rig.deps.counters.peer_version.get(), None, "an unreachable peer named nothing");
    rig.peer.unreachable.store(false, Ordering::Relaxed);
    run_pass(&rig.deps);
    rig.settings.active.store(true, Ordering::Relaxed);
    assert!(matches!(run_pass(&rig.deps), PassOutcome::Idle));
    assert_eq!(rig.deps.counters.peer_version.get(), None, "an active node pulls from no one");
}

const PHYS: (&str, usize, u32) = ("physical_devices_a0", 9, 1);
const LAMPS: (&str, usize, u32) = ("virtual_lamps_a0", 5, 2);
const POLL: (&str, usize, u32) = ("poller_settings", 4, 3);

fn lands(rig: &Rig, rows: &[(&str, usize, u32)]) {
    *rig.sink.local.lock().unwrap() = rows.iter().map(|(n, b, c)| digest(n, *b, *c)).collect();
}

fn fetches_of(rig: &Rig, name: &str) -> usize {
    let path = format!("/api/v1/config/slices/{name}");
    rig.peer.asked.lock().unwrap().iter().filter(|asked| **asked == path).count()
}

#[test]
fn a_slice_counts_as_pulled_once_the_registry_holds_it() {
    let rig = rig(Vec::new(), Vec::new());
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, LAMPS, POLL]);
    assert!(matches!(run_pass(&rig.deps), PassOutcome::UpToDate));
    assert_eq!(rig.deps.counters.slices_pulled.load(Ordering::Relaxed), 3);
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 0);
}

#[test]
fn a_copy_that_failed_to_land_once_is_fetched_again_on_the_next_pass() {
    let rig = rig(Vec::new(), Vec::new());
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, POLL]);
    run_pass(&rig.deps);
    assert_eq!(fetches_of(&rig, LAMPS.0), 2, "a flash busy with an update is not a refusal");
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 0);
}

fn refuse_lamps_twice(rig: &Rig) {
    run_pass(&rig.deps);
    lands(rig, &[PHYS, POLL]);
    for _ in 0..REFUSAL_STRIKES {
        run_pass(&rig.deps);
    }
}

#[test]
fn a_slice_the_registry_refused_is_counted_once_and_not_fetched_again_while_the_peer_holds_it() {
    let rig = rig(Vec::new(), Vec::new());
    refuse_lamps_twice(&rig);
    let fetched = fetches_of(&rig, LAMPS.0);
    for _ in 0..3 {
        run_pass(&rig.deps);
    }
    assert_eq!(rig.deps.counters.slices_pulled.load(Ordering::Relaxed), 2);
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 1, "counted once, not per pass");
    assert_eq!(fetches_of(&rig, LAMPS.0), fetched, "a refused copy is not fetched every pass");

    let changed = rig.peer.manifest.lock().unwrap().replace(r#""crc32":2"#, r#""crc32":7"#);
    *rig.peer.manifest.lock().unwrap() = changed;
    run_pass(&rig.deps);
    assert_eq!(fetches_of(&rig, LAMPS.0), fetched + 1, "the peer's new copy is fetched");
}

#[test]
fn a_refused_slice_is_tried_again_after_its_quiet_passes() {
    let rig = rig(Vec::new(), Vec::new());
    refuse_lamps_twice(&rig);
    let fetched = fetches_of(&rig, LAMPS.0);
    for _ in 1..REFUSED_RETRY_PASSES {
        run_pass(&rig.deps);
    }
    assert_eq!(fetches_of(&rig, LAMPS.0), fetched);
    run_pass(&rig.deps);
    assert_eq!(fetches_of(&rig, LAMPS.0), fetched + 1, "a refusal does not hold forever");
}

#[test]
fn a_family_whose_banks_are_all_held_is_not_fetched_and_one_new_bank_brings_them_all() {
    let manifest = r#"[
            {"name":"rules_b0","bytes":4,"crc32":1},
            {"name":"rules_b3","bytes":4,"crc32":2}
        ]"#;
    let bodies = [("rules_b0", &b"rule"[..]), ("rules_b3", &b"more"[..])];
    let rig = rig_serving(Vec::new(), Vec::new(), manifest, &bodies);
    for _ in 0..=REFUSAL_STRIKES {
        run_pass(&rig.deps);
    }
    let (b0, b3) = (fetches_of(&rig, "rules_b0"), fetches_of(&rig, "rules_b3"));
    run_pass(&rig.deps);
    assert_eq!((fetches_of(&rig, "rules_b0"), fetches_of(&rig, "rules_b3")), (b0, b3), "a refused text waits");
    let changed = rig.peer.manifest.lock().unwrap().replace(r#""crc32":2"#, r#""crc32":9"#);
    *rig.peer.manifest.lock().unwrap() = changed;
    run_pass(&rig.deps);
    assert_eq!(
        (fetches_of(&rig, "rules_b0"), fetches_of(&rig, "rules_b3")),
        (b0 + 1, b3 + 1),
        "the peer's fixed text comes whole: the held bank travels with the new one"
    );
}

#[test]
fn a_single_failure_does_not_count_toward_a_later_one() {
    let rig = rig(Vec::new(), Vec::new());
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, POLL]);
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, POLL, (LAMPS.0, LAMPS.1, 99)]);
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, POLL]);
    run_pass(&rig.deps);
    run_pass(&rig.deps);
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 0, "two failures with a pass between are not a refusal");
}

#[test]
fn a_slice_rewritten_here_before_the_settle_is_not_a_refusal() {
    let rig = rig(Vec::new(), Vec::new());
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, POLL, (LAMPS.0, LAMPS.1, 99)]);
    run_pass(&rig.deps);
    lands(&rig, &[PHYS, POLL, (LAMPS.0, LAMPS.1, 98)]);
    run_pass(&rig.deps);
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 0);
}

#[test]
fn a_pass_whose_slices_cannot_be_staged_asks_for_no_reload() {
    let rig = rig(Vec::new(), Vec::new());
    rig.sink.busy.store(true, Ordering::Relaxed);
    assert!(matches!(run_pass(&rig.deps), PassOutcome::NotLanded));
    assert_eq!(drain_reloads(&rig, 0), 0);
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 3);
    assert_eq!(rig.deps.counters.slices_pulled.load(Ordering::Relaxed), 0);
}

#[test]
fn a_bank_whose_fetch_failed_holds_back_the_rest_of_its_family() {
    let manifest = r#"[
            {"name":"rules_b0","bytes":4,"crc32":1},
            {"name":"rules_b3","bytes":4,"crc32":2},
            {"name":"poller_settings","bytes":4,"crc32":3}
        ]"#;
    let bodies = [("rules_b0", &b"rule"[..]), ("poller_settings", &b"poll"[..])];
    let rig = rig_serving(Vec::new(), Vec::new(), manifest, &bodies);
    let outcome = run_pass(&rig.deps);
    assert!(matches!(outcome, PassOutcome::Pulled(ref v) if v == &["poller_settings"]), "{outcome:?}");
    assert_eq!(rig.deps.counters.slices_rejected.load(Ordering::Relaxed), 2);
}

#[test]
fn an_unreachable_peer_leaves_the_local_copy_alone() {
    let rig = rig(vec![digest("poller_settings", 4, 99)], Vec::new());
    rig.peer.unreachable.store(true, Ordering::Relaxed);
    assert!(matches!(run_pass(&rig.deps), PassOutcome::PeerUnreachable(_)));
    assert!(rig.sink.written.lock().unwrap().is_empty());
    assert_eq!(
        rig.deps.counters.peer_unreachable.load(Ordering::Relaxed),
        1
    );
}

#[test]
fn an_active_controller_never_pulls() {
    let rig = rig(Vec::new(), Vec::new());
    rig.settings.active.store(true, Ordering::Relaxed);
    assert!(matches!(run_pass(&rig.deps), PassOutcome::Idle));
    assert!(rig.peer.asked.lock().unwrap().is_empty());
    assert_eq!(rig.deps.counters.passes.load(Ordering::Relaxed), 0);
}

const OFFERING: &str = r#"[
    {"name":"virtual_lamps_a0","bytes":5,"crc32":2,"offered":true},
    {"name":"poller_settings","bytes":4,"crc32":3}
]"#;
const TELLS: &str = "POST /api/v1/redundancy/config-changed";

fn written_while_standing_in(rig: &Rig, name: &str) {
    rig.deps.persisted.offered.stand_in(true);
    rig.deps.persisted.offered.note_written(|| name.to_string());
}

fn written(rig: &Rig) -> Vec<String> {
    rig.sink.written.lock().unwrap().iter().map(|(name, _)| name.clone()).collect()
}

#[test]
fn an_active_controller_takes_only_what_its_peer_offers() {
    let rig = rig(Vec::new(), Vec::new());
    rig.settings.active.store(true, Ordering::Relaxed);
    *rig.peer.manifest.lock().unwrap() = OFFERING.to_string();
    assert_eq!(take_offers(&rig.deps), PassOutcome::Pulled(vec!["virtual_lamps_a0".to_string()]));
    assert_eq!(written(&rig), ["virtual_lamps_a0"]);
}

#[test]
fn an_active_controller_takes_nothing_from_a_peer_that_offers_nothing() {
    let rig = rig(Vec::new(), Vec::new());
    rig.settings.active.store(true, Ordering::Relaxed);
    assert_eq!(take_offers(&rig.deps), PassOutcome::Idle);
    assert!(written(&rig).is_empty());
}

#[test]
fn a_passive_controller_or_an_unpaired_one_takes_no_offer() {
    let rig = rig(Vec::new(), Vec::new());
    *rig.peer.manifest.lock().unwrap() = OFFERING.to_string();
    assert_eq!(take_offers(&rig.deps), PassOutcome::Idle);
    rig.settings.active.store(true, Ordering::Relaxed);
    rig.settings.enabled.store(false, Ordering::Relaxed);
    assert_eq!(take_offers(&rig.deps), PassOutcome::Idle);
    assert!(rig.peer.asked.lock().unwrap().is_empty());
}

#[test]
fn a_passive_controller_keeps_what_it_offers_and_pulls_the_rest() {
    let rig = rig(vec![digest("virtual_lamps_a0", 7, 9)], Vec::new());
    written_while_standing_in(&rig, "virtual_lamps_a0");
    run_pass(&rig.deps);
    assert_eq!(written(&rig), ["physical_devices_a0", "poller_settings"]);
    assert!(rig.deps.persisted.offered.offers("virtual_lamps_a0"));
}

#[test]
fn an_offer_ends_once_the_peer_holds_the_same_slice() {
    let rig = rig(vec![digest("virtual_lamps_a0", 5, 2)], Vec::new());
    written_while_standing_in(&rig, "virtual_lamps_a0");
    run_pass(&rig.deps);
    assert!(rig.deps.persisted.offered.is_empty());
}

#[test]
fn an_offered_bank_brings_the_rest_of_its_family() {
    let manifest = r#"[{"name":"rules_b0","bytes":4,"crc32":1,"offered":true},{"name":"rules_b1","bytes":4,"crc32":2}]"#;
    let bodies = [("rules_b0", &b"one!"[..]), ("rules_b1", &b"two!"[..])];
    let rig = rig_serving(Vec::new(), Vec::new(), manifest, &bodies);
    rig.settings.active.store(true, Ordering::Relaxed);
    take_offers(&rig.deps);
    assert_eq!(written(&rig), ["rules_b0", "rules_b1"]);
}

#[test]
fn a_standby_that_still_leads_ends_the_offer_its_passive_peer_has_pulled_and_no_other() {
    let rig = rig(vec![digest("virtual_lamps_a0", 5, 2), digest("poller_settings", 4, 9)], Vec::new());
    written_while_standing_in(&rig, "virtual_lamps_a0");
    written_while_standing_in(&rig, "poller_settings");
    rig.settings.active.store(true, Ordering::Relaxed);
    assert_eq!(run_pass(&rig.deps), PassOutcome::Idle);
    let offered = &rig.deps.persisted.offered;
    assert!(!offered.offers("virtual_lamps_a0") && offered.offers("poller_settings"));
}

fn tells(rig: &Rig, offering: &mut Offering, at: u32) -> bool {
    let heard = || rig.peer.asked.lock().unwrap().iter().filter(|line| *line == TELLS).count();
    let before = heard();
    offering.tell_the_peer(&rig.deps, at);
    heard() > before
}

#[test]
fn an_offer_starts_its_count_anew_after_the_standby_has_led_again_or_had_nothing_to_offer() {
    for led_again in [true, false] {
        let rig = rig(vec![digest("virtual_lamps_a0", 7, 9)], Vec::new());
        written_while_standing_in(&rig, "virtual_lamps_a0");
        let mut offering = Offering::default();
        assert!(tells(&rig, &mut offering, 0));
        rig.settings.active.store(led_again, Ordering::Relaxed);
        if !led_again {
            rig.deps.persisted.offered.withdraw_all();
        }
        offering.follow_the_role(&rig.deps);
        rig.settings.active.store(false, Ordering::Relaxed);
        written_while_standing_in(&rig, "virtual_lamps_a0");
        assert!(tells(&rig, &mut offering, 1), "led again: {led_again}");
    }
}

#[test]
fn an_offer_is_told_at_its_pace_and_withdrawn_when_nobody_takes_it() {
    let rig = rig(vec![digest("virtual_lamps_a0", 7, 9)], Vec::new());
    written_while_standing_in(&rig, "virtual_lamps_a0");
    let mut offering = Offering::default();
    for told in 0..OFFERS_UNTIL_WITHDRAWN {
        let at = told * OFFER_INTERVAL_MS;
        assert!(offering.tell_the_peer(&rig.deps, at).is_some());
        assert!(offering.tell_the_peer(&rig.deps, at + 1).is_some(), "too early to tell again");
        let heard = rig.peer.asked.lock().unwrap().iter().filter(|line| *line == TELLS).count();
        assert_eq!(heard, told as usize + 1);
    }
    offering.tell_the_peer(&rig.deps, OFFERS_UNTIL_WITHDRAWN * OFFER_INTERVAL_MS);
    assert!(rig.deps.persisted.offered.is_empty());
}

fn in_step(rig: &Rig) {
    let manifest = r#"[{"name":"poller_settings","bytes":4,"crc32":3},{"name":"buttons","bytes":null,"crc32":0}]"#;
    *rig.peer.manifest.lock().unwrap() = manifest.to_string();
    *rig.sink.local.lock().unwrap() = vec![digest("poller_settings", 4, 3)];
    assert_eq!(run_pass(&rig.deps), PassOutcome::UpToDate);
}

fn offers_a_write(rig: &Rig) -> bool {
    let offered = &rig.deps.persisted.offered;
    offered.withdraw_all();
    offered.note_written(|| "rules_b0".to_string());
    offered.offers("rules_b0")
}

#[test]
fn only_a_standby_that_leads_the_bus_and_was_in_step_offers_what_it_writes() {
    let rig = rig(Vec::new(), Vec::new());
    let lead = |active: bool| rig.settings.active.store(active, Ordering::Relaxed);
    let mut offering = Offering::default();
    lead(true);
    offering.follow_the_role(&rig.deps);
    assert!(!offers_a_write(&rig), "a controller that never was in step may know nothing");
    lead(false);
    in_step(&rig);
    offering.follow_the_role(&rig.deps);
    assert!(!offers_a_write(&rig), "a passive controller writes only what it pulled");
    lead(true);
    offering.follow_the_role(&rig.deps);
    assert!(offers_a_write(&rig));
}

#[test]
fn a_primary_or_a_controller_without_redundancy_offers_nothing() {
    let rig = rig(Vec::new(), Vec::new());
    in_step(&rig);
    rig.settings.active.store(true, Ordering::Relaxed);
    rig.settings.primary.store(true, Ordering::Relaxed);
    Offering::default().follow_the_role(&rig.deps);
    assert!(!offers_a_write(&rig), "a primary leads by right");
    rig.settings.primary.store(false, Ordering::Relaxed);
    rig.settings.enabled.store(false, Ordering::Relaxed);
    Offering::default().follow_the_role(&rig.deps);
    assert!(!offers_a_write(&rig), "without redundancy there is no pair");
}

#[test]
fn a_pass_that_left_a_slice_behind_is_no_proof_of_being_in_step() {
    let rig = rig(vec![digest("poller_settings", 4, 3)], vec!["physical_devices_a0", "virtual_lamps_a0"]);
    run_pass(&rig.deps);
    rig.settings.active.store(true, Ordering::Relaxed);
    Offering::default().follow_the_role(&rig.deps);
    assert!(!offers_a_write(&rig));
}

#[test]
fn a_standby_restarted_while_it_led_offers_all_it_holds_and_only_when_it_was_paired() {
    for paired in [true, false] {
        let absent = SliceDigest { bytes: None, ..digest("buttons", 0, 0) };
        let rig = rig(vec![digest("poller_settings", 4, 3), absent], Vec::new());
        rig.settings.active.store(true, Ordering::Relaxed);
        rig.sink.paired.store(paired, Ordering::Relaxed);
        Offering::default().follow_the_role(&rig.deps);
        assert_eq!(rig.deps.persisted.offered.offers("poller_settings"), paired);
        assert!(!rig.deps.persisted.offered.offers("buttons"), "a slice it does not hold");
    }
}

#[test]
fn a_takeover_after_the_first_turn_offers_nothing_unwritten() {
    let rig = rig(vec![digest("poller_settings", 4, 3)], Vec::new());
    rig.sink.paired.store(true, Ordering::Relaxed);
    let mut offering = Offering::default();
    offering.follow_the_role(&rig.deps);
    rig.settings.active.store(true, Ordering::Relaxed);
    offering.follow_the_role(&rig.deps);
    assert!(rig.deps.persisted.offered.is_empty());
}
