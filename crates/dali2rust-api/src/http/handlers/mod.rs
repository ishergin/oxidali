pub mod commissioning;
pub mod adapters;
pub mod common;
pub mod controller;
pub mod diagnostics;
pub mod button_firmware;
pub mod firmware;
pub mod groups;
pub mod hcl;
pub mod input_device_keys;
pub mod input_devices;
pub mod rules;
pub mod hcl_override;
pub mod hcl_validate;
pub mod night;
pub mod room_fade;
pub mod rooms;
pub mod health;
pub mod json_command;
pub mod master_switches;
pub mod memory_luminaire;
pub mod operation_dispatch;
pub mod operations;
pub mod physical_devices;
pub(crate) mod resource_surface;
pub mod scenes;
pub mod settings_home_assistant;
pub mod cluster;
pub mod channel_group_guard;
pub mod cluster_channel_lamps;
pub mod cluster_commands;
pub mod cluster_group_map;
pub mod cluster_info;
pub mod cluster_lamp_commands;
pub mod cluster_lamps;
pub mod cluster_status;
pub mod cluster_part_relay;
pub mod cluster_parts;
pub mod cluster_relay;
pub mod cluster_records;
pub mod config_transfer;
pub mod policies;
pub mod redundancy;
pub mod settings_dali;
pub mod settings_redundancy;
pub mod settings_poller;
pub mod settings_display;
pub mod static_assets;
pub mod stats;
pub mod time;
pub mod virtual_lamps;

pub use adapters::{AdapterGetHandler, AdapterPatchHandler, AdaptersListHandler};
pub use controller::ControllerSummaryHandler;
pub use groups::{
    GroupApplyHandler, GroupGetHandler, GroupMembershipMatrixGetHandler,
    GroupMembershipMatrixWriteHandler, GroupPatchHandler, GroupTargetStateHandler,
    GroupsListHandler,
};
pub use json_command::{DaliCommandMapper, JsonCommandHandler, LevelMapper, RawMapper};
pub use memory_luminaire::PhysicalDeviceMemoryLuminaireHandler;
pub use operations::{OperationGetHandler, OperationsListHandler};
pub use scenes::{
    SceneApplyHandler, SceneGetHandler, SceneMatrixGetHandler, SceneMatrixWriteHandler,
    ScenePatchHandler, SceneRecallHandler, ScenesListHandler,
};
pub use physical_devices::{
    AdapterDiscoveryRunsHandler, PhysicalDeviceAttributeReadsHandler,
    PhysicalDeviceAttributesHandler, PhysicalDeviceGetHandler, PhysicalDeviceMemoryBanksHandler,
    PhysicalDevicePatchHandler, PhysicalDeviceTargetStateHandler,
    PhysicalDeviceWriteAttributesHandler, PhysicalDevicesListHandler,
};
pub use virtual_lamps::{
    VirtualLampBindingDeleteHandler, VirtualLampBindingPutHandler, VirtualLampGetHandler,
    VirtualLampPatchHandler, VirtualLampTargetStateHandler, VirtualLampsListHandler,
};
pub use time::TimeHandler;
