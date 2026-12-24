use dali2rust_rules_model::{
    CrossDirection, InputEventMatch, InputRef, InputSelector, OccupancyState, Trigger,
};

use crate::runtime::engine::input::{EngineInput, InputEventKind};
use crate::runtime::engine::world::INPUT_VALUE_MASK_10BIT;

pub(super) type PriorLight<'a> = &'a dyn Fn(&InputRef) -> Option<u16>;

pub(super) fn matches(trigger: &Trigger, input: &EngineInput<'_>, prior: PriorLight<'_>) -> bool {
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
                && light_crosses(prior(source), *direction, *threshold, *value)
        }
        Trigger::InputPositionChange { source } => {
            instance_is(source, *adapter_id, *short_address, *instance_number)
                && *kind == InputEventKind::PositionChanged
        }
        _ => false,
    }
}

fn instance_is(
    source: &InputRef,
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
