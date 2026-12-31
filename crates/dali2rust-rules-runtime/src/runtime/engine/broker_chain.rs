use dali2rust_contracts::msg::ClusterHintTarget;
use dali2rust_rules_model::{GroupRef, LampRef, LightTarget};

use super::chain::{target_keys, Chain, ChainKey, Via};
use super::cluster_chain;
use super::outcome::Effect;
use super::world::WorldSnapshot;

#[derive(Debug, PartialEq, Eq)]
enum Commanded {
    Line(LightTarget),
    Channel(u8),
    AnyClusterScene,
    Night,
}

const CLUSTER_FACE: &str = "dali-cluster-";
const NIGHT_COMMAND: [&str; 2] = ["night", "house"];

pub(super) fn effect(chain: &mut Chain, world: &WorldSnapshot, effect: &Effect, depth: u32) {
    let Effect::MqttPublish { topic, .. } = effect else {
        return;
    };
    let keys = match commanded_by(topic) {
        Some(Commanded::Line(target)) => target_keys(world, &target),
        Some(Commanded::Channel(number)) => {
            return cluster_chain::command(chain, world, &ClusterHintTarget::Channel(number), depth);
        }
        Some(Commanded::AnyClusterScene) => {
            cluster_chain::command(chain, world, &ClusterHintTarget::All, depth);
            vec![ChainKey::AnyClusterScene]
        }
        Some(Commanded::Night) => vec![ChainKey::Night],
        None => return,
    };
    for key in keys {
        chain.link(key, Via::Broker, depth, world.now_ms);
    }
}

fn commanded_by(topic: &str) -> Option<Commanded> {
    let mut tail = topic.strip_suffix("/set")?.rsplit('/');
    let (last, before) = (tail.next()?, tail.next()?);
    if last == "scene_select" {
        return selects_a_scene(before);
    }
    if [last, before] == NIGHT_COMMAND {
        return Some(Commanded::Night);
    }
    let (id, owner) = (last.parse::<u8>().ok()?, tail.next()?);
    if before == "ch" {
        return owner.starts_with(CLUSTER_FACE).then_some(Commanded::Channel(id));
    }
    let adapter_id = adapter_of(owner)?;
    match before {
        "vl" => Some(Commanded::Line(LightTarget::Lamp(LampRef { adapter_id, id: id.into() }))),
        "group" => Some(Commanded::Line(LightTarget::Group(GroupRef { adapter_id, id: id.into() }))),
        _ => None,
    }
}

fn selects_a_scene(owner: &str) -> Option<Commanded> {
    if owner.starts_with(CLUSTER_FACE) {
        return Some(Commanded::AnyClusterScene);
    }
    adapter_of(owner).map(|adapter_id| Commanded::Line(LightTarget::Broadcast { adapter_id }))
}

fn adapter_of(level: &str) -> Option<u8> {
    level.strip_prefix('a')?.parse().ok()
}
