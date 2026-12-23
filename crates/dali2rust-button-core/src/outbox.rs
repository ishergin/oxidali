use crate::button::Gesture;
use crate::device::TestFrame;
use crate::frame::Reply;
use crate::settings::Action;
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
    Lamp { instance: u8, action: Action, check: bool, dim_up: bool },
    PowerNotification,
    Test(TestFrame),
}

impl Work {
    const fn instance(&self) -> Option<u8> {
        match self {
            Self::Event { instance, .. } | Self::Lamp { instance, .. } => Some(*instance),
            Self::PowerNotification | Self::Test(_) => None,
        }
    }

    fn repeats(&self, other: &Self) -> bool {
        let repeatable = match self {
            Self::Event { gesture, .. } => *gesture == Gesture::LongRepeat,
            Self::Lamp { action, .. } => action.is_dim(),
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
    pub lamp_on: bool,
    pub dropped: u16,
}

impl Outbox {
    pub const EMPTY: Self =
        Self { entries: [None; QUEUE], count: 0, attempts: 0, step: 0, lamp_on: false, dropped: 0 };

    #[must_use]
    pub fn head(&self) -> Option<Work> {
        self.entries[0].map(|entry| entry.work)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn clear(&mut self) {
        self.dropped = self.dropped.wrapping_add(u16::from(self.count));
        *self = Self { dropped: self.dropped, ..Self::EMPTY };
    }

    pub fn push(&mut self, work: Work, now: Micros) {
        let waiting = self.entries.iter().take(usize::from(self.count)).skip(1).flatten();
        if waiting.into_iter().any(|entry| work.repeats(&entry.work)) {
            return;
        }
        if usize::from(self.count) == QUEUE {
            self.remove(self.superseded(&work));
            self.dropped = self.dropped.wrapping_add(1);
        }
        self.entries[usize::from(self.count)] = Some(Entry { work, since: now });
        self.count += 1;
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
        self.entries.copy_within(index + 1.., index);
        self.entries[QUEUE - 1] = None;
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

    // IEC 62386-101 §9.2
    pub fn retry(&mut self, now: Micros) {
        self.step = 0;
        self.attempts = self.attempts.saturating_add(1);
        let age = self.entries[0].map_or(0, |entry| now.wrapping_sub(entry.since));
        let late = self.attempts >= MAX_ATTEMPTS || age >= MAX_AGE;
        if late && !self.holds_last_event() {
            self.dropped = self.dropped.wrapping_add(1);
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
        assert!(!outbox.is_empty());
        outbox.retry(1);
        assert!(outbox.is_empty());
        outbox.push(Work::PowerNotification, 0);
        outbox.retry(MAX_AGE);
        assert!(outbox.is_empty());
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
