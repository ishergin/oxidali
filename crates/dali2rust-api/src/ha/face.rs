use dali2rust_contracts::msg::{ClusterAction, ClusterBirthMark, ClusterRecallScope, ClusterRecordRef, ClusterTarget};
use dali2rust_domain::registry::{CapabilityFlagsView, ColorTemperatureRangeView, HaLampView};
use std::collections::HashMap;

use serde_json::{json, Map, Value};

use super::brightness::level_to_ha;
use super::discovery::{entity_label, lamp_discovery_payload, light_entity_payload, EntityBase, HaDevice, LightTopics};
use super::topics::HaTopics;
use super::{ha_light_command_to_request, SCENE_SELECT_NONE};
use crate::http::cluster_info_state::ClusterInfoSource;
use crate::http::cluster_lamps_state::{ClusterLampAddressDto, ClusterLampDto, ClusterLampHaDto};
use crate::http::cluster_records_state::ClusterRecordDto;
use crate::http::handlers::cluster_commands::light_verb;
use crate::http::handlers::cluster_lamp_commands::{declined_refusal, lamp_light_action, stale_refusal, unbound_refusal};
use crate::http::handlers::common::vl_cap_supports_color_mode;
use crate::http::physical_device_state::PhysicalDeviceStateDto;
use crate::http::target_state_request::GroupTargetRequest;

pub mod inputs;

#[cfg(test)]
mod tests;

pub const FACE_COMMAND_SUBSCRIPTIONS: usize = 4;

pub const FACE_PUBLISHED_FILTERS: usize = 9;

pub const FACE_COMMAND_UNPARSED: &str = "invalid_command";

const LIGHT: &str = "light";
const SELECT: &str = "select";
const SCENE_SELECT_OBJECT_ID: &str = "scene_select";
const POWER_ON: &str = "on";
const POWER_OFF: &str = "off";

#[must_use]
pub fn cluster_id(tag: u32) -> String {
    format!("dali-cluster-{tag:08x}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceTopics {
    pub discovery_prefix: String,
    pub cluster_id: String,
    root: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceInputAddress {
    pub node: u8,
    pub adapter: u8,
    pub short_address: u8,
    pub instance: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceCommandTarget {
    Lamp(ClusterLampAddressDto),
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
    pub fn node_availability_topic(&self, node: u8) -> String {
        format!("{}/n{node}/availability", self.root)
    }

    #[must_use]
    pub fn lamp_availability_topic(&self, node: u8, lamp: u8) -> String {
        format!("{}/n{node}/vl/{lamp}/availability", self.root)
    }

    #[must_use]
    pub fn lamp_topic(&self, address: ClusterLampAddressDto, leaf: &str) -> String {
        let ClusterLampAddressDto { node, adapter, lamp } = address;
        format!("{}/n{node}/a{adapter}/vl/{lamp}/{leaf}", self.root)
    }

    #[must_use]
    pub fn inputs_availability_topic(&self, node: u8) -> String {
        format!("{}/n{node}/in/availability", self.root)
    }

    #[must_use]
    pub fn input_topic(&self, address: FaceInputAddress, leaf: &str) -> String {
        let FaceInputAddress { node, adapter, short_address, instance } = address;
        format!("{}/n{node}/a{adapter}/in/{short_address}/{instance}/{leaf}", self.root)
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
        format!("ch{}_{}_{:08x}", record.number, record.birth_mark.generation, record.birth_mark.nonce)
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
        self.discovery_topic(LIGHT, &Self::channel_object_id(record))
    }

    #[must_use]
    pub fn scene_select_discovery_topic(&self) -> String {
        self.discovery_topic(SELECT, SCENE_SELECT_OBJECT_ID)
    }

    #[must_use]
    pub fn command_subscriptions(&self) -> [String; FACE_COMMAND_SUBSCRIPTIONS] {
        let root = &self.root;
        [format!("{root}/+/+/vl/+/set"), format!("{root}/ch/+/set"), format!("{root}/scene_select/set"), self.availability_topic()]
    }

    #[must_use]
    pub fn published_topic_filters(&self) -> [String; FACE_PUBLISHED_FILTERS] {
        let root = &self.root;
        [
            self.availability_topic(),
            format!("{root}/+/availability"),
            format!("{root}/+/+/vl/+/state"),
            format!("{root}/+/vl/+/availability"),
            format!("{root}/+/+/in/+/+/state"),
            format!("{root}/+/in/availability"),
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
            [node, adapter, "vl", lamp, "set"] => lamp_address(node, adapter, lamp).map(FaceCommandTarget::Lamp),
            _ => None,
        }
    }
}

fn lamp_address(node: &str, adapter: &str, lamp: &str) -> Option<ClusterLampAddressDto> {
    let node = node.strip_prefix('n')?.parse().ok()?;
    let adapter = adapter.strip_prefix('a')?.parse().ok()?;
    Some(ClusterLampAddressDto { node, adapter, lamp: lamp.parse().ok()? })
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

#[must_use]
pub fn face_lamp_view(dto: &ClusterLampDto) -> HaLampView {
    let range = dto.lamp.color_temperature_range.as_ref();
    HaLampView {
        virtual_lamp_id: dto.cluster_address.lamp,
        name: dto.lamp.name.clone(),
        ha_entity_enabled: dto.lamp.ha_entity_enabled,
        capabilities: CapabilityFlagsView::from(&dto.lamp.capabilities),
        color_temperature_range: range.map(|range| ColorTemperatureRangeView { min_kelvin: range.min_kelvin, max_kelvin: range.max_kelvin }),
        unreachable: false,
    }
}

#[must_use]
pub fn face_lamp_discovery_json(topics: &FaceTopics, device: &FaceDevice<'_>, dto: &ClusterLampDto, ha: &ClusterLampHaDto) -> String {
    let address = dto.cluster_address;
    let shape = HaTopics::new("", "", "");
    let shape_device = HaDevice { controller_id: "", version: "" };
    let mut payload = lamp_discovery_payload(&shape, &shape_device, address.adapter, &face_lamp_view(dto));
    if let Some(m) = payload.as_object_mut() {
        m.insert("unique_id".into(), json!(ha.unique_id));
        m.insert("state_topic".into(), json!(topics.lamp_topic(address, "state")));
        m.insert("command_topic".into(), json!(topics.lamp_topic(address, "set")));
        let availability = [topics.availability_topic(), topics.node_availability_topic(address.node), topics.lamp_availability_topic(address.node, address.lamp)];
        m.insert("availability".into(), json!(availability.map(|topic| json!({ "topic": topic }))));
        m.insert("device".into(), device.to_json());
    }
    payload.to_string()
}

fn power_known(state: &PhysicalDeviceStateDto) -> Option<bool> {
    match state.power.as_str() {
        POWER_ON => Some(true),
        POWER_OFF => Some(false),
        _ => None,
    }
}

#[must_use]
pub fn face_lamp_available(dto: &ClusterLampDto) -> bool {
    let heard = matches!(dto.source, ClusterInfoSource::Own | ClusterInfoSource::Cached);
    heard && dto.lamp.state.error.is_none() && power_known(&dto.lamp.state).is_some()
}

#[must_use]
pub fn face_lamp_state_json(dto: &ClusterLampDto) -> Option<String> {
    let state = &dto.lamp.state;
    let on = power_known(state).filter(|_| face_lamp_available(dto))?;
    let mut m = Map::new();
    m.insert("state".into(), json!(if on { "ON" } else { "OFF" }));
    if let Some(level) = state.level.filter(|level| on && *level > 0) {
        m.insert("brightness".into(), json!(level_to_ha(level)));
    }
    insert_colour(&mut m, state);
    Some(Value::Object(m).to_string())
}

fn insert_colour(m: &mut Map<String, Value>, state: &PhysicalDeviceStateDto) {
    let colour = match state.color_mode.as_str() {
        "cct" => state.color_temperature_kelvin.map(|kelvin| ("color_temp", "color_temp", json!(kelvin))),
        "xy" => state.xy.map(|xy| ("xy", "color", json!({ "x": xy.x, "y": xy.y }))),
        "rgb" | "rgbwaf" => state.rgb.as_ref().map(|rgb| ("rgb", "color", json!({ "r": rgb.r, "g": rgb.g, "b": rgb.b }))),
        _ => None,
    };
    if let Some((mode, key, value)) = colour {
        m.insert("color_mode".into(), json!(mode));
        m.insert(key.into(), value);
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
    let light = LightTopics { state: topics.channel_topic(record.number, "state"), command: topics.channel_topic(record.number, "set") };
    Value::Object(light_entity_payload(base, &CHANNEL_CAPABILITIES, light)).to_string()
}

#[must_use]
pub fn face_channel_state_json(on: Option<bool>) -> String {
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

pub fn face_lamp_action(
    dto: &ClusterLampDto,
    (refusal, accepts): (Option<&'static str>, Option<bool>),
    payload: &[u8],
) -> Result<ClusterAction, &'static str> {
    refusal.or_else(|| stale_refusal(dto)).map_or(Ok(()), Err)?;
    let request = ha_light_command_to_request(payload, |mode| vl_cap_supports_color_mode(&dto.lamp, mode))
        .map_err(|_| FACE_COMMAND_UNPARSED)?;
    unbound_refusal(dto).or_else(|| declined_refusal(accepts)).map_or(Ok(()), Err)?;
    Ok(lamp_light_action(dto, request))
}

pub fn face_channel_action(record: &ClusterRecordDto, payload: &[u8]) -> Result<ClusterAction, &'static str> {
    let request = ha_light_command_to_request(payload, |_| true).map_err(|_| FACE_COMMAND_UNPARSED)?;
    let verb = light_verb(GroupTargetRequest::Target(request));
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
