use crate::time::Micros;

pub const YES: u8 = 0xFF;
pub const FORWARD_16: u8 = 16;
pub const FORWARD_24: u8 = 24;
pub const FORWARD_32: u8 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Received {
    pub data: u32,
    pub bits: u8,
    pub start: Micros,
    pub end: Micros,
}

// IEC 62386-101 §9.5.2
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reply {
    #[default]
    None,
    Byte(u8),
    Violation,
}

impl Reply {
    #[must_use]
    pub const fn yes_if(condition: bool) -> Self {
        if condition { Self::Byte(YES) } else { Self::None }
    }

    #[must_use]
    pub fn merged(self, other: Self) -> Self {
        match (self, other) {
            (Self::None, reply) | (reply, Self::None) => reply,
            (Self::Byte(one), Self::Byte(two)) if one == two => self,
            _ => Self::Violation,
        }
    }
}

const PAIR_GAP_MIN: Micros = 2_400;
const PAIR_GAP_MAX: Micros = 94_000;

// IEC 62386-101 §9.3
#[derive(Debug, Clone, Copy, Default)]
pub struct SendTwice {
    first: Option<(u32, u8, Micros)>,
}

impl SendTwice {
    pub const NEW: Self = Self { first: None };

    pub fn completes(&mut self, frame: &Received) -> bool {
        let paired = self.first.is_some_and(|(data, bits, end)| {
            let gap = frame.start.wrapping_sub(end);
            data == frame.data && bits == frame.bits && (PAIR_GAP_MIN..=PAIR_GAP_MAX).contains(&gap)
        });
        self.first = (!paired).then_some((frame.data, frame.bits, frame.end));
        paired
    }

    pub fn interrupt(&mut self) {
        self.first = None;
    }

    pub fn expire(&mut self, now: Micros) {
        let stale = |(_, _, end): &(u32, u8, Micros)| now.wrapping_sub(*end) > 2 * PAIR_GAP_MAX;
        if self.first.as_ref().is_some_and(stale) {
            self.first = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn frame(data: u32, start: Micros) -> Received {
        Received { data, bits: FORWARD_24, start, end: start + 21_000 }
    }

    #[test]
    fn answers_merge_only_when_equal() {
        assert_eq!(Reply::Byte(3).merged(Reply::None), Reply::Byte(3));
        assert_eq!(Reply::Byte(3).merged(Reply::Byte(3)), Reply::Byte(3));
        assert_eq!(Reply::Byte(3).merged(Reply::Byte(5)), Reply::Violation);
        assert_eq!(Reply::Violation.merged(Reply::Byte(5)), Reply::Violation);
    }

    #[test]
    fn a_pair_needs_the_same_frame_in_time_and_is_used_once() {
        let mut twice = SendTwice::default();
        assert!(!twice.completes(&frame(1, 0)));
        assert!(twice.completes(&frame(1, 21_000 + 14_000)));
        assert!(!twice.completes(&frame(1, 70_000)), "a third frame starts a new pair");
        assert!(!twice.completes(&frame(2, 105_000)), "another frame is no repetition");
        assert!(!twice.completes(&frame(2, 126_000 + 94_001)), "too late");
    }

    #[test]
    fn a_first_frame_is_forgotten_before_the_clock_wraps() {
        let mut twice = SendTwice::default();
        twice.completes(&frame(1, 0));
        twice.expire(SECOND_LATER);
        assert!(!twice.completes(&frame(1, 21_000 + 14_000)));
    }

    const SECOND_LATER: Micros = 1_000_000;
}
