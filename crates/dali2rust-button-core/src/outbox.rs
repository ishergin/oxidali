use crate::button::Gesture;
use crate::device::TestFrame;
use crate::frame::Reply;
use crate::statistics::count;
use crate::time::{Micros, SECOND};

pub const QUEUE: usize = 8;
const MAX_ATTEMPTS: u8 = 20;
const MAX_AGE: Micros = 3 * SECOND;

pub const TRANSACTION_PRIORITY: u8 = 1;
pub const KEY_COMMAND_PRIORITY: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transmit {
    pub data: u32,
    pub bits: u8,
    pub priority: u8,
    pub expects_answer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Sent(Reply),
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Event { instance: u8, gesture: Gesture },
    Position,
    PowerNotification,
    Test(TestFrame),
}

impl Work {
    const fn instance(&self) -> Option<u8> {
        match self {
            Self::Event { instance, .. } => Some(*instance),
            Self::Position | Self::PowerNotification | Self::Test(_) => None,
        }
    }

    fn repeats(&self, other: &Self) -> bool {
        let repeatable = match self {
            Self::Event { gesture, .. } => *gesture == Gesture::LongRepeat,
            Self::Position => true,
            Self::PowerNotification | Self::Test(_) => false,
        };
        repeatable && self == other
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    work: Work,
    since: Micros,
}

#[derive(Debug, Clone, Copy)]
pub struct Outbox {
    entries: [Option<Entry>; QUEUE],
    count: u8,
    attempts: u8,
    pub step: u8,
    pub discarded: u32,
}

impl Outbox {
    pub const EMPTY: Self =
        Self { entries: [None; QUEUE], count: 0, attempts: 0, step: 0, discarded: 0 };

    #[must_use]
    pub fn head(&self) -> Option<Work> {
        self.entries[0].map(|entry| entry.work)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn clear(&mut self) {
        *self = Self { discarded: self.discarded.saturating_add(u32::from(self.count)), ..Self::EMPTY };
    }

    pub fn push(&mut self, work: Work, now: Micros) {
        let waiting = self.entries.iter().take(usize::from(self.count)).skip(1).flatten();
        if waiting.into_iter().any(|entry| work.repeats(&entry.work)) {
            return;
        }
        if usize::from(self.count) == QUEUE {
            self.remove(self.superseded(&work));
            count(&mut self.discarded);
        }
        if let Some(free) = self.entries.get_mut(usize::from(self.count)) {
            *free = Some(Entry { work, since: now });
            self.count += 1;
        }
    }

    // IEC 62386-301 §9.4.7
    fn superseded(&self, newest: &Work) -> usize {
        let source = |index: usize| self.entries.get(index).map_or(newest.instance(), |entry| {
            entry.as_ref().and_then(|entry| entry.work.instance())
        });
        (1..QUEUE)
            .find(|&index| source(index).is_some() && (index + 1..=QUEUE).any(|later| source(later) == source(index)))
            .unwrap_or(1)
    }

    fn remove(&mut self, index: usize) {
        let mut kept = self.entries.into_iter().enumerate().filter(|&(at, _)| at != index);
        self.entries = core::array::from_fn(|_| kept.next().and_then(|(_, entry)| entry));
        self.count -= 1;
    }

    pub fn finish(&mut self) {
        if self.count > 0 {
            self.remove(0);
        }
        self.step = 0;
        self.attempts = 0;
    }

    pub fn advance(&mut self) {
        self.step += 1;
    }

    pub fn interrupted(&mut self, now: Micros) {
        if self.step > 0 && matches!(self.head(), Some(Work::Test(TestFrame { transaction: true, .. }))) {
            self.retry(now);
        }
    }

    // IEC 62386-101 §9.2
    pub fn retry(&mut self, now: Micros) {
        self.step = 0;
        self.attempts = self.attempts.saturating_add(1);
        let age = self.entries[0].map_or(0, |entry| now.wrapping_sub(entry.since));
        let late = self.attempts >= MAX_ATTEMPTS || age >= MAX_AGE;
        if late && !self.holds_last_event() {
            count(&mut self.discarded);
            self.finish();
        }
    }

    // IEC 62386-301 §9.4.7
    fn holds_last_event(&self) -> bool {
        let source = |entry: &Option<Entry>| match entry {
            Some(Entry { work: Work::Event { instance, .. }, .. }) => Some(*instance),
            _ => None,
        };
        let head = source(&self.entries[0]);
        head.is_some() && self.entries[1..].iter().all(|entry| source(entry) != head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn event(instance: u8, gesture: Gesture) -> Work {
        Work::Event { instance, gesture }
    }

    #[test]
    fn a_full_queue_keeps_the_last_event_of_every_key() {
        let mut outbox = Outbox::EMPTY;
        outbox.push(event(3, Gesture::Short), 0);
        outbox.push(event(1, Gesture::LongStart), 0);
        for _ in 0..QUEUE {
            outbox.push(event(2, Gesture::Pressed), 0);
        }
        let mut kept = Vec::new();
        while let Some(work) = outbox.head() {
            kept.push(work);
            outbox.finish();
        }
        assert_eq!(kept.len(), QUEUE);
        assert_eq!(kept[..2], [event(3, Gesture::Short), event(1, Gesture::LongStart)]);
    }

    #[test]
    fn waiting_repeats_do_not_pile_up() {
        let mut outbox = Outbox::EMPTY;
        for _ in 0..5 {
            outbox.push(event(1, Gesture::LongRepeat), 0);
        }
        outbox.finish();
        outbox.finish();
        assert!(outbox.is_empty());
    }

    #[test]
    fn a_retry_starts_the_unit_over_and_gives_up_by_count_or_age() {
        let mut outbox = Outbox::EMPTY;
        outbox.push(Work::PowerNotification, 0);
        outbox.advance();
        outbox.retry(1);
        assert_eq!((outbox.step, outbox.is_empty()), (0, false));
        for _ in 2..MAX_ATTEMPTS {
            outbox.retry(1);
        }
        assert_eq!((outbox.is_empty(), outbox.discarded), (false, 0));
        outbox.retry(1);
        assert_eq!((outbox.is_empty(), outbox.discarded), (true, 1));
        outbox.push(Work::PowerNotification, 0);
        outbox.retry(MAX_AGE - 1);
        assert_eq!((outbox.is_empty(), outbox.discarded), (false, 1));
        outbox.retry(MAX_AGE);
        assert_eq!((outbox.is_empty(), outbox.discarded), (true, 2));
    }

    #[test]
    fn a_cleared_queue_counts_everything_that_waited() {
        let mut outbox = Outbox::EMPTY;
        (1..=3).for_each(|instance| outbox.push(event(instance, Gesture::Short), 0));
        outbox.clear();
        assert_eq!((outbox.is_empty(), outbox.discarded), (true, 3));
        outbox.clear();
        assert_eq!(outbox.discarded, 3);
    }

    // IEC 62386-301 §9.4.7
    #[test]
    fn a_busy_bus_never_takes_the_last_event_of_a_key() {
        let mut outbox = Outbox::EMPTY;
        outbox.push(event(1, Gesture::LongStart), 0);
        outbox.push(event(1, Gesture::LongStop), 0);
        outbox.push(event(2, Gesture::Short), 0);
        for _ in 0..3 * MAX_ATTEMPTS {
            outbox.retry(MAX_AGE);
        }
        assert_eq!(outbox.head(), Some(event(1, Gesture::LongStop)));
        outbox.finish();
        outbox.retry(MAX_AGE);
        assert_eq!(outbox.head(), Some(event(2, Gesture::Short)));
    }
}
