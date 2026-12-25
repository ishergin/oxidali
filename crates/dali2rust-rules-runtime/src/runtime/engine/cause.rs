use dali2rust_contracts::msg::ClusterHintTarget;
use dali2rust_rules_model::limits::MAX_ASKED_TARGETS;
use dali2rust_rules_model::{LightTarget, TriggerKind};

use super::chain::ChainKey;
use super::input::EngineInput as In;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Auto,
    Manual,
    Dry,
}

#[derive(Debug, Clone)]
pub(crate) struct Cause {
    pub kind: TriggerKind,
    pub ctx: EventCtx,
    pub depth: u32,
    pub mode: Mode,
    pub starter: Option<ChainKey>,
}

impl Cause {
    pub fn is_dry(&self) -> bool {
        self.mode == Mode::Dry
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct EventCtx {
    pub value: Option<i64>,
    pub device: Option<i64>,
    pub instance: Option<i64>,
    pub option: Option<i64>,
    pub asked: Option<Asked>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asked {
    pub since_ms: u64,
    pub target: LightTarget,
    pub lit: Option<bool>,
    before: [Option<(LightTarget, Option<bool>)>; MAX_ASKED_TARGETS - 1],
}

impl Asked {
    pub const fn first(target: LightTarget, since_ms: u64) -> Self {
        Self { since_ms, target, lit: None, before: [None; MAX_ASKED_TARGETS - 1] }
    }

    pub fn has_room(&self) -> bool {
        self.before.iter().any(Option::is_none)
    }

    pub fn then(mut self, target: LightTarget) -> Self {
        if let Some(free) = self.before.iter_mut().find(|row| row.is_none()) {
            *free = Some((self.target, self.lit));
        }
        Self { target, lit: None, ..self }
    }

    pub fn rows(&self) -> impl Iterator<Item = (LightTarget, Option<bool>)> + '_ {
        self.before.iter().copied().flatten().chain(std::iter::once((self.target, self.lit)))
    }

    pub fn includes(&self, target: &LightTarget) -> bool {
        self.rows().any(|(asked, _)| asked == *target)
    }
}

impl EventCtx {
    pub fn of(input: &In<'_>) -> EventCtx {
        match input {
            In::ClusterInputEvent { value, instance_number, instance_groups, short_address, .. } => {
                EventCtx::of_an_input(Some(*short_address), *instance_number, instance_groups[0], *value)
            }
            In::InputEvent { value, instance_number, instance_groups, short_address, .. } => {
                EventCtx::of_an_input(*short_address, *instance_number, instance_groups[0], *value)
            }
            other => EventCtx { value: value_of(other), ..EventCtx::default() },
        }
    }

    fn of_an_input(device: Option<u8>, instance: Option<u8>, option: Option<u8>, value: u16) -> EventCtx {
        EventCtx {
            value: Some(i64::from(value)),
            device: device.map(i64::from),
            instance: instance.map(i64::from),
            option: option.map(i64::from),
            asked: None,
        }
    }
}

fn value_of(input: &In<'_>) -> Option<i64> {
    match input {
        In::LampChanged { level, .. } | In::ClusterLampChanged { level, .. } => level.map(i64::from),
        In::GroupChanged { any_on, .. }
        | In::ClusterChannelChanged { any_on, .. }
        | In::LinkedGroupChanged { any_on, .. } => Some(i64::from(*any_on)),
        In::SceneRecalled { scene_id, .. } => Some(i64::from(*scene_id)),
        In::ClusterCommandSeen { target: ClusterHintTarget::Scene { scene, .. }, .. } => Some(i64::from(*scene)),
        In::MqttMessage { payload, truncated, .. } => mqtt_value(payload, *truncated),
        _ => None,
    }
}

fn mqtt_value(payload: &[u8], truncated: bool) -> Option<i64> {
    if truncated {
        return None;
    }
    let number: i32 = core::str::from_utf8(payload).ok()?.parse().ok()?;
    Some(i64::from(number))
}
