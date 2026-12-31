use std::collections::VecDeque;

use dali2rust_domain::rooms::{Brightness, RoomTarget, TimedCommand};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    On,
    Off,
    OffInAnyCase,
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
    way: Way,
    cause: Option<u64>,
    began_ms: u64,
    left: VecDeque<TimedCommand>,
    lost_a_step: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Passes(Vec<Pass>);

impl Passes {
    pub(crate) fn begin(&mut self, room: u8, (way, cause): (Way, Option<u64>), commands: Vec<TimedCommand>, now_ms: u64) {
        self.stop(room);
        if !commands.is_empty() {
            self.0.push(Pass { room, way, cause, began_ms: now_ms, left: commands.into(), lost_a_step: false });
        }
    }

    pub(crate) fn stop(&mut self, room: u8) {
        self.0.retain(|pass| pass.room != room);
    }

    pub(crate) fn stop_lighting(&mut self) {
        self.0.retain(|pass| pass.way != Way::On);
    }

    pub(crate) fn stop_all(&mut self) {
        self.0.clear();
    }

    pub(crate) fn leave_lit(&mut self, room: u8, targets: &[RoomTarget]) {
        for pass in self.0.iter_mut().filter(|pass| pass.room == room) {
            let steps = pass.left.len();
            pass.left.retain(|command| command.level.is_some() || !targets.contains(&command.target));
            pass.lost_a_step |= pass.left.len() < steps;
        }
        self.0.retain(|pass| !pass.left.is_empty());
    }

    pub(crate) fn lost_a_step(&self, room: u8) -> bool {
        self.0.iter().any(|pass| pass.room == room && pass.lost_a_step)
    }

    pub(crate) fn keep(&mut self, is_as_before: impl Fn(u8) -> bool) {
        self.0.retain(|pass| is_as_before(pass.room));
    }

    pub(crate) fn running(&self, room: u8) -> Option<Way> {
        self.0.iter().find(|pass| pass.room == room).map(|pass| pass.way)
    }

    pub(crate) fn hurry(&mut self, room: u8) {
        for command in self.0.iter_mut().filter(|pass| pass.room == room).flat_map(|pass| &mut pass.left) {
            command.after_ms = 0;
        }
    }

    pub(crate) fn next_at_ms(&self) -> Option<u64> {
        self.0.iter().filter_map(Pass::next_at_ms).min()
    }

    pub(crate) fn due(&mut self, now_ms: u64) -> Option<Step> {
        let first = self.0.iter_mut().filter(|pass| pass.next_at_ms().is_some_and(|at_ms| at_ms <= now_ms));
        let pass = first.min_by_key(|pass| pass.next_at_ms())?;
        let (room, cause) = (pass.room, pass.cause);
        let step = pass.left.pop_front().map(|command| Step { room, target: command.target, level: command.level, cause });
        self.0.retain(|pass| !pass.left.is_empty());
        step
    }
}

impl Pass {
    fn next_at_ms(&self) -> Option<u64> {
        self.left.front().map(|command| self.began_ms + u64::from(command.after_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALL: u8 = 1;
    const BATH: u8 = 2;
    const START: u64 = 5_000;
    const ON: (Way, Option<u64>) = (Way::On, None);
    const OFF: (Way, Option<u64>) = (Way::Off, None);

    const fn lamp(id: u8) -> RoomTarget {
        RoomTarget::Lamp { adapter_id: 0, id }
    }

    fn lit(steps: &[(u32, u8)]) -> Vec<TimedCommand> {
        steps.iter().map(|(after_ms, id)| TimedCommand { after_ms: *after_ms, target: lamp(*id), level: Some(Brightness::Level(100)) }).collect()
    }

    fn drained(passes: &mut Passes, now_ms: u64) -> Vec<(u8, RoomTarget)> {
        std::iter::from_fn(|| passes.due(now_ms)).map(|step| (step.room, step.target)).collect()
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
