use dali2rust_contracts::msg::PolicyException;
use dali2rust_domain::registry::{MemoryBankSummaryView, PhysicalDeviceAttributesView};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

const CLUSTER_BLOCK_SIZE: usize = dali2rust_domain::registry::CLUSTER_NUMBERS_PER_NODE as usize;

pub const ADAPTERS_SLICE_VERSION: u32 = 9;
pub const GROUPS_SLICE_VERSION: u32 = 10;
pub const VIRTUAL_LAMPS_SLICE_VERSION: u32 = 9;
pub const PHYSICAL_DEVICES_SLICE_VERSION: u32 = 16;
pub const SCENES_SLICE_VERSION: u32 = 11;
pub const HCL_SCHEDULES_SLICE_VERSION: u32 = 9;
pub const POLLER_SETTINGS_SLICE_VERSION: u32 = 12;
pub const INPUT_DEVICES_SLICE_VERSION: u32 = 1;
pub const DALI_SETTINGS_SLICE_VERSION: u32 = 11;
pub const REDUNDANCY_SETTINGS_SLICE_VERSION: u32 = 2;
pub const POLICIES_SLICE_VERSION: u32 = 2;
pub const HOME_ASSISTANT_SETTINGS_SLICE_VERSION: u32 = 2;
pub const DISPLAY_SETTINGS_SLICE_VERSION: u32 = 1;
pub const CLUSTER_SETTINGS_SLICE_VERSION: u32 = 2;
pub const CLUSTER_CHANNEL_PARTS_SLICE_VERSION: u32 = 2;
pub const CLUSTER_SCENE_PARTS_SLICE_VERSION: u32 = 1;
pub const CLUSTER_CHANNEL_COPIES_SLICE_VERSION: u32 = 1;
pub const CLUSTER_SCENE_COPIES_SLICE_VERSION: u32 = 1;
pub const CLUSTER_PLACEMENT_SLICE_VERSION: u32 = 1;
pub const HA_DELIVERED_SLICE_VERSION: u32 = 1;
pub const BUTTONS_SLICE_VERSION: u32 = 2;
pub const KEY_ACTIONS_SLICE_VERSION: u32 = 1;







#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistenceEnvelope<T> {
    pub version: u32,
    pub data: T,
}

impl<T> PersistenceEnvelope<T> {
    pub fn new(version: u32, data: T) -> Self {
        Self { version, data }
    }
}

pub fn encode_persistence_blob<T: Serialize + ?Sized>(
    value: &T,
) -> Result<Vec<u8>, postcard::Error> {
    postcard::to_allocvec(value)
}

pub fn decode_persistence_blob<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, postcard::Error> {
    postcard::from_bytes(bytes)
}

pub fn decode_versioned_slice<T: DeserializeOwned>(
    bytes: &[u8],
    expected: u32,
) -> Result<T, SliceDecodeError> {
    let (version, body) =
        postcard::take_from_bytes::<u32>(bytes).map_err(SliceDecodeError::Malformed)?;
    if version != expected {
        return Err(SliceDecodeError::Version { found: version, expected });
    }
    postcard::from_bytes(body).map_err(SliceDecodeError::Malformed)
}

pub fn decode_grown_slice<Now: DeserializeOwned, Before: DeserializeOwned>(
    bytes: &[u8],
    version: u32,
    grow: impl FnOnce(Before) -> Now,
) -> Result<Now, SliceDecodeError> {
    decode_versioned_slice(bytes, version)
        .or_else(|whole| decode_versioned_slice(bytes, version).map(grow).map_err(|_| whole))
}

#[derive(Debug)]
pub enum SliceDecodeError {
    Version { found: u32, expected: u32 },
    Malformed(postcard::Error),
}

impl core::fmt::Display for SliceDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Version { found, expected } => {
                write!(f, "unsupported persistence version: {found} (this build writes {expected})")
            }
            Self::Malformed(e) => write!(f, "malformed persistence blob: {e}"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableAdapterSlice {
    pub adapters: Vec<PersistableAdapterRow>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableAdapterRow {
    pub adapter_id: u8,
    pub name: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableHclSchedulesSlice {
    pub schedules: Vec<PersistableHclSchedule>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableHclSchedule {
    pub schedule_id: String,
    pub enabled: bool,
    pub algorithm: u8,
    pub active_days_mask: u8,
    pub latitude_microdeg: Option<i32>,
    pub longitude_microdeg: Option<i32>,
    pub targets: Vec<PersistableHclTarget>,
    pub points: Vec<PersistableHclPoint>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PersistableHclTarget {
    pub adapter_id: u8,
    pub scope: u8,
    pub group_mask: u16,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PersistableHclPoint {
    pub time_ref: u8,
    pub offset_minutes: i16,
    pub level_mode: u8,
    pub level: Option<u8>,
    pub color_temperature_kelvin: Option<u16>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PersistablePollerSettingsSlice {
    pub enabled: bool,
    pub interval_ms: u32,
    pub attribute_groups_mask: u16,
    pub include_dt8_color: bool,
    pub skip_unbound_virtual_lamps: bool,
    pub include_energy: bool,
    pub include_diagnostics: bool,
    pub power_cycle_watch: bool,
    pub button_watch: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PollerSettingsBeforeButtonWatchSlice {
    pub enabled: bool,
    pub interval_ms: u32,
    pub attribute_groups_mask: u16,
    pub include_dt8_color: bool,
    pub skip_unbound_virtual_lamps: bool,
    pub include_energy: bool,
    pub include_diagnostics: bool,
    pub power_cycle_watch: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PersistableDaliSettingsSlice {
    pub dt8_auto_activation_repair: bool,
    pub dt8_rgbwaf_control_assert: bool,
    pub application_active: bool,
    pub device_short_address: Option<u8>,
    pub random_address: u32,
    pub device_groups: u32,
    pub operating_mode: u8,
    pub power_cycle_notification: bool,
    pub set_by: dali2rust_domain::registry::BusUnitSetBy,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct DaliSettingsBeforeBusUnitSlice {
    pub dt8_auto_activation_repair: bool,
    pub dt8_rgbwaf_control_assert: bool,
    pub application_active: bool,
    pub device_short_address: Option<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableRedundancySettingsSlice {
    pub enabled: bool,
    pub standby_role: bool,
    pub probe_interval_ms: u32,
    pub takeover_after_missed: u8,
    pub boot_listen_ms: u32,
    pub peer_device_short_address: Option<u8>,
    pub peer_url: String,
    pub confirmed_groups: Vec<PersistableControllersGroup>,
    pub joined_groups: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RedundancySettingsBeforeConfirmedGroupsSlice {
    pub enabled: bool,
    pub standby_role: bool,
    pub probe_interval_ms: u32,
    pub takeover_after_missed: u8,
    pub boot_listen_ms: u32,
    pub peer_device_short_address: Option<u8>,
    pub peer_url: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PersistableDisplaySettingsSlice {
    pub enabled: bool,
    pub i2c_address: u8,
    pub upside_down: bool,
    pub screensaver_timeout_s: u32,
    pub pages_mask: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterPlacementRow {
    pub adapter_id: u8,
    pub cluster_lamps: u64,
    pub ha_cluster_lamps: u64,
    pub ha_cluster_groups: u16,
    pub ha_cluster_scene_select: bool,
    pub ha_cluster_input_devices: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableClusterPlacementSlice {
    pub adapters: Vec<PersistableClusterPlacementRow>,
    pub ha_cluster_new_entities: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PersistableHaEntities {
    pub lamps: u64,
    pub groups: u16,
    pub scene_select: bool,
    pub input_devices: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableHaDeliveredRow {
    pub adapter_id: u8,
    pub controller: PersistableHaEntities,
    pub cluster: PersistableHaEntities,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableHaDeliveredSlice {
    pub identity: u32,
    pub cluster_tag: u32,
    pub adapters: Vec<PersistableHaDeliveredRow>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableButton {
    pub adapter_id: u8,
    pub short_address: u8,
    pub gtin: Option<[u8; 6]>,
    pub firmware: Option<[u8; 2]>,
    pub serial: [u8; 8],
    pub hardware: Option<[u8; 2]>,
    pub port_mode: Option<u8>,
    pub generation: u16,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableControllersGroup {
    pub adapter_id: u8,
    pub group: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableButtonSettings {
    pub adapter_id: u8,
    pub short_address: u8,
    pub generation: u16,
    pub read_at_ms: u64,
    pub record: Vec<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableButtonsWithoutSettings {
    pub buttons: Vec<PersistableButton>,
    pub controllers_groups: Vec<PersistableControllersGroup>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableButtonsWithoutReplacements {
    pub buttons: Vec<PersistableButton>,
    pub controllers_groups: Vec<PersistableControllersGroup>,
    pub settings: Vec<PersistableButtonSettings>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReplacementStage {
    #[default]
    Awaited,
    Finished,
    LeavesItsDevice,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PersistableButtonReplacement {
    pub serial: [u8; 8],
    pub adapter_id: u8,
    pub short_address: u8,
    pub left_short_address: u8,
    pub stage: ReplacementStage,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableButtonsSlice {
    pub buttons: Vec<PersistableButton>,
    pub controllers_groups: Vec<PersistableControllersGroup>,
    pub settings: Vec<PersistableButtonSettings>,
    pub replacements: Vec<PersistableButtonReplacement>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableKeyAction {
    pub key: dali2rust_contracts::msg::KeyAddress,
    pub action: dali2rust_domain::key_actions::KeyAction,
    pub own_standin: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistableKeyIndicator {
    pub key: dali2rust_contracts::msg::KeyAddress,
    pub shows: dali2rust_contracts::msg::KeyIndicatorShows,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistableKeyRoom {
    pub key: dali2rust_contracts::msg::KeyAddress,
    pub room: dali2rust_contracts::msg::KeyRoom,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableKeyActionsSlice {
    pub keys: Vec<PersistableKeyAction>,
    pub indicators: Vec<PersistableKeyIndicator>,
    pub rooms: Vec<PersistableKeyRoom>,
}

#[derive(Deserialize)]
pub struct KeyActionsBeforeRoomsSlice {
    pub keys: Vec<PersistableKeyAction>,
    pub indicators: Vec<PersistableKeyIndicator>,
}

#[derive(Deserialize)]
pub struct KeyActionsBeforeIndicatorsSlice {
    pub keys: Vec<PersistableKeyAction>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterSettingsSlice {
    pub enabled: bool,
    pub cluster_name: String,
    pub node_number: u8,
    pub port: u16,
    pub wire_same_as: Option<u8>,
    pub forward_operator: bool,
    pub forward_home_assistant: bool,
    pub forward_hcl: bool,
    pub forward_foreign_master: bool,
    pub accept_all_lamps: bool,
    pub send_all_lamps: bool,
    pub accept_single_lamps: bool,
    pub wire_protection: bool,
    pub channels: Vec<PersistableClusterRecord>,
    pub channel_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub scenes: Vec<PersistableClusterRecord>,
    pub scene_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub share_input_events: bool,
    pub forward_rules: bool,
    pub channel_tombstones: Vec<PersistableClusterTombstone>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterSlice {
    pub settings: PersistableClusterSettingsSlice,
    pub channel_switches: u16,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ClusterSettingsBeforeTombstonesSlice {
    pub enabled: bool,
    pub cluster_name: String,
    pub node_number: u8,
    pub port: u16,
    pub wire_same_as: Option<u8>,
    pub forward_operator: bool,
    pub forward_home_assistant: bool,
    pub forward_hcl: bool,
    pub forward_foreign_master: bool,
    pub accept_all_lamps: bool,
    pub send_all_lamps: bool,
    pub accept_single_lamps: bool,
    pub wire_protection: bool,
    pub channels: Vec<PersistableClusterRecord>,
    pub channel_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub scenes: Vec<PersistableClusterRecord>,
    pub scene_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub share_input_events: bool,
    pub forward_rules: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ClusterSettingsBeforeRulesSlice {
    pub enabled: bool,
    pub cluster_name: String,
    pub node_number: u8,
    pub port: u16,
    pub wire_same_as: Option<u8>,
    pub forward_operator: bool,
    pub forward_home_assistant: bool,
    pub forward_hcl: bool,
    pub forward_foreign_master: bool,
    pub accept_all_lamps: bool,
    pub send_all_lamps: bool,
    pub accept_single_lamps: bool,
    pub wire_protection: bool,
    pub channels: Vec<PersistableClusterRecord>,
    pub channel_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub scenes: Vec<PersistableClusterRecord>,
    pub scene_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub share_input_events: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ClusterSettingsBeforeInputsSlice {
    pub enabled: bool,
    pub cluster_name: String,
    pub node_number: u8,
    pub port: u16,
    pub wire_same_as: Option<u8>,
    pub forward_operator: bool,
    pub forward_home_assistant: bool,
    pub forward_hcl: bool,
    pub forward_foreign_master: bool,
    pub accept_all_lamps: bool,
    pub send_all_lamps: bool,
    pub accept_single_lamps: bool,
    pub wire_protection: bool,
    pub channels: Vec<PersistableClusterRecord>,
    pub channel_generations: [u32; CLUSTER_BLOCK_SIZE],
    pub scenes: Vec<PersistableClusterRecord>,
    pub scene_generations: [u32; CLUSTER_BLOCK_SIZE],
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistableClusterCopiesSlice {
    pub copies: Vec<PersistableClusterCopy>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterCopy {
    pub number: u8,
    pub generation: u32,
    pub nonce: u32,
    pub name: String,
    pub revision: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterPartsSlice<P = PersistableClusterPart> {
    pub parts: Vec<P>,
}

impl<P> Default for PersistableClusterPartsSlice<P> {
    fn default() -> Self {
        Self { parts: Vec::new() }
    }
}

pub type PersistableChannelPartsSlice = PersistableClusterPartsSlice<PersistableChannelPart>;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableChannelPart {
    pub part: PersistableClusterPart,
    pub taken: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterPart {
    pub adapter: u8,
    pub local: u8,
    pub number: u8,
    pub generation: u32,
    pub nonce: u32,
    pub send: bool,
    pub accept: bool,
    pub revision: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterTombstone {
    pub index: u8,
    pub generation: u32,
    pub nonce: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PersistableClusterRecord {
    pub index: u8,
    pub generation: u32,
    pub nonce: u32,
    pub name: String,
    pub revision: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistablePoliciesSlice {
    pub system_failure_level: Option<u8>,
    pub power_on_level: Option<u8>,
    pub apply_on_discovery: bool,
    pub exceptions: Vec<PolicyException>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PersistableHomeAssistantSettingsSlice {
    pub enabled: bool,
    pub broker_host: String,
    pub broker_port: u16,
    pub broker_username: String,
    pub broker_password: String,
    pub discovery_prefix: String,
    pub state_topic_prefix: String,
    pub controller_id: String,
    pub publish_qos: u8,
    pub retain_state: bool,
    pub retain_discovery: bool,
    pub expose_input_devices: bool,
    pub show_cluster: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableVirtualLampsSlice {
    pub adapter_id: u8,
    pub lamps: Vec<PersistableVlRecord>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableGroupsSlice {
    pub adapter_id: u8,
    pub groups: Vec<PersistableGroupRecord>,
    pub rows: Vec<PersistableGroupMatrixRow>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableGroupRecord {
    pub group_id: u8,
    pub name: String,
    pub ha_entity_enabled: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableGroupMatrixRow {
    pub virtual_lamp_id: u8,
    pub desired_groups_mask: u16,
    pub desired_seeded: bool,
    pub desired_from_operator: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableSceneSlice {
    pub adapter_id: u8,
    pub scene_id: u8,
    pub name: String,
    pub ha_select_enabled: bool,
    pub rows: Vec<PersistableSceneRow>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableSceneRow {
    pub virtual_lamp_id: u8,
    pub included: bool,
    pub desired_seeded: bool,
    pub desired_from_operator: bool,
    pub power: Option<dali2rust_contracts::msg::PowerState>,
    pub level: Option<u8>,
    pub color: Option<dali2rust_contracts::msg::ColorValue>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistableVlRecord {
    pub virtual_lamp_id: u8,
    pub name: String,
    pub ha_entity_enabled: bool,
    pub binding_short: Option<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistablePhysicalDevicesSlice {
    pub adapter_id: u8,
    pub devices: Vec<PersistablePhysicalDeviceRecord>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistablePhysicalDeviceRecord {
    pub short_address: u8,
    pub random_address: Option<u32>,
    pub name: String,
    pub notes: Option<String>,
    pub device_type_override: Option<dali2rust_contracts::msg::DeviceType>,
    pub color_mode_override: Option<dali2rust_contracts::msg::ColorMode>,
    pub attributes: PhysicalDeviceAttributesView,
    pub memory_banks: Vec<MemoryBankSummaryView>,
    pub device_type_discovered: dali2rust_contracts::msg::DeviceType,
    pub color_mode_discovered: dali2rust_contracts::msg::ColorMode,
    pub cap_cct: bool,
    pub cap_xy: bool,
    pub cap_rgb: bool,
    pub tc_coolest_mirek: Option<u16>,
    pub tc_warmest_mirek: Option<u16>,
    pub dt8_auto_activation_repair: Option<bool>,
    pub dt8_rgbwaf_control_assert: Option<bool>,
    pub cap_rgbwaf: bool,
    pub supported_device_types: Option<dali2rust_contracts::msg::DeviceTypeSet>,
}

#[cfg(test)]
mod extended_fade_shape_tests {
    use super::{decode_persistence_blob, encode_persistence_blob};
    use dali2rust_domain::registry::{AttributeSource, ExtendedAttributesView, ObservedValue};
    use serde::Serialize;

    #[derive(Serialize)]
    struct ExtendedAttributesBeforeWidening {
        fade_time_ms: Option<ObservedValue<u16>>,
        version_number: Option<ObservedValue<u8>>,
    }

    fn observed<T>(value: T) -> ObservedValue<T> {
        ObservedValue { value, source: AttributeSource::Readback, last_read_ms: Some(1_234), last_write_confirmed_ms: None }
    }

    #[test]
    fn a_physical_devices_slice_written_with_a_u16_extended_fade_still_decodes() {
        let before = ExtendedAttributesBeforeWidening {
            fade_time_ms: Some(observed(u16::MAX)),
            version_number: Some(observed(2)),
        };
        let blob = encode_persistence_blob(&before).expect("encode");
        let after: ExtendedAttributesView = decode_persistence_blob(&blob).expect(
            "postcard writes u16 and u32 as the same varint, so the slice keeps its version",
        );
        assert_eq!(after.fade_time_ms, Some(observed(u32::from(u16::MAX))));
        assert_eq!(after.version_number, Some(observed(2)));
    }
}

#[cfg(test)]
mod colour_shape_tests {
    use super::{encode_persistence_blob, SCENES_SLICE_VERSION};
    use dali2rust_contracts::msg::{ColorMode, ColorValue};

    #[test]
    fn scene_colour_wire_shape_is_frozen() {
        const FROZEN_V10: &[u8] = &[
            0x05,
            0x8C, 0x15,
            0xE8, 0x07,
            0xD0, 0x0F,
            0x01, 0x02, 0x03,
            0x04, 0x05, 0x06,
        ];
        let sample = ColorValue {
            mode: ColorMode::Rgbwaf,
            color_temperature_kelvin: 2700,
            x: 1000,
            y: 2000,
            r: 1,
            g: 2,
            b: 3,
            w: 4,
            a: 5,
            f: 6,
        };
        assert_eq!(
            encode_persistence_blob(&sample).expect("encode colour"),
            FROZEN_V10,
            "ColorValue changed shape: bump SCENES_SLICE_VERSION (currently {SCENES_SLICE_VERSION}) \
             and re-freeze these bytes"
        );
    }
}
