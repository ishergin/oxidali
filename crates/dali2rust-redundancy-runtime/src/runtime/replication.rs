use dali2rust_views::http::config_transfer::{parse_slice_manifest, SliceManifestEntry, SliceVersion};
pub use dali2rust_domain::registry::should_pull;
use dali2rust_platform::http_fetch::{FetchError, HttpFetch};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceDigest {
    pub name: String,
    pub bytes: Option<usize>,
    pub crc32: u32,
}

impl SliceDigest {
    #[must_use]
    pub fn version(&self) -> Option<SliceVersion> {
        Some(SliceVersion { bytes: self.bytes?, crc32: self.crc32 })
    }
}

fn version_of(rows: &[SliceDigest], name: &str) -> Option<SliceVersion> {
    rows.iter().find(|row| row.name == name).and_then(SliceDigest::version)
}

#[must_use]
pub fn slices_to_pull(peer: &[SliceDigest], local: &[SliceDigest]) -> Vec<String> {
    peer.iter()
        .filter(|row| row.bytes.is_some())
        .filter(|row| {
            local
                .iter()
                .find(|mine| mine.name == row.name)
                .is_none_or(|mine| mine.crc32 != row.crc32 || mine.bytes != row.bytes)
        })
        .map(|row| row.name.clone())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassOutcome {
    Idle,
    PeerUnreachable(FetchError),
    UpToDate,
    Pulled(Vec<String>),
    NotLanded,
    RoleMoved,
}

impl PassOutcome {
    #[must_use]
    pub const fn has_reached_the_peer(&self) -> bool {
        matches!(self, Self::UpToDate | Self::Pulled(_) | Self::NotLanded | Self::Idle)
    }
}

pub const MANIFEST_PATH: &str = "/api/v1/config/slices";

#[must_use]
pub fn slice_path(name: &str) -> String {
    let mut encoded = String::with_capacity(name.len());
    for byte in name.bytes() {
        match byte {
            b'/' | b'%' | b'?' | b'#' | b' ' => {
                encoded.push_str(&format!("%{byte:02X}"));
            }
            _ => encoded.push(char::from(byte)),
        }
    }
    format!("{MANIFEST_PATH}/{encoded}")
}

pub fn fetch_manifest(
    fetch: &dyn HttpFetch,
    peer_url: &str,
) -> Result<Vec<SliceDigest>, FetchError> {
    let body = fetch.get(peer_url, MANIFEST_PATH)?;
    parse_manifest(&body)
}

pub fn parse_manifest(body: &[u8]) -> Result<Vec<SliceDigest>, FetchError> {
    let rows = parse_slice_manifest(body).ok_or(FetchError::Malformed)?;
    Ok(rows.into_iter().map(SliceDigest::from).collect())
}

impl From<SliceManifestEntry> for SliceDigest {
    fn from(row: SliceManifestEntry) -> Self {
        Self {
            name: row.name,
            bytes: row.bytes,
            crc32: row.crc32,
        }
    }
}

fn pulls_when_idle(is_due_while_hurried: Option<bool>, wait: Duration, has_edits: bool) -> bool {
    is_due_while_hurried.unwrap_or(wait >= PERIOD || has_edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_hurried_by_a_hold_pulls_only_when_the_period_is_over() {
        for (is_due, wait, has_edits, pulls) in [
            (Some(false), Duration::ZERO, true, false),
            (Some(true), Duration::ZERO, false, true),
            (None, PERIOD, false, true),
            (None, Duration::ZERO, true, true),
            (None, Duration::ZERO, false, false),
        ] {
            assert_eq!(pulls_when_idle(is_due, wait, has_edits), pulls, "{is_due:?} {wait:?} {has_edits}");
        }
    }

    fn row(name: &str, bytes: Option<usize>, crc: u32) -> SliceDigest {
        SliceDigest {
            name: name.to_string(),
            bytes,
            crc32: crc,
        }
    }

    #[test]
    fn only_a_passive_controller_with_a_peer_pulls() {
        assert!(should_pull(true, false, "http://peer"));
        assert!(!should_pull(true, true, "http://peer"));
        assert!(!should_pull(false, false, "http://peer"));
        assert!(!should_pull(true, false, ""));
    }

    #[test]
    fn a_slice_we_do_not_have_is_pulled() {
        let peer = vec![row("groups_a0", Some(40), 7)];
        assert_eq!(slices_to_pull(&peer, &[]), vec!["groups_a0"]);
    }

    #[test]
    fn a_same_length_edit_is_still_a_difference() {
        let peer = vec![row("poller_settings", Some(40), 7)];
        let local = vec![row("poller_settings", Some(40), 9)];
        assert_eq!(slices_to_pull(&peer, &local), vec!["poller_settings"]);
    }

    #[test]
    fn an_identical_slice_is_left_alone() {
        let peer = vec![row("poller_settings", Some(40), 7)];
        let local = vec![row("poller_settings", Some(40), 7)];
        assert!(slices_to_pull(&peer, &local).is_empty());
    }

    #[test]
    fn a_slice_the_peer_does_not_hold_is_skipped_rather_than_deleted() {
        let peer = vec![row("groups_a0", None, 0)];
        let local = vec![row("groups_a0", Some(40), 7)];
        assert!(slices_to_pull(&peer, &local).is_empty());
    }

    #[test]
    fn the_peers_order_survives_because_hydration_depends_on_it() {
        let peer = vec![
            row("physical_devices_a0", Some(9), 1),
            row("virtual_lamps_a0", Some(9), 2),
        ];
        assert_eq!(
            slices_to_pull(&peer, &[]),
            vec!["physical_devices_a0", "virtual_lamps_a0"]
        );
    }

    #[test]
    fn a_manifest_row_this_build_does_not_understand_is_skipped_not_fatal() {
        let body = br#"[
            {"name":"poller_settings","bytes":40,"crc32":7},
            {"name":"future_slice"},
            {"name":"groups_a0","bytes":null,"crc32":0}
        ]"#;
        let rows = parse_manifest(body).expect("manifest");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "poller_settings");
        assert_eq!(rows[1].bytes, None);
    }

    #[test]
    fn a_body_that_is_not_a_manifest_is_malformed() {
        assert_eq!(parse_manifest(b"not json"), Err(FetchError::Malformed));
    }

    #[test]
    fn the_slice_path_hangs_off_the_manifest_path() {
        assert_eq!(slice_path("groups_a0"), "/api/v1/config/slices/groups_a0");
    }

    #[test]
    fn an_adapter_scoped_name_stays_one_path_segment() {
        assert_eq!(slice_path("a0/groups"), "/api/v1/config/slices/a0%2Fgroups");
        assert_eq!(
            slice_path("a0/physical_devices"),
            "/api/v1/config/slices/a0%2Fphysical_devices"
        );
    }
}

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use std::time::Duration;

use dali2rust_bus::{
    recv_then_drain, BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx, PublishResult,
    WorkerTurn,
};
use dali2rust_contracts::msg::{BusEventPayload, RegistrySliceReloadCommand};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::registry::{DaliSettingsReadPort, RedundancySettingsReadPort};
use dali2rust_views::http::health_state::parse_health_version;
use dali2rust_views::http::redundancy_state::{
    not_taken, why_the_peer_takes_nothing, OfferedSlice, RefusedSliceDto,
};
use dali2rust_platform::liveness::monotonic_ms;

use super::hand_set::{HandSetLevels, HandSetPorts};
use super::peer_night::PeerNight;
use super::pair_edits::Landing;
use super::peer_wake::{should_wake, PersistedConfigMark, PEER_WAKE_PATH, PEER_WAKE_QUIET_MS};
use super::telling::Telling;

pub const REPLICATION_INTERVAL_MS: u64 = 30_000;

pub const HEALTH_PATH: &str = "/api/v1/health";

pub const REDUNDANCY_PATH: &str = "/api/v1/redundancy";

#[derive(Debug, Default)]
pub struct PeerVersion {
    held: std::sync::Mutex<Option<String>>,
}

impl PeerVersion {
    #[must_use]
    pub fn get(&self) -> Option<String> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn set(&self, version: Option<String>) {
        *self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = version;
    }
}

#[derive(Debug, Default)]
pub struct ReplicationCounters {
    pub passes: AtomicU32,
    pub peer_unreachable: AtomicU32,
    pub slices_pulled: AtomicU32,
    pub slices_rejected: AtomicU32,
    pub reload_publish_failed: AtomicU32,
    pub wakes_sent: AtomicU32,
    pub wakes_failed: AtomicU32,
    pub wakes_received: AtomicU32,
    pub peer_version: PeerVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulledSlice {
    pub name: String,
    pub bytes: Vec<u8>,
    pub over: Option<SliceVersion>,
}

pub trait ReplicationSink: Send + Sync {
    fn local_digests(&self) -> Vec<SliceDigest>;
    fn accepts(&self, name: &str) -> bool;
    fn family(&self, name: &str) -> String;
    fn stage(&self, pulled: Vec<PulledSlice>) -> bool;
    fn discard_staged(&self);
    fn refused(&self) -> Vec<RefusedSliceDto>;
    fn keep_refused_among(&self, offered: &[SliceDigest]);
}

pub const REFUSED_RETRY_PASSES: u32 = 20;

pub const REFUSAL_STRIKES: u32 = 2;

#[derive(Debug, Default)]
pub struct ReplicationLedger {
    held: std::sync::Mutex<LedgerRows>,
}

#[derive(Debug, Default)]
struct LedgerRows {
    landing: Vec<Sent>,
    refusals: Vec<Refusal>,
}

#[derive(Debug)]
struct Sent {
    sent: SliceDigest,
    before: Option<SliceDigest>,
}

#[derive(Debug)]
struct Refusal {
    row: SliceDigest,
    strikes: u32,
    at: u32,
}

impl LedgerRows {
    fn strike(&mut self, row: SliceDigest, pass: u32, counters: &ReplicationCounters) {
        let strikes = match self.refusals.iter_mut().find(|r| r.row == row) {
            Some(held) => {
                held.strikes = held.strikes.saturating_add(1);
                held.at = pass;
                held.strikes
            }
            None => {
                self.refusals.push(Refusal { row, strikes: 1, at: pass });
                1
            }
        };
        if strikes == REFUSAL_STRIKES {
            counters.slices_rejected.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl ReplicationLedger {
    fn rows(&self) -> std::sync::MutexGuard<'_, LedgerRows> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn forgive(&self, refused: &[RefusedSliceDto]) {
        let waits = |sent: &SliceDigest| {
            let same = |row: &RefusedSliceDto| row.slice == sent.name && Some(row.version) == sent.version();
            refused.iter().any(|row| row.why.may_pass() && same(row))
        };
        self.rows().landing.retain(|landing| !waits(&landing.sent));
    }

    fn settle(&self, peer: &[SliceDigest], local: &[SliceDigest], pass: u32, counters: &ReplicationCounters) {
        let mut rows = self.rows();
        for landing in std::mem::take(&mut rows.landing) {
            let now = local.iter().find(|row| row.name == landing.sent.name);
            if now == Some(&landing.sent) {
                counters.slices_pulled.fetch_add(1, Ordering::Relaxed);
            } else if now == landing.before.as_ref() && peer.contains(&landing.sent) {
                rows.strike(landing.sent, pass, counters);
            }
        }
        rows.refusals.retain(|r| {
            let live = r.at == pass || (r.strikes >= REFUSAL_STRIKES && pass.wrapping_sub(r.at) < REFUSED_RETRY_PASSES);
            live && peer.contains(&r.row)
        });
    }

    fn held(&self, digest: &SliceDigest) -> bool {
        self.rows().refusals.iter().any(|r| r.row == *digest && r.strikes >= REFUSAL_STRIKES)
    }

    fn landing(&self, sent: Vec<SliceDigest>, local: &[SliceDigest]) {
        let before = |row: &SliceDigest| local.iter().find(|mine| mine.name == row.name).cloned();
        self.rows().landing = sent.into_iter().map(|sent| Sent { before: before(&sent), sent }).collect();
    }
}

pub struct ReplicationDeps {
    pub publisher: BusPublisher,
    pub bus_id: BusId,
    pub fetch: Arc<dyn HttpFetch>,
    pub sink: Arc<dyn ReplicationSink>,
    pub redundancy: Arc<dyn RedundancySettingsReadPort>,
    pub dali: Arc<dyn DaliSettingsReadPort>,
    pub counters: Arc<ReplicationCounters>,
    pub persisted: Arc<PersistedConfigMark>,
    pub ledger: ReplicationLedger,
    pub hand_set: HandSetPorts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stance {
    Following(String),
    Returning(String),
    Leading(String),
    Apart,
}

#[must_use]
pub fn stance(deps: &ReplicationDeps) -> Stance {
    let settings = deps.redundancy.redundancy_settings_view();
    let active = deps.dali.dali_settings_view().application_active;
    if should_wake(settings.enabled, active, &settings.peer_url) {
        return Stance::Leading(settings.peer_url);
    }
    match should_pull(settings.enabled, active, &settings.peer_url) {
        true if settings.standby_role => Stance::Following(settings.peer_url),
        true => Stance::Returning(settings.peer_url),
        false => Stance::Apart,
    }
}

pub fn run_pass(deps: &ReplicationDeps) -> PassOutcome {
    let taken_in = stance(deps);
    let edits = &deps.persisted.edits;
    if !deps.redundancy.redundancy_settings_view().standby_role {
        edits.forget_edits();
    }
    edits.save_what_was_not();
    let (outcome, peer_url) = match &taken_in {
        Stance::Following(peer_url) => (pull_from(deps, peer_url, &taken_in), peer_url),
        Stance::Returning(peer_url) => (take_from(deps, peer_url, &taken_in), peer_url),
        Stance::Leading(peer_url) => return idle(deps, Some(peer_url)),
        Stance::Apart => return idle(deps, None),
    };
    let reported = match outcome {
        PassOutcome::PeerUnreachable(_) => None,
        _ => deps.fetch.get(peer_url, HEALTH_PATH).ok(),
    };
    deps.counters.peer_version.set(reported.and_then(|body| parse_health_version(&body)));
    outcome
}

fn idle(deps: &ReplicationDeps, peer_url: Option<&str>) -> PassOutcome {
    deps.counters.peer_version.set(None);
    let edits = &deps.persisted.edits;
    let Some(peer_url) = peer_url else {
        deps.sink.keep_refused_among(&[]);
        return PassOutcome::Idle;
    };
    if edits.is_empty() && deps.sink.refused().is_empty() {
        return PassOutcome::Idle;
    }
    if let Ok(peer) = fetch_manifest(deps.fetch.as_ref(), peer_url) {
        let local = deps.sink.local_digests();
        edits.forget_what_both_hold(&peer, &local);
        still_refused(deps, &peer, &local);
    }
    PassOutcome::Idle
}

fn still_refused(deps: &ReplicationDeps, peer: &[SliceDigest], local: &[SliceDigest]) {
    let offered: Vec<SliceDigest> = peer.iter().filter(|row| !local.contains(row)).cloned().collect();
    deps.sink.keep_refused_among(&offered);
}

fn peers_rows(deps: &ReplicationDeps, peer_url: &str) -> Result<Vec<SliceManifestEntry>, FetchError> {
    let fetched = deps.fetch.get(peer_url, MANIFEST_PATH);
    let rows = fetched.and_then(|body| parse_slice_manifest(&body).ok_or(FetchError::Malformed));
    if rows.is_err() {
        deps.counters.peer_unreachable.fetch_add(1, Ordering::Relaxed);
        deps.persisted.edits.held_up_by(Some(not_taken::PEER_UNREACHABLE));
    }
    rows
}

fn next_pass(deps: &ReplicationDeps) -> u32 {
    deps.counters.passes.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

fn pull_from(deps: &ReplicationDeps, peer_url: &str, taken_in: &Stance) -> PassOutcome {
    let pass = next_pass(deps);
    let theirs = match peers_rows(deps, peer_url) {
        Ok(rows) => rows,
        Err(e) => return PassOutcome::PeerUnreachable(e),
    };
    let local = deps.sink.local_digests();
    let peer: Vec<SliceDigest> = theirs.iter().cloned().map(SliceDigest::from).collect();
    deps.persisted.edits.forget_what_both_hold(&peer, &local);
    let kept = kept_for_the_peer(deps, &theirs, &local);
    still_refused(deps, &peer, &local);
    if !kept.is_empty() {
        deps.persisted.edits.held_up_by(why_kept(deps, peer_url, &peer, &local));
    }
    let rows: Vec<SliceDigest> =
        peer.into_iter().filter(|row| !kept.contains(&deps.sink.family(&row.name))).collect();
    take_rows(deps, (peer_url, taken_in), &Offered { rows, over_ours: Vec::new() }, &local, pass)
}

fn why_kept(
    deps: &ReplicationDeps,
    peer_url: &str,
    peer: &[SliceDigest],
    local: &[SliceDigest],
) -> Option<&'static str> {
    let Ok(body) = deps.fetch.get(peer_url, REDUNDANCY_PATH) else {
        return Some(not_taken::PEER_UNREACHABLE);
    };
    let families: Vec<String> = deps.persisted.edits.pending().iter().map(|name| deps.sink.family(name)).collect();
    let offered = local.iter().filter(|row| families.contains(&deps.sink.family(&row.name)));
    let offered: Vec<OfferedSlice> = offered.filter_map(|row| Some((row.name.clone(), row.version()?))).collect();
    let unheard_of = |(name, _): &OfferedSlice| !peer.iter().any(|row| row.name == *name);
    let unread = offered.iter().any(unheard_of).then_some(not_taken::PEER_CANNOT_READ);
    why_the_peer_takes_nothing(&body, &offered).or(unread)
}

fn own_row(deps: &ReplicationDeps, name: &str, local: &[SliceDigest]) -> SliceManifestEntry {
    let held = local.iter().find(|row| row.name == name).map_or((None, 0), |row| (row.bytes, row.crc32));
    deps.persisted.edits.manifest_row(name.to_string(), held)
}

fn kept_for_the_peer(deps: &ReplicationDeps, peer: &[SliceManifestEntry], local: &[SliceDigest]) -> Vec<String> {
    let moved_on = |row: &&SliceManifestEntry| row.changed_apart_from(&own_row(deps, &row.name, local));
    let moved_on: Vec<String> = peer.iter().filter(moved_on).map(|row| deps.sink.family(&row.name)).collect();
    let edited = deps.persisted.edits.pending().into_iter().map(|name| deps.sink.family(&name));
    edited.filter(|family| !moved_on.contains(family)).collect()
}

pub fn take_what_the_peer_changed(deps: &ReplicationDeps) -> PassOutcome {
    match stance(deps) {
        Stance::Leading(peer_url) => take_from(deps, &peer_url, &Stance::Leading(peer_url.clone())),
        _ => PassOutcome::Idle,
    }
}

fn take_from(deps: &ReplicationDeps, peer_url: &str, taken_in: &Stance) -> PassOutcome {
    let pass = next_pass(deps);
    let rows = match peers_rows(deps, peer_url) {
        Ok(rows) => rows,
        Err(e) => return PassOutcome::PeerUnreachable(e),
    };
    let local = deps.sink.local_digests();
    let peer: Vec<SliceDigest> = rows.iter().cloned().map(SliceDigest::from).collect();
    still_refused(deps, &peer, &local);
    let wanted = match taken_in {
        Stance::Returning(_) => all_the_leader_holds(deps, rows, &local),
        _ => made_on_what_we_hold(deps, rows, &local),
    };
    if wanted.rows.is_empty() {
        return PassOutcome::Idle;
    }
    take_rows(deps, (peer_url, taken_in), &wanted, &local, pass)
}

struct Offered {
    rows: Vec<SliceDigest>,
    over_ours: Vec<String>,
}

fn changed_apart(deps: &ReplicationDeps, row: &SliceManifestEntry, local: &[SliceDigest]) -> bool {
    own_row(deps, &row.name, local).changed_apart_from(row)
}

fn all_the_leader_holds(deps: &ReplicationDeps, rows: Vec<SliceManifestEntry>, local: &[SliceDigest]) -> Offered {
    let over_ours = rows.iter().filter(|row| changed_apart(deps, row, local)).map(|row| row.name.clone()).collect();
    Offered { rows: rows.into_iter().map(SliceDigest::from).collect(), over_ours }
}

fn made_on_what_we_hold(deps: &ReplicationDeps, rows: Vec<SliceManifestEntry>, local: &[SliceDigest]) -> Offered {
    let family = |row: &SliceManifestEntry| deps.sink.family(&row.name);
    let refused: Vec<String> = rows.iter().filter(|row| changed_apart(deps, row, local)).map(family).collect();
    let edited: Vec<String> = rows.iter().filter(|row| row.base.is_some()).map(family).collect();
    let taken = |row: &SliceManifestEntry| !refused.contains(&family(row)) && edited.contains(&family(row));
    Offered { rows: rows.into_iter().filter(taken).map(SliceDigest::from).collect(), over_ours: Vec::new() }
}

fn take_rows(
    deps: &ReplicationDeps,
    (peer_url, taken_in): (&str, &Stance),
    offered: &Offered,
    local: &[SliceDigest],
    pass: u32,
) -> PassOutcome {
    deps.ledger.forgive(&deps.sink.refused());
    deps.ledger.settle(&offered.rows, local, pass, &deps.counters);
    let wanted = wanted_now(deps, &offered.rows, local);
    let pulled = pull_each(deps, peer_url, &wanted, local);
    if pulled.is_empty() {
        return PassOutcome::UpToDate;
    }
    if stance(deps) != *taken_in {
        return PassOutcome::RoleMoved;
    }
    land(deps, offered, local, pulled)
}

fn wanted_now(deps: &ReplicationDeps, peer: &[SliceDigest], local: &[SliceDigest]) -> Vec<String> {
    let wanted = slices_to_pull(peer, local);
    let held = |name: &String| peer.iter().any(|row| row.name == *name && deps.ledger.held(row));
    let moved: Vec<String> = wanted.iter().filter(|name| !held(name)).map(|name| deps.sink.family(name)).collect();
    wanted.into_iter().filter(|name| moved.contains(&deps.sink.family(name))).collect()
}

fn land(
    deps: &ReplicationDeps,
    offered: &Offered,
    local: &[SliceDigest],
    pulled: Vec<PulledSlice>,
) -> PassOutcome {
    let names: Vec<String> = pulled.iter().map(|slice| slice.name.clone()).collect();
    let count = u32::try_from(names.len()).unwrap_or(u32::MAX);
    let landing = |slice: &PulledSlice| Landing {
        name: slice.name.clone(),
        version: SliceVersion::of(&slice.bytes),
        over_a_change_of_ours: offered.over_ours.contains(&slice.name),
    };
    deps.persisted.edits.expect(pulled.iter().map(landing).collect());
    if !deps.sink.stage(pulled) {
        deps.counters.slices_rejected.fetch_add(count, Ordering::Relaxed);
        return PassOutcome::NotLanded;
    }
    if !request_reload(deps, &names) {
        deps.sink.discard_staged();
        deps.counters.slices_rejected.fetch_add(count, Ordering::Relaxed);
        return PassOutcome::NotLanded;
    }
    let sent = offered.rows.iter().filter(|row| names.contains(&row.name)).cloned().collect();
    deps.ledger.landing(sent, local);
    PassOutcome::Pulled(names)
}

fn pull_each(
    deps: &ReplicationDeps,
    peer_url: &str,
    wanted: &[String],
    local: &[SliceDigest],
) -> Vec<PulledSlice> {
    let mut pulled = Vec::new();
    let mut missed = Vec::new();
    for name in wanted {
        let fetched = deps.sink.accepts(name).then(|| deps.fetch.get(peer_url, &slice_path(name)));
        match fetched {
            Some(Ok(bytes)) => pulled.push(PulledSlice {
                name: name.clone(),
                bytes,
                over: version_of(local, name),
            }),
            _ => {
                deps.counters.slices_rejected.fetch_add(1, Ordering::Relaxed);
                missed.push(deps.sink.family(name));
            }
        }
    }
    let (torn, whole): (Vec<_>, Vec<_>) =
        pulled.into_iter().partition(|slice| missed.contains(&deps.sink.family(&slice.name)));
    let torn = u32::try_from(torn.len()).unwrap_or(u32::MAX);
    deps.counters.slices_rejected.fetch_add(torn, Ordering::Relaxed);
    whole
}

fn request_reload(deps: &ReplicationDeps, pulled: &[String]) -> bool {
    let first = pulled.first().map(String::as_str).unwrap_or("");
    let name = if pulled.len() > 1 {
        format!("{first}+{}", pulled.len() - 1)
    } else {
        first.to_string()
    };
    let ce = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        CORRELATION_NONE,
        deps.bus_id.0,
        Some(dali2rust_contracts::msg::Origin::Poller),
        RegistrySliceReloadCommand {
            slice_name: dali2rust_contracts::msg::fixed_text_32(&name),
        },
    );
    let queued = deps.publisher.try_publish(BusChannel::Commands, BusFrame::command(ce))
        == PublishResult::Queued;
    if !queued {
        deps.counters
            .reload_publish_failed
            .fetch_add(1, Ordering::Relaxed);
    }
    queued
}

const PERIOD: Duration = Duration::from_millis(REPLICATION_INTERVAL_MS);
const PERIOD_MS: u32 = REPLICATION_INTERVAL_MS as u32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Turn {
    pull: bool,
    woken: bool,
}

dali2rust_contracts::dispatch_bus_events! {
    pub const REPLICATION_HANDLED_EVENTS;
    fn note_event(payload: &BusEventPayload, turn: &mut Turn, counters: &ReplicationCounters);
    payload = payload;
    ignored = {};
    RedundancySettingsChangedEvent(_body) => turn.pull = true,
    PeerConfigChangedEvent(_body) => {
        counters.wakes_received.fetch_add(1, Ordering::Relaxed);
        *turn = Turn { pull: true, woken: true };
    },
    DaliSettingsChangedEvent(_body) => turn.pull = true,
    ConfigSlicePersistedEvent(_body) => {},
    NightChangedEvent(_body) => {},
}

pub fn wake_peer_when_quiet(deps: &ReplicationDeps, now_ms: u32) -> Duration {
    if !deps.persisted.is_raised() {
        return PERIOD;
    }
    let Some(peer_url) = wake_target(deps) else {
        deps.persisted.lower();
        return PERIOD;
    };
    let quiet = deps.persisted.quiet_for(now_ms);
    if quiet < PEER_WAKE_QUIET_MS {
        return Duration::from_millis(u64::from(PEER_WAKE_QUIET_MS - quiet));
    }
    deps.persisted.lower();
    let counter = match deps.fetch.post(&peer_url, PEER_WAKE_PATH) {
        Ok(()) => &deps.counters.wakes_sent,
        Err(_) => &deps.counters.wakes_failed,
    };
    counter.fetch_add(1, Ordering::Relaxed);
    PERIOD
}

fn wake_target(deps: &ReplicationDeps) -> Option<String> {
    let settings = deps.redundancy.redundancy_settings_view();
    let active = deps.dali.dali_settings_view().application_active;
    should_wake(settings.enabled, active, &settings.peer_url).then_some(settings.peer_url)
}

pub fn spawn_replication_worker(
    ev_rx: BusSubscriberRx,
    deps: ReplicationDeps,
) -> std::thread::JoinHandle<()> {
    dali2rust_bsp::esp_thread::spawn_named_stack_in(
        c"replication",
        dali2rust_bsp::std_thread_stack::EVENT_WORKER_STACK,
        dali2rust_bsp::esp_thread::StackHome::ExternalOnXip,
        move || replication_loop(&ev_rx, &deps),
    )
}

fn replication_loop(ev_rx: &BusSubscriberRx, deps: &ReplicationDeps) {
    let mut turn = Turn { pull: true, woken: false };
    let mut telling = Telling::default();
    let mut hand_set = HandSetLevels::default();
    let mut night = PeerNight::default();
    let mut pulled_ms = monotonic_ms();
    loop {
        if turn.pull {
            pulled_ms = monotonic_ms();
            let outcome = run_pass(deps);
            hand_set.follow(deps, &outcome);
            night.follow(deps, &outcome);
            log_outcome(outcome);
        }
        if turn.woken {
            log_outcome(take_what_the_peer_changed(deps));
        }
        deps.persisted.edits.save_what_was_not();
        let now_ms = monotonic_ms();
        night.has_turned(deps, now_ms);
        let wait = wake_peer_when_quiet(deps, now_ms);
        let wait = telling.tell_the_peer(deps, now_ms).map_or(wait, |told| told.min(wait));
        let steps = [hand_set.step(deps, now_ms), night.step(deps, now_ms)];
        let sooner = steps.into_iter().flatten().min().filter(|sooner| *sooner < wait);
        let is_due = sooner.map(|_| now_ms.wrapping_sub(pulled_ms) >= PERIOD_MS);
        let Some(next) = next_turn(ev_rx, deps, sooner.unwrap_or(wait), is_due) else {
            return;
        };
        turn = next;
    }
}

fn next_turn(ev_rx: &BusSubscriberRx, deps: &ReplicationDeps, wait: Duration, is_due: Option<bool>) -> Option<Turn> {
    let mut turn = Turn::default();
    let polled = recv_then_drain(ev_rx, wait, |frame| {
        if let BusFrame::Event(ev) = frame {
            note_event(&ev.payload, &mut turn, &deps.counters);
        }
    });
    match polled {
        WorkerTurn::Handled => Some(turn),
        WorkerTurn::Idle => {
            let pull = pulls_when_idle(is_due, wait, !deps.persisted.edits.is_empty());
            Some(Turn { pull, woken: false })
        },
        WorkerTurn::Disconnected => None,
    }
}

fn log_outcome(outcome: PassOutcome) {
    match outcome {
        PassOutcome::Pulled(slices) => {
            log::info!("replication: {} slice(s) from the peer handed to the registry: {slices:?}", slices.len());
        }
        PassOutcome::NotLanded => log::warn!("replication: the pass could not reach the registry"),
        PassOutcome::RoleMoved => log::info!("replication: the role moved during the pass, and its copies are dropped"),
        _ => {}
    }
}
