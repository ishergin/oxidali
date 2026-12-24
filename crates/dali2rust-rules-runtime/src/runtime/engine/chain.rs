use dali2rust_rules_model::LightTarget;

use super::broker_chain;
use super::cluster_chain;
use super::input::{ChangeOrigin, EngineInput as In};
use super::outcome::Effect;
use super::world::{HclTargetKey, WorldSnapshot};

pub const MAX_CHAIN_DEPTH: u32 = 4;
pub const CHAIN_WINDOW_MS: u64 = 2_000;

const SCENE_ADAPTER: u8 = 0;
const UNTARGETED_SCENE: LightTarget = LightTarget::Broadcast { adapter_id: SCENE_ADAPTER };

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChainKey {
    Lamp(u8, u16),
    Group(u8, u16),
    AdapterWide(u8),
    Scene(u8),
    Hcl(HclTargetKey),
    BrokerTopic(String),
    CutRule(String),
    ClusterLamp(u8, u8, u8),
    ClusterChannel(u8),
    ClusterScene(u8),
    ClusterNode(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Via {
    Wire,
    Cluster,
    Broker,
}

impl Via {
    const fn reaches(self, origin: ChangeOrigin) -> bool {
        match origin {
            ChangeOrigin::Outside => false,
            ChangeOrigin::Broker => matches!(self, Self::Broker),
            ChangeOrigin::Cluster => matches!(self, Self::Cluster),
            ChangeOrigin::Unproven => true,
        }
    }
}

#[derive(Debug, Clone)]
struct Link {
    key: ChainKey,
    via: Via,
    depth: u32,
    at_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Chain {
    links: Vec<Link>,
}

impl Chain {
    pub fn forget_old(&mut self, now_ms: u64) {
        self.links.retain(|link| now_ms.saturating_sub(link.at_ms) <= CHAIN_WINDOW_MS);
    }

    pub fn link(&mut self, key: ChainKey, via: Via, depth: u32, now_ms: u64) {
        self.links.push(Link { key, via, depth, at_ms: now_ms });
    }

    pub fn effect(&mut self, world: &WorldSnapshot, effect: &Effect, depth: u32) {
        for key in effect_keys(effect) {
            self.link(key, Via::Wire, depth, world.now_ms);
        }
        cluster_chain::effect(self, world, effect, depth);
        broker_chain::effect(self, world, effect, depth);
    }

    pub fn depth_of(&mut self, world: &WorldSnapshot, input: &In<'_>) -> u32 {
        if let In::RuleFailed { name, depth } = input {
            return self.failure_depth(name, *depth, world.now_ms);
        }
        self.depth_after(&input_keys(world, input), input.origin())
    }

    fn depth_after(&self, keys: &[ChainKey], origin: ChangeOrigin) -> u32 {
        let heard = self.links.iter().filter(|link| link.via.reaches(origin) && keys.contains(&link.key));
        heard.map(|link| link.depth.saturating_add(1)).max().unwrap_or(0)
    }

    fn failure_depth(&mut self, name: &str, depth: u32, now_ms: u64) -> u32 {
        if depth <= MAX_CHAIN_DEPTH {
            return depth;
        }
        let key = ChainKey::CutRule(name.to_owned());
        let told = self.depth_after(std::slice::from_ref(&key), ChangeOrigin::Unproven) > 0;
        self.link(key, Via::Wire, depth, now_ms);
        if told { depth } else { MAX_CHAIN_DEPTH }
    }
}

fn input_keys(world: &WorldSnapshot, input: &In<'_>) -> Vec<ChainKey> {
    match input {
        In::LampChanged { adapter_id, lamp_id, .. } => {
            vec![ChainKey::Lamp(*adapter_id, *lamp_id), ChainKey::AdapterWide(*adapter_id)]
        }
        In::GroupChanged { adapter_id, group_id, .. } => group_keys(world, *adapter_id, *group_id),
        In::SceneRecalled { adapter_id, scene_id, .. } => {
            vec![ChainKey::Scene(*scene_id), ChainKey::AdapterWide(*adapter_id)]
        }
        In::HclOverride { target, .. } => vec![ChainKey::Hcl(*target)],
        In::MqttMessage { topic, .. } => vec![ChainKey::BrokerTopic((*topic).to_owned())],
        other => cluster_chain::input_keys(world, other),
    }
}

pub(crate) fn group_keys(world: &WorldSnapshot, adapter_id: u8, group_id: u16) -> Vec<ChainKey> {
    let members = world.group(adapter_id, group_id).map_or(0, |group| group.members);
    let lamps = (0..u64::BITS).filter(|lamp| members & (1 << lamp) != 0);
    let mut keys = vec![ChainKey::Group(adapter_id, group_id), ChainKey::AdapterWide(adapter_id)];
    keys.extend(lamps.map(|lamp| ChainKey::Lamp(adapter_id, lamp as u16)));
    keys
}

fn effect_keys(effect: &Effect) -> Vec<ChainKey> {
    match effect {
        Effect::Light { target, .. } => target_keys(target),
        Effect::SceneRecall { scene, target, .. } => scene_keys(*scene, target.unwrap_or(UNTARGETED_SCENE)),
        Effect::SceneApply { scene, .. } => scene_keys(*scene, UNTARGETED_SCENE),
        Effect::HclResume { target } | Effect::HclHold { target } => vec![ChainKey::Hcl(*target)],
        Effect::MqttPublish { topic, .. } => vec![ChainKey::BrokerTopic(topic.clone())],
        _ => Vec::new(),
    }
}

fn scene_keys(scene: u8, target: LightTarget) -> Vec<ChainKey> {
    let mut keys = target_keys(&target);
    keys.push(ChainKey::Scene(scene));
    keys
}

pub(super) fn target_keys(target: &LightTarget) -> Vec<ChainKey> {
    match target {
        LightTarget::Lamp(lamp) => vec![ChainKey::Lamp(lamp.adapter_id, lamp.id)],
        LightTarget::Group(group) => {
            vec![ChainKey::Group(group.adapter_id, group.id), ChainKey::AdapterWide(group.adapter_id)]
        }
        LightTarget::Broadcast { adapter_id } => vec![ChainKey::AdapterWide(*adapter_id)],
    }
}
