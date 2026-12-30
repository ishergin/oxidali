use std::time::{Duration, Instant};

pub const BURST_BATCH: u32 = 8;

pub const BURST_PAUSE: Duration = Duration::from_millis(15);

#[derive(Default)]
pub struct BurstPace {
    since_pause: u32,
    last: Option<Instant>,
}

impl BurstPace {
    pub fn before_one_more(&mut self) {
        if self.owes_a_pause(Instant::now()) {
            // sleep-ok: bounded inter-batch pacing, ADR-007 mass-command policy
            std::thread::sleep(BURST_PAUSE);
        }
        self.last = Some(Instant::now());
    }

    fn owes_a_pause(&mut self, now: Instant) -> bool {
        let is_quiet = self.last.is_none_or(|last| now.saturating_duration_since(last) >= BURST_PAUSE);
        let is_full = !is_quiet && self.since_pause >= BURST_BATCH;
        self.since_pause = if is_quiet || is_full { 1 } else { self.since_pause + 1 };
        is_full
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_more(pace: &mut BurstPace, now: Instant) -> bool {
        let owes = pace.owes_a_pause(now);
        pace.last = Some(now);
        owes
    }

    #[test]
    fn a_burst_pauses_before_every_batch_but_the_first() {
        let now = Instant::now();
        let mut pace = BurstPace::default();
        let pauses: Vec<u32> = (0..3 * BURST_BATCH).filter(|_| one_more(&mut pace, now)).collect();
        assert_eq!(pauses, [BURST_BATCH, 2 * BURST_BATCH]);
    }

    #[test]
    fn a_pause_the_publisher_made_itself_starts_a_new_batch() {
        let start = Instant::now();
        let mut pace = BurstPace::default();
        assert!((0..BURST_BATCH).all(|_| !one_more(&mut pace, start)));
        let later = start + BURST_PAUSE;
        assert!((0..BURST_BATCH).all(|_| !one_more(&mut pace, later)));
        assert!(one_more(&mut pace, later));
    }
}
