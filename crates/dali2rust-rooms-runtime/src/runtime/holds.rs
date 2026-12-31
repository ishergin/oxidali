use std::collections::VecDeque;

use dali2rust_contracts::msg::{DimDirection, KeyAddress};
use dali2rust_domain::rooms::RoomTarget;

const FRAME_MS: u64 = 30;
const LONGER_THAN_ANY_REPEAT_MS: u64 = 2_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dim {
    pub(crate) room: u8,
    pub(crate) target: RoomTarget,
    pub(crate) direction: DimDirection,
}

#[derive(Debug)]
struct Hold {
    key: KeyAddress,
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
    pub(crate) fn begin(&mut self, key: KeyAddress, is_lit: bool, now_ms: u64) {
        let before = self.keys.iter().position(|hold| hold.key == key).map(|at| self.keys.swap_remove(at).direction);
        let direction = if is_lit && before == Some(DimDirection::Up) { DimDirection::Down } else { DimDirection::Up };
        self.keys.push(Hold { key, direction, again_at_ms: now_ms, is_over_at_ms: now_ms + LONGER_THAN_ANY_REPEAT_MS });
    }

    pub(crate) fn is_held(&mut self, key: &KeyAddress, now_ms: u64) -> bool {
        let Some(hold) = self.keys.iter_mut().find(|hold| hold.key == *key && hold.is_over_at_ms > now_ms) else { return false };
        hold.is_over_at_ms = now_ms + LONGER_THAN_ANY_REPEAT_MS;
        true
    }

    pub(crate) fn let_go(&mut self, key: &KeyAddress) {
        for hold in self.keys.iter_mut().filter(|hold| hold.key == *key) {
            hold.is_over_at_ms = 0;
        }
    }

    pub(crate) fn dim(&mut self, key: &KeyAddress, room: u8, targets: &[RoomTarget], now_ms: u64) {
        let Some(hold) = self.keys.iter_mut().find(|hold| hold.key == *key && hold.again_at_ms <= now_ms) else { return };
        let direction = hold.direction;
        hold.again_at_ms = now_ms + FRAME_MS * targets.len() as u64;
        self.left.extend(targets.iter().map(|target| Dim { room, target: *target, direction }));
    }

    pub(crate) fn stop(&mut self, room: u8) {
        self.left.retain(|dim| dim.room != room);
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

    fn dimmed(holds: &mut Holds, key: &KeyAddress, now_ms: u64) -> Vec<DimDirection> {
        holds.dim(key, HALL, &TARGETS, now_ms);
        std::iter::from_fn(|| holds.next()).map(|dim| dim.direction).collect()
    }

    #[test]
    fn each_hold_turns_the_direction_of_its_own_key_and_the_dark_goes_up() {
        let mut holds = Holds::default();
        let mut begun = |instance, is_lit| {
            holds.begin(key(instance), is_lit, NOW);
            dimmed(&mut holds, &key(instance), NOW)
        };
        assert_eq!(begun(1, true), [DimDirection::Up; 2]);
        assert_eq!(begun(1, true), [DimDirection::Down; 2]);
        assert_eq!(begun(2, true), [DimDirection::Up; 2], "another key has a direction of its own");
        assert_eq!(begun(1, true), [DimDirection::Up; 2]);
        assert_eq!(begun(1, false), [DimDirection::Up; 2]);
    }

    #[test]
    fn a_repeat_waits_until_the_line_has_carried_the_one_before_it() {
        let mut holds = Holds::default();
        holds.begin(key(1), true, NOW);
        assert_eq!(dimmed(&mut holds, &key(1), NOW).len(), 2);
        assert_eq!(dimmed(&mut holds, &key(1), NOW + 59), []);
        assert_eq!(dimmed(&mut holds, &key(1), NOW + 60).len(), 2);
        assert_eq!(dimmed(&mut holds, &key(2), NOW + 60), [], "a key nobody holds");
    }

    #[test]
    fn a_key_let_go_is_not_held_and_keeps_its_direction_for_the_next_time() {
        let mut holds = Holds::default();
        assert!(!holds.is_held(&key(1), NOW));
        holds.begin(key(1), true, NOW);
        holds.begin(key(2), true, NOW);
        holds.let_go(&key(1));
        assert_eq!((holds.is_held(&key(1), NOW), holds.is_held(&key(2), NOW)), (false, true));
        holds.begin(key(1), true, NOW);
        assert!(holds.is_held(&key(1), NOW));
        assert_eq!(dimmed(&mut holds, &key(1), NOW), [DimDirection::Down; 2]);
    }

    #[test]
    fn a_hold_whose_end_was_never_heard_is_over_when_its_repeats_stop() {
        const REPEAT: u64 = LONGER_THAN_ANY_REPEAT_MS - 1;
        let mut holds = Holds::default();
        holds.begin(key(1), true, NOW);
        assert!(holds.is_held(&key(1), NOW + REPEAT));
        assert!(holds.is_held(&key(1), NOW + 2 * REPEAT), "each repeat goes on holding");
        assert!(!holds.is_held(&key(1), NOW + 3 * REPEAT + 1));
    }

    #[test]
    fn a_room_that_stops_leaves_the_steps_of_the_others() {
        let mut holds = Holds::default();
        holds.begin(key(1), true, NOW);
        holds.begin(key(2), true, NOW);
        holds.dim(&key(1), HALL, &TARGETS, NOW);
        holds.dim(&key(2), BATH, &TARGETS[..1], NOW);
        holds.stop(HALL);
        assert!(!holds.is_idle());
        assert_eq!(holds.next(), Some(Dim { room: BATH, target: TARGETS[0], direction: DimDirection::Up }));
        assert!(holds.is_idle());
    }
}
