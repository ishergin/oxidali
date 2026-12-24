use dali2rust_rules_model::{
    CrossDirection, GroupAggregate, GroupRef, InputEventMatch, InputSelector, OccupancyState,
    OnlineTransition, OverrideTransition, PowerTransition, ReadScope, Rule, Trigger, TriggerKind,
};

use super::input::{EngineInput, InputEventKind};
use super::state::{Volatile, INPUT_VALUE_MASK_10BIT};
use super::world::WorldSnapshot;

pub(crate) fn rule_matches(
    rule: &Rule,
    input: &EngineInput<'_>,
    vol: &Volatile,
    world: &WorldSnapshot,
) -> Option<TriggerKind> {
    let from_the_cluster = input.comes_from_the_cluster();
    rule.triggers
        .iter()
        .filter(|t| world.controller_active || !(from_the_cluster || t.kind().is_cluster()))
        .find(|t| trigger_matches(t, input, vol, world))
        .map(Trigger::kind)
}

pub(crate) fn trigger_matches(trigger: &Trigger, input: &EngineInput<'_>, vol: &Volatile, world: &WorldSnapshot) -> bool {
    if trigger.kind().is_cluster() {
        return super::cluster_match::matches(trigger, input, vol, world);
    }
    match input {
        EngineInput::InputEvent { .. } => {
            input_event_matches(trigger, input, &|a, s, i| vol.light_edge.get(&(a, s, i)).copied())
        }
        EngineInput::PowerCycled { .. } | EngineInput::ManualConfigChanged { .. } => {
            lifecycle_matches(trigger, input)
        }
        EngineInput::GroupChanged { .. } | EngineInput::LinkedGroupChanged { .. } => {
            group_matches(trigger, input, world)
        }
        EngineInput::LampChanged { .. }
        | EngineInput::SceneRecalled { .. }
        | EngineInput::DevicePresence { .. }
        | EngineInput::HclOverride { .. } => state_matches(trigger, input),
        EngineInput::ControllerActive { .. }
        | EngineInput::ControllerStarts
        | EngineInput::RuleFailed { .. }
        | EngineInput::MqttMessage { .. } => system_matches(trigger, input),
        EngineInput::RunRule { .. }
        | EngineInput::Tick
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
        EngineInput::SceneRecalled { adapter_id, scene_id } => matches!(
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

pub(crate) type PriorLight<'a> = &'a dyn Fn(u8, u8, u8) -> Option<u16>;

pub(crate) fn input_event_matches(trigger: &Trigger, input: &EngineInput<'_>, prior: PriorLight<'_>) -> bool {
    let EngineInput::InputEvent {
        adapter_id,
        short_address,
        instance_number,
        instance_type,
        instance_groups,
        kind,
        value,
    } = input
    else {
        return false;
    };
    match trigger {
        Trigger::InputEvent { source, event } => {
            source_matches(source, *adapter_id, *short_address, *instance_number, *instance_type, instance_groups)
                && event_matches(event, *kind, *value)
        }
        Trigger::InputOccupancy { source, becomes } => {
            instance_is(source, *adapter_id, *short_address, *instance_number)
                && occupancy_matches(*becomes, *kind)
        }
        Trigger::InputLightCross { source, direction, threshold } => {
            instance_is(source, *adapter_id, *short_address, *instance_number)
                && light_value_kind(*kind)
                && light_crosses(prior_of(source, prior), *direction, *threshold, *value)
        }
        Trigger::InputPositionChange { source } => {
            instance_is(source, *adapter_id, *short_address, *instance_number)
                && *kind == InputEventKind::PositionChanged
        }
        _ => false,
    }
}

fn prior_of(source: &dali2rust_rules_model::InputRef, prior: PriorLight<'_>) -> Option<u16> {
    prior(source.adapter_id, source.device_short_address, source.instance_number)
}

fn instance_is(
    source: &dali2rust_rules_model::InputRef,
    adapter_id: u8,
    short_address: Option<u8>,
    instance_number: Option<u8>,
) -> bool {
    source.adapter_id == adapter_id
        && Some(source.device_short_address) == short_address
        && Some(source.instance_number) == instance_number
}

fn source_matches(
    source: &InputSelector,
    adapter_id: u8,
    short_address: Option<u8>,
    instance_number: Option<u8>,
    instance_type: Option<u8>,
    instance_groups: &[Option<u8>; 3],
) -> bool {
    match source {
        InputSelector::Instance(input) => {
            instance_is(input, adapter_id, short_address, instance_number)
        }
        InputSelector::Group(sel) => {
            sel.adapter_id == adapter_id
                && instance_groups.contains(&Some(sel.instance_group))
                && sel.instance_type.is_none_or(|t| Some(t) == instance_type)
        }
    }
}

fn event_matches(matcher: &InputEventMatch, kind: InputEventKind, value: u16) -> bool {
    match matcher {
        InputEventMatch::Press => kind == InputEventKind::Press,
        InputEventMatch::Release => kind == InputEventKind::Release,
        InputEventMatch::ShortPress => kind == InputEventKind::ShortPress,
        InputEventMatch::DoublePress => kind == InputEventKind::DoublePress,
        InputEventMatch::LongPressStart => kind == InputEventKind::LongPressStart,
        InputEventMatch::LongPressRepeat => kind == InputEventKind::LongPressRepeat,
        InputEventMatch::LongPressStop => kind == InputEventKind::LongPressStop,
        InputEventMatch::ButtonFree => kind == InputEventKind::ButtonFree,
        InputEventMatch::ButtonStuck => kind == InputEventKind::ButtonStuck,
        InputEventMatch::Movement => kind == InputEventKind::Movement,
        InputEventMatch::NoMovement => kind == InputEventKind::NoMovement,
        InputEventMatch::AnyEvent => !derived_from_a_report(kind),
        InputEventMatch::Raw { data } => !derived_from_a_report(kind) && value == *data,
    }
}

fn derived_from_a_report(kind: InputEventKind) -> bool {
    matches!(kind, InputEventKind::BecameOccupied | InputEventKind::BecameVacant)
}

fn occupancy_matches(becomes: OccupancyState, kind: InputEventKind) -> bool {
    match becomes {
        OccupancyState::Occupied => kind == InputEventKind::BecameOccupied,
        OccupancyState::Vacant => kind == InputEventKind::BecameVacant,
    }
}

fn light_value_kind(kind: InputEventKind) -> bool {
    matches!(
        kind,
        InputEventKind::LightCrossedAbove | InputEventKind::LightCrossedBelow
    )
}

fn light_crosses(prior: Option<u16>, direction: CrossDirection, threshold: u16, value: u16) -> bool {
    if value == INPUT_VALUE_MASK_10BIT {
        return false;
    }
    let Some(prev) = prior else {
        return false;
    };
    match direction {
        CrossDirection::Above => prev <= threshold && value > threshold,
        CrossDirection::Below => prev >= threshold && value < threshold,
    }
}

pub(crate) fn lamp_matches(trigger: &Trigger, input: &EngineInput<'_>) -> bool {
    let EngineInput::LampChanged {
        adapter_id,
        lamp_id,
        is_on,
        level,
        was_on,
        previous_level,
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
        EngineInput::GroupChanged { adapter_id, group_id, any_on, was_any_on } => (adapter_id, group_id, any_on, was_any_on, false),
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

pub(crate) const fn becomes_edge(becomes: GroupAggregate, any_on: bool, was_any_on: bool) -> bool {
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
