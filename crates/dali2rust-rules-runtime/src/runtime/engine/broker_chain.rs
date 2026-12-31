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
    AMaster,
}

const CLUSTER_FACE: &str = "dali-cluster-";
const HOUSE: &str = "house";
const NIGHT: &str = "night";
const MASTER_PREFIX: &str = "master_";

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
        Some(Commanded::AMaster) => a_master_turns(chain, world, depth),
        None => return,
    };
    for key in keys {
        chain.link(key, Via::Broker, depth, world.now_ms);
    }
}

fn a_master_turns(chain: &mut Chain, world: &WorldSnapshot, depth: u32) -> Vec<ChainKey> {
    cluster_chain::command(chain, world, &ClusterHintTarget::All, depth);
    for line in cluster_chain::every_adapter(world) {
        chain.link(line, Via::Rooms, depth, world.now_ms);
    }
    vec![ChainKey::Night]
}

fn commanded_by(topic: &str) -> Option<Commanded> {
    let mut tail = topic.strip_suffix("/set")?.rsplit('/');
    let (last, before) = (tail.next()?, tail.next()?);
    if last == "scene_select" {
        return selects_a_scene(before);
    }
    if before == HOUSE {
        return of_the_house(last);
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

fn of_the_house(object: &str) -> Option<Commanded> {
    if object == NIGHT {
        return Some(Commanded::Night);
    }
    let number = object.strip_prefix(MASTER_PREFIX)?;
    number.parse::<u8>().is_ok().then_some(Commanded::AMaster)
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
