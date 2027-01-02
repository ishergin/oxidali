use std::time::Duration;

use dali2rust_contracts::msg::NightAdoptCommand;
use dali2rust_platform::http_fetch::{FetchBounds, FetchError, PULL_BOUNDS};
use dali2rust_views::http::night_state::parse_night_of_the_peer;

use super::before_leading::{BeforeLeading, LeftByThePeer, Next, NEXT_COMMANDS};
use super::hand_set::{publish, told_by};
use super::replication::{stance, PassOutcome, ReplicationDeps, Stance};

pub const NIGHT_PATH: &str = "/api/v1/redundancy/night";

pub(super) struct TheNight;

#[derive(Default)]
pub struct PeerNight {
    pub(super) before_leading: BeforeLeading<TheNight>,
    told: Option<NightAdoptCommand>,
}

impl LeftByThePeer for TheNight {
    type Told = NightAdoptCommand;

    fn waits(deps: &ReplicationDeps) -> bool {
        deps.hand_set.night.waits_for_the_peer()
    }

    fn may_ask(_deps: &ReplicationDeps) -> bool {
        true
    }

    fn ask(deps: &ReplicationDeps, peer_url: &str, bounds: FetchBounds) -> Result<Option<Self::Told>, FetchError> {
        parse_night_of_the_peer(&told_by(deps, peer_url, NIGHT_PATH, bounds)?).ok_or(FetchError::Malformed)
    }

    fn is_nothing(_deps: &ReplicationDeps, _told: &Self::Told) -> bool {
        false
    }

    fn has_landed(deps: &ReplicationDeps, _told: &Self::Told) -> bool {
        !Self::waits(deps)
    }
}

impl PeerNight {
    pub fn follow(&mut self, deps: &ReplicationDeps, outcome: &PassOutcome) {
        let (Stance::Following(peer_url) | Stance::Returning(peer_url)) = stance(deps) else {
            return;
        };
        let told = outcome.has_reached_the_peer().then(|| TheNight::ask(deps, &peer_url, PULL_BOUNDS));
        if let Some(Ok(Some(theirs))) = told.filter(|_| !matches!(stance(deps), Stance::Leading(_))) {
            let ours = deps.hand_set.night.night();
            if !ours.is_known || ours.told != theirs {
                publish(deps, theirs.into());
            }
        }
    }

    pub fn has_turned(&mut self, deps: &ReplicationDeps, now_ms: u32) {
        let night = deps.hand_set.night.night();
        let before = self.told.replace(night.told.clone());
        if before.map_or(!night.rooms.is_empty(), |before| before != night.told) {
            let _ = deps.persisted.note(now_ms);
        }
    }

    pub fn step(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Option<Duration> {
        if !TheNight::waits(deps) {
            return None;
        }
        match self.before_leading.step(deps, now_ms) {
            Next::Wait(time) => Some(time),
            Next::Take(theirs) => {
                if !publish(deps, theirs.clone().into()) {
                    return Some(NEXT_COMMANDS);
                }
                self.before_leading.lands(now_ms, theirs);
                Some(Duration::ZERO)
            }
            Next::Lead => {
                self.before_leading = BeforeLeading::default();
                deps.hand_set.night.peer_was_asked();
                None
            }
        }
    }
}
