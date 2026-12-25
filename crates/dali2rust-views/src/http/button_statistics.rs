use dali2rust_contracts::msg::ButtonCounters;
use dali2rust_domain::dali::db4b::record::statistics::Counter;
use dali2rust_domain::registry::ButtonStatisticsCopy;
use serde::Serialize;

const MS_PER_SECOND: u64 = 1_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ButtonStatisticsDto {
    pub read_at_ms: Option<u64>,
    pub supported: Option<bool>,
    pub counted_s: Option<u32>,
    pub counting_since_ms: Option<u64>,
    pub counters: Option<ButtonCountersDto>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonCountersDto {
    pub received: ButtonReceivedDto,
    pub sent: ButtonSentDto,
    pub trouble: ButtonTroubleDto,
    pub discarded: ButtonDiscardedDto,
    pub controller: ButtonControllerDto,
    pub actions_executed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonReceivedDto {
    pub frames: u32,
    pub commands: u32,
    pub queries: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonSentDto {
    pub frames: u32,
    pub answers: u32,
    pub events: u32,
    pub commands: u32,
    pub queries: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonTroubleDto {
    pub lost: u32,
    pub repeated: u32,
    pub collisions: u32,
    pub yielded: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonDiscardedDto {
    pub events: u32,
    pub actions: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonControllerDto {
    pub answers: u32,
    pub silences: u32,
}

impl ButtonStatisticsDto {
    #[must_use]
    pub fn new(copy: Option<ButtonStatisticsCopy>) -> Self {
        let Some(ButtonStatisticsCopy { read_at_ms, counters }) = copy else { return Self::default() };
        let counted_s = counters.as_ref().map(|counters| value(counters, Counter::Seconds));
        Self {
            read_at_ms: Some(read_at_ms),
            supported: Some(counters.is_some()),
            counted_s,
            counting_since_ms: counted_s.and_then(|seconds| read_at_ms.checked_sub(u64::from(seconds) * MS_PER_SECOND)),
            counters: counters.as_ref().map(ButtonCountersDto::from),
        }
    }
}

fn value(counters: &ButtonCounters, counter: Counter) -> u32 {
    counters.get(counter as usize).copied().unwrap_or(0)
}

impl From<&ButtonCounters> for ButtonCountersDto {
    fn from(counters: &ButtonCounters) -> Self {
        let of = |counter| value(counters, counter);
        Self {
            received: ButtonReceivedDto {
                frames: of(Counter::FramesReceived),
                commands: of(Counter::CommandsReceived),
                queries: of(Counter::QueriesReceived),
            },
            sent: ButtonSentDto::from(counters),
            trouble: ButtonTroubleDto {
                lost: of(Counter::Lost),
                repeated: of(Counter::Repeated),
                collisions: of(Counter::Collisions),
                yielded: of(Counter::Yielded),
            },
            discarded: ButtonDiscardedDto { events: of(Counter::EventsDiscarded), actions: of(Counter::ActionsDiscarded) },
            controller: ButtonControllerDto {
                answers: of(Counter::ControllerAnswers),
                silences: of(Counter::ControllerSilences),
            },
            actions_executed: of(Counter::ActionsExecuted),
        }
    }
}

impl From<&ButtonCounters> for ButtonSentDto {
    fn from(counters: &ButtonCounters) -> Self {
        let parts = [Counter::AnswersSent, Counter::EventsSent, Counter::CommandsSent, Counter::QueriesSent];
        let [answers, events, commands, queries] = parts.map(|counter| value(counters, counter));
        let frames = [answers, events, commands, queries].into_iter().fold(0, u32::saturating_add);
        Self { frames, answers, events, commands, queries }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::BUTTON_COUNTERS;
    use serde_json::json;

    const READ_AT_MS: u64 = 1_000_000;

    fn shown_at(read_at_ms: u64, counters: Option<ButtonCounters>) -> serde_json::Value {
        serde_json::to_value(ButtonStatisticsDto::new(Some(ButtonStatisticsCopy { read_at_ms, counters }))).expect("json")
    }

    fn shown(counters: Option<ButtonCounters>) -> serde_json::Value {
        shown_at(READ_AT_MS, counters)
    }

    fn marks(read_at_ms: u64, seconds: u32) -> [serde_json::Value; 2] {
        let read = shown_at(read_at_ms, Some([seconds; BUTTON_COUNTERS]));
        ["counted_s", "counting_since_ms"].map(|name| read[name].clone())
    }

    #[test]
    fn every_counter_of_the_button_has_a_place_of_its_own() {
        let counters = core::array::from_fn(|index| 1 << index);
        assert_eq!(shown(Some(counters)), json!({
            "read_at_ms": 1_000_000,
            "supported": true,
            "counted_s": 1,
            "counting_since_ms": 999_000,
            "counters": {
                "received": {"frames": 1 << 1, "commands": 1 << 2, "queries": 1 << 3},
                "sent": {"frames": 0b1111 << 4, "answers": 1 << 4, "events": 1 << 5, "commands": 1 << 6, "queries": 1 << 7},
                "trouble": {"lost": 1 << 8, "repeated": 1 << 9, "collisions": 1 << 10, "yielded": 1 << 11},
                "discarded": {"events": 1 << 12, "actions": 1 << 13},
                "controller": {"answers": 1 << 14, "silences": 1 << 15},
                "actions_executed": 1 << 16,
            },
        }));
    }

    #[test]
    fn counters_never_read_and_counters_a_button_has_not_are_told_apart() {
        let absent = json!({"read_at_ms": null, "supported": null, "counted_s": null, "counting_since_ms": null, "counters": null});
        assert_eq!(serde_json::to_value(ButtonStatisticsDto::new(None)).expect("json"), absent);
        let old = json!({"read_at_ms": 1_000_000, "supported": false, "counted_s": null, "counting_since_ms": null, "counters": null});
        assert_eq!(shown(None), old);
    }

    #[test]
    fn a_clock_younger_than_the_button_names_no_beginning_and_keeps_its_seconds() {
        assert_eq!(marks(READ_AT_MS, 1_000), [json!(1_000), json!(0)]);
        assert_eq!(marks(READ_AT_MS, 1_001), [json!(1_001), json!(null)]);
    }

    #[test]
    fn a_restart_is_a_fall_of_the_seconds_and_not_a_move_of_the_mark() {
        let before = marks(READ_AT_MS, 500);
        let clock_corrected = marks(READ_AT_MS + 700_000, 510);
        assert_eq!((&before[0], &clock_corrected[0]), (&json!(500), &json!(510)));
        assert_ne!(before[1], clock_corrected[1], "the mark moved without a restart");
        let restarted_under_a_clock_set_back = marks(READ_AT_MS - 495_000, 5);
        assert_eq!(restarted_under_a_clock_set_back, [json!(5), before[1].clone()], "a restart may leave the mark in place");
    }

    #[test]
    fn a_full_counter_stays_full() {
        let sent = &shown(Some([u32::MAX; BUTTON_COUNTERS]))["counters"]["sent"];
        assert_eq!((&sent["frames"], &sent["events"]), (&json!(u32::MAX), &json!(u32::MAX)));
    }
}
