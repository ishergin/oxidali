use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dali2rust_domain::registry::RedundancySettingsView;

use super::peer_wake::PEER_WAKE_PATH;
use super::replication::{ReplicationDeps, SliceDigest};

pub const OFFER_INTERVAL_MS: u32 = 5_000;

pub const OFFERS_UNTIL_WITHDRAWN: u32 = 6;

#[derive(Debug, Default)]
pub struct OfferedSlices {
    standing_in: AtomicBool,
    in_step_once: AtomicBool,
    names: Mutex<BTreeSet<String>>,
}

impl OfferedSlices {
    fn names(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stand_in(&self, standing_in: bool) {
        self.standing_in.store(standing_in, Ordering::Release);
    }

    pub fn note_written(&self, name: impl FnOnce() -> String) {
        if self.standing_in.load(Ordering::Acquire) {
            self.names().insert(name());
        }
    }

    pub fn note_compared(&self, peer: &[SliceDigest], local: &[SliceDigest]) {
        if peer.iter().all(|row| row.bytes.is_none() || local.contains(row)) {
            self.in_step_once.store(true, Ordering::Release);
        }
        self.withdraw_taken(peer, local);
    }

    fn offer_stored(&self, local: Vec<SliceDigest>) {
        self.names().extend(local.into_iter().filter(|row| row.bytes.is_some()).map(|row| row.name));
    }

    #[must_use]
    pub fn offers(&self, name: &str) -> bool {
        self.names().contains(name)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names().is_empty()
    }

    pub fn withdraw_all(&self) {
        self.names().clear();
    }

    fn withdraw_taken(&self, peer: &[SliceDigest], local: &[SliceDigest]) {
        self.names().retain(|name| {
            let row = |rows: &[SliceDigest]| rows.iter().find(|row| row.name == *name).cloned();
            row(peer) != row(local)
        });
    }
}

#[derive(Debug, Default)]
pub struct Offering {
    past_the_first_turn: bool,
    told_at: Option<u32>,
    told: u32,
}

impl Offering {
    pub fn follow_the_role(&mut self, deps: &ReplicationDeps) {
        let settings = deps.redundancy.redundancy_settings_view();
        let active = deps.dali.dali_settings_view().application_active;
        let offered = &deps.persisted.offered;
        let known = offered.in_step_once.load(Ordering::Acquire) || deps.sink.paired_before();
        let standing_in = settings.enabled && settings.standby_role && active && known;
        offered.stand_in(standing_in);
        let first_turn = !std::mem::replace(&mut self.past_the_first_turn, true);
        if first_turn && standing_in {
            offered.offer_stored(deps.sink.local_digests());
        }
        if active || offered.is_empty() {
            (self.told_at, self.told) = (None, 0);
        }
    }

    pub fn tell_the_peer(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Option<Duration> {
        let peer_url = offers_to(deps)?;
        let waited = self.told_at.map(|at| now_ms.wrapping_sub(at));
        if let Some(waited) = waited.filter(|waited| *waited < OFFER_INTERVAL_MS) {
            return Some(Duration::from_millis(u64::from(OFFER_INTERVAL_MS - waited)));
        }
        if self.told >= OFFERS_UNTIL_WITHDRAWN {
            log::warn!("replication: the peer does not take what was written while it was away");
            deps.persisted.offered.withdraw_all();
            return Some(Duration::ZERO);
        }
        self.told_at = Some(now_ms);
        if deps.fetch.post(&peer_url, PEER_WAKE_PATH).is_ok() {
            self.told = self.told.saturating_add(1);
        }
        Some(Duration::from_millis(u64::from(OFFER_INTERVAL_MS)))
    }
}

fn offers_to(deps: &ReplicationDeps) -> Option<String> {
    if deps.persisted.offered.is_empty() {
        return None;
    }
    let RedundancySettingsView { enabled, peer_url, .. } = deps.redundancy.redundancy_settings_view();
    let active = deps.dali.dali_settings_view().application_active;
    super::replication::should_pull(enabled, active, &peer_url).then_some(peer_url)
}
