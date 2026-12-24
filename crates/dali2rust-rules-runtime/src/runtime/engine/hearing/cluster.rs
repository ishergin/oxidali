use dali2rust_contracts::msg::ClusterHintTarget;
use dali2rust_rules_model::{GroupAggregate, InputRef, ReadScope, Trigger};

use super::events;
use super::facts::{becomes_edge, lamp_matches};
use super::{input_heard, LightSeen};
use crate::runtime::engine::input::{ChangeOrigin, EngineInput};
use crate::runtime::engine::world::WorldSnapshot;

fn local_twin(trigger: &Trigger) -> Option<(u8, Trigger)> {
    Some(match trigger {
        Trigger::ClusterLampTurns { lamp, to } => (lamp.node(), Trigger::LampTurns { lamp: lamp.lamp(), to: *to }),
        Trigger::ClusterLampLevelCross { lamp, direction, threshold } => (
            lamp.node(),
            Trigger::LampLevelCross { lamp: lamp.lamp(), direction: *direction, threshold: *threshold },
        ),
        Trigger::ClusterInputEvent { source, event } => {
            (source.node(), Trigger::InputEvent { source: source.source(), event: *event })
        }
        Trigger::ClusterInputOccupancy { source, becomes } => {
            (source.node(), Trigger::InputOccupancy { source: source.input(), becomes: *becomes })
        }
        Trigger::ClusterInputLightCross { source, direction, threshold } => (
            source.node(),
            Trigger::InputLightCross { source: source.input(), direction: *direction, threshold: *threshold },
        ),
        Trigger::ClusterInputPositionChange { source } => {
            (source.node(), Trigger::InputPositionChange { source: source.input() })
        }
        _ => return None,
    })
}

pub(crate) fn hears(trigger: &Trigger, input: &EngineInput<'_>, own_node: Option<u8>) -> bool {
    let unread = |_: &InputRef| None;
    match local_twin(trigger) {
        Some((node, twin)) => own_node == Some(node) && events::matches(&twin, input, &unread),
        None => events::matches(trigger, input, &unread),
    }
}

pub(super) fn matches(trigger: &Trigger, input: &EngineInput<'_>, seen: &LightSeen, world: &WorldSnapshot) -> bool {
    let own = world.own_node();
    match trigger {
        Trigger::ClusterChannelBecomes { channel, becomes, reads } => {
            channel_matches(channel.number(), *reads, *becomes, input)
        }
        Trigger::ClusterSceneRecalled { scene } => matches!(
            input,
            EngineInput::ClusterCommandSeen { target: ClusterHintTarget::Scene { scene: seen, .. }, .. }
                if *seen == scene.number()
        ),
        _ => match local_twin(trigger) {
            Some((node, twin)) if own == Some(node) => input_heard(&twin, input, seen, world),
            Some((node, twin)) => remote_matches(&twin, node, input, seen),
            None => false,
        },
    }
}

fn channel_matches(number: u8, scope: ReadScope, becomes: GroupAggregate, input: &EngineInput<'_>) -> bool {
    let EngineInput::ClusterChannelChanged { channel, reads, any_on, was_any_on } = *input else {
        return false;
    };
    channel == number && reads == scope && becomes_edge(becomes, any_on, was_any_on)
}

fn remote_matches(twin: &Trigger, node: u8, input: &EngineInput<'_>, seen: &LightSeen) -> bool {
    match *input {
        EngineInput::ClusterLampChanged { node: from, adapter_id, lamp, is_on, level, was_on, previous_level }
            if from == node =>
        {
            let local = EngineInput::LampChanged {
                adapter_id,
                lamp_id: u16::from(lamp),
                is_on,
                level,
                was_on,
                previous_level,
                origin: ChangeOrigin::Unproven,
            };
            lamp_matches(twin, &local)
        }
        EngineInput::ClusterInputEvent { node: from, .. } if from == node => {
            events::matches(twin, &local_input(input), &|at| seen.at(node, at))
        }
        _ => false,
    }
}

fn local_input<'a>(input: &EngineInput<'_>) -> EngineInput<'a> {
    match *input {
        EngineInput::ClusterInputEvent {
            adapter_id,
            short_address,
            instance_number,
            instance_type,
            instance_groups,
            kind,
            value,
            ..
        } => EngineInput::InputEvent {
            adapter_id,
            short_address: Some(short_address),
            instance_number,
            instance_type,
            instance_groups,
            kind,
            value,
        },
        _ => EngineInput::Tick,
    }
}
