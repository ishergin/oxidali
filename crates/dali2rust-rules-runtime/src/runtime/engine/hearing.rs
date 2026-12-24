mod clock;
mod cluster;
mod events;
mod facts;
mod light_seen;

use dali2rust_rules_model::{Rule, Trigger, TriggerKind};

use super::input::EngineInput;
use super::wheel::Period;
use super::world::WorldSnapshot;
pub(crate) use clock::{sun_is_missed, Minutes};
pub(crate) use cluster::hears;
pub(crate) use light_seen::LightSeen;

#[derive(Clone, Copy)]
pub(crate) enum Occasion<'a> {
    Input(&'a EngineInput<'a>),
    TimerFired(&'a str),
    PeriodOver(&'a Period),
    Minutes(Minutes),
}

impl Occasion<'_> {
    pub fn is_of_the_clock(&self) -> bool {
        !matches!(self, Occasion::Input(_))
    }
}

pub(crate) fn heard(rule: &Rule, occasion: &Occasion<'_>, seen: &LightSeen, world: &WorldSnapshot) -> Option<TriggerKind> {
    let hears = |(at, trigger): &(usize, &Trigger)| match occasion {
        Occasion::Input(input) => may_hear(trigger, input, world) && input_heard(trigger, input, seen, world),
        Occasion::TimerFired(name) => matches!(trigger, Trigger::TimerFires { timer } if timer == name),
        Occasion::PeriodOver(period) => period.rule == rule.name && period.trigger_idx == *at,
        Occasion::Minutes(minutes) => clock::passed(trigger, *minutes, world),
    };
    rule.triggers.iter().enumerate().find(hears).map(|(_, trigger)| trigger.kind())
}

fn may_hear(trigger: &Trigger, input: &EngineInput<'_>, world: &WorldSnapshot) -> bool {
    world.controller_active || !(input.comes_from_the_cluster() || trigger.kind().is_cluster())
}

fn input_heard(trigger: &Trigger, input: &EngineInput<'_>, seen: &LightSeen, world: &WorldSnapshot) -> bool {
    if trigger.kind().is_cluster() {
        return cluster::matches(trigger, input, seen, world);
    }
    match input {
        EngineInput::InputEvent { .. } => events::matches(trigger, input, &|at| seen.locally(at)),
        other => facts::matches(trigger, other, world),
    }
}
