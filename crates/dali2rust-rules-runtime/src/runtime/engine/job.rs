use std::collections::VecDeque;

use dali2rust_rules_model::limits::MAX_ACTIONS_EXPANDED;
use dali2rust_rules_model::{Action, AskedTarget, DefBlock, LightOp, Rule};

use super::cause::{Asked, Cause};
use super::steps::{flatten, FlatStep};

#[derive(Debug)]
pub(crate) struct Job {
    pub rule: String,
    pub cause: Cause,
    pub hold_hcl: bool,
    pub activation: u64,
    pub dims_from_dark: Option<bool>,
    pub overtaken: bool,
    budget_left: u32,
    steps: VecDeque<FlatStep>,
}

impl Job {
    pub fn of(rule: &Rule, cause: Cause, activation: u64, blocks: &[DefBlock]) -> Job {
        Job {
            rule: rule.name.clone(),
            cause,
            hold_hcl: rule.hold_hcl,
            activation,
            dims_from_dark: None,
            overtaken: false,
            budget_left: MAX_ACTIONS_EXPANDED as u32,
            steps: flatten(&rule.actions, blocks),
        }
    }

    pub fn with_steps(&self, steps: VecDeque<FlatStep>) -> Job {
        Job {
            rule: self.rule.clone(),
            cause: self.cause.clone(),
            hold_hcl: self.hold_hcl,
            activation: self.activation,
            dims_from_dark: None,
            overtaken: self.overtaken,
            budget_left: self.budget_left,
            steps,
        }
    }

    pub fn back_before(mut self, step: FlatStep, asked: Asked) -> Job {
        self.steps.push_front(step);
        self.budget_left += 1;
        self.dims_from_dark = None;
        self.cause.ctx.asked = Some(asked);
        self
    }

    pub fn dimmed_next(&self) -> impl Iterator<Item = AskedTarget> + '_ {
        self.steps.iter().map_while(|step| match step {
            FlatStep::Prim(Action::Light(light)) if light.op == LightOp::DimAlternate => Some(AskedTarget::Local(light.target)),
            FlatStep::Prim(Action::ClusterLight(light)) if light.op == LightOp::DimAlternate => Some(AskedTarget::Cluster(light.target)),
            _ => None,
        })
    }

    pub fn is_out_of_budget(&self) -> bool {
        self.budget_left == 0 && !self.steps.is_empty()
    }

    pub fn next_step(&mut self) -> Option<FlatStep> {
        let step = self.steps.pop_front()?;
        self.budget_left = self.budget_left.saturating_sub(1);
        Some(step)
    }

    pub fn skip_step(&mut self) {
        let with_it = match self.steps.front() {
            Some(FlatStep::Branch { then_len, else_len, .. }) => 1 + then_len + else_len,
            _ => 1,
        };
        self.take_steps(with_it);
    }

    pub fn take_steps(&mut self, count: usize) -> Vec<FlatStep> {
        let count = count.min(self.steps.len());
        self.steps.drain(..count).collect()
    }

    pub fn take_the_rest(&mut self) -> VecDeque<FlatStep> {
        std::mem::take(&mut self.steps)
    }

    pub fn put_first(&mut self, steps: Vec<FlatStep>) {
        for step in steps.into_iter().rev() {
            self.steps.push_front(step);
        }
    }

    pub fn put_last(&mut self, steps: Vec<FlatStep>) {
        self.steps.extend(steps);
    }
}
