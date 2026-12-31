use dali2rust_rules_model::{
    CrossDirection, GroupAggregate, GroupRef, OnlineTransition, OverrideTransition, PowerTransition, ReadScope, Trigger,
};

use crate::runtime::engine::input::EngineInput;
use crate::runtime::engine::world::WorldSnapshot;

pub(super) fn matches(trigger: &Trigger, input: &EngineInput<'_>, world: &WorldSnapshot) -> bool {
    match input {
        EngineInput::PowerCycled { .. } | EngineInput::ManualConfigChanged { .. } => lifecycle_matches(trigger, input),
        EngineInput::GroupChanged { .. } | EngineInput::LinkedGroupChanged { .. } => group_matches(trigger, input, world),
        EngineInput::LampChanged { .. }
        | EngineInput::SceneRecalled { .. }
        | EngineInput::DevicePresence { .. }
        | EngineInput::HclOverride { .. } => state_matches(trigger, input),
        EngineInput::ControllerActive { .. }
        | EngineInput::ControllerStarts
        | EngineInput::RuleFailed { .. }
        | EngineInput::MqttMessage { .. } => system_matches(trigger, input),
        EngineInput::NightTurned { turned, .. } => {
            matches!(trigger, Trigger::NightTurns { transition, room } if world.night.hears(turned, *transition, room.as_ref()))
        }
        EngineInput::InputEvent { .. }
        | EngineInput::RunRule { .. }
        | EngineInput::Tick
        | EngineInput::LitAnswered { .. }
        | EngineInput::LampCommanded { .. }
        | EngineInput::ButtonSettingsChanged { .. }
        | EngineInput::ClusterLampChanged { .. }
        | EngineInput::ClusterChannelChanged { .. }
        | EngineInput::ClusterCommandSeen { .. }
        | EngineInput::ClusterInputEvent { .. } => false,
    }
}

fn state_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    match input {
        EngineInput::LampChanged { .. } => lamp_matches(trigger, input),
        EngineInput::SceneRecalled { adapter_id, scene_id, .. } => matches!(
            trigger,
            Trigger::SceneRecalled { adapter_id: a, scene }
                if a == adapter_id && scene == scene_id
        ),
        EngineInput::DevicePresence { .. } => presence_matches(trigger, input),
        EngineInput::HclOverride { started, target } => matches!(
            trigger,
            Trigger::HclOverride { target: t, transition }
                if t == target && *started == (*transition == OverrideTransition::Starts)
        ),
        _ => false,
    }
}

fn system_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    match input {
        EngineInput::ControllerActive { active } => {
            *active && matches!(trigger, Trigger::ControllerBecomesActive)
        }
        EngineInput::ControllerStarts => matches!(trigger, Trigger::ControllerStarts),
        EngineInput::RuleFailed { name, .. } => {
            matches!(trigger, Trigger::RuleFails { rule } if rule == name)
        }
        EngineInput::MqttMessage { .. } => mqtt_matches(trigger, input),
        _ => false,
    }
}

fn mqtt_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    let (
        Trigger::MqttMessage { topic, payload },
        EngineInput::MqttMessage { topic: arrived, payload: body, truncated },
    ) = (trigger, input)
    else {
        return false;
    };
    topic == arrived
        && payload
            .as_ref()
            .is_none_or(|literal| !truncated && literal.as_bytes() == *body)
}

fn lifecycle_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    match (input, trigger) {
        (
            EngineInput::PowerCycled { adapter_id, short_address },
            Trigger::InputDevicePowerCycled { device },
        ) => device.adapter_id == *adapter_id && Some(device.device_short_address) == *short_address,
        (
            EngineInput::ManualConfigChanged { adapter_id, short_address },
            Trigger::InputDeviceManualConfigChanged { device },
        ) => device.adapter_id == *adapter_id && device.device_short_address == *short_address,
        _ => false,
    }
}

pub(super) fn lamp_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    let EngineInput::LampChanged {
        adapter_id,
        lamp_id,
        is_on,
        level,
        was_on,
        previous_level,
        ..
    } = input
    else {
        return false;
    };
    match trigger {
        Trigger::LampTurns { lamp, to } => {
            lamp.adapter_id == *adapter_id
                && lamp.id == *lamp_id
                && was_on != is_on
                && (*to == PowerTransition::On) == *is_on
        }
        Trigger::LampLevelCross {
            lamp,
            direction,
            threshold,
        } => {
            lamp.adapter_id == *adapter_id
                && lamp.id == *lamp_id
                && match (previous_level, level, direction) {
                    (Some(was), Some(now), CrossDirection::Above) => was <= threshold && now > threshold,
                    (Some(was), Some(now), CrossDirection::Below) => was >= threshold && now < threshold,
                    _ => false,
                }
        }
        _ => false,
    }
}

fn group_matches(trigger: &Trigger, input: &EngineInput<'_>, world: &WorldSnapshot) -> bool {
    let Trigger::GroupBecomes { group, becomes, reads } = trigger else {
        return false;
    };
    let (adapter_id, group_id, any_on, was_any_on, from_channel) = match *input {
        EngineInput::GroupChanged { adapter_id, group_id, any_on, was_any_on, .. } => (adapter_id, group_id, any_on, was_any_on, false),
        EngineInput::LinkedGroupChanged { adapter_id, group_id, reads: read, any_on, was_any_on, .. } if read == *reads => {
            (adapter_id, group_id, any_on, was_any_on, true)
        }
        _ => return false,
    };
    group.adapter_id == adapter_id
        && group.id == group_id
        && (from_channel || !reads_its_channel(world, group, *reads))
        && becomes_edge(*becomes, any_on, was_any_on)
}

fn reads_its_channel(world: &WorldSnapshot, group: &GroupRef, reads: ReadScope) -> bool {
    reads != ReadScope::Local && world.linked_channel(group.adapter_id, group.id).is_some()
}

pub(super) const fn becomes_edge(becomes: GroupAggregate, any_on: bool, was_any_on: bool) -> bool {
    match becomes {
        GroupAggregate::AnyOn => !was_any_on && any_on,
        GroupAggregate::AllOff => was_any_on && !any_on,
    }
}

fn presence_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    let EngineInput::DevicePresence {
        adapter_id,
        short_address,
        online,
    } = input
    else {
        return false;
    };
    let Trigger::DeviceOnlineTransition { device, transition } = trigger else {
        return false;
    };
    device.adapter_id == *adapter_id
        && device.short_address == *short_address
        && (*transition == OnlineTransition::ComesOnline) == *online
}
