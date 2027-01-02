use std::time::{Duration, Instant};

use dali2rust_platform::http_fetch::{FetchBounds, FetchError, PULL_BOUNDS};

use super::replication::{stance, ReplicationDeps, Stance};

pub const ASK_AGAIN: Duration = Duration::from_secs(1);
pub const PEER_WITHIN_MS: u32 = 10_000;
pub const LAND_WITHIN_MS: u32 = 1_000;
pub(super) const NEXT_COMMANDS: Duration = Duration::from_millis(50);

pub(super) trait LeftByThePeer {
    type Told;

    fn waits(deps: &ReplicationDeps) -> bool;
    fn may_ask(deps: &ReplicationDeps) -> bool;
    fn ask(deps: &ReplicationDeps, peer_url: &str, bounds: FetchBounds) -> Result<Option<Self::Told>, FetchError>;
    fn is_nothing(deps: &ReplicationDeps, told: &Self::Told) -> bool;
    fn has_landed(deps: &ReplicationDeps, told: &Self::Told) -> bool;
}

pub(super) struct BeforeLeading<L: LeftByThePeer> {
    asked_since: Option<u32>,
    landing: Option<(u32, L::Told)>,
    spared_ms: Option<u32>,
}

pub(super) enum Next<T> {
    Lead,
    Wait(Duration),
    Take(T),
}

impl<L: LeftByThePeer> Default for BeforeLeading<L> {
    fn default() -> Self {
        Self { asked_since: None, landing: None, spared_ms: None }
    }
}

impl<L: LeftByThePeer> BeforeLeading<L> {
    pub(super) fn begin(&mut self, deps: &ReplicationDeps, now_ms: u32) {
        if L::waits(deps) && L::may_ask(deps) {
            self.asked_since.get_or_insert(now_ms);
        }
    }

    pub(super) fn is_over(&self, deps: &ReplicationDeps, now_ms: u32) -> bool {
        L::waits(deps) && self.left_ms(now_ms) == Some(0)
    }

    pub(super) fn spares_ms(&self, deps: &ReplicationDeps, now_ms: u32) -> Option<u32> {
        let left_ms = self.left_ms(now_ms).filter(|_| L::waits(deps));
        if self.landing.is_some() { left_ms.map(|_| 0) } else { left_ms }
    }

    pub(super) fn is_spared(&mut self, spared_ms: Option<u32>) {
        self.spared_ms = spared_ms;
    }

    fn left_ms(&self, now_ms: u32) -> Option<u32> {
        let asked_until = self.asked_since.map(|since_ms| since_ms.wrapping_add(PEER_WITHIN_MS));
        let until_ms = self.landing.as_ref().map(|(until_ms, _)| *until_ms).or(asked_until)?;
        Some(u32::try_from(until_ms.wrapping_sub(now_ms) as i32).unwrap_or(0))
    }

    pub(super) fn step(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Next<L::Told> {
        let Stance::Leading(peer_url) = stance(deps) else {
            return Next::Lead;
        };
        if let Some((until_ms, theirs)) = &self.landing {
            let is_late = now_ms.wrapping_sub(*until_ms) as i32 >= 0;
            return if is_late || L::has_landed(deps, theirs) { Next::Lead } else { Next::Wait(NEXT_COMMANDS) };
        }
        if !L::may_ask(deps) {
            return Next::Wait(ASK_AGAIN);
        }
        let asked_for_ms = now_ms.wrapping_sub(*self.asked_since.get_or_insert(now_ms));
        if asked_for_ms >= PEER_WITHIN_MS {
            return Next::Lead;
        }
        match (PEER_WITHIN_MS - asked_for_ms).min(self.spared_ms.unwrap_or(u32::MAX)) {
            0 => Next::Wait(NEXT_COMMANDS),
            left_ms => ask_within::<L>(deps, &peer_url, Duration::from_millis(u64::from(left_ms))),
        }
    }

    pub(super) fn lands(&mut self, now_ms: u32, theirs: L::Told) {
        self.landing = Some((now_ms.wrapping_add(LAND_WITHIN_MS), theirs));
    }
}

fn ask_within<L: LeftByThePeer>(deps: &ReplicationDeps, peer_url: &str, left: Duration) -> Next<L::Told> {
    let asked_at = Instant::now();
    match L::ask(deps, peer_url, bounds_within(left)) {
        Ok(Some(theirs)) if !L::is_nothing(deps, &theirs) => Next::Take(theirs),
        told if may_tell_yet(&told) => Next::Wait(ASK_AGAIN.min(left.saturating_sub(asked_at.elapsed()))),
        _ => Next::Lead,
    }
}

fn may_tell_yet<T>(told: &Result<Option<T>, FetchError>) -> bool {
    match told {
        Ok(told) => told.is_none(),
        Err(error) => matches!(error, FetchError::Connect(_) | FetchError::NoSocket | FetchError::Transport(_) | FetchError::Deadline),
    }
}

fn bounds_within(left: Duration) -> FetchBounds {
    FetchBounds { connect: PULL_BOUNDS.connect.min(left), deadline: PULL_BOUNDS.deadline.min(left) }
}
