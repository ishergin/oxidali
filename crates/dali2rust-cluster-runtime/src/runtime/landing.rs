use core::ops::RangeInclusive;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_contracts::cluster_number;
use dali2rust_platform::liveness::monotonic_ms;

use crate::frame::{Action, Command, LightVerb, SourceClass, Target};

use super::announce::reached;
use super::counters::{bump, ClusterCounters};
use super::execute::{ClusterExecution, Gate, Outcome, Stamp};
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

impl Way {
    const fn gate(self) -> Option<Gate> {
        match self {
            Self::Here(gate) => Some(gate),
            Self::Already(_) => Some(Gate::Own),
            Self::ByAnother => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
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
        let by_another = self.landed.iter_mut().filter(|landed| landed.gate.is_none() && landed.waits());
        by_another.for_each(|landed| landed.turn = Turn::Ran(self.turns));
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

    fn note(&mut self, next: Landed) {
        self.landed.retain(|landed| {
            landed.place > next.place || landed.turn > next.turn || !outdone(&landed.command, &next.command)
        });
        if self.landed.len() >= RECENT_COMMANDS {
            self.landed.pop_front();
        }
        let at = self.landed.partition_point(|landed| landed.place <= next.place);
        self.landed.insert(at, next);
    }

    fn ran(&mut self, numbers: RangeInclusive<u32>, now_ms: u32) {
        let turn = Turn::Ran(self.next_turn());
        let waiting = |landed: &&mut Landed| matches!(landed.turn, Turn::Queued(queued) if numbers.contains(&queued));
        for landed in self.landed.iter_mut().filter(waiting) {
            (landed.turn, landed.at_ms) = (turn, now_ms);
        }
    }

    fn undone(&self, at: usize) -> Option<(&Command, Gate)> {
        let landed = self.landed.get(at)?;
        let mut earlier = self.landed.iter().take(at);
        let undone = earlier.any(|earlier| earlier.turn > landed.turn && undoes(&earlier.command.action, &landed.command.action));
        landed.gate.filter(|_| undone).map(|gate| (&landed.command, gate))
    }
}

fn undoes(earlier: &Action, later: &Action) -> bool {
    let (of_earlier, of_later) = (target_of(earlier), target_of(later));
    if is_relative(later) {
        return covers(of_earlier, of_later) && !is_relative(earlier) && moves_level(earlier);
    }
    let one_field = (moves_level(earlier) && moves_level(later)) || (moves_colour(earlier) && moves_colour(later));
    one_field && (covers(of_earlier, of_later) || covers(of_later, of_earlier))
}

fn moves_level(action: &Action) -> bool {
    match action {
        Action::Light { verb: LightVerb::Setpoint(setpoint), .. } => setpoint.commanded_power().is_some(),
        Action::Light { verb: LightVerb::Transition(_) | LightVerb::StopFade, .. } | Action::RecallScene { .. } => true,
    }
}

fn moves_colour(action: &Action) -> bool {
    match action {
        Action::Light { verb: LightVerb::Setpoint(setpoint), .. } => setpoint.states_color(),
        Action::Light { verb: LightVerb::Transition(_) | LightVerb::StopFade, .. } => false,
        Action::RecallScene { .. } => true,
    }
}

fn covers(by: Target, target: Target) -> bool {
    match (by, target) {
        (Target::Lamp(_), _) | (_, Target::Lamp(_)) => false,
        (Target::All, _) => true,
        _ => by == target,
    }
}

fn outdone(earlier: &Command, by: &Command) -> bool {
    covers(target_of(&by.action), target_of(&earlier.action))
        && settles(&by.action, &earlier.action)
        && (stops_schedules(by) || !stops_schedules(earlier))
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
        if let Some(number) = cluster_number(correlation_id) {
            self.ran_at(number, monotonic_ms());
        }
    }

    fn ran_at(&self, number: u32, now_ms: u32) {
        self.line().ran(0..=number, now_ms);
    }

    pub(crate) fn prune(&self, now_ms: u32) {
        self.line().expire(now_ms);
    }

    pub(crate) fn superseded(&self, number: u32) {
        self.line().ran(number..=number, monotonic_ms());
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
        let (outcome, turn) = self.take_turn(command, way);
        if let Some(turn) = turn {
            line.note(Landed { place, command: command.clone(), gate: way.gate(), turn, at_ms: now_ms });
            self.mend(&mut line, now_ms);
        }
        outcome
    }

    fn take_turn(&self, command: &Command, way: Way) -> (Option<Outcome>, Option<Turn>) {
        match way {
            Way::Here(gate) => {
                let outcome = self.execution.execute(&command.action, Stamp::of(command), gate);
                (Some(outcome), outcome.last.map(Turn::Queued))
            }
            Way::Already(turn) => (None, Some(Turn::Ran(turn))),
            Way::ByAnother => (None, Some(Turn::Queued(self.execution.next_number()))),
        }
    }

    fn mend(&self, line: &mut LandingLine, now_ms: u32) {
        for at in 0..line.landed.len() {
            let queued = line.undone(at).and_then(|(command, gate)| self.run_again(command, gate));
            if let (Some(number), Some(landed)) = (queued, line.landed.get_mut(at)) {
                (landed.turn, landed.at_ms) = (Turn::Queued(number), now_ms);
            }
        }
    }

    fn run_again(&self, command: &Command, gate: Gate) -> Option<u32> {
        bump(&self.counters.commands_run_again_total);
        let stamp = Stamp { repeat: true, ..Stamp::of(command) };
        self.execution.execute(&command.action, stamp, gate).last
    }
}
