use std::collections::VecDeque;

use dali2rust_domain::rooms::{Brightness, Column, LampSet, RoomLamp, RoomTarget, TimedCommand};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    On,
    Off,
    OffInAnyCase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Walk {
    pub(crate) way: Way,
    pub(crate) column: Option<Column>,
    pub(crate) cause: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) room: u8,
    pub(crate) target: RoomTarget,
    pub(crate) level: Option<Brightness>,
    pub(crate) cause: Option<u64>,
}

#[derive(Debug)]
struct Pass {
    room: u8,
    walk: Walk,
    began_ms: u64,
    left: VecDeque<TimedCommand>,
    lost_a_step: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Passes {
    own: Vec<Pass>,
    with_others: VecDeque<(RoomTarget, Step)>,
}

impl Walk {
    pub(crate) const fn of(way: Way, cause: Option<u64>) -> Self {
        Self { way, column: None, cause }
    }
}

impl Passes {
    pub(crate) fn begin(&mut self, room: u8, walk: Walk, commands: Vec<TimedCommand>, now_ms: u64) {
        self.stop(room);
        if !commands.is_empty() {
            self.own.push(Pass { room, walk, began_ms: now_ms, left: commands.into(), lost_a_step: false });
        }
    }

    pub(crate) fn join(&mut self, row: RoomTarget, steps: impl Iterator<Item = Step>) {
        self.with_others.extend(steps.map(|step| (row, step)));
    }

    pub(crate) fn stop(&mut self, room: u8) {
        self.own.retain(|pass| pass.room != room);
    }

    pub(crate) fn stop_lighting(&mut self) {
        self.own.retain(|pass| pass.walk.way != Way::On);
    }

    pub(crate) fn stop_all(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn light_only_what_others_ask_for(&mut self, is_asked_for: impl Fn(u8, RoomTarget) -> bool) {
        self.with_others.retain(|(row, step)| step.level.is_none() || is_asked_for(step.room, *row));
    }

    pub(crate) fn leave_lit(&mut self, room: u8, targets: &[RoomTarget]) {
        for pass in self.own.iter_mut().filter(|pass| pass.room == room) {
            let steps = pass.left.len();
            pass.left.retain(|command| command.level.is_some() || !targets.contains(&command.target));
            pass.lost_a_step |= pass.left.len() < steps;
        }
        self.own.retain(|pass| !pass.left.is_empty());
    }

    pub(crate) fn leave_to_a_hand(&mut self, touched: &LampSet, lit_by: impl Fn(RoomTarget) -> LampSet) {
        let left_of = |target| Some(lit_by(target)).filter(|lamps| !lamps.and(touched).is_empty()).map(|lamps| lamps.without(touched));
        for pass in &mut self.own {
            pass.lost_a_step |= take_out(&mut pass.left, |command| &mut command.target, left_of);
        }
        self.own.retain(|pass| !pass.left.is_empty());
        take_out(&mut self.with_others, |(_, step)| &mut step.target, left_of);
    }

    pub(crate) fn goes_on(&self, room: u8, walk: Walk) -> bool {
        let is_the_same = |pass: &Pass| (pass.walk.way, pass.walk.column) == (walk.way, walk.column);
        self.of(room).is_some_and(is_the_same) && !self.lost_a_step(room)
    }

    fn lost_a_step(&self, room: u8) -> bool {
        self.of(room).is_some_and(|pass| pass.lost_a_step)
    }

    pub(crate) fn keep(&mut self, is_as_before: impl Fn(u8) -> bool) {
        self.own.retain(|pass| is_as_before(pass.room));
    }

    pub(crate) fn running(&self, room: u8) -> Option<Way> {
        self.of(room).map(|pass| pass.walk.way)
    }

    fn of(&self, room: u8) -> Option<&Pass> {
        self.own.iter().find(|pass| pass.room == room)
    }

    pub(crate) fn hurry(&mut self, room: u8) {
        for command in self.own.iter_mut().filter(|pass| pass.room == room).flat_map(|pass| &mut pass.left) {
            command.after_ms = 0;
        }
    }

    pub(crate) fn next_at_ms(&self) -> Option<u64> {
        if self.with_others.is_empty() { self.own.iter().filter_map(Pass::next_at_ms).min() } else { Some(0) }
    }

    fn first_due_of_its_own(&self, now_ms: u64) -> Option<usize> {
        let due = self.own.iter().enumerate().filter(|(_, pass)| pass.next_at_ms().is_some_and(|at_ms| at_ms <= now_ms));
        due.min_by_key(|(_, pass)| pass.next_at_ms()).map(|(at, _)| at)
    }

    pub(crate) fn first_due(&self, now_ms: u64) -> Option<Step> {
        let of_its_own = || self.own[self.first_due_of_its_own(now_ms)?].first();
        self.with_others.front().map(|(_, step)| *step).or_else(of_its_own)
    }

    pub(crate) fn the_first_is_told(&mut self, now_ms: u64, lamp_by_lamp: &[(RoomLamp, u8)]) {
        let apart = || lamp_by_lamp.iter().rev().map(|(lamp, level)| (RoomTarget::from(*lamp), Some(Brightness::Level(*level))));
        if let Some((row, step)) = self.with_others.pop_front() {
            return apart().for_each(|(target, level)| self.with_others.push_front((row, Step { target, level, ..step })));
        }
        let Some(at) = self.first_due_of_its_own(now_ms) else { return };
        let left = &mut self.own[at].left;
        if let Some(command) = left.pop_front() {
            apart().for_each(|(target, level)| left.push_front(TimedCommand { target, level, ..command }));
        }
        self.own.retain(|pass| !pass.left.is_empty());
    }
}

fn take_out<S: Copy>(steps: &mut VecDeque<S>, target_of: impl Fn(&mut S) -> &mut RoomTarget, left_of: impl Fn(RoomTarget) -> Option<LampSet>) -> bool {
    let mut is_touched = false;
    for mut step in std::mem::take(steps) {
        let Some(left) = left_of(*target_of(&mut step)) else {
            steps.push_back(step);
            continue;
        };
        is_touched = true;
        for lamp in left.iter() {
            *target_of(&mut step) = lamp.into();
            steps.push_back(step);
        }
    }
    is_touched
}

impl Pass {
    fn next_at_ms(&self) -> Option<u64> {
        self.left.front().map(|command| self.began_ms + u64::from(command.after_ms))
    }

    fn first(&self) -> Option<Step> {
        let TimedCommand { target, level, .. } = *self.left.front()?;
        Some(Step { room: self.room, target, level, cause: self.walk.cause })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALL: u8 = 1;
    const BATH: u8 = 2;
    const START: u64 = 5_000;
    const ON: Walk = Walk::of(Way::On, None);
    const OFF: Walk = Walk::of(Way::Off, None);

    const fn lamp(id: u8) -> RoomTarget {
        RoomTarget::Lamp { adapter_id: 0, id }
    }

    fn lit(steps: &[(u32, u8)]) -> Vec<TimedCommand> {
        steps.iter().map(|(after_ms, id)| TimedCommand { after_ms: *after_ms, target: lamp(*id), level: Some(Brightness::Level(100)) }).collect()
    }

    fn drained(passes: &mut Passes, now_ms: u64) -> Vec<(u8, RoomTarget)> {
        let told = || passes.first_due(now_ms).inspect(|_| passes.the_first_is_told(now_ms, &[]));
        std::iter::from_fn(told).map(|step| (step.room, step.target)).collect()
    }

    #[test]
    fn a_step_is_due_at_its_own_time_and_the_pass_ends_with_the_last() {
        let mut passes = Passes::default();
        passes.begin(HALL, ON, lit(&[(0, 1), (1_000, 2)]), START);
        assert_eq!(drained(&mut passes, START), [(HALL, lamp(1))]);
        assert_eq!((passes.next_at_ms(), passes.running(HALL)), (Some(START + 1_000), Some(Way::On)));
        assert_eq!(drained(&mut passes, START + 999), []);
        assert_eq!(drained(&mut passes, START + 1_000), [(HALL, lamp(2))]);
        assert_eq!((passes.next_at_ms(), passes.running(HALL)), (None, None));
    }

    #[test]
    fn overdue_steps_of_two_rooms_come_in_the_order_of_their_times() {
        let mut passes = Passes::default();
        passes.begin(HALL, ON, lit(&[(0, 1), (1_000, 2)]), START);
        passes.begin(BATH, ON, lit(&[(0, 8), (300, 9)]), START + 200);
        let expected = [(HALL, lamp(1)), (BATH, lamp(8)), (BATH, lamp(9)), (HALL, lamp(2))];
        assert_eq!(drained(&mut passes, START + 60_000), expected);
    }

    #[test]
    fn a_new_pass_of_a_room_takes_the_place_of_the_old_one_alone() {
        let mut passes = Passes::default();
        passes.begin(HALL, ON, lit(&[(0, 1), (1_000, 2)]), START);
        passes.begin(BATH, ON, lit(&[(1_000, 9)]), START);
        passes.begin(HALL, OFF, lit(&[(0, 1)]), START);
        assert_eq!(passes.running(HALL), Some(Way::Off));
        assert_eq!(drained(&mut passes, START + 1_000), [(HALL, lamp(1)), (BATH, lamp(9))]);
        passes.begin(BATH, ON, lit(&[(0, 9)]), START);
        passes.begin(BATH, ON, Vec::new(), START);
        assert_eq!(passes.running(BATH), None, "nothing to do is not a pass");
    }

    #[test]
    fn a_house_that_goes_dark_stops_only_what_lights_it() {
        let mut passes = Passes::default();
        passes.begin(HALL, ON, lit(&[(0, 1)]), START);
        passes.begin(BATH, OFF, lit(&[(0, 9)]), START);
        passes.stop_lighting();
        assert_eq!(drained(&mut passes, START), [(BATH, lamp(9))]);
    }

    #[test]
    fn a_pass_that_puts_out_leaves_a_light_asked_for_anew_and_says_so() {
        let mut passes = Passes::default();
        let out = |id| TimedCommand { after_ms: 0, target: lamp(id), level: None };
        passes.begin(HALL, OFF, vec![out(1), out(2)], START);
        passes.leave_lit(HALL, &[lamp(9)]);
        assert!(!passes.lost_a_step(HALL), "a light of another pass");
        passes.leave_lit(HALL, &[lamp(1)]);
        assert!(passes.lost_a_step(HALL));
        assert_eq!(drained(&mut passes, START), [(HALL, lamp(2))]);
    }

    #[test]
    fn a_hurried_pass_is_due_whole_and_in_its_order() {
        let mut passes = Passes::default();
        passes.begin(HALL, ON, lit(&[(0, 1), (1_000, 2), (2_000, 3)]), START);
        passes.begin(BATH, ON, lit(&[(1_000, 9)]), START);
        passes.hurry(HALL);
        assert_eq!(drained(&mut passes, START), [(HALL, lamp(1)), (HALL, lamp(2)), (HALL, lamp(3))]);
        assert_eq!(passes.next_at_ms(), Some(START + 1_000));
        passes.stop(BATH);
        assert_eq!(passes.next_at_ms(), None);
    }
}
