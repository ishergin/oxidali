use dali2rust_rules_model::LightTarget;

use super::broker_chain;
use super::cluster_chain;
use super::input::{ChangeOrigin, EngineInput as In};
use super::outcome::Effect;
use super::world::{HclTargetKey, WorldSnapshot};

pub const MAX_CHAIN_DEPTH: u32 = 4;
pub const CHAIN_WINDOW_MS: u64 = 2_000;
pub const MAX_KEY_ROUNDS: u32 = 20;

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
    AnyClusterScene,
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
            ChangeOrigin::Outside | ChangeOrigin::Rule { .. } => false,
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
    batch: Option<u32>,
}

#[derive(Debug)]
struct Rounds {
    key: ChainKey,
    count: u32,
    at_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Chain {
    links: Vec<Link>,
    rounds: Vec<Rounds>,
    echoes: Vec<Rounds>,
    batch: Option<u32>,
    batches: u32,
}

impl Chain {
    pub fn forget_old(&mut self, now_ms: u64) {
        let recent = |at_ms: u64| now_ms.saturating_sub(at_ms) <= CHAIN_WINDOW_MS;
        self.links.retain(|link| recent(link.at_ms));
        self.rounds.retain(|rounds| recent(rounds.at_ms));
        self.echoes.retain(|echoes| recent(echoes.at_ms));
    }

    pub fn open_batch(&mut self) {
        self.batches = self.batches.wrapping_add(1);
        self.batch = Some(self.batches);
    }

    pub fn close_batch(&mut self) {
        self.batch = None;
    }

    pub fn link(&mut self, key: ChainKey, via: Via, depth: u32, now_ms: u64) {
        self.links.push(Link { key, via, depth, at_ms: now_ms, batch: self.batch });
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
        let origin = input.origin();
        let keys = input_keys(world, input);
        if let ChangeOrigin::Rule { depth } = origin {
            let branches = keys.first().is_some_and(|key| self.echoed_too_often(key, world.now_ms));
            return if branches { MAX_CHAIN_DEPTH + 1 } else { u32::from(depth) + 1 };
        }
        let ours: Vec<&Link> = self.told_before(&keys).collect();
        let answered = !ours.is_empty();
        let heard = ours.into_iter().filter(|link| link.via.reaches(origin));
        match heard.map(|link| link.depth.saturating_add(1)).max() {
            Some(depth) => depth,
            None if self.outlasted(&keys, answered, world.now_ms) => MAX_CHAIN_DEPTH + 1,
            None => 0,
        }
    }

    fn told_before<'c>(&'c self, keys: &'c [ChainKey]) -> impl Iterator<Item = &'c Link> {
        let earlier = move |link: &&Link| self.batch.is_none() || link.batch != self.batch;
        self.links.iter().filter(earlier).filter(|link| keys.contains(&link.key))
    }

    fn echoed_too_often(&mut self, key: &ChainKey, now_ms: u64) -> bool {
        let held = self.echoes.iter().position(|echoes| echoes.key == *key);
        let at = held.unwrap_or_else(|| {
            self.echoes.push(Rounds { key: key.clone(), count: 0, at_ms: now_ms });
            self.echoes.len() - 1
        });
        self.echoes[at].count = self.echoes[at].count.saturating_add(1);
        self.echoes[at].count > MAX_KEY_ROUNDS
    }

    fn outlasted(&mut self, keys: &[ChainKey], answered: bool, now_ms: u64) -> bool {
        let Some(key) = keys.first() else {
            return false;
        };
        let held = self.rounds.iter().position(|rounds| rounds.key == *key);
        let count = held.map_or(0, |at| self.rounds.swap_remove(at).count);
        if !answered {
            return false;
        }
        let count = count.saturating_add(1);
        self.rounds.push(Rounds { key: key.clone(), count, at_ms: now_ms });
        count > MAX_KEY_ROUNDS
    }

    fn failure_depth(&mut self, name: &str, depth: u32, now_ms: u64) -> u32 {
        if depth <= MAX_CHAIN_DEPTH {
            return depth;
        }
        let key = ChainKey::CutRule(name.to_owned());
        let told = self.links.iter().any(|link| link.key == key);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(lamp_id: u16, origin: ChangeOrigin) -> In<'static> {
        let (level, previous_level) = (None, None);
        In::LampChanged { adapter_id: 0, lamp_id, is_on: true, level, was_on: false, previous_level, origin }
    }

    #[test]
    fn a_window_later_the_chain_holds_nothing() {
        let mut chain = Chain::default();
        for turn in 0..500_u16 {
            let world = WorldSnapshot::empty(1_000 + u64::from(turn));
            chain.link(ChainKey::Lamp(0, turn % 64), Via::Wire, 0, world.now_ms);
            chain.depth_of(&world, &lit(turn % 64, ChangeOrigin::Outside));
            chain.depth_of(&world, &lit(turn % 64, ChangeOrigin::Rule { depth: 0 }));
        }
        assert_eq!((chain.rounds.len(), chain.echoes.len()), (64, 64), "one of each for a lamp");
        chain.forget_old(1_501 + CHAIN_WINDOW_MS);
        assert_eq!((chain.links.len(), chain.rounds.len(), chain.echoes.len()), (0, 0, 0));
    }
}
