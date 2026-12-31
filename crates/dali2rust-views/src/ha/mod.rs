pub mod brightness;
pub mod command;
pub mod discovery;
pub mod face;
pub mod state;
pub mod switch;
pub mod topics;

use dali2rust_contracts::msg::LightSetpoint;
use dali2rust_domain::registry::{HaGroupView, HaLampView, HaSceneView};

pub fn input_instance_discovery_json(
    topics: &HaTopics,
    device: &HaDevice<'_>,
    adapter_id: u8,
    device_name: Option<&str>,
    short_address: u8,
    instance_number: u8,
    instance_type: u8,
) -> Option<String> {
    discovery::input_instance_discovery_payload(
        topics,
        device,
        adapter_id,
        device_name,
        short_address,
        instance_number,
        instance_type,
    )
    .map(|payload| payload.to_string())
}

pub fn lamp_discovery_json(
    topics: &HaTopics,
    device: &HaDevice<'_>,
    adapter_id: u8,
    lamp: &HaLampView,
) -> String {
    lamp_discovery_payload(topics, device, adapter_id, lamp).to_string()
}

pub fn group_discovery_json(
    topics: &HaTopics,
    device: &HaDevice<'_>,
    adapter_id: u8,
    group: &HaGroupView,
) -> String {
    group_discovery_payload(topics, device, adapter_id, group).to_string()
}

pub fn scene_select_discovery_json(
    topics: &HaTopics,
    device: &HaDevice<'_>,
    adapter_id: u8,
    scenes: &[HaSceneView],
) -> String {
    scene_select_discovery_payload(topics, device, adapter_id, scenes).to_string()
}

pub fn light_state_json(setpoint: &LightSetpoint) -> String {
    light_state_payload(setpoint).to_string()
}

pub fn group_state_json(state: &dali2rust_domain::registry::HaGroupStateView) -> String {
    group_state_payload(state).to_string()
}

pub fn scene_select_state(active: Option<u8>, scenes: &[HaSceneView]) -> String {
    active
        .and_then(|id| scenes.iter().find(|s| s.scene_id == id))
        .map_or_else(|| SCENE_SELECT_NONE.to_string(), scene_option_label)
}

pub use brightness::{ha_to_level, level_to_ha, HA_BRIGHTNESS_SCALE};
pub use discovery::{
    group_discovery_payload, input_component, input_state_is_retained, lamp_discovery_payload, scene_option_label,
    scene_select_discovery_payload, supported_color_modes, HaDevice, DISCOVERY_RETRACTION,
    SCENE_SELECT_NONE,
};
pub use command::{caps_accept, caps_accept_for_group, ha_light_command_to_request};
pub use state::{group_state_payload, input_event_state_payload, input_reading_state_payload, light_state_payload};
pub use switch::{key_switch_discovery_json, master_switch_discovery_json, night_switch_discovery_json, switch_command, switch_state, SWITCH};
pub use topics::{is_topic_safe, HaCommandTarget, HaTopics, COMMAND_SUBSCRIPTIONS, NIGHT_OBJECT_ID};
