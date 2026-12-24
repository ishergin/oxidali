use dali2rust_contracts::msg::ClusterHintTarget;
use dali2rust_rules_model::TriggerKind;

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
