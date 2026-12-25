pub const STATISTICS_BANK: u8 = 3;
pub const STATISTICS_FORMAT: u8 = 1;

pub const FORMAT_AT: u8 = 0x03;
pub const COUNTERS_AT: u8 = 0x04;
pub const COUNTER_BYTES: u8 = 4;
pub const COUNTERS: usize = Counter::ALL.len();
pub const STATISTICS_LAST: u8 = COUNTERS_AT + COUNTERS as u8 * COUNTER_BYTES - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    Seconds,
    FramesReceived,
    CommandsReceived,
    QueriesReceived,
    AnswersSent,
    EventsSent,
    CommandsSent,
    QueriesSent,
    Lost,
    Repeated,
    Collisions,
    Yielded,
    EventsDiscarded,
    ActionsDiscarded,
    ControllerAnswers,
    ControllerSilences,
    ActionsExecuted,
}

impl Counter {
    pub const ALL: [Self; 17] = [
        Self::Seconds,
        Self::FramesReceived,
        Self::CommandsReceived,
        Self::QueriesReceived,
        Self::AnswersSent,
        Self::EventsSent,
        Self::CommandsSent,
        Self::QueriesSent,
        Self::Lost,
        Self::Repeated,
        Self::Collisions,
        Self::Yielded,
        Self::EventsDiscarded,
        Self::ActionsDiscarded,
        Self::ControllerAnswers,
        Self::ControllerSilences,
        Self::ActionsExecuted,
    ];

    #[must_use]
    pub const fn location(self) -> u8 {
        COUNTERS_AT + self as u8 * COUNTER_BYTES
    }

    #[must_use]
    pub fn at(location: u8) -> Option<(Self, u8)> {
        let offset = location.checked_sub(COUNTERS_AT)?;
        let counter = Self::ALL.get(usize::from(offset / COUNTER_BYTES))?;
        Some((*counter, offset % COUNTER_BYTES))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_counter_has_four_locations_of_its_own() {
        for (index, counter) in Counter::ALL.into_iter().enumerate() {
            assert_eq!(counter as usize, index);
            for byte in 0..COUNTER_BYTES {
                assert_eq!(Counter::at(counter.location() + byte), Some((counter, byte)));
            }
        }
        assert_eq!(STATISTICS_LAST, 0x47);
        assert_eq!([COUNTERS_AT - 1, STATISTICS_LAST + 1, u8::MAX].map(Counter::at), [None; 3]);
    }
}
