use std::time::{Duration, Instant};

use dali2rust_contracts::msg::IdSet;

const PAUSE_PER_SENDING: u32 = 4;

pub const SHORTEST_PAUSE: Duration = Duration::from_millis(10);

pub const LONGEST_PAUSE: Duration = Duration::from_secs(1);

type LampsOfAdapter = (u8, IdSet);

#[derive(Default)]
pub struct OwedStates {
    owed: Vec<LampsOfAdapter>,
    oldest: Option<Instant>,
    round: Option<Round>,
    not_before: Option<Instant>,
}

struct Round {
    left: Vec<LampsOfAdapter>,
    since: Instant,
    took: Duration,
    is_refused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Portion {
    pub adapter_id: u8,
    pub short_addresses: IdSet,
    pub is_last_of_adapter: bool,
    pub since: Instant,
}

impl OwedStates {
    pub fn note(&mut self, adapter_id: u8, short_addresses: IdSet, now: Instant) -> u32 {
        if short_addresses.is_empty() {
            return 0;
        }
        self.oldest.get_or_insert(now);
        self.add(adapter_id, short_addresses)
    }

    fn add(&mut self, adapter_id: u8, short_addresses: IdSet) -> u32 {
        match self.owed.iter_mut().find(|(adapter, _)| *adapter == adapter_id) {
            Some((_, owed)) => {
                let merged = owed.mask() & short_addresses.mask();
                *owed = owed.union(short_addresses);
                merged.count_ones()
            }
            None => {
                self.owed.push((adapter_id, short_addresses));
                0
            }
        }
    }

    pub fn did_not_fit(&mut self, portion: Portion, short_addresses: IdSet) {
        if let Some(round) = self.round.as_mut().filter(|_| !short_addresses.is_empty()) {
            round.left.push((portion.adapter_id, short_addresses));
        }
    }

    pub fn refused(&mut self, portion: Portion, short_addresses: IdSet) {
        self.oldest = Some(self.oldest.map_or(portion.since, |oldest| oldest.min(portion.since)));
        self.add(portion.adapter_id, short_addresses);
        if let Some(round) = self.round.as_mut() {
            round.is_refused = true;
        }
    }

    fn since(&self) -> Option<Instant> {
        self.round.as_ref().map(|round| round.since).or(self.oldest)
    }

    fn due_at(&self) -> Option<Instant> {
        let since = self.since()?;
        Some(self.not_before.map_or(since, |at| at.max(since)))
    }

    #[must_use]
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.due_at().map(|at| at.saturating_duration_since(now))
    }

    #[must_use]
    pub fn is_due(&self, now: Instant) -> bool {
        self.wait(now) == Some(Duration::ZERO)
    }

    #[must_use]
    pub fn is_late(&self, now: Instant) -> bool {
        self.due_at().is_some_and(|at| now.saturating_duration_since(at) >= LONGEST_PAUSE)
    }

    #[must_use]
    pub fn age(&self, now: Instant) -> Duration {
        self.since().map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    pub fn next(&mut self, most: usize) -> Option<Portion> {
        if self.round.is_none() {
            let since = self.oldest.take()?;
            let left = core::mem::take(&mut self.owed);
            self.round = Some(Round { left, since, took: Duration::ZERO, is_refused: false });
        }
        let round = self.round.as_mut()?;
        let (adapter_id, left) = round.left.last_mut()?;
        let short_addresses: IdSet = left.iter().take(most).collect();
        *left = left.without(short_addresses);
        let is_last_of_adapter = left.is_empty();
        let portion = Portion { adapter_id: *adapter_id, short_addresses, is_last_of_adapter, since: round.since };
        if is_last_of_adapter {
            round.left.pop();
        }
        Some(portion)
    }

    pub fn sent(&mut self, took: Duration, now: Instant) -> Option<Duration> {
        let round = self.round.as_mut()?;
        round.took += took;
        if !round.left.is_empty() {
            return None;
        }
        let pause = if round.is_refused { LONGEST_PAUSE } else { round.took.saturating_mul(PAUSE_PER_SENDING) };
        self.round = None;
        Some(self.pause_after(now, pause))
    }

    pub fn hold_back(&mut self, now: Instant) {
        self.pause_after(now, SHORTEST_PAUSE);
    }

    fn pause_after(&mut self, now: Instant, pause: Duration) -> Duration {
        let pause = pause.clamp(SHORTEST_PAUSE, LONGEST_PAUSE);
        self.not_before = Some(now + pause);
        pause
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADAPTER: u8 = 0;
    const ALL: usize = 64;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn sent_in(owed: &mut OwedStates, took_ms: u64, now: Instant) -> Option<Duration> {
        owed.next(ALL).expect("a portion");
        owed.sent(Duration::from_millis(took_ms), now)
    }

    #[test]
    fn the_first_change_after_quiet_goes_at_once() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        assert_eq!(owed.wait(start), None, "nothing is owed");
        assert_eq!(owed.next(ALL), None);
        assert_eq!(owed.note(ADAPTER, IdSet::one(3), start), 0);
        assert!(owed.is_due(start));
        let told = Portion { adapter_id: ADAPTER, short_addresses: IdSet::one(3), is_last_of_adapter: true, since: start };
        assert_eq!(owed.next(ALL), Some(told));
        owed.sent(Duration::ZERO, start);
        assert_eq!(owed.wait(start), None, "a told state is no longer owed");
    }

    #[test]
    fn the_pause_is_four_times_what_the_last_sending_took() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        owed.note(ADAPTER, IdSet::one(3), start);
        assert_eq!(sent_in(&mut owed, 5, at(start, 5)), Some(Duration::from_millis(20)));
        owed.note(ADAPTER, IdSet::one(3), at(start, 6));
        assert_eq!(owed.wait(at(start, 6)), Some(Duration::from_millis(19)));
        assert!(!owed.is_due(at(start, 24)));
        assert!(owed.is_due(at(start, 25)));
    }

    #[test]
    fn a_pause_is_never_shorter_or_longer_than_its_limits() {
        for (took_ms, pause) in [(2, SHORTEST_PAUSE), (150, Duration::from_millis(600)), (900, LONGEST_PAUSE)] {
            let start = Instant::now();
            let mut owed = OwedStates::default();
            owed.note(ADAPTER, IdSet::one(3), start);
            assert_eq!(sent_in(&mut owed, took_ms, start), Some(pause), "after {took_ms} ms");
        }
    }

    #[test]
    fn a_round_goes_in_portions_and_pauses_only_after_the_last_of_them() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        owed.note(ADAPTER, (0..20).collect(), start);
        let mut sizes = Vec::new();
        let pause = loop {
            let portion = owed.next(8).expect("the round goes on");
            sizes.push((portion.short_addresses.len(), portion.is_last_of_adapter));
            owed.note(ADAPTER, IdSet::one(1), at(start, 1));
            let pause = owed.sent(Duration::from_millis(10), at(start, 30));
            assert!(pause.is_some() || owed.is_due(at(start, 30)), "a portion waits for no pause");
            if pause.is_some() {
                break pause;
            }
        };
        assert_eq!(sizes, [(8, false), (8, false), (4, true)]);
        assert_eq!(pause, Some(Duration::from_millis(120)), "the whole round counts");
        let later = owed.next(8).map(|portion| (portion.short_addresses, portion.since));
        assert_eq!(later, Some((IdSet::one(1), at(start, 1))), "what changed meanwhile goes with the next round");
    }

    #[test]
    fn what_did_not_fit_goes_on_with_its_round_before_what_changed_meanwhile() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        owed.note(ADAPTER, (0..20).collect(), start);
        let portion = owed.next(ALL).expect("a portion");
        owed.did_not_fit(portion, (8..20).collect());
        owed.note(ADAPTER, (0..20).collect(), at(start, 5));
        assert_eq!(owed.sent(Duration::from_millis(1), at(start, 5)), None, "the round goes on");
        let rest = Portion { short_addresses: (8..20).collect(), ..portion };
        assert_eq!(owed.next(ALL), Some(rest));
        owed.did_not_fit(rest, IdSet::EMPTY);
        assert_eq!(owed.sent(Duration::from_millis(1), at(start, 6)), Some(SHORTEST_PAUSE), "nothing is left");
        assert_eq!(owed.next(ALL).map(|portion| (portion.short_addresses, portion.since)), Some(((0..20).collect(), at(start, 5))));
    }

    #[test]
    fn what_was_refused_is_owed_again_with_its_age_and_waits_the_longest_pause() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        owed.note(ADAPTER, [3, 4].into_iter().collect(), start);
        let portion = owed.next(ALL).expect("a portion");
        owed.refused(portion, IdSet::one(4));
        assert_eq!(owed.sent(Duration::from_millis(5), at(start, 5)), Some(LONGEST_PAUSE));
        assert_eq!(owed.age(at(start, 40)), Duration::from_millis(40));
        assert!(!owed.is_due(at(start, 1_004)) && owed.is_due(at(start, 1_005)));
        assert_eq!(owed.next(ALL).map(|portion| portion.short_addresses), Some(IdSet::one(4)));
    }

    #[test]
    fn an_adapter_is_owed_again_even_when_none_of_its_lamps_is() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        owed.note(ADAPTER, IdSet::one(3), start);
        let portion = owed.next(ALL).expect("a portion");
        owed.refused(portion, IdSet::EMPTY);
        owed.sent(Duration::ZERO, start);
        let again = owed.next(ALL).expect("the adapter is owed");
        assert_eq!((again.adapter_id, again.short_addresses, again.is_last_of_adapter), (ADAPTER, IdSet::EMPTY, true));
    }

    #[test]
    fn a_state_is_late_once_it_could_have_gone_for_the_longest_pause() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        assert!(!owed.is_late(at(start, 5_000)), "nothing is owed");
        owed.note(ADAPTER, (0..20).collect(), start);
        assert!(!owed.is_late(at(start, 999)));
        assert!(owed.is_late(at(start, 1_000)));
        let portion = owed.next(8).expect("a portion");
        owed.sent(Duration::from_millis(1), at(start, 1_001));
        assert!(owed.is_late(at(start, 1_002)), "a late round is late to its end");
        owed.refused(portion, portion.short_addresses);
        assert_eq!(sent_in(&mut owed, 1, at(start, 1_100)), Some(LONGEST_PAUSE));
        assert!(!owed.is_late(at(start, 2_100)), "it may go only now");
        assert!(owed.is_late(at(start, 3_100)));
    }

    #[test]
    fn a_reader_that_is_behind_holds_the_states_back_for_a_moment() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        owed.note(ADAPTER, IdSet::one(3), start);
        owed.hold_back(start);
        assert_eq!(owed.wait(start), Some(SHORTEST_PAUSE));
        assert_eq!(owed.age(at(start, 10)), SHORTEST_PAUSE, "the wait counts into its age");
    }

    #[test]
    fn a_change_of_a_lamp_already_owed_is_counted_as_merged() {
        let start = Instant::now();
        let mut owed = OwedStates::default();
        assert_eq!(owed.note(ADAPTER, [1, 2].into_iter().collect(), at(start, 110)), 0);
        assert_eq!(owed.note(ADAPTER, [2, 3].into_iter().collect(), at(start, 120)), 1);
        assert_eq!(owed.note(ADAPTER + 1, IdSet::one(2), at(start, 130)), 0, "another adapter");
        assert_eq!(owed.age(at(start, 150)), Duration::from_millis(40), "the oldest change counts");
        let mut told: Vec<LampsOfAdapter> = Vec::new();
        while let Some(portion) = owed.next(ALL) {
            told.push((portion.adapter_id, portion.short_addresses));
        }
        told.sort_unstable_by_key(|(adapter, _)| *adapter);
        assert_eq!(told, [(ADAPTER, [1, 2, 3].into_iter().collect()), (ADAPTER + 1, IdSet::one(2))]);
        owed.sent(Duration::ZERO, at(start, 200));
        assert_eq!(owed.age(at(start, 200)), Duration::ZERO);
    }
}
