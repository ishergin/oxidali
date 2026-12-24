use dali2rust_contracts::msg::ClusterHintTarget;
use dali2rust_rules_model::{GroupRef, LampRef, LightTarget};

use super::chain::{target_keys, Chain, Via};
use super::cluster_chain::hint_keys;
use super::outcome::Effect;
use super::world::WorldSnapshot;

#[derive(Debug, PartialEq, Eq)]
enum Commanded {
    Line(LightTarget),
    Cluster(ClusterHintTarget),
}

const CLUSTER_FACE: &str = "dali-cluster-";

pub(super) fn effect(chain: &mut Chain, world: &WorldSnapshot, effect: &Effect, depth: u32) {
    let Effect::MqttPublish { topic, .. } = effect else {
        return;
    };
    let (via, keys) = match commanded_by(topic) {
        Some(Commanded::Line(target)) => (Via::Broker, target_keys(&target)),
        Some(Commanded::Cluster(target)) => (Via::Cluster, hint_keys(world, &target)),
        None => return,
    };
    for key in keys {
        chain.link(key, via, depth, world.now_ms);
    }
}

fn commanded_by(topic: &str) -> Option<Commanded> {
    let mut tail = topic.strip_suffix("/set")?.rsplit('/');
    let (last, before) = (tail.next()?, tail.next()?);
    if last == "scene_select" {
        return selects_a_scene(before);
    }
    let (id, owner) = (last.parse::<u8>().ok()?, tail.next()?);
    if before == "ch" {
        return owner.starts_with(CLUSTER_FACE).then_some(Commanded::Cluster(ClusterHintTarget::Channel(id)));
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
        return Some(Commanded::Cluster(ClusterHintTarget::All));
    }
    adapter_of(owner).map(|adapter_id| Commanded::Line(LightTarget::Broadcast { adapter_id }))
}

fn adapter_of(level: &str) -> Option<u8> {
    level.strip_prefix('a')?.parse().ok()
}
