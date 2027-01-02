use std::time::Duration;

use super::hand_set::HandSetLevels;
use super::peer_night::PeerNight;
use super::replication::{PassOutcome, ReplicationDeps};

pub struct PeerQuestions<C> {
    hand_set: HandSetLevels,
    night: PeerNight,
    clock_ms: C,
}

impl<C: Fn() -> u32> PeerQuestions<C> {
    pub fn timed_by(clock_ms: C) -> Self {
        Self { hand_set: HandSetLevels::default(), night: PeerNight::default(), clock_ms }
    }

    pub fn follow(&mut self, deps: &ReplicationDeps, outcome: &PassOutcome) {
        self.hand_set.follow(deps, outcome);
        self.night.follow(deps, outcome);
    }

    pub fn note_the_night(&mut self, deps: &ReplicationDeps, now_ms: u32) {
        self.night.has_turned(deps, now_ms);
    }

    pub fn step(&mut self, deps: &ReplicationDeps) -> Option<Duration> {
        let began_ms = (self.clock_ms)();
        self.begin(deps, began_ms);
        let (mut hand_set, mut night) = (self.step_hand_set(deps), self.step_night(deps));
        let now_ms = (self.clock_ms)();
        self.begin(deps, began_ms);
        if self.hand_set.is_over(deps, now_ms) {
            hand_set = self.step_hand_set(deps);
        }
        if self.night.before_leading.is_over(deps, now_ms) {
            night = self.step_night(deps);
        }
        [hand_set, night].into_iter().flatten().min()
    }

    fn begin(&mut self, deps: &ReplicationDeps, now_ms: u32) {
        self.hand_set.before_leading.begin(deps, now_ms);
        self.night.before_leading.begin(deps, now_ms);
    }

    fn step_hand_set(&mut self, deps: &ReplicationDeps) -> Option<Duration> {
        let now_ms = (self.clock_ms)();
        self.hand_set.before_leading.is_spared(self.night.before_leading.spares_ms(deps, now_ms));
        let wait = self.hand_set.step(deps, now_ms);
        self.hand_set.before_leading.answered(now_ms, (self.clock_ms)());
        wait
    }

    fn step_night(&mut self, deps: &ReplicationDeps) -> Option<Duration> {
        let now_ms = (self.clock_ms)();
        self.night.before_leading.is_spared(self.hand_set.before_leading.spares_ms(deps, now_ms));
        let wait = self.night.step(deps, now_ms);
        self.night.before_leading.answered(now_ms, (self.clock_ms)());
        wait
    }
}
