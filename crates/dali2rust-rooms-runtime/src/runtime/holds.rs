use std::collections::VecDeque;

use dali2rust_contracts::msg::{DimDirection, KeyAddress, RoomVerb};
use dali2rust_domain::rooms::RoomTarget;

const FRAME_MS: u64 = 30;
const LONGER_THAN_ANY_REPEAT_MS: u64 = 2_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DimStep {
    By(DimDirection),
    OutOfTheDark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dim {
    pub(crate) room: u8,
    pub(crate) target: RoomTarget,
    pub(crate) step: DimStep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Repeat {
    Held,
    PutAside,
    NotHeld,
}

#[derive(Debug)]
struct Hold {
    key: KeyAddress,
    room: u8,
    verb: RoomVerb,
    is_put_aside: bool,
    direction: DimDirection,
    again_at_ms: u64,
    is_over_at_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Holds {
    keys: Vec<Hold>,
    left: VecDeque<Dim>,
}

impl Holds {
    pub(crate) fn begin(&mut self, (key, room): (KeyAddress, u8), verb: RoomVerb, is_lit: bool, now_ms: u64) {
        let before = self.keys.iter().position(|hold| hold.key == key).map(|at| self.keys.swap_remove(at).direction);
        let direction = match verb {
            RoomVerb::DimUp => DimDirection::Up,
            RoomVerb::DimDown => DimDirection::Down,
            _ if is_lit && before == Some(DimDirection::Up) => DimDirection::Down,
            _ => DimDirection::Up,
        };
        self.leave_only_the_lighting(room, is_lit);
        self.set_aside(room);
        let is_over_at_ms = now_ms + LONGER_THAN_ANY_REPEAT_MS;
        self.keys.push(Hold { key, room, verb, is_put_aside: false, direction, again_at_ms: now_ms, is_over_at_ms });
    }

    fn leave_only_the_lighting(&mut self, room: u8, is_lit: bool) {
        self.left.retain(|dim| dim.room != room || is_lit && dim.step == DimStep::OutOfTheDark);
    }

    pub(crate) fn put_aside(&mut self, room: u8) {
        self.left.retain(|dim| dim.room != room);
        self.set_aside(room);
    }

    pub(crate) fn put_all_aside(&mut self) {
        self.left.clear();
        self.keys.iter_mut().for_each(|hold| hold.is_put_aside = true);
    }

    fn set_aside(&mut self, room: u8) {
        for hold in self.keys.iter_mut().filter(|hold| hold.room == room) {
            hold.is_put_aside = true;
        }
    }

    pub(crate) fn repeat(&mut self, (key, room): (&KeyAddress, u8), verb: RoomVerb, now_ms: u64) -> Repeat {
        let is_the_same = |hold: &&mut Hold| hold.key == *key && (hold.room, hold.verb) == (room, verb) && hold.is_over_at_ms > now_ms;
        let Some(hold) = self.keys.iter_mut().find(is_the_same) else { return Repeat::NotHeld };
        hold.is_over_at_ms = now_ms + LONGER_THAN_ANY_REPEAT_MS;
        if hold.is_put_aside { Repeat::PutAside } else { Repeat::Held }
    }

    pub(crate) fn let_go(&mut self, key: &KeyAddress) {
        for hold in self.keys.iter_mut().filter(|hold| hold.key == *key) {
            hold.is_over_at_ms = 0;
        }
    }

    pub(crate) fn dim(&mut self, key: &KeyAddress, targets: &[RoomTarget], now_ms: u64) {
        let Some(hold) = self.keys.iter().find(|hold| hold.key == *key && hold.again_at_ms <= now_ms) else { return };
        self.tell(key, DimStep::By(hold.direction), targets, now_ms);
    }

    pub(crate) fn tell(&mut self, key: &KeyAddress, step: DimStep, targets: &[RoomTarget], now_ms: u64) {
        let Some(hold) = self.keys.iter_mut().find(|hold| hold.key == *key) else { return };
        hold.again_at_ms = now_ms + FRAME_MS * targets.len() as u64;
        let room = hold.room;
        self.left.extend(targets.iter().map(|target| Dim { room, target: *target, step }));
    }

    pub(crate) fn stop_all(&mut self) {
        self.left.clear();
    }

    pub(crate) fn keep(&mut self, is_as_before: impl Fn(u8) -> bool) {
        self.left.retain(|dim| is_as_before(dim.room));
    }

    pub(crate) fn next(&mut self) -> Option<Dim> {
        self.left.pop_front()
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.left.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALL: u8 = 1;
    const BATH: u8 = 2;
    const NOW: u64 = 1_000;
    const TARGETS: [RoomTarget; 2] = [RoomTarget::Lamp { adapter_id: 0, id: 1 }, RoomTarget::Channel(4)];

    const fn key(instance_number: u8) -> KeyAddress {
        KeyAddress { registry_adapter_id: 0, short_address: 5, instance_number, gesture: 11 }
    }

    fn begun(holds: &mut Holds, instance: u8, verb: RoomVerb, is_lit: bool) {
        holds.begin((key(instance), instance), verb, is_lit, NOW);
    }

    fn dimmed(holds: &mut Holds, key: &KeyAddress, now_ms: u64) -> Vec<DimDirection> {
        holds.dim(key, &TARGETS, now_ms);
        let ways = std::iter::from_fn(|| holds.next()).map(|dim| match dim.step {
            DimStep::By(direction) => direction,
            DimStep::OutOfTheDark => panic!("told of a lit room"),
        });
        ways.collect()
    }

    #[test]
    fn each_hold_turns_the_direction_of_its_own_key_and_the_dark_goes_up() {
        let mut holds = Holds::default();
        let mut hold = |instance, is_lit| {
            begun(&mut holds, instance, RoomVerb::DimAlternate, is_lit);
            dimmed(&mut holds, &key(instance), NOW)
        };
        assert_eq!(hold(1, true), [DimDirection::Up; 2]);
        assert_eq!(hold(1, true), [DimDirection::Down; 2]);
        assert_eq!(hold(2, true), [DimDirection::Up; 2], "another key has a direction of its own");
        assert_eq!(hold(1, true), [DimDirection::Up; 2]);
        assert_eq!(hold(1, false), [DimDirection::Up; 2]);
    }

    #[test]
    fn a_key_of_one_way_goes_that_way_each_time() {
        let mut holds = Holds::default();
        for (verb, way) in [(RoomVerb::DimUp, DimDirection::Up), (RoomVerb::DimDown, DimDirection::Down)] {
            for is_lit in [true, true, false] {
                begun(&mut holds, 1, verb, is_lit);
                assert_eq!(dimmed(&mut holds, &key(1), NOW), [way; 2]);
            }
        }
    }

    #[test]
    fn the_key_held_later_takes_the_room_and_the_other_room_goes_on() {
        let mut holds = Holds::default();
        for (instance, room) in [(1, HALL), (3, BATH), (2, HALL)] {
            holds.begin((key(instance), room), RoomVerb::DimUp, true, NOW);
            holds.dim(&key(instance), &TARGETS[..1], NOW);
        }
        assert_eq!([holds.next(), holds.next(), holds.next()].map(|dim| dim.map(|dim| dim.room)), [Some(BATH), Some(HALL), None]);
        let repeats = |holds: &mut Holds, at_ms| [(1, HALL), (2, HALL), (3, BATH)].map(|(instance, room)| holds.repeat((&key(instance), room), RoomVerb::DimUp, at_ms));
        assert_eq!(repeats(&mut holds, NOW), [Repeat::PutAside, Repeat::Held, Repeat::Held]);
        holds.let_go(&key(2));
        assert_eq!(repeats(&mut holds, NOW), [Repeat::PutAside, Repeat::NotHeld, Repeat::Held]);
        holds.begin((key(1), HALL), RoomVerb::DimUp, true, NOW);
        assert_eq!(repeats(&mut holds, NOW), [Repeat::Held, Repeat::NotHeld, Repeat::Held], "held anew");
        holds.put_aside(BATH);
        assert_eq!(repeats(&mut holds, NOW), [Repeat::Held, Repeat::NotHeld, Repeat::PutAside]);
    }

    #[test]
    fn a_key_given_another_room_or_another_way_while_it_is_held_begins_anew() {
        let mut holds = Holds::default();
        holds.begin((key(1), HALL), RoomVerb::DimUp, true, NOW);
        let mut repeat = |room, verb| holds.repeat((&key(1), room), verb, NOW);
        assert_eq!(repeat(BATH, RoomVerb::DimUp), Repeat::NotHeld);
        assert_eq!(repeat(HALL, RoomVerb::DimDown), Repeat::NotHeld);
        assert_eq!(repeat(HALL, RoomVerb::DimUp), Repeat::Held);
    }

    #[test]
    fn the_next_key_held_leaves_a_lit_room_the_lighting_that_waits_and_nothing_else() {
        let waits = |is_lit| {
            let mut holds = Holds::default();
            holds.begin((key(1), HALL), RoomVerb::DimUp, false, NOW);
            holds.tell(&key(1), DimStep::OutOfTheDark, &TARGETS[..1], NOW);
            holds.tell(&key(1), DimStep::By(DimDirection::Up), &TARGETS[1..], NOW);
            holds.begin((key(2), HALL), RoomVerb::DimDown, is_lit, NOW);
            std::iter::from_fn(|| holds.next()).map(|dim| dim.step).collect::<Vec<_>>()
        };
        assert_eq!(waits(true), [DimStep::OutOfTheDark]);
        assert_eq!(waits(false), []);
    }

    #[test]
    fn a_repeat_waits_until_the_line_has_carried_the_one_before_it() {
        let mut holds = Holds::default();
        begun(&mut holds, 1, RoomVerb::DimAlternate, true);
        assert_eq!(dimmed(&mut holds, &key(1), NOW).len(), 2);
        assert_eq!(dimmed(&mut holds, &key(1), NOW + 59), []);
        assert_eq!(dimmed(&mut holds, &key(1), NOW + 60).len(), 2);
        assert_eq!(dimmed(&mut holds, &key(2), NOW + 60), [], "a key nobody holds");
        holds.tell(&key(1), DimStep::OutOfTheDark, &TARGETS, NOW + 120);
        assert_eq!(std::iter::from_fn(|| holds.next()).map(|dim| (dim.room, dim.step)).collect::<Vec<_>>(), [(HALL, DimStep::OutOfTheDark); 2]);
        assert_eq!(dimmed(&mut holds, &key(1), NOW + 179), []);
    }

    #[test]
    fn a_key_let_go_is_not_held_and_keeps_its_direction_for_the_next_time() {
        let mut holds = Holds::default();
        let repeat = |holds: &mut Holds, instance| holds.repeat((&key(instance), instance), RoomVerb::DimAlternate, NOW);
        assert_eq!(repeat(&mut holds, 1), Repeat::NotHeld);
        begun(&mut holds, 1, RoomVerb::DimAlternate, true);
        begun(&mut holds, 2, RoomVerb::DimAlternate, true);
        holds.let_go(&key(1));
        assert_eq!([1, 2].map(|instance| repeat(&mut holds, instance)), [Repeat::NotHeld, Repeat::Held]);
        begun(&mut holds, 1, RoomVerb::DimAlternate, true);
        assert_eq!(repeat(&mut holds, 1), Repeat::Held);
        assert_eq!(dimmed(&mut holds, &key(1), NOW), [DimDirection::Down; 2]);
    }

    #[test]
    fn a_hold_whose_end_was_never_heard_is_over_when_its_repeats_stop() {
        const REPEAT: u64 = LONGER_THAN_ANY_REPEAT_MS - 1;
        let mut holds = Holds::default();
        begun(&mut holds, 1, RoomVerb::DimAlternate, true);
        let mut repeat = |at_ms| holds.repeat((&key(1), HALL), RoomVerb::DimAlternate, at_ms);
        assert_eq!(repeat(NOW + REPEAT), Repeat::Held);
        assert_eq!(repeat(NOW + 2 * REPEAT), Repeat::Held, "each repeat goes on holding");
        assert_eq!(repeat(NOW + 3 * REPEAT + 1), Repeat::NotHeld);
    }

    #[test]
    fn all_the_holds_put_aside_say_nothing_until_they_are_let_go() {
        let mut holds = Holds::default();
        begun(&mut holds, 1, RoomVerb::DimUp, true);
        holds.dim(&key(1), &TARGETS, NOW);
        holds.put_all_aside();
        assert!(holds.is_idle());
        assert_eq!(holds.repeat((&key(1), HALL), RoomVerb::DimUp, NOW + 1), Repeat::PutAside);
    }

    #[test]
    fn a_room_that_stops_leaves_the_steps_of_the_others() {
        let mut holds = Holds::default();
        for (instance, room, targets) in [(1, HALL, &TARGETS[..]), (2, BATH, &TARGETS[..1])] {
            holds.begin((key(instance), room), RoomVerb::DimAlternate, true, NOW);
            holds.dim(&key(instance), targets, NOW);
        }
        holds.put_aside(HALL);
        assert!(!holds.is_idle());
        assert_eq!(holds.next(), Some(Dim { room: BATH, target: TARGETS[0], step: DimStep::By(DimDirection::Up) }));
        assert!(holds.is_idle());
    }
}
