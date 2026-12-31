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
    Lamps(u8, u64),
    Scene(u8),
    Hcl(HclTargetKey),
    BrokerTopic(String),
    CutRule(String),
    ClusterLamp(u8, u8, u8),
    ClusterChannel(u8),
    ClusterScene(u8),
    AnyClusterScene,
    ClusterNode(u8),
    Night,
}

impl ChainKey {
    pub const fn line(adapter_id: u8) -> Self {
        Self::Lamps(adapter_id, u64::MAX)
    }

    pub fn members(world: &WorldSnapshot, adapter_id: u8, group_id: u16) -> Self {
        Self::Lamps(adapter_id, world.group(adapter_id, group_id).map_or(u64::MAX, |group| group.members))
    }

    fn meets(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Lamps(adapter, lamps), Self::Lamps(at, among)) => adapter == at && lamps & among != 0,
            _ => self == other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Via {
    Wire,
    Cluster,
    Broker,
    Rooms,
}

impl Via {
    const fn reaches(self, origin: ChangeOrigin) -> bool {
        match origin {
            ChangeOrigin::Outside | ChangeOrigin::Rule { .. } => false,
            ChangeOrigin::Broker => matches!(self, Self::Broker),
            ChangeOrigin::Cluster => matches!(self, Self::Cluster),
            ChangeOrigin::Rooms => matches!(self, Self::Rooms),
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
    starter: Option<ChainKey>,
}

impl Link {
    fn is_known_to_cause(&self, keys: &[ChainKey]) -> bool {
        let named = !matches!(self.key, ChainKey::Lamps(..)) && keys.contains(&self.key);
        named || self.starter.is_none() || self.starter.as_ref() == keys.first()
    }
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
    starter: Option<ChainKey>,
}

impl Chain {
    pub fn forget_old(&mut self, now_ms: u64) {
        self.starter = None;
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

    pub fn started_by(&mut self, starter: Option<ChainKey>) {
        self.starter = starter;
    }

    pub fn link(&mut self, key: ChainKey, via: Via, depth: u32, now_ms: u64) {
        self.links.push(Link { key, via, depth, at_ms: now_ms, batch: self.batch, starter: self.starter.clone() });
    }

    pub fn effect(&mut self, world: &WorldSnapshot, effect: &Effect, depth: u32) {
        for key in effect_keys(world, effect) {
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
        let heard = ours.into_iter().filter(|link| link.via.reaches(origin) && link.is_known_to_cause(&keys));
        match heard.map(|link| link.depth.saturating_add(1)).max() {
            Some(depth) => depth,
            None if self.outlasted(&keys, answered, world.now_ms) => MAX_CHAIN_DEPTH + 1,
            None => 0,
        }
    }

    fn told_before<'c>(&'c self, keys: &'c [ChainKey]) -> impl Iterator<Item = &'c Link> {
        let earlier = move |link: &&Link| self.batch.is_none() || link.batch != self.batch;
        self.links.iter().filter(earlier).filter(|link| keys.iter().any(|key| key.meets(&link.key)))
    }

    fn echoed_too_often(&mut self, key: &ChainKey, now_ms: u64) -> bool {
        if matches!(key, ChainKey::Scene(_)) {
            return false;
        }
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

pub(crate) fn starter_of(world: &WorldSnapshot, input: &In<'_>) -> Option<ChainKey> {
    input_keys(world, input).into_iter().next()
}

fn input_keys(world: &WorldSnapshot, input: &In<'_>) -> Vec<ChainKey> {
    match input {
        In::LampChanged { adapter_id, lamp_id, .. } => {
            vec![ChainKey::Lamp(*adapter_id, *lamp_id), ChainKey::Lamps(*adapter_id, bit_of(*lamp_id))]
        }
        In::GroupChanged { adapter_id, group_id, .. } => group_keys(world, *adapter_id, *group_id),
        In::SceneRecalled { adapter_id, scene_id, .. } => {
            vec![ChainKey::Scene(*scene_id), ChainKey::line(*adapter_id)]
        }
        In::HclOverride { target, .. } => vec![ChainKey::Hcl(*target)],
        In::MqttMessage { topic, .. } => vec![ChainKey::BrokerTopic((*topic).to_owned())],
        In::NightTurned { .. } => vec![ChainKey::Night],
        other => cluster_chain::input_keys(world, other),
    }
}

fn bit_of(lamp_id: u16) -> u64 {
    1u64.checked_shl(u32::from(lamp_id)).unwrap_or(u64::MAX)
}

pub(crate) fn group_keys(world: &WorldSnapshot, adapter_id: u8, group_id: u16) -> Vec<ChainKey> {
    let members = world.group(adapter_id, group_id).map_or(0, |group| group.members);
    let lamps = (0..u64::BITS).filter(|lamp| members & (1 << lamp) != 0);
    let mut keys = vec![ChainKey::Group(adapter_id, group_id), ChainKey::members(world, adapter_id, group_id)];
    keys.extend(lamps.map(|lamp| ChainKey::Lamp(adapter_id, lamp as u16)));
    keys
}

fn effect_keys(world: &WorldSnapshot, effect: &Effect) -> Vec<ChainKey> {
    match effect {
        Effect::Light { target, .. } => target_keys(world, target),
        Effect::SceneRecall { scene, target, .. } => scene_keys(world, *scene, target.unwrap_or(UNTARGETED_SCENE)),
        Effect::SceneApply { scene, .. } => scene_keys(world, *scene, UNTARGETED_SCENE),
        Effect::HclResume { target } | Effect::HclHold { target } => vec![ChainKey::Hcl(*target)],
        Effect::MqttPublish { topic, .. } => vec![ChainKey::BrokerTopic(topic.clone())],
        Effect::NightTurn { .. } => vec![ChainKey::Night],
        _ => Vec::new(),
    }
}

fn scene_keys(world: &WorldSnapshot, scene: u8, target: LightTarget) -> Vec<ChainKey> {
    let mut keys = target_keys(world, &target);
    keys.push(ChainKey::Scene(scene));
    keys
}

pub(super) fn target_keys(world: &WorldSnapshot, target: &LightTarget) -> Vec<ChainKey> {
    match target {
        LightTarget::Lamp(lamp) => vec![ChainKey::Lamp(lamp.adapter_id, lamp.id)],
        LightTarget::Group(group) => {
            vec![ChainKey::Group(group.adapter_id, group.id), ChainKey::members(world, group.adapter_id, group.id)]
        }
        LightTarget::Broadcast { adapter_id } => vec![ChainKey::line(*adapter_id)],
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

    #[test]
    fn a_change_nobody_answered_starts_the_count_again() {
        let mut chain = Chain::default();
        let mut heard = |links: bool, at: u64| {
            let world = WorldSnapshot::empty(at);
            chain.forget_old(at);
            if links {
                chain.link(ChainKey::Lamp(0, 1), Via::Wire, 0, at);
            }
            chain.depth_of(&world, &lit(1, ChangeOrigin::Outside))
        };
        heard(true, 1_000);
        for turn in 1..u64::from(MAX_KEY_ROUNDS) {
            assert_eq!(heard(false, 1_000 + turn * 100), 0);
        }
        assert_eq!(heard(false, 3_001), 0, "the link is gone, the last round is not");
        for turn in 0..u64::from(MAX_KEY_ROUNDS) {
            assert_eq!(heard(true, 3_002 + turn), 0, "round {turn} of the new count");
        }
        assert_eq!(heard(true, 3_100), MAX_CHAIN_DEPTH + 1);
    }
}
