use dali2rust_button_record::bank::{LOCKED, LOCK_AT, UNLOCKED};
use dali2rust_button_record::statistics::{Counter, COUNTER_BYTES, FORMAT_AT, STATISTICS_FORMAT, STATISTICS_LAST};

use crate::time::{Micros, SECOND};

pub const fn count(counter: &mut u32) {
    *counter = counter.saturating_add(1);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineCounts {
    pub frames_received: u32,
    pub answers: u32,
    pub events: u32,
    pub commands: u32,
    pub queries: u32,
    pub lost: u32,
    pub repeated: u32,
    pub collisions: u32,
    pub yielded: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeviceCounts {
    pub commands: u32,
    pub queries: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunCounts {
    pub answers: u32,
    pub silences: u32,
    pub executed: u32,
    pub discarded: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Uptime {
    pub seconds: u32,
    since: Micros,
}

impl Uptime {
    #[must_use]
    pub const fn starting(now: Micros) -> Self {
        Self { seconds: 0, since: now }
    }

    pub const fn tick(&mut self, now: Micros) {
        if now.wrapping_sub(self.since) >= SECOND {
            self.since = self.since.wrapping_add(SECOND);
            count(&mut self.seconds);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Latch {
    counter: Counter,
    bytes: [u8; COUNTER_BYTES as usize],
}

// IEC 62386-103 §9.10.2, Table 11
#[derive(Debug, Clone, Copy)]
pub struct StatisticsBank {
    lock: u8,
    latch: Option<Latch>,
}

impl StatisticsBank {
    pub const NEW: Self = Self { lock: LOCKED, latch: None };

    // IEC 62386-103 §9.10.4
    #[must_use]
    pub fn read(&mut self, location: u8, value: u32) -> Option<u8> {
        if let Some((counter, byte)) = Counter::at(location) {
            let held = self.latch.filter(|latch| byte > 0 && latch.counter == counter);
            let latch = held.unwrap_or(Latch { counter, bytes: value.to_be_bytes() });
            self.latch = Some(latch);
            return latch.bytes.get(usize::from(byte)).copied();
        }
        match location {
            0x00 => Some(STATISTICS_LAST),
            LOCK_AT => Some(self.lock),
            FORMAT_AT => Some(STATISTICS_FORMAT),
            _ => None,
        }
    }

    pub fn unlatch(&mut self) {
        self.latch = None;
    }

    pub fn write(&mut self, location: u8, value: u8) -> bool {
        if location == LOCK_AT {
            self.lock = value;
        }
        location == LOCK_AT
    }

    // IEC 62386-103 §9.11.2
    pub fn reset(&mut self) {
        if self.lock == UNLOCKED {
            self.lock = LOCKED;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_counter_stands_still() {
        let mut counter = u32::MAX - 1;
        for _ in 0..2 {
            count(&mut counter);
            assert_eq!(counter, u32::MAX);
        }
    }

    #[test]
    fn the_seconds_are_whole_and_cross_the_wrap_of_the_clock() {
        let mut uptime = Uptime::starting(u32::MAX - SECOND);
        for step in 1..=2 * SECOND / 1_000 {
            uptime.tick((u32::MAX - SECOND).wrapping_add(step * 1_000 - 1));
        }
        assert_eq!(uptime.seconds, 1);
        uptime.tick(SECOND);
        assert_eq!(uptime.seconds, 2);
    }

    #[test]
    fn a_value_is_whole_however_it_grows_between_its_bytes() {
        let at = Counter::Lost.location();
        let mut bank = StatisticsBank::NEW;
        let mut read = |offset: u8, value: u32| bank.read(at + offset, value);
        assert_eq!([read(0, 0x00FF_FFFF), read(1, 0x0100_0000)], [0x00, 0xFF].map(Some));
        assert_eq!([read(2, 0x0100_0000), read(3, 0x0100_0000)], [0xFF, 0xFF].map(Some));
        assert_eq!([read(0, 0x0100_0000), read(1, 0x0100_0000)], [0x01, 0x00].map(Some), "its first byte takes it anew");
        assert_eq!(read(5, 0x1234_5678), Some(0x34), "another counter is not read from this latch");
        bank.unlatch();
        assert_eq!(bank.read(at + 1, 0x1234_5678), Some(0x34));
    }
}
