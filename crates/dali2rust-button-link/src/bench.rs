use dali2rust_button_core::frame::{Received, Reply, FORWARD_24};
use dali2rust_button_core::outbox::{Outcome, Transmit};
use dali2rust_button_core::statistics::LineCounts;

use crate::time::Micros;
use crate::wire::Application;

pub const KEYS: usize = 4;
pub const QUEUE: usize = 8;
pub const SHORT_PRESS: u32 = 0x00_8002;
pub const INSTANCE_SHIFT: u32 = 10;
pub const PRIORITY: u8 = 3;

const DEBOUNCE_US: Micros = 20_000;
const SHORT_MAX_US: Micros = 400_000;
const ATTEMPTS: u8 = 2;

#[derive(Debug, Clone, Copy, Default)]
struct Key {
    changed: Micros,
    pressed_at: Micros,
    raw: bool,
    stable: bool,
    armed: bool,
    started: bool,
    sampled: bool,
}

impl Key {
    fn sample(&mut self, now: Micros, pressed: bool) -> bool {
        if !self.sampled {
            *self = Self { changed: now, raw: pressed, stable: pressed, armed: !pressed, sampled: true, ..*self };
            return false;
        }
        if pressed != self.raw {
            self.raw = pressed;
            self.changed = now;
        }
        if now.wrapping_sub(self.changed) < DEBOUNCE_US {
            return false;
        }
        let moved = pressed != self.stable;
        self.stable = pressed;
        let completed = moved && !pressed && self.started;
        if moved && pressed {
            self.started = self.armed;
            self.pressed_at = self.changed;
        }
        self.armed |= !pressed;
        completed && self.changed.wrapping_sub(self.pressed_at) <= SHORT_MAX_US
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ShortPresses {
    keys: [Key; KEYS],
    queue: [u8; QUEUE],
    head: usize,
    attempts: u8,
    pub pending: usize,
    pub dropped: u32,
}

impl ShortPresses {
    pub fn push(&mut self, key: u8) {
        if self.pending == QUEUE {
            self.dropped += 1;
            return;
        }
        self.queue[(self.head + self.pending) % QUEUE] = key;
        self.pending += 1;
    }

    fn finish(&mut self) {
        self.head = (self.head + 1) % QUEUE;
        self.pending = self.pending.saturating_sub(1);
        self.attempts = 0;
    }
}

impl Application for ShortPresses {
    fn receive(&mut self, _frame: &Received, _line: impl FnOnce() -> LineCounts, _entropy: u32) -> Reply {
        Reply::None
    }

    fn inputs(&mut self, now: Micros, pressed: u8) {
        for index in 0..KEYS {
            if self.keys[index].sample(now, pressed >> index & 1 == 1) {
                self.push(index as u8);
            }
        }
    }

    fn next(&mut self, _now: Micros) -> Option<Transmit> {
        let data = SHORT_PRESS | u32::from(self.queue[self.head]) << INSTANCE_SHIFT;
        (self.pending > 0).then_some(Transmit { data, bits: FORWARD_24, priority: PRIORITY, expects_answer: false })
    }

    fn transmitted(&mut self, _now: Micros, outcome: Outcome) {
        if self.pending == 0 {
            return;
        }
        if let Outcome::Sent(_) = outcome {
            self.finish();
            return;
        }
        self.attempts += 1;
        if self.attempts >= ATTEMPTS {
            self.dropped += 1;
            self.finish();
        }
    }

    fn reception_interrupted(&mut self) {}

    fn bus_down(&mut self) {
        self.dropped += self.pending as u32;
        self.pending = 0;
        for key in &mut self.keys {
            key.started = false;
            key.armed = false;
        }
    }

    fn power_cycle(&mut self, _now: Micros, _entropy: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(samples: &[(Micros, u8)]) -> (usize, u32) {
        let mut bench = ShortPresses::default();
        for &(now, keys) in samples {
            bench.inputs(now, keys);
        }
        (bench.pending, bench.dropped)
    }

    #[test]
    fn a_key_held_at_the_start_counts_from_its_next_press() {
        let held = [(0, 2), (4_000, 3), (24_000, 3), (36_000, 0), (56_000, 0)];
        assert_eq!(pressed(&held), (1, 0), "only the key pressed after the start");
        let again = [(60_000, 3), (80_000, 3), (100_000, 0), (120_000, 0)];
        assert_eq!(pressed(&[&held[..], &again[..]].concat()), (3, 0));
    }

    #[test]
    fn an_event_is_dropped_after_its_attempts() {
        let mut bench = ShortPresses::default();
        bench.push(1);
        bench.push(2);
        bench.transmitted(0, Outcome::Lost);
        assert_eq!(bench.next(0).map(|frame| frame.data), Some(0x00_8402));
        bench.transmitted(0, Outcome::Lost);
        assert_eq!((bench.next(0).map(|frame| frame.data), bench.dropped), (Some(0x00_8802), 1));
        bench.transmitted(0, Outcome::Sent(Reply::None));
        assert_eq!(bench.next(0), None);
    }
}
