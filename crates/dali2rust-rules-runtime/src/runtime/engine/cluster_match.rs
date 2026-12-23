use dali2rust_contracts::msg::ClusterHintTarget;
use dali2rust_rules_model::{GroupAggregate, ReadScope, Trigger};

use super::input::EngineInput;
use super::matching::{becomes_edge, input_event_matches, lamp_matches, trigger_matches};
use super::state::Volatile;
use super::world::WorldSnapshot;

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
    let unread = |_, _, _| None;
    match local_twin(trigger) {
        Some((node, twin)) => own_node == Some(node) && input_event_matches(&twin, input, &unread),
        None => input_event_matches(trigger, input, &unread),
    }
}

pub(crate) fn matches(trigger: &Trigger, input: &EngineInput<'_>, vol: &Volatile, world: &WorldSnapshot) -> bool {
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
            Some((node, twin)) if own == Some(node) => trigger_matches(&twin, input, vol, world),
            Some((node, twin)) => remote_matches(&twin, node, input, vol),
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

fn remote_matches(twin: &Trigger, node: u8, input: &EngineInput<'_>, vol: &Volatile) -> bool {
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
            };
            lamp_matches(twin, &local)
        }
        EngineInput::ClusterInputEvent { node: from, .. } if from == node => {
            let prior = |a: u8, s: u8, i: u8| vol.cluster_light_edge.get(&(node, a, s, i)).copied();
            input_event_matches(twin, &local_input(input), &prior)
        }
        _ => false,
    }
}

pub(crate) fn local_input<'a>(input: &EngineInput<'_>) -> EngineInput<'a> {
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
