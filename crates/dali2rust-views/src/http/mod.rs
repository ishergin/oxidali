#[macro_use]
mod widest;
pub mod adapter_state;
pub mod diagnostics_state;
pub mod group_state;
pub mod ha_device;
pub mod hcl_state;
pub mod health_state;
pub mod hex_id;
pub mod lenient;
pub mod button_firmware_state;
pub mod button_settings;
pub mod button_statistics;
pub mod input_device_state;
pub mod rules_state;
pub mod physical_device_state;
pub mod home_assistant_settings_state;
pub mod dali_settings_state;
pub mod policies_state;
pub mod redundancy_settings_state;
pub mod redundancy_state;
pub mod role;
pub mod firmware_state;
pub mod poller_settings_state;
pub mod cluster_info_state;
pub mod cluster_inputs_state;
pub mod cluster_lamps_state;
pub mod cluster_parts_state;
pub mod cluster_records_state;
pub mod cluster_settings_state;
pub mod cluster_status_state;
pub mod display_settings_state;
pub mod scene_state;
pub(crate) mod settings_surface;
pub mod stats_causes_state;
pub mod stats_state;
pub mod target_state_request;
pub mod types;
pub mod virtual_lamp_state;
pub mod config_transfer;
pub mod dali_command_body;
mod json_node;
pub mod json_util;
pub mod key_actions;
pub mod key_indicators;
pub mod relay_answer;
pub mod room_fade_state;
pub mod room_company;
mod room_sensors;
pub mod rooms_state;
pub mod master_switches_state;
pub mod night_state;

pub use adapter_state::{
    AdapterDto, AdapterHttpState, AdapterHttpStateBridge, AdapterLimitsDto,
    AdapterSettingsApplyWatch, AdapterSettingsApplyWatchBridge, AdaptersListBody,
};
pub use hcl_state::{
    hcl_schedule_view_to_dto, HclLocationDto, HclScheduleDto, HclScheduleHttpState,
    HclScheduleHttpStateBridge, HclSchedulePointDto, HclSchedulesListBody, HclTargetDto,
};
pub use group_state::{
    GroupDto, GroupHttpState, GroupHttpStateBridge, GroupMetadataApplyWatch,
    GroupMetadataApplyWatchBridge,
    GroupMembershipMatrixDto, GroupMembershipMatrixRowDto, GroupMatrixGroupDto, GroupsListBody,
};
pub use physical_device_state::{
    PhysicalDeviceHttpStateBridge, PhysicalDevicePatchWatch, PhysicalDevicePatchWatchBridge,
};
pub use scene_state::{
    SceneDto, SceneHttpState, SceneHttpStateBridge,
    SceneMatrixDto, SceneMatrixRowDto, SceneMetadataApplyWatch,
    SceneMetadataApplyWatchBridge, SceneRowStateDto, ScenesListBody,
};
pub use types::HttpBody;
pub use virtual_lamp_state::{
    VirtualLampBindingApplyWatch, VirtualLampBindingApplyWatchBridge, VirtualLampBindingDto,
    VirtualLampDto, VirtualLampHttpState, VirtualLampHttpStateBridge, VirtualLampPatchWatch,
    VirtualLampPatchWatchBridge, VirtualLampsListBody,
};
