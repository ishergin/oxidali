use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_platform::liveness::monotonic_ms;

use crate::frame::{Action, Command, Target};

use super::announce::reached;
use super::counters::{bump, ClusterCounters};
use super::execute::{ClusterExecution, Gate, Outcome, Stamp};
use super::hold::{settles, target_of};
use super::outgoing::is_relative;

#[cfg(test)]
mod tests;

pub(crate) const CONTEST_MS: u32 = 250;

pub(crate) const RECENT_COMMANDS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    order: u32,
    node: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Here(Gate),
    Already,
    ByAnother,
}

impl Way {
    const fn gate(self) -> Option<Gate> {
        match self {
            Self::Here(gate) => Some(gate),
            Self::Already => Some(Gate::Own),
            Self::ByAnother => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Landed {
    place: Place,
    command: Command,
    way: Way,
    at_ms: u32,
}

#[derive(Debug)]
struct LandingLine {
    newest: u32,
    landed: VecDeque<Landed>,
}

impl LandingLine {
    fn new() -> Self {
        Self { newest: 0, landed: VecDeque::with_capacity(RECENT_COMMANDS) }
    }

    fn next_order(&mut self) -> u32 {
        self.newest = self.newest.saturating_add(1);
        self.newest
    }

    fn hear(&mut self, order: u32) {
        self.newest = self.newest.max(order);
    }

    fn expire(&mut self, now_ms: u32) {
        self.landed.retain(|landed| !reached(now_ms, landed.at_ms.wrapping_add(CONTEST_MS)));
    }

    fn touching<'a>(&'a self, action: &'a Action) -> impl Iterator<Item = &'a Landed> {
        self.landed.iter().filter(|landed| overlap(target_of(&landed.command.action), target_of(action)))
    }

    fn newer<'a>(&'a self, place: Place, action: &'a Action) -> impl Iterator<Item = &'a Landed> {
        self.touching(action).filter(move |landed| landed.place > place)
    }

    fn overtaken(&self, place: Place, action: &Action) -> bool {
        self.newer(place, action).any(|landed| outdone(action, &landed.command.action))
    }

    fn crossed(&self, place: Place, action: &Action) -> bool {
        self.touching(action).any(|landed| landed.place.node != place.node)
    }

    fn note(&mut self, next: Landed) {
        if is_relative(&next.command.action) {
            return;
        }
        let by = &next.command.action;
        self.landed.retain(|landed| landed.place > next.place || !outdone(&landed.command.action, by));
        if self.landed.len() >= RECENT_COMMANDS {
            self.landed.pop_front();
        }
        let at = self.landed.partition_point(|landed| landed.place < next.place);
        self.landed.insert(at, next);
    }
}

fn overlap(one: Target, other: Target) -> bool {
    match (one, other) {
        (Target::Lamp(_), _) | (_, Target::Lamp(_)) => false,
        (Target::All, _) | (_, Target::All) => true,
        (Target::Channel(one), Target::Channel(other)) => one == other,
    }
}

fn outdone(earlier: &Action, by: &Action) -> bool {
    let (target, of_later) = (target_of(earlier), target_of(by));
    (of_later == target || of_later == Target::All) && settles(by, earlier)
}

pub(crate) struct CommandLanding {
    line: Mutex<LandingLine>,
    execution: Arc<ClusterExecution>,
    counters: Arc<ClusterCounters>,
}

impl CommandLanding {
    pub(crate) fn new(execution: Arc<ClusterExecution>, counters: Arc<ClusterCounters>) -> Self {
        Self { line: Mutex::new(LandingLine::new()), execution, counters }
    }

    fn line(&self) -> MutexGuard<'_, LandingLine> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn next_order(&self) -> u32 {
        self.line().next_order()
    }

    pub(crate) fn hear(&self, order: u32) {
        self.line().hear(order);
    }

    pub(crate) fn land(&self, node: u8, command: &Command, way: Way) -> Option<Outcome> {
        self.land_at(node, command, way, monotonic_ms())
    }

    fn land_at(&self, node: u8, command: &Command, way: Way, now_ms: u32) -> Option<Outcome> {
        let mut line = self.line();
        line.expire(now_ms);
        let place = Place { order: command.order, node };
        let outcome = match way {
            Way::Here(_) if line.overtaken(place, &command.action) => {
                bump(&self.counters.commands_overtaken_total);
                return None;
            }
            Way::Here(gate) => Some(self.run(command, gate)),
            Way::Already => self.run_after_crossing(&line, place, command),
            Way::ByAnother => None,
        };
        if outcome.is_none_or(|outcome| outcome.accepted > 0) {
            self.run_again(line.newer(place, &command.action));
            line.note(Landed { place, command: command.clone(), way, at_ms: now_ms });
        }
        outcome
    }

    fn run(&self, command: &Command, gate: Gate) -> Outcome {
        self.execution.execute(&command.action, Stamp::of(command), gate)
    }

    fn run_after_crossing(&self, line: &LandingLine, place: Place, command: &Command) -> Option<Outcome> {
        let again = !is_relative(&command.action) && line.crossed(place, &command.action);
        again.then(|| {
            bump(&self.counters.commands_run_again_total);
            self.run(command, Gate::Own)
        })
    }

    fn run_again<'a>(&self, newer: impl Iterator<Item = &'a Landed>) {
        for (command, gate) in newer.filter_map(|landed| Some((&landed.command, landed.way.gate()?))) {
            bump(&self.counters.commands_run_again_total);
            self.run(command, gate);
        }
    }
}
