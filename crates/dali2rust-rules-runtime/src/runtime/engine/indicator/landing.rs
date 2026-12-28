use dali2rust_rules_model::{InputRef, LightTarget};

pub(super) const SENT_AT_ONCE: usize = 8;
const LANDS_WITHIN_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sent {
    Led(InputRef),
    Question(LightTarget),
}

#[derive(Debug)]
struct Flight {
    correlation_id: u64,
    what: Sent,
    at_ms: u64,
}

#[derive(Debug, Default)]
pub(super) struct Landing(Vec<Flight>);

impl Landing {
    pub(super) fn left(&mut self, what: Sent, correlation_id: u64, at_ms: u64) {
        self.landed(&what);
        self.0.push(Flight { correlation_id, what, at_ms });
    }

    pub(super) fn landed(&mut self, what: &Sent) {
        self.0.retain(|flight| flight.what != *what);
    }

    pub(super) fn concluded(&mut self, correlation_id: u64) -> Option<Sent> {
        let at = self.0.iter().position(|flight| flight.correlation_id == correlation_id)?;
        Some(self.0.swap_remove(at).what)
    }

    pub(super) fn lost(&mut self, now_ms: u64) -> Vec<Sent> {
        let is_lost = |flight: &Flight| now_ms.saturating_sub(flight.at_ms) > LANDS_WITHIN_MS;
        let lost = self.0.iter().filter(|flight| is_lost(flight)).map(|flight| flight.what).collect();
        self.0.retain(|flight| !is_lost(flight));
        lost
    }

    pub(super) fn room(&self) -> Room {
        Room::of(SENT_AT_ONCE.saturating_sub(self.0.len()))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug)]
pub(super) struct Room {
    free: usize,
    pub(super) is_short: bool,
}

impl Room {
    pub(super) const fn of(free: usize) -> Self {
        Self { free, is_short: false }
    }

    pub(super) fn takes_one(&mut self) -> bool {
        self.is_short |= self.free == 0;
        let fits = self.free > 0;
        self.free = self.free.saturating_sub(1);
        fits
    }
}
