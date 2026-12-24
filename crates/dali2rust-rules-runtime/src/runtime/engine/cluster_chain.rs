use dali2rust_contracts::msg::{
    ClusterHintTarget, ClusterRecallScope, ClusterRecordKind, ClusterSourceClass, ClusterTarget,
};

use dali2rust_domain::registry::CLUSTER_NODE_COUNT;

use super::input::EngineInput;
use super::outcome::Effect;
use super::state::{group_chain_keys, ChainKey, Volatile, MAX_CHAIN_DEPTH};
use super::world::WorldSnapshot;
use crate::runtime::cluster_port::OwnPart;

pub(crate) fn hint_of_effect(effect: &Effect) -> Option<ClusterHintTarget> {
    match effect {
        Effect::ClusterLight { target: ClusterTarget::Channel(record), .. } => {
            Some(ClusterHintTarget::Channel(record.number))
        }
        Effect::ClusterLight { target: ClusterTarget::All, .. } => Some(ClusterHintTarget::All),
        Effect::ClusterLight { target: ClusterTarget::Lamp(lamp), .. } => Some(ClusterHintTarget::Lamp(*lamp)),
        Effect::ClusterScene { scene, scope, .. } => Some(ClusterHintTarget::Scene {
            scene: scene.number,
            channel: match scope {
                ClusterRecallScope::Node => None,
                ClusterRecallScope::Channel(channel) => Some(channel.number),
            },
        }),
        _ => None,
    }
}

fn own_parts(world: &WorldSnapshot, kind: ClusterRecordKind, number: u8) -> impl Iterator<Item = OwnPart> {
    world.cluster().map(|port| port.own_parts(kind, number)).into_iter().flatten().flatten()
}

fn own_part_keys(world: &WorldSnapshot, kind: ClusterRecordKind, number: u8, keys: &mut Vec<ChainKey>) {
    for part in own_parts(world, kind, number) {
        keys.push(match kind {
            ClusterRecordKind::Channel => ChainKey::Group(part.adapter, u16::from(part.local)),
            ClusterRecordKind::Scene => ChainKey::Scene(part.local),
        });
        keys.push(ChainKey::AdapterWide(part.adapter));
    }
}

fn every_adapter(world: &WorldSnapshot, keys: &mut Vec<ChainKey>) {
    for lamp in &world.view().lamps {
        let key = ChainKey::AdapterWide(lamp.adapter_id);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
}

pub(crate) fn hint_keys(world: &WorldSnapshot, target: &ClusterHintTarget) -> Vec<ChainKey> {
    let mut keys = Vec::new();
    match *target {
        ClusterHintTarget::Channel(number) => {
            keys.push(ChainKey::ClusterChannel(number));
            own_part_keys(world, ClusterRecordKind::Channel, number, &mut keys);
        }
        ClusterHintTarget::All => every_adapter(world, &mut keys),
        ClusterHintTarget::Lamp(lamp) => {
            keys.push(ChainKey::ClusterLamp(lamp.node, lamp.adapter, lamp.lamp));
            if world.own_node() == Some(lamp.node) {
                keys.push(ChainKey::Lamp(lamp.adapter, u16::from(lamp.lamp)));
            }
        }
        ClusterHintTarget::Scene { scene, channel } => {
            keys.push(ChainKey::ClusterScene(scene));
            own_part_keys(world, ClusterRecordKind::Scene, scene, &mut keys);
            if let Some(number) = channel {
                keys.push(ChainKey::ClusterChannel(number));
            }
        }
    }
    keys
}

pub(crate) fn record_cluster_effect(vol: &mut Volatile, world: &WorldSnapshot, effect: &Effect, depth: u32) {
    let Some(target) = hint_of_effect(effect) else {
        return;
    };
    for key in hint_keys(world, &target) {
        vol.record_chain(key, depth, world.now_ms);
    }
    for node in holding_nodes(world, &target) {
        vol.record_chain(ChainKey::ClusterNode(node), depth, world.now_ms);
    }
}

fn holding_nodes(world: &WorldSnapshot, target: &ClusterHintTarget) -> impl Iterator<Item = u8> {
    let held = match (*target, world.cluster()) {
        (ClusterHintTarget::Channel(number), Some(port)) => port.part_nodes(ClusterRecordKind::Channel, number),
        (ClusterHintTarget::Scene { scene, .. }, Some(port)) => port.part_nodes(ClusterRecordKind::Scene, scene),
        (ClusterHintTarget::Lamp(lamp), _) => 1u8.checked_shl(u32::from(lamp.node)).unwrap_or(0),
        _ => 0,
    };
    let own = world.own_node();
    (0..CLUSTER_NODE_COUNT).filter(move |node| held & (1 << node) != 0 && own != Some(*node))
}

pub(crate) fn seeds_a_hint(input: &EngineInput<'_>) -> bool {
    matches!(input, EngineInput::ClusterCommandSeen { source: ClusterSourceClass::Rules, .. })
}

pub(crate) fn seed_from_hint(vol: &mut Volatile, world: &WorldSnapshot, input: &EngineInput<'_>) -> bool {
    let EngineInput::ClusterCommandSeen { node, outgoing, source: ClusterSourceClass::Rules, depth, target } = input
    else {
        return false;
    };
    let depth = u32::from(*depth).min(MAX_CHAIN_DEPTH + 1);
    for key in hint_keys(world, target) {
        vol.record_chain(key, depth, world.now_ms);
    }
    if *outgoing {
        for held in holding_nodes(world, target) {
            vol.record_chain(ChainKey::ClusterNode(held), depth, world.now_ms);
        }
    } else {
        vol.record_chain(ChainKey::ClusterNode(*node), depth, world.now_ms);
    }
    true
}

pub(crate) fn input_keys(world: &WorldSnapshot, input: &EngineInput<'_>) -> Vec<ChainKey> {
    match input {
        EngineInput::ClusterLampChanged { node, adapter_id, lamp, .. } => {
            vec![ChainKey::ClusterLamp(*node, *adapter_id, *lamp), ChainKey::ClusterNode(*node)]
        }
        EngineInput::ClusterChannelChanged { channel, .. } | EngineInput::LinkedGroupChanged { channel, .. } => {
            let mut keys = vec![ChainKey::ClusterChannel(*channel)];
            for part in own_parts(world, ClusterRecordKind::Channel, *channel) {
                keys.extend(group_chain_keys(world, part.adapter, u16::from(part.local)));
            }
            keys.extend(holding_nodes(world, &ClusterHintTarget::Channel(*channel)).map(ChainKey::ClusterNode));
            keys
        }
        EngineInput::ClusterCommandSeen { node, outgoing, target: ClusterHintTarget::Scene { scene, .. }, .. } => {
            let mut keys = vec![ChainKey::ClusterScene(*scene)];
            own_part_keys(world, ClusterRecordKind::Scene, *scene, &mut keys);
            if !outgoing {
                keys.push(ChainKey::ClusterNode(*node));
            }
            keys
        }
        _ => Vec::new(),
    }
}
