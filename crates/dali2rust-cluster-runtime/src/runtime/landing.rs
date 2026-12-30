use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_platform::liveness::monotonic_ms;

use crate::frame::{Command, SourceClass, Target};

use super::announce::reached;
use super::counters::{bump, ClusterCounters};
use super::execute::{own_number, ClusterExecution, Gate, Outcome, Stamp};
use super::hold::{settles, target_of};
use super::outgoing::is_relative;

#[cfg(test)]
mod tests;

pub(crate) const CONTEST_MS: u32 = 250;

const LONGEST_QUEUE_MS: u32 = 1000;

pub(crate) const RECENT_COMMANDS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    order: u32,
    node: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Here(Gate),
    Already(u32),
    ByAnother,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    Elsewhere,
    Ran(u32),
    Queued(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Landed {
    place: Place,
    command: Command,
    gate: Option<Gate>,
    turn: Turn,
    at_ms: u32,
}

impl Landed {
    fn target(&self) -> Target {
        target_of(&self.command.action)
    }

    const fn waits(&self) -> bool {
        matches!(self.turn, Turn::Queued(_))
    }

    fn ran_after(&self, other: &Self) -> bool {
        !self.waits() && self.turn > other.turn
    }
}

#[derive(Debug)]
struct LandingLine {
    newest: u32,
    turns: u32,
    landed: VecDeque<Landed>,
}

impl LandingLine {
    fn new() -> Self {
        Self { newest: 0, turns: 0, landed: VecDeque::with_capacity(RECENT_COMMANDS) }
    }

    fn next_order(&mut self) -> u32 {
        self.newest = self.newest.saturating_add(1);
        self.newest
    }

    fn next_turn(&mut self) -> u32 {
        self.turns = self.turns.saturating_add(1);
        self.turns
    }

    fn hear(&mut self, order: u32) {
        self.newest = self.newest.max(order);
    }

    fn expire(&mut self, now_ms: u32) {
        let within = |landed: &Landed, life_ms| !reached(now_ms, landed.at_ms.wrapping_add(life_ms));
        let one_waits = self.landed.iter().any(|landed| landed.waits() && within(landed, LONGEST_QUEUE_MS));
        self.landed.retain(|landed| one_waits || within(landed, CONTEST_MS));
    }

    fn overtaken(&self, place: Place, command: &Command) -> bool {
        self.landed.iter().any(|landed| landed.place > place && outdone(command, &landed.command))
    }

    fn note(&mut self, next: Landed) -> usize {
        self.landed.retain(|landed| {
            landed.place > next.place || landed.turn > next.turn || !outdone(&landed.command, &next.command)
        });
        if self.landed.len() >= RECENT_COMMANDS {
            self.landed.pop_front();
        }
        let at = self.landed.partition_point(|landed| landed.place < next.place);
        self.landed.insert(at, next);
        at
    }

    fn ran(&mut self, number: u32, now_ms: u32) -> bool {
        let turn = Turn::Ran(self.next_turn());
        let mut any = false;
        for landed in self.landed.iter_mut().filter(|landed| matches!(landed.turn, Turn::Queued(queued) if queued <= number)) {
            (landed.turn, landed.at_ms, any) = (turn, now_ms, true);
        }
        any
    }

    fn undone(&self, at: usize, just_landed: Option<usize>) -> Option<(&Command, Gate)> {
        let landed = self.landed.get(at)?;
        let gate = landed.gate?;
        let mut earlier = self.landed.iter().enumerate().take(at);
        let undone = earlier.any(|(index, earlier)| {
            overlap(earlier.target(), landed.target()) && (Some(index) == just_landed || earlier.ran_after(landed))
        });
        undone.then_some((&landed.command, gate))
    }
}

fn overlap(one: Target, other: Target) -> bool {
    match (one, other) {
        (Target::Lamp(_), _) | (_, Target::Lamp(_)) => false,
        (Target::All, _) | (_, Target::All) => true,
        (Target::Channel(one), Target::Channel(other)) => one == other,
    }
}

fn outdone(earlier: &Command, by: &Command) -> bool {
    let (target, of_later) = (target_of(&earlier.action), target_of(&by.action));
    let covered = of_later == target || of_later == Target::All;
    covered && settles(&by.action, &earlier.action) && (stops_schedules(by) || !stops_schedules(earlier))
}

fn stops_schedules(command: &Command) -> bool {
    command.hold_hcl && command.source != SourceClass::Hcl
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

    pub(crate) fn ran_now(&self) -> u32 {
        self.line().next_turn()
    }

    pub(crate) fn ran(&self, correlation_id: u64) {
        if let Some(number) = own_number(correlation_id) {
            self.ran_at(number, monotonic_ms());
        }
    }

    fn ran_at(&self, number: u32, now_ms: u32) {
        let mut line = self.line();
        if line.ran(number, now_ms) {
            self.mend(&mut line, None, now_ms);
        }
    }

    pub(crate) fn refused(&self, number: u32) {
        self.line().landed.retain(|landed| landed.turn != Turn::Queued(number));
    }

    pub(crate) fn land(&self, node: u8, command: &Command, way: Way) -> Option<Outcome> {
        self.land_at(node, command, way, monotonic_ms())
    }

    fn land_at(&self, node: u8, command: &Command, way: Way, now_ms: u32) -> Option<Outcome> {
        let mut line = self.line();
        line.expire(now_ms);
        let place = Place { order: command.order, node };
        if matches!(way, Way::Here(_)) && line.overtaken(place, command) {
            bump(&self.counters.commands_overtaken_total);
            return None;
        }
        let (outcome, gate, turn) = self.take_turn(command, way);
        if let Some(turn) = turn {
            let gate = gate.filter(|_| !is_relative(&command.action));
            let at = line.note(Landed { place, command: command.clone(), gate, turn, at_ms: now_ms });
            self.mend(&mut line, Some(at), now_ms);
        }
        outcome
    }

    fn take_turn(&self, command: &Command, way: Way) -> (Option<Outcome>, Option<Gate>, Option<Turn>) {
        match way {
            Way::Here(gate) => {
                let outcome = self.execution.execute(&command.action, Stamp::of(command), gate);
                (Some(outcome), Some(gate), outcome.last.map(Turn::Queued))
            }
            Way::Already(turn) => (None, Some(Gate::Own), Some(Turn::Ran(turn))),
            Way::ByAnother => (None, None, Some(Turn::Elsewhere)),
        }
    }

    fn mend(&self, line: &mut LandingLine, just_landed: Option<usize>, now_ms: u32) {
        for at in 0..line.landed.len() {
            let queued = line.undone(at, just_landed).and_then(|(command, gate)| self.run_again(command, gate));
            if let (Some(number), Some(landed)) = (queued, line.landed.get_mut(at)) {
                (landed.turn, landed.at_ms) = (Turn::Queued(number), now_ms);
            }
        }
    }

    fn run_again(&self, command: &Command, gate: Gate) -> Option<u32> {
        bump(&self.counters.commands_run_again_total);
        let stamp = Stamp { hold_hcl: false, ..Stamp::of(command) };
        self.execution.execute(&command.action, stamp, gate).last
    }
}
