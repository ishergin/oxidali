use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::{KeyAction, KeyCommands, KeyEffect, KeyGesture, KeyStep, KeyTarget, KeyVerb, MINUTES_PER_DAY};

use crate::action::{Action, CctSpec, DimDirection, FlowAction, LevelSpec, LightAction, LightOp, SceneAction};
use crate::cluster::{ClusterChannelRef, ClusterLightAction, ClusterLightTarget};
use crate::condition::{AskedTarget, Condition};
use crate::refs::{GroupRef, InputRef, InputSelector, LampRef, LightTarget, ReadScope};
use crate::limits::MAX_ASKED_TARGETS;
use crate::rule::{default_cooldown_ms, Rule};
use crate::time::{DurationMs, TimeBound, TimeOfDay};
use crate::trigger::{GroupAggregate, InputEventMatch, Trigger};
use crate::value::ValueExpr;

mod text;

pub use text::rule_text;

const RESERVED_MARK: char = '"';
const MS_PER_SECOND: u32 = 1_000;
const MINUTES_PER_HOUR: u16 = 60;

#[derive(Debug, Clone, Copy)]
pub struct KeyOrigin<'a> {
    pub key: InputRef,
    pub event: ButtonEvent,
    pub name: &'a str,
    pub adapters: &'a [u8],
    pub clock_is_set: bool,
}

#[must_use]
pub fn reserved_name(key: InputRef, gesture: impl Into<KeyGesture>) -> String {
    let InputRef { adapter_id, device_short_address, instance_number } = key;
    format!("{RESERVED_MARK}a{adapter_id}/s{device_short_address}/i{instance_number} {}{RESERVED_MARK}", gesture.into().name())
}

#[must_use]
pub fn is_reserved_name(name: &str) -> bool {
    name.starts_with(RESERVED_MARK)
}

#[must_use]
pub fn are_of_one_key(name: &str, other: &str) -> bool {
    is_reserved_name(name) && name.split(' ').next() == other.split(' ').next()
}

#[must_use]
pub fn key_rules(origin: &KeyOrigin<'_>, action: &KeyAction) -> Vec<Rule> {
    let plain = |actions| vec![origin.rule(origin.name.to_owned(), origin.starts(action.repeats()), actions)];
    let each = |op: LightOp| lights(&action.targets, &[op]);
    match &action.effect {
        KeyEffect::Toggle { level } => plain(toggle(&action.targets, *level)),
        KeyEffect::On { level } => plain(each(on_at(Some(*level)))),
        KeyEffect::Off => plain(each(LightOp::Off)),
        KeyEffect::AllOff => plain(origin.adapters.iter().filter_map(|id| light(everything(*id), LightOp::Off)).collect()),
        KeyEffect::Dim => plain(each(LightOp::DimAlternate)),
        KeyEffect::Scene { scene } => plain(action.targets.iter().map(|target| recall(*scene, *target)).collect()),
        KeyEffect::Temperature { kelvin, level } => plain(coloured(&action.targets, white(*kelvin), *level)),
        KeyEffect::Colour { rgb, level } => plain(coloured(&action.targets, rgb_of(*rgb), *level)),
        KeyEffect::Commands(commands) => plain(command_list(commands)),
        KeyEffect::NextScene { scenes } => plain(vec![origin.next_scene(scenes, action.targets.first().copied())]),
        KeyEffect::OnThenOff { level, seconds } => origin.on_then_off(&action.targets, *level, *seconds),
        KeyEffect::Night { level, night_level, from_min, to_min } => {
            origin.night(&action.targets, (*level, *night_level), (*from_min, *to_min))
        }
        KeyEffect::TurnBrightness | KeyEffect::TurnTemperature { .. } | KeyEffect::TurnColour => Vec::new(),
    }
}

// IEC 62386-301 Table 2, note a
const fn told_in_place_of(event: ButtonEvent) -> &'static [ButtonEvent] {
    match event {
        ButtonEvent::Press => &[ButtonEvent::DoublePress],
        ButtonEvent::Release => &[ButtonEvent::LongPressStop, ButtonEvent::ButtonFree],
        _ => &[],
    }
}

impl KeyOrigin<'_> {
    fn rule(&self, name: String, triggers: Vec<Trigger>, actions: Vec<Action>) -> Rule {
        Rule {
            name,
            enabled: true,
            cooldown_ms: default_cooldown_ms(&triggers),
            hold_hcl: true,
            triggers,
            conditions: Vec::new(),
            actions,
        }
    }

    fn on(&self, event: ButtonEvent) -> Trigger {
        Trigger::InputEvent { source: InputSelector::Instance(self.key), event: event_match(event) }
    }

    fn starts(&self, repeats: bool) -> Vec<Trigger> {
        let repeated = repeats.then_some(ButtonEvent::LongPressRepeat);
        let events = std::iter::once(self.event).chain(told_in_place_of(self.event).iter().copied()).chain(repeated);
        events.map(|event| self.on(event)).collect()
    }

    fn part(&self, suffix: &str) -> String {
        match self.name.strip_suffix(RESERVED_MARK) {
            Some(open) => format!("{open} {suffix}{RESERVED_MARK}"),
            None => format!("{} {suffix}", self.name),
        }
    }

    fn next_scene(&self, scenes: &[u8], target: Option<KeyTarget>) -> Action {
        let target = target.unwrap_or(everything(self.key.adapter_id));
        Action::Scene(SceneAction::Cycle { scenes: scenes.to_vec(), target: local(target) })
    }

    fn on_then_off(&self, targets: &[KeyTarget], level: Option<u8>, seconds: u32) -> Vec<Rule> {
        let timer = self.part("off");
        let duration_ms = DurationMs(seconds.saturating_mul(MS_PER_SECOND));
        let mut lit = vec![Action::Flow(FlowAction::TimerRestart { timer: timer.clone(), duration_ms })];
        lit.extend(lights(targets, &[on_at(level)]));
        let dark = lights(targets, &[LightOp::Off]);
        vec![
            self.rule(self.name.to_owned(), self.starts(false), lit),
            self.rule(timer.clone(), vec![Trigger::TimerFires { timer }], dark),
        ]
    }

    fn night(&self, targets: &[KeyTarget], levels: (Option<u8>, u8), night: (u16, u16)) -> Vec<Rule> {
        let day = self.rule(self.name.to_owned(), self.starts(false), toggle(targets, levels.0));
        if !self.clock_is_set {
            return vec![day];
        }
        let late = self.rule(self.part("night"), self.starts(false), toggle(targets, Some(levels.1)));
        vec![within(day, night.1, night.0), within(late, night.0, night.1)]
    }
}

fn within(rule: Rule, from: u16, until: u16) -> Rule {
    let last = (until + MINUTES_PER_DAY - 1) % MINUTES_PER_DAY;
    let conditions = vec![Condition::TimeInRange { start: clock(from), end: clock(last) }];
    Rule { conditions, ..rule }
}

fn clock(minute: u16) -> TimeBound {
    let part = |value: u16| u8::try_from(value).unwrap_or_default();
    TimeBound::Clock(TimeOfDay { hour: part(minute / MINUTES_PER_HOUR), minute: part(minute % MINUTES_PER_HOUR) })
}

const fn everything(adapter_id: u8) -> KeyTarget {
    KeyTarget::All { adapter_id }
}

const fn event_match(event: ButtonEvent) -> InputEventMatch {
    match event {
        ButtonEvent::Release => InputEventMatch::Release,
        ButtonEvent::Press => InputEventMatch::Press,
        ButtonEvent::ShortPress => InputEventMatch::ShortPress,
        ButtonEvent::DoublePress => InputEventMatch::DoublePress,
        ButtonEvent::LongPressStart => InputEventMatch::LongPressStart,
        ButtonEvent::LongPressRepeat => InputEventMatch::LongPressRepeat,
        ButtonEvent::LongPressStop => InputEventMatch::LongPressStop,
        ButtonEvent::ButtonFree => InputEventMatch::ButtonFree,
        ButtonEvent::ButtonStuck => InputEventMatch::ButtonStuck,
    }
}

fn local(target: KeyTarget) -> Option<LightTarget> {
    Some(match target {
        KeyTarget::Lamp { adapter_id, id } => LightTarget::Lamp(LampRef { adapter_id, id: u16::from(id) }),
        KeyTarget::Group { adapter_id, id } => LightTarget::Group(GroupRef { adapter_id, id: u16::from(id) }),
        KeyTarget::All { adapter_id } => LightTarget::Broadcast { adapter_id },
        KeyTarget::Channel(_) => return None,
    })
}

#[must_use]
pub fn place_of(target: KeyTarget) -> Option<AskedTarget> {
    match local(target) {
        Some(target) => Some(AskedTarget::Local(target)),
        None => channel(target).map(|channel| AskedTarget::Cluster(ClusterLightTarget::Channel(channel))),
    }
}

fn channel(target: KeyTarget) -> Option<ClusterChannelRef> {
    match target {
        KeyTarget::Channel(number) => ClusterChannelRef::new(number),
        _ => None,
    }
}

fn light(target: KeyTarget, op: LightOp) -> Option<Action> {
    if let Some(target) = local(target) {
        return Some(Action::Light(LightAction { op, target, hold_hcl: None }));
    }
    let target = ClusterLightTarget::Channel(channel(target)?);
    Some(Action::ClusterLight(ClusterLightAction { op, target, hold_hcl: None }))
}

fn lights(targets: &[KeyTarget], ops: &[LightOp]) -> Vec<Action> {
    targets.iter().flat_map(|target| ops.iter().filter_map(|op| light(*target, op.clone()))).collect()
}

fn recall(scene: u8, target: KeyTarget) -> Action {
    Action::Scene(SceneAction::Recall { scene: literal(scene), target: local(target) })
}

fn literal(value: impl Into<i64>) -> ValueExpr {
    ValueExpr::Literal(value.into())
}

fn on_at(level: Option<u8>) -> LightOp {
    LightOp::On { level: level.map(literal) }
}

fn level(level: u8) -> LightOp {
    LightOp::Level { level: LevelSpec::Absolute(literal(level)) }
}

fn white(kelvin: u16) -> LightOp {
    LightOp::Cct { cct: CctSpec::Absolute(literal(kelvin)) }
}

const fn rgb_of([r, g, b]: [u8; 3]) -> LightOp {
    LightOp::Rgb { r, g, b }
}

fn toggle(targets: &[KeyTarget], level: Option<u8>) -> Vec<Action> {
    let turned_on = [on_at(level)];
    match targets {
        [] => Vec::new(),
        [_] => lights(targets, &[LightOp::Toggle { level: level.map(literal) }]),
        several => either(several, lights(targets, &[LightOp::Off]), lights(targets, &turned_on)),
    }
}

fn either(asked: &[KeyTarget], then_actions: Vec<Action>, else_actions: Vec<Action>) -> Vec<Action> {
    let branch = |condition| Action::Flow(FlowAction::Conditional { condition, then_actions, else_actions });
    some_is_lit(asked).map(branch).into_iter().collect()
}

fn some_is_lit(asked: &[KeyTarget]) -> Option<Condition> {
    match asked {
        [] => None,
        [one] => is_lit(*one),
        several => {
            Some(Condition::FirstKnownIs { targets: several.iter().filter_map(|target| place_of(*target)).collect(), on: true })
        }
    }
}

fn is_lit(target: KeyTarget) -> Option<Condition> {
    let (state, reads) = (GroupAggregate::AnyOn, ReadScope::default());
    Some(match local(target) {
        Some(LightTarget::Lamp(lamp)) => Condition::LampIs { lamp, on: true },
        Some(LightTarget::Group(group)) => Condition::GroupState { group, state, reads },
        Some(LightTarget::Broadcast { adapter_id }) => Condition::BroadcastState { adapter_id, state },
        None => Condition::ClusterChannelState { channel: channel(target)?, state, reads },
    })
}

fn coloured(targets: &[KeyTarget], colour: LightOp, at: Option<u8>) -> Vec<Action> {
    let ops: Vec<LightOp> = std::iter::once(colour).chain(at.map(level)).collect();
    lights(targets, &ops)
}

fn command_list(commands: &KeyCommands) -> Vec<Action> {
    let list = |steps: &[KeyStep]| steps.iter().filter_map(step).collect();
    match commands.depends_on {
        None => list(&commands.lit),
        Some(asked) => either(&asked_in_turn(asked, commands), list(&commands.lit), list(&commands.dark)),
    }
}

fn asked_in_turn(first: KeyTarget, commands: &KeyCommands) -> Vec<KeyTarget> {
    let mut asked = vec![first];
    for step in commands.lit.iter().chain(&commands.dark) {
        match step {
            KeyStep::Light { target, .. } if asked.len() < MAX_ASKED_TARGETS && !asked.contains(target) => asked.push(*target),
            _ => {}
        }
    }
    asked
}

fn step(step: &KeyStep) -> Option<Action> {
    match *step {
        KeyStep::Wait(time) => Some(Action::Flow(FlowAction::Wait { duration_ms: DurationMs(u32::from(time)) })),
        KeyStep::Light { target, verb: KeyVerb::Scene(scene) } => Some(recall(scene, target)),
        KeyStep::Light { target, verb } => light(target, op_of(verb)),
    }
}

fn op_of(verb: KeyVerb) -> LightOp {
    match verb {
        KeyVerb::Off => LightOp::Off,
        KeyVerb::LastActive => LightOp::LastActive,
        KeyVerb::Max => LightOp::RecallMax,
        KeyVerb::Min => LightOp::RecallMin,
        KeyVerb::Up => LightOp::DimHold { direction: DimDirection::Up },
        KeyVerb::Down => LightOp::DimHold { direction: DimDirection::Down },
        KeyVerb::Level(at) => level(at),
        KeyVerb::Temperature(kelvin) => white(kelvin),
        KeyVerb::Colour(rgb) => rgb_of(rgb),
        stepped => stepping(stepped),
    }
}

const fn stepping(verb: KeyVerb) -> LightOp {
    match verb {
        KeyVerb::StepUp => LightOp::StepUp,
        KeyVerb::StepDown => LightOp::StepDown,
        KeyVerb::OnAndStepUp => LightOp::OnAndStepUp,
        KeyVerb::StepDownAndOff => LightOp::StepDownAndOff,
        _ => LightOp::StopFade,
    }
}
