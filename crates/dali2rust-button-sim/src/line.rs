use std::collections::VecDeque;

pub const HALF_BIT_US: u64 = 417;
pub const STOP_US: u64 = 2_400;

const HALF: std::ops::RangeInclusive<u64> = 333..=500;
const DOUBLE: std::ops::RangeInclusive<u64> = 667..=1_000;
const POWER_DOWN_US: u64 = 45_000;

pub type Meant = (u32, u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Speaker {
    Supply,
    Controller,
    Member(usize),
    Gear(usize),
    Button(usize),
    Master(usize),
    Foreign(usize),
}

#[derive(Debug, Default)]
pub struct Source {
    pub low: bool,
    pub meant: Option<Meant>,
    changes: VecDeque<(u64, bool)>,
}

impl Source {
    pub fn change(&mut self, at: u64, low: bool) {
        self.changes.push_back((at, low));
    }

    pub fn frame(&mut self, at: u64, data: u32, bits: u8) -> u64 {
        self.frame_at_speed(at, (data, bits), HALF_BIT_US)
    }

    pub fn frame_at_speed(&mut self, at: u64, (data, bits): Meant, half_bit_us: u64) -> u64 {
        self.meant = Some((data, bits));
        let ones = std::iter::once(true).chain((0..bits).rev().map(|bit| data >> bit & 1 != 0));
        let mut half = at;
        let mut low = false;
        for one in ones {
            for level_low in [one, !one] {
                if level_low != low {
                    self.change(half, level_low);
                    low = level_low;
                }
                half += half_bit_us;
            }
        }
        if low {
            self.change(half, false);
        }
        half
    }

    #[must_use]
    pub fn wanted(&self) -> bool {
        self.changes.back().map_or(self.low, |&(_, low)| low)
    }

    #[must_use]
    pub fn next(&self) -> Option<u64> {
        self.changes.front().map(|&(at, _)| at)
    }

    pub fn advance(&mut self, now: u64) {
        while let Some(&(_, low)) = self.changes.front().filter(|&&(at, _)| at <= now) {
            self.low = low;
            self.changes.pop_front();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub start: u64,
    pub end: u64,
    pub idle_before: u64,
    pub speakers: Vec<Speaker>,
    pub frame: Option<Meant>,
}

#[derive(Debug)]
pub struct Monitor {
    edge_at: u64,
    idle_before: u64,
    start: Option<u64>,
    middle: bool,
    valid: bool,
    value: u64,
    count: u8,
    speakers: Vec<Speaker>,
    high: bool,
}

impl Monitor {
    pub const NEW: Self = Self {
        edge_at: 0,
        idle_before: 0,
        start: None,
        middle: false,
        valid: true,
        value: 0,
        count: 0,
        speakers: Vec::new(),
        high: true,
    };

    pub fn note(&mut self, speaker: Speaker) {
        if self.start.is_some() && !self.speakers.contains(&speaker) {
            self.speakers.push(speaker);
        }
    }

    pub fn edge(&mut self, now: u64, high: bool) {
        let width = now - self.edge_at;
        self.edge_at = now;
        self.high = high;
        if self.start.is_none() {
            if high {
                return;
            }
            (self.start, self.idle_before) = (Some(now), width);
            (self.middle, self.valid, self.value, self.count) = (false, true, 0, 0);
            self.speakers.clear();
            return;
        }
        let (half, double) = (HALF.contains(&width), DOUBLE.contains(&width));
        self.valid &= half || (self.middle && double);
        self.middle = !self.middle || double;
        if self.middle {
            self.value = self.value << 1 | u64::from(high);
            self.count = self.count.saturating_add(1);
        }
    }

    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.start.map(|_| self.edge_at + if self.high { STOP_US } else { POWER_DOWN_US })
    }

    pub fn idle(&mut self, now: u64) -> Option<Heard> {
        if self.deadline().is_none_or(|deadline| now < deadline) {
            return None;
        }
        let bits = self.count.saturating_sub(1);
        let whole = self.valid && self.high && matches!(bits, 8 | 16 | 24 | 32);
        let frame = whole.then(|| ((self.value & ((1 << bits) - 1)) as u32, bits));
        Some(Heard {
            start: self.start.take()?,
            end: self.edge_at,
            idle_before: self.idle_before,
            speakers: std::mem::take(&mut self.speakers),
            frame,
        })
    }

    #[must_use]
    pub const fn idle_since(&self) -> Option<u64> {
        if self.high { Some(self.edge_at) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(data: u32, bits: u8) -> Heard {
        let mut source = Source::default();
        let mut monitor = Monitor::NEW;
        source.frame(1_000, data, bits);
        while let Some(at) = source.next() {
            source.advance(at);
            monitor.edge(at, !source.low);
        }
        let end = monitor.deadline().expect("a frame is open");
        assert_eq!(monitor.idle(end - 1), None);
        monitor.idle(end).expect("a frame ended")
    }

    #[test]
    fn continuous_transitions_longer_than_the_accumulator_are_one_bad_capture() {
        let mut monitor = Monitor::NEW;
        for index in 0..160 {
            monitor.edge(index * HALF_BIT_US, index % 2 != 0);
        }
        assert_eq!(monitor.idle(160 * HALF_BIT_US + STOP_US).expect("a capture").frame, None);
    }

    #[test]
    fn restoring_power_does_not_start_a_frame() {
        let mut monitor = Monitor::NEW;
        monitor.edge(0, false);
        assert!(monitor.idle(POWER_DOWN_US).is_some());
        monitor.edge(POWER_DOWN_US + 1, true);
        assert_eq!(monitor.deadline(), None);
    }

    #[test]
    fn every_length_survives_its_own_encoding() {
        for (data, bits) in [(0xFF, 8), (0x00, 8), (0x87_93, 16), (0x82_80_02, 24), (0xBF_FB_08_00, 32)] {
            assert_eq!(heard(data, bits).frame, Some((data, bits)));
        }
        assert_eq!(heard(0b1010, 4).frame, None);
    }
}
