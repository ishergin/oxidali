#![allow(dead_code, reason = "Shared across several test binaries; each uses a subset")]

pub mod hand_set;
pub mod peer_night;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_contracts::msg::BusCommandPayload;
use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId, BusSubscriberRx};
use dali2rust_domain::registry::{
    DaliSettingsReadPort, DaliSettingsView, RedundancySettingsReadPort, RedundancySettingsView,
};
use dali2rust_platform::http_fetch::{FetchBounds, FetchError, FetchRequest, FetchResponse, HttpFetch};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_redundancy_runtime::{
    OwnWritesPort, PersistedConfigMark, PulledSlice, ReplicationCounters, ReplicationDeps, ReplicationLedger,
    ReplicationSink, SliceDigest, WakeOnPersistSliceStore, HCL_HOLDS_PATH, NIGHT_PATH, PEER_WAKE_PATH,
};
use dali2rust_test_support::write_slice;
use hand_set::Scheduler;
use peer_night::NightHere;
use dali2rust_views::http::config_transfer::{SliceManifestEntry, SliceVersion};
use dali2rust_views::http::redundancy_state::{RefusalReason, RefusedSliceDto};

pub const KEYS: [SliceKey; 6] = [
    SliceKey::PollerSettings,
    SliceKey::Policies,
    SliceKey::InputDevices { bank: 0 },
    SliceKey::InputDevices { bank: 1 },
    SliceKey::Rules { bank: 0 },
    SliceKey::Rules { bank: 1 },
];

const COMMANDS: &[&str] = &["RegistrySliceReloadCommand", "HclOverrideHoldCommand", "HclOverrideClearCommand", "NightAdoptCommand"];
const MANIFEST: &str = "/api/v1/config/slices";

pub fn key_of(name: &str) -> Option<SliceKey> {
    KEYS.into_iter().find(|key| key.label() == name)
}

pub struct Unit {
    pub active: AtomicBool,
    pub enabled: AtomicBool,
    pub knows_its_peer: AtomicBool,
    observes: AtomicBool,
    standby: bool,
}

impl RedundancySettingsReadPort for Unit {
    fn redundancy_settings_view(&self) -> RedundancySettingsView {
        let peer_url = if self.knows_its_peer.load(Ordering::Relaxed) { "http://peer" } else { "" };
        RedundancySettingsView {
            enabled: self.enabled.load(Ordering::Relaxed),
            standby_role: self.standby,
            probe_interval_ms: 250,
            takeover_after_missed: 2,
            boot_listen_ms: 0,
            peer_device_short_address: None,
            peer_url: peer_url.to_string(),
        }
    }
}

impl DaliSettingsReadPort for Unit {
    fn dali_settings_view(&self) -> DaliSettingsView {
        DaliSettingsView { application_active: self.active.load(Ordering::Relaxed), ..DaliSettingsView::default() }
    }
}

impl OwnWritesPort for Unit {
    fn stands_by(&self) -> bool {
        self.standby
    }

    fn writes_in_the_lead(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    fn a_user_changed(&self, _key: SliceKey) -> bool {
        !self.observes.load(Ordering::Relaxed)
    }
}

pub struct Flash {
    store: Arc<WakeOnPersistSliceStore>,
    pub refuses: Mutex<Vec<(SliceKey, RefusalReason)>>,
    refused: Mutex<Vec<RefusedSliceDto>>,
}

impl Flash {
    fn refusal_of(&self, slice: &PulledSlice) -> Option<RefusedSliceDto> {
        let refuses = self.refuses.lock().expect("refuses");
        let (_, why) = refuses.iter().find(|(key, _)| key.label() == slice.name)?;
        Some(RefusedSliceDto { slice: slice.name.clone(), version: SliceVersion::of(&slice.bytes), why: *why })
    }
}

impl ReplicationSink for Flash {
    fn local_digests(&self) -> Vec<SliceDigest> {
        let digest = |key: SliceKey| {
            let version = self.store.load(key).ok().map(|bytes| SliceVersion::of(&bytes));
            SliceDigest { name: key.label(), bytes: version.map(|v| v.bytes), crc32: version.map_or(0, |v| v.crc32) }
        };
        KEYS.into_iter().map(digest).collect()
    }

    fn accepts(&self, name: &str) -> bool {
        key_of(name).is_some()
    }

    fn family(&self, name: &str) -> String {
        key_of(name).map_or_else(|| name.to_string(), |key| key.family().label())
    }

    fn stage(&self, pulled: Vec<PulledSlice>) -> bool {
        for slice in pulled {
            let refusal = self.refusal_of(&slice);
            let mut refused = self.refused.lock().expect("refused");
            refused.retain(|row| row.slice != slice.name);
            if let Some(row) = refusal {
                refused.push(row);
                continue;
            }
            drop(refused);
            write_slice(self.store.as_ref(), key_of(&slice.name).expect("accepted"), &slice.bytes);
        }
        true
    }

    fn discard_staged(&self) {}

    fn refused(&self) -> Vec<RefusedSliceDto> {
        self.refused.lock().expect("refused").clone()
    }

    fn keep_refused_among(&self, offered: &[SliceDigest]) {
        let still = |row: &RefusedSliceDto| offered.iter().any(|offer| offer.name == row.slice && offer.version() == Some(row.version));
        self.refused.lock().expect("refused").retain(still);
    }
}

type Hook = Box<dyn Fn() + Send + Sync>;

struct Slow {
    paths: Vec<&'static str>,
    answer_ms: u32,
    clock_ms: Arc<AtomicU32>,
}

#[derive(Default)]
pub struct Link {
    peer: Mutex<Option<Arc<Board>>>,
    down: AtomicBool,
    pub speaks_the_old_firmware: AtomicBool,
    pub unknown_to_the_peer: Mutex<Option<SliceKey>>,
    pub during_a_body: Mutex<Option<Hook>>,
    pub wakes: Mutex<usize>,
    pub asked_for_holds: Mutex<Vec<FetchBounds>>,
    slow: Mutex<Option<Slow>>,
}

impl Link {
    pub fn cut(&self, down: bool) {
        self.down.store(down, Ordering::Relaxed);
    }

    pub fn reaches(&self, peer: Option<&Arc<Board>>) {
        *self.peer.lock().unwrap_or_else(PoisonError::into_inner) = peer.cloned();
    }

    pub fn takes(&self, answer_ms: u32, paths: &[&'static str], clock_ms: &Arc<AtomicU32>) {
        *self.slow.lock().expect("slow") = Some(Slow { paths: paths.to_vec(), answer_ms, clock_ms: Arc::clone(clock_ms) });
    }

    fn answers_in_time(&self, request: &FetchRequest<'_>) -> bool {
        let slow = self.slow.lock().expect("slow");
        let Some(slow) = slow.as_ref().filter(|slow| slow.paths.contains(&request.path)) else { return true };
        let deadline_ms = u32::try_from(request.bounds.deadline.as_millis()).unwrap_or(u32::MAX);
        slow.clock_ms.fetch_add(slow.answer_ms.min(deadline_ms), Ordering::Relaxed);
        slow.answer_ms < deadline_ms
    }

    fn redundancy_of(&self, peer: &Board) -> Vec<u8> {
        let enabled = peer.unit.enabled.load(Ordering::Relaxed);
        let set = peer.unit.knows_its_peer.load(Ordering::Relaxed);
        if self.speaks_the_old_firmware.load(Ordering::Relaxed) {
            return format!(r#"{{"enabled":{enabled}}}"#).into_bytes();
        }
        let refused = serde_json::to_string(&peer.sink.refused()).expect("refused");
        let replication = format!(r#"{{"refused":{refused}}}"#);
        format!(r#"{{"enabled":{enabled},"peer_url_set":{set},"replication":{replication}}}"#).into_bytes()
    }

    fn manifest_of(&self, peer: &Board) -> Vec<SliceManifestEntry> {
        let unknown = self.unknown_to_the_peer.lock().expect("unknown").map(|key| key.label());
        peer.manifest().into_iter().filter(|row| Some(&row.name) != unknown.as_ref()).collect()
    }

    fn body(&self, peer: &Board, name: &str) -> Option<Vec<u8>> {
        let bytes = peer.held(key_of(name)?)?.into_bytes();
        peer.mark.edits.note_served(name, &bytes);
        if let Some(hook) = self.during_a_body.lock().expect("hook").take() {
            hook();
        }
        Some(bytes)
    }
}

impl HttpFetch for Link {
    fn exchange(&self, _base: &str, request: &FetchRequest<'_>) -> Result<FetchResponse, FetchError> {
        if request.path == HCL_HOLDS_PATH {
            self.asked_for_holds.lock().expect("asked").push(request.bounds);
        }
        if !self.answers_in_time(request) {
            return Err(FetchError::Deadline);
        }
        let peer = self.peer.lock().expect("peer").clone().filter(|_| !self.down.load(Ordering::Relaxed));
        let peer = peer.ok_or_else(|| FetchError::Connect("no answer".to_string()))?;
        if request.path == PEER_WAKE_PATH {
            *self.wakes.lock().expect("wakes") += 1;
            return Ok(FetchResponse { status: 204, body: Vec::new() });
        }
        let body = match request.path {
            MANIFEST => Some(serde_json::to_vec(&self.manifest_of(&peer)).expect("manifest")),
            "/api/v1/redundancy" => Some(self.redundancy_of(&peer)),
            HCL_HOLDS_PATH => (!self.speaks_the_old_firmware.load(Ordering::Relaxed)).then(|| peer.scheduler.told()),
            NIGHT_PATH => (!self.speaks_the_old_firmware.load(Ordering::Relaxed)).then(|| peer.night.told()),
            path => path.strip_prefix(MANIFEST).and_then(|name| self.body(&peer, name.trim_start_matches('/'))),
        };
        let status = if body.is_some() { 200 } else { 404 };
        Ok(FetchResponse { status, body: body.unwrap_or_default() })
    }
}

pub struct Board {
    pub unit: Arc<Unit>,
    pub flash: Arc<InMemorySliceStore>,
    pub store: Arc<WakeOnPersistSliceStore>,
    pub mark: Arc<PersistedConfigMark>,
    pub link: Arc<Link>,
    pub sink: Arc<Flash>,
    pub deps: ReplicationDeps,
    pub scheduler: Arc<Scheduler>,
    pub night: Arc<NightHere>,
    commands: Mutex<BusSubscriberRx>,
    _host: BusHost,
}

impl Board {
    pub fn boot(standby: bool, active: bool, flash: Arc<InMemorySliceStore>) -> Arc<Self> {
        let (host, publisher, commands) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(64, COMMANDS));
        let (scheduler, night) = (Arc::new(Scheduler::default()), Arc::new(NightHere::default()));
        let unit = Arc::new(Unit {
            active: AtomicBool::new(active),
            enabled: AtomicBool::new(true),
            knows_its_peer: AtomicBool::new(true),
            observes: AtomicBool::new(false),
            standby,
        });
        let mark = Arc::new(PersistedConfigMark::over(Arc::clone(&flash) as Arc<dyn SliceStore>));
        mark.edits.follow(Arc::clone(&unit) as Arc<dyn OwnWritesPort>);
        let inner = Arc::clone(&flash) as Arc<dyn SliceStore>;
        let store = WakeOnPersistSliceStore::new(inner, KEYS.to_vec(), Arc::clone(&mark), publisher.clone(), BusId(1));
        let store = Arc::new(store);
        let link = Arc::new(Link::default());
        let sink = Arc::new(Flash { store: Arc::clone(&store), refuses: Mutex::default(), refused: Mutex::default() });
        let deps = ReplicationDeps {
            publisher,
            bus_id: BusId(1),
            fetch: Arc::clone(&link) as Arc<dyn HttpFetch>,
            sink: Arc::clone(&sink) as Arc<dyn ReplicationSink>,
            redundancy: Arc::clone(&unit) as Arc<dyn RedundancySettingsReadPort>,
            dali: Arc::clone(&unit) as Arc<dyn DaliSettingsReadPort>,
            counters: Arc::new(ReplicationCounters::default()),
            persisted: Arc::clone(&mark),
            ledger: ReplicationLedger::default(),
            hand_set: scheduler.ports(Arc::clone(&night) as _),
        };
        Arc::new(Self { unit, flash, store, mark, link, sink, deps, scheduler, night, commands: Mutex::new(commands), _host: host })
    }

    fn manifest(&self) -> Vec<SliceManifestEntry> {
        let row = |digest: SliceDigest| self.mark.edits.manifest_row(digest.name, (digest.bytes, digest.crc32));
        self.deps.sink.local_digests().into_iter().map(row).collect()
    }

    pub fn scheduler_hears(&self, commands: usize) {
        self.commands_go_out(commands, |command| self.scheduler.does(command));
    }

    pub fn scheduler_misses(&self, commands: usize) {
        self.commands_go_out(commands, |_| ());
    }

    pub fn the_night_hears(&self, commands: usize) {
        let leads = self.unit.active.load(Ordering::Relaxed);
        self.commands_go_out(commands, |command| self.night.hears(command, leads));
    }

    fn commands_go_out(&self, commands: usize, done: impl Fn(&BusCommandPayload)) {
        let heard = self.commands.lock().expect("commands");
        for _ in 0..commands {
            let frame = heard.recv_timeout(Duration::from_secs(2)).expect("a command for the scheduler");
            let BusFrame::Command(command) = frame else { panic!("only commands are subscribed") };
            done(&command.payload);
        }
        assert!(heard.recv_timeout(Duration::from_millis(20)).is_err(), "and nothing more");
    }

    pub fn leads(&self, active: bool) {
        self.unit.active.store(active, Ordering::Relaxed);
    }

    pub fn writes(&self, key: SliceKey, text: &str) {
        write_slice(self.store.as_ref(), key, text.as_bytes());
    }

    pub fn observes(&self, key: SliceKey, text: &str) {
        self.unit.observes.store(true, Ordering::Relaxed);
        self.writes(key, text);
        self.unit.observes.store(false, Ordering::Relaxed);
    }

    pub fn held(&self, key: SliceKey) -> Option<String> {
        self.flash.load(key).ok().map(|bytes| String::from_utf8(bytes).expect("text"))
    }

    pub fn conflicts(&self) -> (u32, Vec<String>) {
        self.mark.edits.conflicts()
    }

    pub fn not_taken(&self) -> Option<&'static str> {
        let view = self.unit.redundancy_settings_view();
        self.mark.edits.not_taken(&view, self.unit.active.load(Ordering::Relaxed))
    }
}

pub fn join(primary: &Arc<Board>, standby: &Arc<Board>) {
    primary.link.reaches(Some(standby));
    standby.link.reaches(Some(primary));
}

pub fn part(primary: &Board, standby: &Board) {
    primary.link.reaches(None);
    standby.link.reaches(None);
}
