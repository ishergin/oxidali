use std::fmt::Write;

use crate::action::{Action, CctSpec, DimDirection, FlowAction, LevelSpec, LightOp, SceneAction};
use crate::cluster::ClusterLightTarget;
use crate::condition::{AskedTarget, Condition};
use crate::limits::validate;
use crate::refs::{InputSelector, LightTarget, ReadScope};
use crate::rule::{Rule, RuleSet};
use crate::time::{TimeBound, TimeOfDay};
use crate::trigger::{GroupAggregate, Trigger};
use crate::value::ValueExpr;

use super::event_match;
use dali2rust_domain::dali::dev103::ButtonEvent;

const MS_PER_SECOND: u32 = 1_000;

#[must_use]
pub fn rule_text(rules: &[Rule], primary_adapter: u8) -> Option<String> {
    let set = RuleSet { rules: rules.to_vec(), ..RuleSet::empty(0) };
    validate(&set).ok()?;
    let texts: Option<Vec<String>> = rules.iter().map(|rule| one_rule(rule, primary_adapter)).collect();
    texts.map(|texts| texts.join("\n"))
}

fn one_rule(rule: &Rule, primary: u8) -> Option<String> {
    let mut text = format!("rule \"{}\" {{\n", rule.name);
    for trigger in &rule.triggers {
        writeln!(text, "  when {}", trigger_text(trigger)?).ok()?;
    }
    let conditions: Option<Vec<String>> = rule.conditions.iter().map(|held| condition_text(held, primary)).collect();
    let conditions = conditions?;
    if !conditions.is_empty() {
        writeln!(text, "  if   {}", conditions.join(" and ")).ok()?;
    }
    let actions = actions_text(&rule.actions, primary, "       ")?;
    writeln!(text, "  do   {}\n}}", actions.trim_start()).ok()?;
    Some(text)
}

fn trigger_text(trigger: &Trigger) -> Option<String> {
    match trigger {
        Trigger::InputEvent { source: InputSelector::Instance(key), event } => {
            let named = ButtonEvent::ALL.into_iter().find(|known| event_match(*known) == *event)?;
            let (adapter, device, instance) = (key.adapter_id, key.device_short_address, key.instance_number);
            Some(format!("input(dev={device}, inst={instance}, adapter={adapter}) is {}", named.name()))
        }
        Trigger::TimerFires { timer } => Some(format!("timer(\"{timer}\") fires")),
        _ => None,
    }
}

fn aggregate(state: GroupAggregate) -> &'static str {
    match state {
        GroupAggregate::AnyOn => "any_on",
        GroupAggregate::AllOff => "all_off",
    }
}

fn clock_text(bound: &TimeBound) -> Option<String> {
    match bound {
        TimeBound::Clock(TimeOfDay { hour, minute }) => Some(format!("{hour:02}:{minute:02}")),
        TimeBound::Solar { .. } => None,
    }
}

fn condition_text(condition: &Condition, primary: u8) -> Option<String> {
    Some(match condition {
        Condition::TimeInRange { start, end } => format!("time in {} .. {}", clock_text(start)?, clock_text(end)?),
        Condition::LampIs { lamp, on: true } => format!("lamp({}, adapter={}) is on", lamp.id, lamp.adapter_id),
        Condition::GroupState { group, state, reads: ReadScope::Cluster } => {
            format!("group({}, adapter={}) {}", group.id, group.adapter_id, aggregate(*state))
        }
        Condition::BroadcastState { adapter_id, state } if *adapter_id == primary => {
            format!("broadcast {}", aggregate(*state))
        }
        Condition::ClusterChannelState { channel, state, reads: ReadScope::Cluster } => {
            format!("cluster.channel({}) {}", channel.number(), aggregate(*state))
        }
        Condition::FirstKnownIs { targets, on: true } => {
            let asked: Option<Vec<String>> = targets.iter().map(|target| asked_text(target, primary)).collect();
            format!("first_known({}) is on", asked?.join(", "))
        }
        _ => return None,
    })
}

fn asked_text(target: &AskedTarget, primary: u8) -> Option<String> {
    match target {
        AskedTarget::Local(target) => place(target, primary),
        AskedTarget::Cluster(ClusterLightTarget::Channel(channel)) => Some(format!("cluster.channel({})", channel.number())),
        AskedTarget::Cluster(ClusterLightTarget::Lamp(_)) => None,
    }
}

fn actions_text(actions: &[Action], primary: u8, indent: &str) -> Option<String> {
    let lines: Option<Vec<String>> = actions.iter().map(|action| action_text(action, primary, indent)).collect();
    lines.map(|lines| lines.iter().map(|line| format!("{indent}{line}")).collect::<Vec<_>>().join("\n"))
}

fn action_text(action: &Action, primary: u8, indent: &str) -> Option<String> {
    match action {
        Action::Light(light) => Some(format!("{}.{}", place(&light.target, primary)?, verb_text(&light.op)?)),
        Action::ClusterLight(light) => match light.target {
            ClusterLightTarget::Channel(channel) => {
                Some(format!("cluster.channel({}).{}", channel.number(), verb_text(&light.op)?))
            }
            ClusterLightTarget::Lamp(_) => None,
        },
        Action::Scene(scene) => scene_text(scene, primary),
        Action::Flow(flow) => flow_text(flow, primary, indent),
        _ => None,
    }
}

fn place(target: &LightTarget, primary: u8) -> Option<String> {
    match target {
        LightTarget::Lamp(lamp) => Some(format!("lamp({}, adapter={})", lamp.id, lamp.adapter_id)),
        LightTarget::Group(group) => Some(format!("group({}, adapter={})", group.id, group.adapter_id)),
        LightTarget::Broadcast { adapter_id } => (*adapter_id == primary).then(|| "broadcast".to_owned()),
    }
}

fn number(value: &ValueExpr) -> Option<i64> {
    match value {
        ValueExpr::Literal(number) => Some(*number),
        _ => None,
    }
}

fn scene_text(scene: &SceneAction, primary: u8) -> Option<String> {
    match scene {
        SceneAction::Recall { scene, target: Some(target) } => {
            Some(format!("scene({}).recall({})", number(scene)?, place(target, primary)?))
        }
        SceneAction::Cycle { scenes, target: Some(target) } => {
            let list: Vec<String> = scenes.iter().map(u8::to_string).collect();
            Some(format!("scene.cycle({}, {})", list.join(", "), place(target, primary)?))
        }
        _ => None,
    }
}

fn duration(ms: u32) -> String {
    if ms % MS_PER_SECOND == 0 { format!("{}s", ms / MS_PER_SECOND) } else { format!("{ms}ms") }
}

fn flow_text(flow: &FlowAction, primary: u8, indent: &str) -> Option<String> {
    match flow {
        FlowAction::Wait { duration_ms } => Some(format!("wait {}", duration(duration_ms.0))),
        FlowAction::TimerRestart { timer, duration_ms } => {
            Some(format!("timer(\"{timer}\").restart({})", duration(duration_ms.0)))
        }
        FlowAction::Conditional { condition, then_actions, else_actions } => {
            let deeper = format!("{indent}  ");
            let list = |actions: &[Action]| actions_text(actions, primary, &deeper);
            let asked = condition_text(condition, primary).filter(|_| !then_actions.is_empty())?;
            let (lit, dark) = (list(then_actions)?, list(else_actions)?);
            let otherwise = if dark.is_empty() { String::new() } else { format!(" else {{\n{dark}\n{indent}}}") };
            Some(format!("if {asked} {{\n{lit}\n{indent}}}{otherwise}"))
        }
        _ => None,
    }
}

fn verb_text(op: &LightOp) -> Option<String> {
    let level_of = |level: &Option<ValueExpr>| match level {
        Some(level) => number(level).map(|level| level.to_string()),
        None => Some(String::new()),
    };
    Some(match op {
        LightOp::On { level } => format!("on({})", level_of(level)?),
        LightOp::Toggle { level } => format!("toggle({})", level_of(level)?),
        LightOp::Level { level: LevelSpec::Absolute(level) } => format!("level({})", number(level)?),
        LightOp::Cct { cct: CctSpec::Absolute(kelvin) } => format!("cct({})", number(kelvin)?),
        LightOp::Rgb { r, g, b } => format!("rgb({r}, {g}, {b})"),
        bare => format!("{}()", bare_verb(bare)?),
    })
}

fn bare_verb(op: &LightOp) -> Option<&'static str> {
    Some(match op {
        LightOp::Off => "off",
        LightOp::LastActive => "last_active",
        LightOp::StopFade => "stop_fade",
        LightOp::RecallMax => "recall_max",
        LightOp::RecallMin => "recall_min",
        LightOp::DimHold { direction: DimDirection::Up } => "dim_up",
        LightOp::DimHold { direction: DimDirection::Down } => "dim_down",
        stepped => step_verb(stepped)?,
    })
}

fn step_verb(op: &LightOp) -> Option<&'static str> {
    Some(match op {
        LightOp::StepUp => "step_up",
        LightOp::StepDown => "step_down",
        LightOp::OnAndStepUp => "on_and_step_up",
        LightOp::StepDownAndOff => "step_down_and_off",
        LightOp::DimAlternate => "dim_alternate",
        _ => return None,
    })
}
