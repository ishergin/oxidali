use dali2rust_contracts::msg::{NightChangedEvent, Origin, RuntimeSource};
use dali2rust_domain::rooms::night::RoomSet;
use dali2rust_rules_model::NightTransition;

use crate::runtime::engine::{ChangeOrigin, EngineInput, NightTurned};

#[derive(Default)]
pub(crate) struct NightEdges {
    rooms: RoomSet,
    is_everywhere: bool,
}

impl NightEdges {
    pub(crate) fn turned(&mut self, news: &NightChangedEvent, (origin, correlation_id): (Origin, u64)) -> Option<EngineInput<'static>> {
        let turned = self.edges(news)?;
        let source = if origin == Origin::Mqtt { RuntimeSource::Mqtt } else { RuntimeSource::Rooms };
        Some(EngineInput::NightTurned { turned, origin: ChangeOrigin::of(source, correlation_id) })
    }

    fn edges(&mut self, news: &NightChangedEvent) -> Option<NightTurned> {
        let now = Self { rooms: RoomSet::from_mask(news.rooms), is_everywhere: news.everywhere };
        let before = std::mem::replace(self, now);
        let started = self.rooms.without(before.rooms).without(RoomSet::from_mask(news.found));
        let ended = before.rooms.and(RoomSet::from_mask(news.awake));
        let everywhere = match (before.is_everywhere, self.is_everywhere) {
            (false, true) => Some(NightTransition::Starts),
            (true, false) if !ended.is_empty() => Some(NightTransition::Ends),
            _ => None,
        };
        (!started.or(ended).is_empty()).then_some(NightTurned { started, ended, everywhere })
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::{rules_echo_correlation, CORRELATION_NONE};

    use super::*;

    const NOWHERE: u32 = 0;
    const HALL: u32 = 0b01;
    const BEDROOM: u32 = 0b10;
    const BOTH: u32 = 0b11;
    const ATTIC: u32 = 0b100;

    fn news(rooms: u32, awake: u32, found: u32) -> NightChangedEvent {
        NightChangedEvent { rooms, everywhere: rooms != NOWHERE && awake == NOWHERE, awake, found }
    }

    fn turned(started: u32, ended: u32, everywhere: Option<NightTransition>) -> Option<NightTurned> {
        Some(NightTurned { started: RoomSet::from_mask(started), ended: RoomSet::from_mask(ended), everywhere })
    }

    fn after(steps: &[NightChangedEvent]) -> Option<NightTurned> {
        let mut edges = NightEdges::default();
        steps.iter().map(|step| edges.edges(step)).last().expect("a step")
    }

    #[test]
    fn the_night_starts_with_the_last_room_and_ends_with_the_first() {
        let starts = Some(NightTransition::Starts);
        assert_eq!(after(&[news(BEDROOM, HALL, NOWHERE)]), turned(BEDROOM, NOWHERE, None));
        assert_eq!(after(&[news(BEDROOM, HALL, NOWHERE), news(BOTH, NOWHERE, NOWHERE)]), turned(HALL, NOWHERE, starts));
        assert_eq!(after(&[news(BOTH, NOWHERE, NOWHERE)]), turned(BOTH, NOWHERE, starts));
        let both = news(BOTH, NOWHERE, NOWHERE);
        assert_eq!(after(&[both.clone(), news(HALL, BEDROOM, NOWHERE)]), turned(NOWHERE, BEDROOM, Some(NightTransition::Ends)));
        assert_eq!(after(&[both.clone(), news(HALL, BEDROOM, NOWHERE), news(NOWHERE, BOTH, NOWHERE)]), turned(NOWHERE, HALL, None));
        assert_eq!(after(&[both.clone(), both]), None);
    }

    #[test]
    fn a_night_that_was_found_did_not_start_and_its_end_is_heard() {
        let found = news(BOTH, NOWHERE, BOTH);
        assert_eq!(after(std::slice::from_ref(&found)), None);
        assert_eq!(after(&[found, news(NOWHERE, BOTH, NOWHERE)]), turned(NOWHERE, BOTH, Some(NightTransition::Ends)));
        let by_hand = news(HALL, BEDROOM, NOWHERE);
        assert_eq!(after(&[by_hand, news(BOTH, NOWHERE, BEDROOM)]), None, "the rest came with the answer of the peer");
    }

    #[test]
    fn an_edit_of_the_table_neither_starts_nor_ends_a_night() {
        let bedroom_alone = news(BEDROOM, HALL, NOWHERE);
        assert_eq!(after(&[bedroom_alone, news(BEDROOM, NOWHERE, NOWHERE)]), None, "the hall is deleted");
        assert_eq!(after(&[news(BEDROOM, NOWHERE, NOWHERE), news(BEDROOM, HALL, NOWHERE)]), None, "the hall is made");
        assert_eq!(after(&[news(BEDROOM, NOWHERE, NOWHERE), news(NOWHERE, NOWHERE, NOWHERE)]), None, "the last room is deleted");
        let made_with_a_sleeper = after(&[news(BEDROOM, NOWHERE, NOWHERE), news(BOTH, ATTIC, NOWHERE)]);
        assert_eq!(made_with_a_sleeper, turned(HALL, NOWHERE, None), "the attic is made while the hall goes to sleep");
    }

    #[test]
    fn a_night_names_who_turned_it() {
        let by = |by| match NightEdges::default().turned(&news(HALL, NOWHERE, NOWHERE), by) {
            Some(EngineInput::NightTurned { origin, .. }) => origin,
            other => panic!("{other:?}"),
        };
        assert_eq!(by((Origin::Rooms, rules_echo_correlation(3))), ChangeOrigin::Rule { depth: 3 });
        assert_eq!(by((Origin::Rooms, CORRELATION_NONE)), ChangeOrigin::of(RuntimeSource::Rooms, CORRELATION_NONE));
        assert_eq!(by((Origin::Mqtt, CORRELATION_NONE)), ChangeOrigin::of(RuntimeSource::Mqtt, CORRELATION_NONE));
    }
}
