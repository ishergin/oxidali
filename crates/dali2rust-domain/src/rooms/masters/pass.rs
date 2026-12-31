use std::collections::VecDeque;

use super::{Act, Stage, Stages, Turn};
use crate::rooms::night::Begun;

const NOBODY: u8 = 0;

#[derive(Clone, Debug)]
pub struct MasterPass {
    pub master: u8,
    pub is_going_dark: bool,
    pub in_any_case: bool,
    is_turning_back: bool,
    pub begun: Begun,
    stages: Stages,
    began_ms: u64,
    left: VecDeque<Turn>,
    put_out: Vec<usize>,
    taken_over: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub stage: Stage,
    pub act: Act,
    pub is_put_out_now: bool,
    pub was_put_out: bool,
}

impl MasterPass {
    #[must_use]
    pub fn going_dark(master: u8, stages: Stages, (turns, in_any_case): (Vec<Turn>, bool), now_ms: u64) -> Self {
        Self { is_going_dark: true, in_any_case, ..Self::lighting(master, stages, turns, now_ms) }
    }

    #[must_use]
    pub fn lighting(master: u8, stages: Stages, turns: Vec<Turn>, now_ms: u64) -> Self {
        let (left, put_out, begun) = (turns.into(), Vec::new(), Begun::default());
        Self { master, is_going_dark: false, in_any_case: false, is_turning_back: false, begun, stages, began_ms: now_ms, left, put_out, taken_over: Vec::new() }
    }

    pub fn takes_over(&mut self, was_on_the_way: impl Fn(&Stage) -> bool) {
        self.taken_over = (0..self.stages.0.len()).filter(|at| was_on_the_way(&self.stages.0[*at])).collect();
    }

    #[must_use]
    pub fn turned_back(self, act_of_a_taken: impl Fn(&Stage) -> Option<Act>, now_ms: u64) -> Self {
        let act = |at: &usize| match self.put_out.contains(at) {
            true => Some(Act::Back),
            false => self.taken_over.contains(at).then(|| act_of_a_taken(&self.stages.0[*at])).flatten(),
        };
        let moved: Vec<(usize, Act)> = (0..self.stages.0.len()).filter_map(|at| Some((at, act(&at)?))).collect();
        let turns = self.stages.back_in_turn(&moved);
        Self { is_turning_back: true, put_out: self.put_out, ..Self::lighting(self.master, self.stages, turns, now_ms) }
    }

    pub fn stages_it_moves(&self) -> impl Iterator<Item = &Stage> {
        let moves = |(at, stage): &(usize, &Stage)| match (self.is_turning_back, self.is_going_dark) {
            (true, _) => self.left.iter().any(|turn| turn.stage == *at),
            (false, true) => stage.is_put_out_by_its_master(),
            (false, false) => stage.is_lit_by_its_master(),
        };
        self.stages.iter().enumerate().filter(moves).map(|(_, stage)| stage)
    }

    pub fn stages_on_the_way(&self) -> impl Iterator<Item = &Stage> {
        let is_on_the_way = |turn: &&Turn| !self.is_going_dark || self.is_moved_already(turn.stage);
        self.left.iter().filter(is_on_the_way).map(|turn| &self.stages.0[turn.stage])
    }

    fn is_moved_already(&self, stage: usize) -> bool {
        self.put_out.contains(&stage) || self.taken_over.contains(&stage)
    }

    #[must_use]
    pub fn is_over(&self) -> bool {
        self.left.is_empty()
    }

    #[must_use]
    pub fn next_at_ms(&self) -> Option<u64> {
        self.left.front().map(|turn| self.began_ms + u64::from(turn.after_ms))
    }

    pub fn due(&mut self, now_ms: u64) -> Option<Due> {
        self.next_at_ms().filter(|at_ms| *at_ms <= now_ms)?;
        let Turn { stage, act, .. } = self.left.pop_front()?;
        let was_put_out = self.put_out.contains(&stage);
        let is_put_out_now = matches!(act, Act::Out | Act::NightLight) && !was_put_out;
        if is_put_out_now {
            self.put_out.push(stage);
        }
        Some(Due { stage: self.stages.0[stage].clone(), act, is_put_out_now, was_put_out })
    }

    pub fn only_ends_the_night_lights(&mut self) {
        self.master = NOBODY;
        let left = std::mem::take(&mut self.left);
        self.left = left.into_iter().filter(|turn| self.is_going_dark && self.is_moved_already(turn.stage)).collect();
    }

    pub fn leave(&mut self, is_left: impl Fn(&Stage) -> bool) {
        let stages = &self.stages.0;
        self.left.retain(|turn| !is_left(&stages[turn.stage]));
        self.put_out.retain(|stage| !is_left(&stages[*stage]));
        self.taken_over.retain(|stage| !is_left(&stages[*stage]));
    }
}
