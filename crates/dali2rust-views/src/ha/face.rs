use dali2rust_contracts::msg::{
    ClusterAction, ClusterBirthMark, ClusterLightVerb, ClusterRecallScope, ClusterRecordRef, ClusterTarget, LevelPreset,
    LevelTransition, LightSetpoint, PowerState,
};
use dali2rust_domain::registry::CapabilityFlagsView;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::discovery::{entity_label, light_entity_payload, EntityBase, EntityTopics};
use super::switch::switch_entity_json;
use super::{ha_light_command_to_request, switch_command, switch_state, SCENE_SELECT_NONE, SWITCH};
use crate::http::cluster_records_state::ClusterRecordDto;
use crate::http::target_state_request::{GroupTargetRequest, TargetRequest};

#[cfg(test)]
mod tests;

pub const FACE_COMMAND_SUBSCRIPTIONS: usize = 3;

pub const FACE_PUBLISHED_FILTERS: usize = 4;

pub const FACE_COMMAND_UNPARSED: &str = "invalid_command";

const CLUSTER_ID_PREFIX: &str = "dali-cluster-";
const LIGHT: &str = "light";
const SELECT: &str = "select";
const CHANNEL_COMPONENTS: [&str; 2] = [LIGHT, SWITCH];
const SCENE_SELECT_OBJECT_ID: &str = "scene_select";

#[must_use]
pub fn cluster_id(tag: u32) -> String {
    format!("{CLUSTER_ID_PREFIX}{tag:08x}")
}

#[must_use]
pub fn cluster_tag_in(topic: &str) -> Option<u32> {
    let tag = topic.split('/').find_map(|level| level.strip_prefix(CLUSTER_ID_PREFIX))?;
    u32::from_str_radix(tag, 16).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceTopics {
    pub discovery_prefix: String,
    pub cluster_id: String,
    root: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceCommandTarget {
    Channel(u8),
    SceneSelect,
    Availability,
}

impl FaceTopics {
    #[must_use]
    pub fn new(discovery_prefix: &str, state_prefix: &str, tag: u32) -> Self {
        let cluster_id = cluster_id(tag);
        let root = format!("{state_prefix}/{cluster_id}");
        Self { discovery_prefix: discovery_prefix.to_owned(), cluster_id, root }
    }

    #[must_use]
    pub fn availability_topic(&self) -> String {
        format!("{}/availability", self.root)
    }

    #[must_use]
    pub fn channel_topic(&self, number: u8, leaf: &str) -> String {
        format!("{}/ch/{number}/{leaf}", self.root)
    }

    #[must_use]
    pub fn scene_select_topic(&self, leaf: &str) -> String {
        format!("{}/scene_select/{leaf}", self.root)
    }

    #[must_use]
    pub fn channel_object_id(record: &ClusterRecordDto) -> String {
        let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
        Self::marked_channel_object_id(record.number, mark)
    }

    #[must_use]
    pub fn marked_channel_object_id(number: u8, mark: ClusterBirthMark) -> String {
        format!("ch{number}_{}_{:08x}", mark.generation, mark.nonce)
    }

    #[must_use]
    pub fn unique_id(&self, object_id: &str) -> String {
        format!("{}_{object_id}", self.cluster_id)
    }

    #[must_use]
    pub fn discovery_topic(&self, component: &str, object_id: &str) -> String {
        format!("{}/{component}/{}/{object_id}/config", self.discovery_prefix, self.cluster_id)
    }

    #[must_use]
    pub fn channel_discovery_topic(&self, record: &ClusterRecordDto) -> String {
        self.discovery_topic(channel_component(record), &Self::channel_object_id(record))
    }

    #[must_use]
    pub fn marked_channel_discovery_topics(&self, number: u8, mark: ClusterBirthMark) -> [String; CHANNEL_COMPONENTS.len()] {
        let object_id = Self::marked_channel_object_id(number, mark);
        CHANNEL_COMPONENTS.map(|component| self.discovery_topic(component, &object_id))
    }

    #[must_use]
    pub fn scene_select_discovery_topic(&self) -> String {
        self.discovery_topic(SELECT, SCENE_SELECT_OBJECT_ID)
    }

    #[must_use]
    pub fn command_subscriptions(&self) -> [String; FACE_COMMAND_SUBSCRIPTIONS] {
        let root = &self.root;
        [format!("{root}/ch/+/set"), format!("{root}/scene_select/set"), self.availability_topic()]
    }

    #[must_use]
    pub fn published_topic_filters(&self) -> [String; FACE_PUBLISHED_FILTERS] {
        let root = &self.root;
        [
            self.availability_topic(),
            format!("{root}/ch/+/state"),
            format!("{root}/scene_select/state"),
            format!("{}/+/{}/+/config", self.discovery_prefix, self.cluster_id),
        ]
    }

    #[must_use]
    pub fn parse_command_topic(&self, topic: &str) -> Option<FaceCommandTarget> {
        let rest = topic.strip_prefix(self.root.as_str())?.strip_prefix('/')?;
        let parts: Vec<&str> = rest.split('/').collect();
        match parts.as_slice() {
            ["availability"] => Some(FaceCommandTarget::Availability),
            ["scene_select", "set"] => Some(FaceCommandTarget::SceneSelect),
            ["ch", number, "set"] => number.parse().ok().map(FaceCommandTarget::Channel),
            _ => None,
        }
    }
}

fn channel_component(record: &ClusterRecordDto) -> &'static str {
    if record.is_switch() { SWITCH } else { LIGHT }
}

pub struct FaceDevice<'a> {
    pub cluster_id: &'a str,
    pub name: &'a str,
}

impl FaceDevice<'_> {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "identifiers": [self.cluster_id],
            "name": format!("DALI cluster {}", self.name),
            "manufacturer": "dali2rust",
            "model": "DALI-2 cluster",
        })
    }
}

const CHANNEL_CAPABILITIES: CapabilityFlagsView =
    CapabilityFlagsView { brightness: true, cct: true, xy: false, rgb: true, rgbwaf: false, scenes: false, groups: false };

#[must_use]
pub fn face_channel_discovery_json(topics: &FaceTopics, device: &FaceDevice<'_>, record: &ClusterRecordDto) -> String {
    let object_id = FaceTopics::channel_object_id(record);
    let name = entity_label(&record.name, || format!("Channel {}", record.number));
    let base = EntityBase {
        unique_id: topics.unique_id(&object_id),
        object_id: &object_id,
        name: &name,
        availability_topic: topics.availability_topic(),
        device: device.to_json(),
    };
    let paired = EntityTopics { state: topics.channel_topic(record.number, "state"), command: topics.channel_topic(record.number, "set") };
    if record.is_switch() {
        return switch_entity_json(base, paired);
    }
    Value::Object(light_entity_payload(base, &CHANNEL_CAPABILITIES, paired)).to_string()
}

#[must_use]
pub fn face_channel_state(record: &ClusterRecordDto, on: Option<bool>) -> String {
    if record.is_switch() {
        return switch_state(on).to_owned();
    }
    let state = on.map(|on| if on { "ON" } else { "OFF" });
    json!({ "state": state }).to_string()
}

#[must_use]
pub fn face_scene_labels(scenes: &[ClusterRecordDto]) -> Vec<String> {
    let named: Vec<String> = scenes.iter().map(|scene| entity_label(&scene.name, || format!("Scene {}", scene.number))).collect();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    named.iter().for_each(|name| *uses.entry(name.as_str()).or_default() += 1);
    let label = |(scene, name): (&ClusterRecordDto, &String)| {
        if uses.get(name.as_str()).copied().unwrap_or(0) > 1 { format!("{name} ({})", scene.number) } else { name.clone() }
    };
    scenes.iter().zip(&named).map(label).collect()
}

#[must_use]
pub fn face_scene_select_discovery_json(topics: &FaceTopics, device: &FaceDevice<'_>, scenes: &[ClusterRecordDto]) -> String {
    let base = EntityBase {
        unique_id: topics.unique_id(SCENE_SELECT_OBJECT_ID),
        object_id: SCENE_SELECT_OBJECT_ID,
        name: "Cluster scenes",
        availability_topic: topics.availability_topic(),
        device: device.to_json(),
    };
    let mut m = super::discovery::entity_payload(base);
    m.insert("state_topic".into(), json!(topics.scene_select_topic("state")));
    m.insert("command_topic".into(), json!(topics.scene_select_topic("set")));
    let options = core::iter::once(SCENE_SELECT_NONE.to_owned()).chain(face_scene_labels(scenes));
    m.insert("options".into(), json!(options.collect::<Vec<_>>()));
    Value::Object(m).to_string()
}

pub const fn light_verb(request: GroupTargetRequest) -> ClusterLightVerb {
    match request {
        GroupTargetRequest::Target(TargetRequest::Setpoint(setpoint)) => ClusterLightVerb::Setpoint(setpoint),
        GroupTargetRequest::Target(TargetRequest::Recall(LevelPreset::MaxLevel)) => {
            ClusterLightVerb::Transition(LevelTransition::RecallMaxLevel)
        }
        GroupTargetRequest::Target(TargetRequest::Recall(LevelPreset::MinLevel)) => {
            ClusterLightVerb::Transition(LevelTransition::RecallMinLevel)
        }
        GroupTargetRequest::Relative(verb) => verb.light_verb(),
    }
}

fn lamps_verb(payload: &[u8]) -> Option<ClusterLightVerb> {
    let request = ha_light_command_to_request(payload, |_| true).ok()?;
    Some(light_verb(GroupTargetRequest::Target(request)))
}

fn switch_verb(payload: &[u8]) -> Option<ClusterLightVerb> {
    let power = if switch_command(payload)? { PowerState::On } else { PowerState::Off };
    Some(ClusterLightVerb::Setpoint(LightSetpoint { power, ..LightSetpoint::default() }))
}

pub fn face_channel_action(record: &ClusterRecordDto, payload: &[u8]) -> Result<ClusterAction, &'static str> {
    let verb = if record.is_switch() { switch_verb(payload) } else { lamps_verb(payload) }.ok_or(FACE_COMMAND_UNPARSED)?;
    Ok(ClusterAction::Light { target: ClusterTarget::Channel(record_ref(record)), verb })
}

#[must_use]
pub fn face_scene_action(scene: &ClusterRecordDto) -> ClusterAction {
    ClusterAction::RecallScene { scene: record_ref(scene), scope: ClusterRecallScope::Node }
}

#[must_use]
pub fn record_ref(record: &ClusterRecordDto) -> ClusterRecordRef {
    let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
    ClusterRecordRef { number: record.number, mark }
}
