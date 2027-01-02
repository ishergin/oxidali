use serde::{Deserialize, Serialize};

use super::cluster::{
    ClusterAction, ClusterCopyAction, ClusterForwarding, ClusterLampsEntry, ClusterLampsRequest,
    ClusterPartLink, ClusterPlacementEntity, ClusterPlacementSetting, ClusterRecordAction, HaHome, ClusterRecordKind, ClusterSourceClass, ClusterTakenRecord, ClusterTextField,
};
use super::bounded::{FixedItems, FixedText32, FixedText48, FixedText60, FixedText64, FixedText96};
use super::device_firmware::{ButtonPackageAction, DeviceFirmwareStep};
use super::id_set::IdSet;
use super::kinds::{
    CommissioningStep, ConfigWriteResource, DaliTargetScope, DeviceTypeSet, DimDirection, DiscoveryMode,
    HclAlgorithm,
    HclLevelMode,
    HclTargetScope, HclTimeRef, InitialiseScope, LevelPreset, MemoryBankReadPreset, OperationType, PowerState, ProbeAudience, RoomVerb, StepKind,
    NightMarks, NightScope,
    RuntimeSource,
};
use super::payload_macros::declare_bus_payloads;
use super::state::{ColorValue, Dt7SwitchingWrite, LightSetpoint, RuntimeObservation};
use super::wire::DaliCommandPayload;

pub const MAX_GROUP_MATRIX_ROWS_PER_COMMAND: usize = 16;
pub type GroupMatrixDesiredRowList =
    FixedItems<GroupMatrixDesiredRow, MAX_GROUP_MATRIX_ROWS_PER_COMMAND>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMatrixDesiredRow {
    pub virtual_lamp_id: u8,
    pub desired_groups_mask: u16,
}

pub const MAX_POLICY_EXCEPTIONS: usize = 32;
pub type PolicyExceptionList = FixedItems<PolicyException, MAX_POLICY_EXCEPTIONS>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PolicyException {
    pub adapter_id: u8,
    pub short_address: u8,
}

pub const MAX_SCENE_MATRIX_ROWS_PER_COMMAND: usize = 4;
pub type SceneMatrixDesiredRowList =
    FixedItems<SceneMatrixDesiredRow, MAX_SCENE_MATRIX_ROWS_PER_COMMAND>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaliSceneTargetState {
    pub power: Option<PowerState>,
    pub level: Option<u8>,
    pub color: Option<ColorValue>,
}

impl DaliSceneTargetState {
    #[must_use]
    pub const fn stored_level(&self) -> u8 {
        match (self.power, self.level) {
            (Some(PowerState::Off), _) | (_, None) => 0,
            (_, Some(level)) => level,
        }
    }

    #[must_use]
    pub fn stores_as(&self, other: &Self) -> bool {
        self.stored_level() == other.stored_level() && self.color == other.color
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneMatrixDesiredRow {
    pub virtual_lamp_id: u8,
    pub included: bool,
    pub target: Option<DaliSceneTargetState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SceneProgramAction {
    Write,
    Update,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DaliProgramTarget {
    VirtualLamp { virtual_lamp_id: u8 },
    Short { short_address: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupMembershipAction {
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeRegistryUpdateEntry {
    pub virtual_lamps: IdSet,
    pub short_address: Option<u8>,
    pub setpoint: Option<LightSetpoint>,
    pub observation: Option<RuntimeObservation>,
    pub last_dapc_source: Option<super::kinds::LastDapcSource>,
    pub source: RuntimeSource,
    pub observed_at_mono_ms: Option<u32>,
    pub hold_hcl: bool,
}

impl Default for RuntimeRegistryUpdateEntry {
    fn default() -> Self {
        Self {
            virtual_lamps: IdSet::EMPTY,
            short_address: None,
            setpoint: None,
            observation: None,
            last_dapc_source: None,
            source: RuntimeSource::Poller,
            observed_at_mono_ms: None,
            hold_hcl: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LuminaireNumbers {
    pub patch_mask: u16,
    pub year: u8,
    pub week: u8,
    pub nominal_input_power_w: u16,
    pub power_at_minimum_w: u16,
    pub nominal_min_ac_voltage_v: u16,
    pub nominal_max_ac_voltage_v: u16,
    pub nominal_light_output_lm: u32,
    pub cri: u8,
    pub cct_kelvin: u16,
    pub light_distribution_type: u8,
    pub lamp_current_ma: u16,
}

impl LuminaireNumbers {
    pub const PATCH_YEAR: u16 = 1 << 0;
    pub const PATCH_WEEK: u16 = 1 << 1;
    pub const PATCH_NOMINAL_INPUT_POWER_W: u16 = 1 << 2;
    pub const PATCH_POWER_AT_MINIMUM_W: u16 = 1 << 3;
    pub const PATCH_NOMINAL_MIN_AC_VOLTAGE_V: u16 = 1 << 4;
    pub const PATCH_NOMINAL_MAX_AC_VOLTAGE_V: u16 = 1 << 5;
    pub const PATCH_NOMINAL_LIGHT_OUTPUT_LM: u16 = 1 << 6;
    pub const PATCH_CRI: u16 = 1 << 7;
    pub const PATCH_CCT_KELVIN: u16 = 1 << 8;
    pub const PATCH_LIGHT_DISTRIBUTION_TYPE: u16 = 1 << 9;
    pub const PATCH_LAMP_CURRENT_MA: u16 = 1 << 10;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LuminaireTextField {
    LuminaireColour,
    LuminaireIdentification,
    LightDistribution,
    OemName,
    CustomerStockingNumber,
    FreeUse,
}

pub type LuminaireText = FixedText60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LuminaireTextWrite {
    pub field: LuminaireTextField,
    pub text: LuminaireText,
}

pub const MAX_HCL_TARGETS_PER_COMMAND: usize = 4;
pub type HclTargetList = FixedItems<HclTargetRow, MAX_HCL_TARGETS_PER_COMMAND>;

pub const MAX_HCL_POINTS_PER_COMMAND: usize = 2;
pub type HclPointList = FixedItems<HclSchedulePointRow, MAX_HCL_POINTS_PER_COMMAND>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HclTargetRow {
    pub adapter_id: u8,
    pub scope: HclTargetScope,
    pub group_mask: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HclSchedulePointRow {
    pub time_ref: HclTimeRef,
    pub offset_minutes: i16,
    pub level_mode: HclLevelMode,
    pub level: Option<u8>,
    pub color_temperature_kelvin: Option<u16>,
}

declare_bus_payloads! {
    union BusCommandPayload;
    names COMMAND_VARIANT_NAMES;
    tests command_payload_tests;
    probe crate::msg::payload_test_samples::command_probe;
    extern {
        DaliCommandPayload {
            budget = DaliCommandPayload {
                wire_address: u8::MAX,
                command: u8::MAX,
                repeat_count: u8::MAX,
                raw_mode: true,
                raw_expects_backward: true,
            };
        }
    }

    pub struct AdapterSettingsUpdateCommand {
        pub patch_mask: u8,
        pub name: FixedText64,
        pub enabled: bool,
    }
    budget = AdapterSettingsUpdateCommand {
        patch_mask: u8::MAX,
        name: crate::msg::payload_test_samples::worst_text64(),
        enabled: true,
    };

    pub struct GroupMetadataUpdateCommand {
        pub adapter_id: u8,
        pub group_id: u8,
        pub patch_mask: u8,
        pub name: FixedText64,
        pub ha_entity_enabled: bool,
    }
    budget = GroupMetadataUpdateCommand {
        adapter_id: u8::MAX,
        group_id: 15,
        patch_mask: u8::MAX,
        name: crate::msg::payload_test_samples::worst_text64(),
        ha_entity_enabled: true,
    };

    pub struct GroupMatrixDesiredPatchCommand {
        pub adapter_id: u8,
        pub rows: GroupMatrixDesiredRowList,
    }
    budget = GroupMatrixDesiredPatchCommand {
        adapter_id: u8::MAX,
        rows: crate::msg::payload_test_samples::worst_group_matrix_rows(),
    };

    pub struct GroupMatrixDesiredReplaceCommand {
        pub adapter_id: u8,
        pub rows: GroupMatrixDesiredRowList,
    }
    budget = GroupMatrixDesiredReplaceCommand {
        adapter_id: u8::MAX,
        rows: crate::msg::payload_test_samples::worst_group_matrix_rows(),
    };

    pub struct RegistryRuntimeUpdateCommand {
        pub adapter_id: u8,
        pub update: RuntimeRegistryUpdateEntry,
    }
    budget = RegistryRuntimeUpdateCommand {
        adapter_id: u8::MAX,
        update: crate::msg::payload_test_samples::worst_runtime_update_entry(),
    };

    pub struct VirtualLampConfigUpdateCommand {
        pub adapter_id: u8,
        pub virtual_lamp_id: u8,
        pub patch_mask: u8,
        pub name: FixedText64,
        pub ha_entity_enabled: bool,
    }
    budget = VirtualLampConfigUpdateCommand {
        adapter_id: u8::MAX,
        virtual_lamp_id: 63,
        patch_mask: u8::MAX,
        name: crate::msg::payload_test_samples::worst_text64(),
        ha_entity_enabled: true,
    };

    pub struct OperationBeginCommand {
        pub operation_key: FixedText32,
        pub operation_type: OperationType,
        pub ttl_ms: u32,
        pub finished_retention_ms: u32,
        pub resource_len: u8,
    }
    budget = OperationBeginCommand {
        operation_key: crate::msg::payload_test_samples::worst_text32(),
        operation_type: OperationType::CommissioningReplaceDevice,
        ttl_ms: u32::MAX,
        finished_retention_ms: u32::MAX,
        resource_len: u8::MAX,
    };

    #[derive(Default)]
    pub struct OperationRegistryResetCommand {}
    budget = OperationRegistryResetCommand {};

    pub struct PhysicalDeviceOverrideCommand {
        pub adapter_id: u8,
        pub short_address: u8,
        pub patch_mask: u8,
        pub name: FixedText64,
        pub clear_device_type_override: bool,
        pub device_type_override: super::kinds::DeviceType,
        pub clear_color_mode_override: bool,
        pub color_mode_override: super::kinds::ColorMode,
        pub dt8_auto_activation_repair: bool,
        pub dt8_rgbwaf_control_assert: bool,
    }
    budget = PhysicalDeviceOverrideCommand {
        adapter_id: u8::MAX,
        short_address: 63,
        patch_mask: u8::MAX,
        name: crate::msg::payload_test_samples::worst_text64(),
        clear_device_type_override: true,
        device_type_override: crate::msg::kinds::DeviceType::Other,
        clear_color_mode_override: true,
        color_mode_override: crate::msg::kinds::ColorMode::Unknown,
        dt8_auto_activation_repair: true,
        dt8_rgbwaf_control_assert: true,
    };

    pub struct DaliSetTargetStateCommand {
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub short_address: u8,
        pub group_id: u8,
        pub setpoint: LightSetpoint,
        pub registry_adapter_id: u8,
        pub hold_hcl: bool,
        pub over_level: Option<u8>,
    }
    budget = DaliSetTargetStateCommand {
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        short_address: 63,
        group_id: 15,
        setpoint: crate::msg::payload_test_samples::worst_setpoint(),
        registry_adapter_id: u8::MAX,
        hold_hcl: true,
        over_level: Some(u8::MAX),
    };

    pub struct DaliWriteAttributesCommand {
        pub short_address: u8,
        pub fade_time_ms: Option<u32>,
        pub fade_rate: Option<u8>,
        pub power_on_level: Option<u8>,
        pub system_failure_level: Option<u8>,
        pub extended_fade_time_ms: Option<u32>,
        pub registry_adapter_id: u8,
        pub tc_coolest_mirek: Option<u16>,
        pub tc_warmest_mirek: Option<u16>,
        pub min_level: Option<u8>,
        pub max_level: Option<u8>,
        pub dimming_curve: Option<u8>,
        pub switching: Dt7SwitchingWrite,
        pub signals_operation: bool,
        pub known_device_types: Option<DeviceTypeSet>,
        pub refusal_fails: bool,
    }
    budget = DaliWriteAttributesCommand {
        short_address: 63,
        fade_time_ms: Some(u32::MAX),
        fade_rate: Some(u8::MAX),
        power_on_level: Some(u8::MAX),
        system_failure_level: Some(u8::MAX),
        extended_fade_time_ms: Some(u32::MAX),
        registry_adapter_id: u8::MAX,
        tc_coolest_mirek: Some(u16::MAX),
        tc_warmest_mirek: Some(u16::MAX),
        min_level: Some(u8::MAX),
        max_level: Some(u8::MAX),
        dimming_curve: Some(u8::MAX),
        switching: Dt7SwitchingWrite::WORST,
        signals_operation: true,
        known_device_types: Some(DeviceTypeSet::from_bits(u64::MAX)),
        refusal_fails: true,
    };

    pub struct DaliDiscoverDevicesCommand {
        pub mode: DiscoveryMode,
        pub registry_adapter_id: u8,
    }
    budget = DaliDiscoverDevicesCommand {
        mode: DiscoveryMode::RefreshKnown,
        registry_adapter_id: u8::MAX,
    };

    pub struct DaliReadAttributesCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub attribute_groups_mask: u16,
        pub memory_banks: MemoryBankReadPreset,
    }
    budget = DaliReadAttributesCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        attribute_groups_mask: u16::MAX,
        memory_banks: MemoryBankReadPreset::All,
    };

    pub struct DaliReadMemoryBankCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub bank: u8,
        pub start: u16,
        pub length: u16,
    }
    budget = DaliReadMemoryBankCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        bank: u8::MAX,
        start: u16::MAX,
        length: u16::MAX,
    };

    pub struct DaliProgramGroupMembershipCommand {
        pub registry_adapter_id: u8,
        pub target: DaliProgramTarget,
        pub group_id: u8,
        pub action: GroupMembershipAction,
    }
    budget = DaliProgramGroupMembershipCommand {
        registry_adapter_id: u8::MAX,
        target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 63 },
        group_id: 15,
        action: GroupMembershipAction::Add,
    };

    pub struct VirtualLampBindCommand {
        pub adapter_id: u8,
        pub virtual_lamp_id: u8,
        pub physical_short_address: u8,
    }
    budget = VirtualLampBindCommand {
        adapter_id: u8::MAX,
        virtual_lamp_id: 63,
        physical_short_address: 63,
    };

    pub struct VirtualLampRebindCommand {
        pub adapter_id: u8,
        pub virtual_lamp_id: u8,
        pub physical_short_address: u8,
    }
    budget = VirtualLampRebindCommand {
        adapter_id: u8::MAX,
        virtual_lamp_id: 63,
        physical_short_address: 63,
    };

    pub struct VirtualLampUnbindCommand {
        pub adapter_id: u8,
        pub virtual_lamp_id: u8,
    }
    budget = VirtualLampUnbindCommand {
        adapter_id: u8::MAX,
        virtual_lamp_id: 63,
    };

    pub struct GroupApplyExecuteCommand {
        pub registry_adapter_id: u8,
        pub operation_key: FixedText32,
    }
    budget = GroupApplyExecuteCommand {
        registry_adapter_id: u8::MAX,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct SceneMetadataUpdateCommand {
        pub adapter_id: u8,
        pub scene_id: u8,
        pub patch_mask: u8,
        pub name: FixedText64,
        pub ha_select_enabled: bool,
    }
    budget = SceneMetadataUpdateCommand {
        adapter_id: u8::MAX,
        scene_id: 15,
        patch_mask: u8::MAX,
        name: crate::msg::payload_test_samples::worst_text64(),
        ha_select_enabled: true,
    };

    pub struct SceneMatrixDesiredPatchCommand {
        pub adapter_id: u8,
        pub scene_id: u8,
        pub rows: SceneMatrixDesiredRowList,
    }
    budget = SceneMatrixDesiredPatchCommand {
        adapter_id: u8::MAX,
        scene_id: 15,
        rows: crate::msg::payload_test_samples::worst_scene_matrix_rows(),
    };

    pub struct SceneMatrixDesiredReplaceCommand {
        pub adapter_id: u8,
        pub scene_id: u8,
        pub rows: SceneMatrixDesiredRowList,
    }
    budget = SceneMatrixDesiredReplaceCommand {
        adapter_id: u8::MAX,
        scene_id: 15,
        rows: crate::msg::payload_test_samples::worst_scene_matrix_rows(),
    };

    pub struct DaliProgramSceneCommand {
        pub registry_adapter_id: u8,
        pub target: DaliProgramTarget,
        pub scene_id: u8,
        pub action: SceneProgramAction,
        pub target_state: Option<DaliSceneTargetState>,
    }
    budget = DaliProgramSceneCommand {
        registry_adapter_id: u8::MAX,
        target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 63 },
        scene_id: 15,
        action: SceneProgramAction::Update,
        target_state: Some(crate::msg::payload_test_samples::worst_scene_target_state()),
    };

    pub struct DaliRecallSceneCommand {
        pub registry_adapter_id: u8,
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub short_address: u8,
        pub group_id: u8,
        pub scene_id: u8,
        pub hold_hcl: bool,
    }
    budget = DaliRecallSceneCommand {
        registry_adapter_id: u8::MAX,
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        short_address: 63,
        group_id: 15,
        scene_id: 15,
        hold_hcl: true,
    };

    pub struct SceneApplyExecuteCommand {
        pub registry_adapter_id: u8,
        pub scene_id: u8,
        pub operation_key: FixedText32,
    }
    budget = SceneApplyExecuteCommand {
        registry_adapter_id: u8::MAX,
        scene_id: 15,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct DaliIdentifyDeviceCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub operation_key: FixedText32,
    }
    budget = DaliIdentifyDeviceCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct DaliAddressingCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub new_short_address: u8,
        pub verify_after_program: bool,
        pub operation_key: FixedText32,
    }
    budget = DaliAddressingCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        new_short_address: 63,
        verify_after_program: true,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct DaliCommissioningStepCommand {
        pub registry_adapter_id: u8,
        pub step: CommissioningStep,
        pub scope: Option<InitialiseScope>,
        pub short_address: Option<u8>,
        pub search_address: Option<u32>,
    }
    budget = DaliCommissioningStepCommand {
        registry_adapter_id: u8::MAX,
        step: CommissioningStep::Terminate,
        scope: Some(InitialiseScope::Short),
        short_address: Some(63),
        search_address: Some(0x00FF_FFFF),
    };

    pub struct DaliReplaceDeviceCommand {
        pub registry_adapter_id: u8,
        pub failed_short_address: u8,
        pub replacement_short_address: u8,
        pub restore_metadata_and_overrides: bool,
        pub operation_key: FixedText32,
    }
    budget = DaliReplaceDeviceCommand {
        registry_adapter_id: u8::MAX,
        failed_short_address: 63,
        replacement_short_address: 63,
        restore_metadata_and_overrides: true,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };
    pub struct HclScheduleUpsertCommand {
        pub schedule_id: FixedText32,
        pub enabled: bool,
        pub algorithm: HclAlgorithm,
        pub active_days_mask: u8,
        pub latitude_microdeg: Option<i32>,
        pub longitude_microdeg: Option<i32>,
        pub first_target_index: u8,
        pub targets: HclTargetList,
        pub first_point_index: u8,
        pub points: HclPointList,
        pub last_chunk: bool,
    }
    budget = HclScheduleUpsertCommand {
        schedule_id: crate::msg::payload_test_samples::worst_text32(),
        enabled: true,
        algorithm: HclAlgorithm::Interpolated,
        active_days_mask: u8::MAX,
        latitude_microdeg: Some(-90_000_000),
        longitude_microdeg: Some(-180_000_000),
        first_target_index: u8::MAX,
        targets: crate::msg::payload_test_samples::worst_hcl_targets(),
        first_point_index: u8::MAX,
        points: crate::msg::payload_test_samples::worst_hcl_points(),
        last_chunk: true,
    };

    pub struct HclScheduleDeleteCommand {
        pub schedule_id: FixedText32,
    }
    budget = HclScheduleDeleteCommand {
        schedule_id: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct DaliRecallLastActiveLevelCommand {
        pub registry_adapter_id: u8,
        pub scope: HclTargetScope,
        pub group_id: Option<u8>,
    }
    budget = DaliRecallLastActiveLevelCommand {
        registry_adapter_id: u8::MAX,
        scope: HclTargetScope::Group,
        group_id: Some(15),
    };

    pub struct PollerSettingsUpdateCommand {
        pub patch_mask: u16,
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
    budget = PollerSettingsUpdateCommand {
        patch_mask: u16::MAX,
        enabled: true,
        interval_ms: u32::MAX,
        attribute_groups_mask: u16::MAX,
        include_dt8_color: true,
        skip_unbound_virtual_lamps: true,
        include_energy: true,
        include_diagnostics: true,
        power_cycle_watch: true,
        button_watch: true,
    };

    pub struct HclOverrideClearCommand {
        pub schedule_id: FixedText32,
    }
    budget = HclOverrideClearCommand {
        schedule_id: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct PhysicalDeviceNotesUpdateCommand {
        pub adapter_id: u8,
        pub short_address: u8,
        pub notes: FixedText48,
    }
    budget = PhysicalDeviceNotesUpdateCommand {
        adapter_id: u8::MAX,
        short_address: 63,
        notes: crate::msg::payload_test_samples::worst_text48(),
    };

    pub struct ConfigWriteCommitCommand {
        pub resource: ConfigWriteResource,
        pub adapter_id: u8,
        pub scene_id: Option<u8>,
        pub chunks: u8,
    }
    budget = ConfigWriteCommitCommand {
        resource: ConfigWriteResource::SceneMatrix,
        adapter_id: u8::MAX,
        scene_id: Some(15),
        chunks: u8::MAX,
    };

    pub struct HomeAssistantSettingsUpdateCommand {
        pub series: u64,
        pub patch_mask: u8,
        pub enabled: bool,
        pub broker_host: FixedText64,
        pub broker_port: u16,
        pub publish_qos: u8,
        pub retain_state: bool,
        pub retain_discovery: bool,
        pub expose_input_devices: bool,
        pub show_cluster: bool,
    }
    budget = HomeAssistantSettingsUpdateCommand {
        series: u64::MAX,
        patch_mask: u8::MAX,
        enabled: true,
        broker_host: crate::msg::payload_test_samples::worst_text64(),
        broker_port: u16::MAX,
        publish_qos: u8::MAX,
        retain_state: true,
        retain_discovery: true,
        expose_input_devices: true,
        show_cluster: true,
    };

    pub struct HomeAssistantCredentialsUpdateCommand {
        pub series: u64,
        pub patch_mask: u8,
        pub broker_username: FixedText32,
        pub broker_password: FixedText48,
    }
    budget = HomeAssistantCredentialsUpdateCommand {
        series: u64::MAX,
        patch_mask: u8::MAX,
        broker_username: crate::msg::payload_test_samples::worst_text32(),
        broker_password: crate::msg::payload_test_samples::worst_text48(),
    };

    pub struct HomeAssistantTopicsUpdateCommand {
        pub series: u64,
        pub patch_mask: u8,
        pub discovery_prefix: FixedText32,
        pub state_topic_prefix: FixedText32,
    }
    budget = HomeAssistantTopicsUpdateCommand {
        series: u64::MAX,
        patch_mask: u8::MAX,
        discovery_prefix: crate::msg::payload_test_samples::worst_text32(),
        state_topic_prefix: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct HomeAssistantControllerIdUpdateCommand {
        pub series: u64,
        pub controller_id: FixedText32,
    }
    budget = HomeAssistantControllerIdUpdateCommand {
        series: u64::MAX,
        controller_id: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct HomeAssistantDiscoveryPublishCommand {}
    budget = HomeAssistantDiscoveryPublishCommand {};

    pub struct DaliSettingsUpdateCommand {
        pub patch_mask: u8,
        pub dt8_auto_activation_repair: bool,
        pub dt8_rgbwaf_control_assert: bool,
        pub application_active: bool,
        pub device_short_address: u8,
        pub power_cycle_notification: bool,
        pub by_redundancy: bool,
    }
    budget = DaliSettingsUpdateCommand {
        patch_mask: u8::MAX,
        dt8_auto_activation_repair: true,
        dt8_rgbwaf_control_assert: true,
        application_active: true,
        device_short_address: u8::MAX,
        power_cycle_notification: true,
        by_redundancy: true,
    };

    pub struct DaliBusHealthProbeCommand {
        pub registry_adapter_id: u8,
        pub query_power_failure: bool,
    }
    budget = DaliBusHealthProbeCommand {
        registry_adapter_id: u8::MAX,
        query_power_failure: true,
    };

    pub struct Dali103ScanCommand {
        pub registry_adapter_id: u8,
    }
    budget = Dali103ScanCommand {
        registry_adapter_id: u8::MAX,
    };

    pub struct Dali103CommissionCommand {
        pub registry_adapter_id: u8,
        pub include_addressed: bool,
    }
    budget = Dali103CommissionCommand {
        registry_adapter_id: u8::MAX,
        include_addressed: true,
    };

    pub struct Dali103InstanceConfigureCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub instance_number: u8,
        pub patch_mask: u16,
        pub event_scheme: u8,
        pub event_filter: [u8; 3],
        pub event_priority: u8,
        pub instance_groups: [Option<u8>; 3],
        pub timer_multipliers: [Option<u8>; 4],
        pub instance_enabled: bool,
    }
    budget = Dali103InstanceConfigureCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        instance_number: 31,
        patch_mask: u16::MAX,
        event_scheme: 4,
        event_filter: [u8::MAX; 3],
        event_priority: 5,
        instance_groups: [Some(31); 3],
        timer_multipliers: [Some(u8::MAX); 4],
        instance_enabled: true,
    };

    pub struct Dali103IdentifyCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103IdentifyCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct InputDeviceMetadataUpdateCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub patch_mask: u8,
        pub name: FixedText64,
        pub ha_expose: bool,
    }
    budget = InputDeviceMetadataUpdateCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        patch_mask: u8::MAX,
        name: crate::msg::payload_test_samples::worst_text64(),
        ha_expose: true,
    };

    pub struct InputDeviceNotesUpdateCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub notes: FixedText48,
    }
    budget = InputDeviceNotesUpdateCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        notes: crate::msg::payload_test_samples::worst_text48(),
    };

    pub struct Dali103FeedbackConfigureCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub instance_number: u8,
        pub patch_mask: u8,
        pub timing: u8,
        pub active_brightness: u8,
        pub active_colour: u8,
        pub inactive_brightness: u8,
        pub inactive_colour: u8,
        pub opcode_map: u8,
    }
    budget = Dali103FeedbackConfigureCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        instance_number: 31,
        patch_mask: u8::MAX,
        timing: u8::MAX,
        active_brightness: u8::MAX,
        active_colour: 63,
        inactive_brightness: u8::MAX,
        inactive_colour: 63,
        opcode_map: 2,
    };

    pub struct Dali103FeedbackDriveCommand {
        pub registry_adapter_id: u8,
        pub action: u8,
        pub short_address: Option<u8>,
        pub feature_number: Option<u8>,
        pub feature_group: Option<u8>,
        pub selected_group: u8,
        pub opcode_map: u8,
    }
    budget = Dali103FeedbackDriveCommand {
        registry_adapter_id: u8::MAX,
        action: 2,
        short_address: Some(63),
        feature_number: Some(31),
        feature_group: Some(31),
        selected_group: 31,
        opcode_map: 2,
    };

    pub struct RuleStageCommand {
        pub chunk_index: u8,
        pub chunk_count: u8,
        pub bytes: FixedItems<u8, RULE_SOURCE_CHUNK_BYTES>,
    }
    budget = RuleStageCommand {
        chunk_index: u8::MAX,
        chunk_count: u8::MAX,
        bytes: crate::msg::payload_test_samples::worst_bytes(),
    };

    pub struct RuleCommitCommand {
        pub chunk_count: u8,
        pub total_len: u16,
        pub source_hash: u32,
        pub base_revision: u32,
        pub lang_id: u8,
    }
    budget = RuleCommitCommand {
        chunk_count: u8::MAX,
        total_len: u16::MAX,
        source_hash: u32::MAX,
        base_revision: u32::MAX,
        lang_id: u8::MAX,
    };

    pub struct RuleEnableCommand {
        pub name: FixedText64,
        pub enabled: bool,
    }
    budget = RuleEnableCommand {
        name: crate::msg::payload_test_samples::worst_text64(),
        enabled: true,
    };

    pub struct RuleRunCommand {
        pub name: FixedText64,
        pub dry: bool,
    }
    budget = RuleRunCommand {
        name: crate::msg::payload_test_samples::worst_text64(),
        dry: true,
    };

    pub struct MqttPublishCommand {
        pub topic: FixedText48,
        pub payload: FixedText48,
        pub retain: bool,
    }
    budget = MqttPublishCommand {
        topic: crate::msg::payload_test_samples::worst_text48(),
        payload: crate::msg::payload_test_samples::worst_text48(),
        retain: true,
    };

    pub struct VirtualLampDeleteCommand {
        pub adapter_id: u8,
        pub virtual_lamp_id: u8,
    }
    budget = VirtualLampDeleteCommand {
        adapter_id: u8::MAX,
        virtual_lamp_id: 63,
    };

    pub struct PhysicalDeviceDeleteCommand {
        pub adapter_id: u8,
        pub short_address: u8,
    }
    budget = PhysicalDeviceDeleteCommand {
        adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct FirmwareUpdateBeginCommand {
        pub url: FixedText96,
    }
    budget = FirmwareUpdateBeginCommand {
        url: crate::msg::payload_test_samples::worst_text96(),
    };

    pub struct RedundancySettingsUpdateCommand {
        pub patch_mask: u8,
        pub enabled: bool,
        pub standby_role: bool,
        pub probe_interval_ms: u32,
        pub takeover_after_missed: u8,
        pub boot_listen_ms: u32,
        pub peer_device_short_address: u8,
        pub peer_url: FixedText64,
    }
    budget = RedundancySettingsUpdateCommand {
        patch_mask: u8::MAX,
        enabled: true,
        standby_role: true,
        probe_interval_ms: u32::MAX,
        takeover_after_missed: u8::MAX,
        boot_listen_ms: u32::MAX,
        peer_device_short_address: u8::MAX,
        peer_url: crate::msg::payload_test_samples::worst_text64(),
    };


    pub struct Dali103ArbitrationProbeCommand {
        pub registry_adapter_id: u8,
        pub audience: ProbeAudience,
    }
    budget = Dali103ArbitrationProbeCommand {
        registry_adapter_id: u8::MAX,
        audience: ProbeAudience::GroupThenSegment(31),
    };


    pub struct Dali103HandoverCommand {
        pub registry_adapter_id: u8,
        pub peer_short_address: u8,
    }
    budget = Dali103HandoverCommand {
        registry_adapter_id: u8::MAX,
        peer_short_address: 63,
    };


    pub struct PoliciesUpdateCommand {
        pub patch_mask: u8,
        pub system_failure_level: u8,
        pub power_on_level: u8,
        pub apply_on_discovery: bool,
        pub exceptions: PolicyExceptionList,
    }
    budget = PoliciesUpdateCommand {
        patch_mask: u8::MAX,
        system_failure_level: u8::MAX,
        power_on_level: u8::MAX,
        apply_on_discovery: true,
        exceptions: crate::msg::payload_test_samples::worst_policy_exceptions(),
    };


    pub struct PolicyApplyExecuteCommand {
        pub registry_adapter_id: u8,
        pub operation_key: FixedText32,
    }
    budget = PolicyApplyExecuteCommand {
        registry_adapter_id: u8::MAX,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };


    pub struct RegistrySliceReloadCommand {
        pub slice_name: FixedText32,
    }
    budget = RegistrySliceReloadCommand {
        slice_name: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct DaliStopFadeCommand {
        pub registry_adapter_id: u8,
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub short_address: u8,
        pub group_id: u8,
    }
    budget = DaliStopFadeCommand {
        registry_adapter_id: u8::MAX,
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        short_address: 63,
        group_id: 15,
    };

    pub struct RegistryLevelTransitionCommand {
        pub adapter_id: u8,
        pub virtual_lamps: IdSet,
        pub short_address: Option<u8>,
        pub transition: super::kinds::LevelTransition,
        pub observation: Option<RuntimeObservation>,
        pub source: RuntimeSource,
        pub observed_at_mono_ms: Option<u32>,
        pub hold_hcl: bool,
    }
    budget = RegistryLevelTransitionCommand {
        adapter_id: u8::MAX,
        virtual_lamps: IdSet::from_mask(u64::MAX),
        short_address: Some(63),
        transition: crate::msg::kinds::LevelTransition::GoToLastActiveLevel,
        observation: Some(crate::msg::payload_test_samples::worst_observation()),
        source: RuntimeSource::Sniffer,
        observed_at_mono_ms: Some(u32::MAX),
        hold_hcl: true,
    };

    pub struct HclScheduleEnableCommand {
        pub schedule_id: FixedText32,
        pub enabled: bool,
    }
    budget = HclScheduleEnableCommand {
        schedule_id: crate::msg::payload_test_samples::worst_text32(),
        enabled: true,
    };

    pub struct HclOverrideHoldCommand {
        pub registry_adapter_id: u8,
        pub target: super::kinds::HclOverrideTarget,
    }
    budget = HclOverrideHoldCommand {
        registry_adapter_id: u8::MAX,
        target: crate::msg::kinds::HclOverrideTarget::VirtualLamp { virtual_lamp_id: 63 },
    };

    pub struct Dali103InstanceActionCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub instance_number: u8,
        pub action: super::kinds::Dali103InstanceAction,
    }
    budget = Dali103InstanceActionCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        instance_number: 31,
        action: crate::msg::kinds::Dali103InstanceAction::CatchMovement,
    };

    pub struct HclOverrideResumeCommand {
        pub registry_adapter_id: u8,
        pub target: super::kinds::HclOverrideTarget,
    }
    budget = HclOverrideResumeCommand {
        registry_adapter_id: u8::MAX,
        target: crate::msg::kinds::HclOverrideTarget::VirtualLamp { virtual_lamp_id: 63 },
    };

    pub struct DaliWriteMemoryLuminaireCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub numbers: LuminaireNumbers,
        pub text: Option<LuminaireTextWrite>,
    }
    budget = DaliWriteMemoryLuminaireCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        numbers: crate::msg::payload_test_samples::worst_luminaire_numbers(),
        text: Some(LuminaireTextWrite {
            field: LuminaireTextField::FreeUse,
            text: crate::msg::payload_test_samples::worst_text60(),
        }),
    };

    pub struct Dali103TestFrameCommand {
        pub registry_adapter_id: u8,
        pub data: u8,
        pub dtr: [u8; 3],
    }
    budget = Dali103TestFrameCommand {
        registry_adapter_id: u8::MAX,
        data: u8::MAX,
        dtr: [u8::MAX; 3],
    };

    pub struct Dali103PowerNotificationCommand {
        pub registry_adapter_id: u8,
        pub short_address: Option<u8>,
        pub device_groups: u32,
    }
    budget = Dali103PowerNotificationCommand {
        registry_adapter_id: u8::MAX,
        short_address: Some(u8::MAX),
        device_groups: u32::MAX,
    };

    pub struct DaliRecallLevelPresetCommand {
        pub registry_adapter_id: u8,
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub short_address: u8,
        pub group_id: u8,
        pub preset: LevelPreset,
        pub hold_hcl: bool,
    }
    budget = DaliRecallLevelPresetCommand {
        registry_adapter_id: u8::MAX,
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        short_address: 63,
        group_id: 15,
        preset: LevelPreset::MinLevel,
        hold_hcl: true,
    };

    pub struct DaliDimCommand {
        pub registry_adapter_id: u8,
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub short_address: u8,
        pub group_id: u8,
        pub direction: DimDirection,
        pub hold_hcl: bool,
    }
    budget = DaliDimCommand {
        registry_adapter_id: u8::MAX,
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        short_address: 63,
        group_id: 15,
        direction: DimDirection::Down,
        hold_hcl: true,
    };

    pub struct HomeAssistantSettingsCommitCommand {
        pub series: u64,
        pub frames: u8,
    }
    budget = HomeAssistantSettingsCommitCommand {
        series: u64::MAX,
        frames: u8::MAX,
    };

    pub struct DisplaySettingsUpdateCommand {
        pub patch_mask: u8,
        pub enabled: bool,
        pub i2c_address: u8,
        pub upside_down: bool,
        pub screensaver_timeout_s: u32,
        pub pages_mask: u8,
    }
    budget = DisplaySettingsUpdateCommand {
        patch_mask: u8::MAX,
        enabled: true,
        i2c_address: u8::MAX,
        upside_down: true,
        screensaver_timeout_s: u32::MAX,
        pages_mask: u8::MAX,
    };

    pub struct ClusterSettingsUpdateCommand {
        pub series: u64,
        pub patch_mask: u16,
        pub enabled: bool,
        pub node_number: u8,
        pub port: u16,
        pub wire_same_as: Option<u8>,
        pub forwarding: ClusterForwarding,
        pub accept_all_lamps: bool,
        pub send_all_lamps: bool,
        pub wire_protection: bool,
        pub share_input_events: bool,
        pub leaves_contested_number: bool,
    }
    budget = ClusterSettingsUpdateCommand {
        series: u64::MAX,
        patch_mask: u16::MAX,
        enabled: true,
        node_number: u8::MAX,
        port: u16::MAX,
        wire_same_as: Some(u8::MAX),
        forwarding: ClusterForwarding { operator: true, home_assistant: true, hcl: true, foreign_master: true, rules: true },
        accept_all_lamps: true,
        send_all_lamps: true,
        wire_protection: true,
        share_input_events: true,
        leaves_contested_number: true,
    };

    pub struct ClusterTextUpdateCommand {
        pub series: u64,
        pub field: ClusterTextField,
        pub text: FixedText64,
    }
    budget = ClusterTextUpdateCommand {
        series: u64::MAX,
        field: ClusterTextField::ClusterName,
        text: crate::msg::payload_test_samples::worst_text64(),
    };

    pub struct ClusterSettingsCommitCommand {
        pub series: u64,
        pub frames: u8,
    }
    budget = ClusterSettingsCommitCommand {
        series: u64::MAX,
        frames: u8::MAX,
    };

    pub struct ClusterForgetNodeCommand {
        pub node: u8,
    }
    budget = ClusterForgetNodeCommand { node: u8::MAX };

    pub struct ClusterRecordUpdateCommand {
        pub series: u64,
        pub kind: ClusterRecordKind,
        pub action: ClusterRecordAction,
    }
    budget = ClusterRecordUpdateCommand {
        series: u64::MAX,
        kind: ClusterRecordKind::Scene,
        action: ClusterRecordAction::Create { number: Some(u8::MAX), nonce: u32::MAX, node: u8::MAX, holds: crate::msg::ClusterChannelKind::Switch },
    };

    pub struct ClusterPartUpdateCommand {
        pub series: u64,
        pub kind: ClusterRecordKind,
        pub adapter: u8,
        pub local: u8,
        pub link: Option<ClusterPartLink>,
        pub replaces: Option<u32>,
    }
    budget = ClusterPartUpdateCommand {
        series: u64::MAX,
        kind: ClusterRecordKind::Scene,
        adapter: u8::MAX,
        local: u8::MAX,
        link: Some(ClusterPartLink {
            record: crate::msg::ClusterRecordRef {
                number: u8::MAX,
                mark: crate::msg::ClusterBirthMark { generation: u32::MAX, nonce: u32::MAX },
            },
            send: true,
            accept: true,
        }),
        replaces: Some(u32::MAX),
    };

    pub struct ClusterCommandCommand {
        pub action: ClusterAction,
        pub source: ClusterSourceClass,
        pub hold_hcl: bool,
        pub chain_depth: u8,
    }
    budget = ClusterCommandCommand {
        action: ClusterAction::Light {
            target: crate::msg::ClusterTarget::Channel(crate::msg::ClusterRecordRef {
                number: u8::MAX,
                mark: crate::msg::ClusterBirthMark { generation: u32::MAX, nonce: u32::MAX },
            }),
            verb: crate::msg::ClusterLightVerb::Setpoint(crate::msg::payload_test_samples::worst_setpoint()),
        },
        source: ClusterSourceClass::ForeignMaster,
        hold_hcl: true,
        chain_depth: u8::MAX,
    };

    pub struct DaliStepCommand {
        pub registry_adapter_id: u8,
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub short_address: u8,
        pub group_id: u8,
        pub step: StepKind,
        pub hold_hcl: bool,
    }
    budget = DaliStepCommand {
        registry_adapter_id: u8::MAX,
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        short_address: 63,
        group_id: 15,
        step: StepKind::DownAndOff,
        hold_hcl: true,
    };

    pub struct ClusterRecordCopyCommand {
        pub kind: ClusterRecordKind,
        pub record: crate::msg::ClusterRecordRef,
        pub action: ClusterCopyAction,
    }
    budget = ClusterRecordCopyCommand {
        kind: ClusterRecordKind::Scene,
        record: crate::msg::ClusterRecordRef {
            number: u8::MAX,
            mark: crate::msg::ClusterBirthMark { generation: u32::MAX, nonce: u32::MAX },
        },
        action: ClusterCopyAction::Store {
            revision: u32::MAX,
            name: crate::msg::payload_test_samples::worst_text64(),
        },
    };

    pub struct ClusterRecordTakeBackCommand {
        pub kind: ClusterRecordKind,
        pub number: u8,
        pub generation_floor: u32,
        pub record: Option<ClusterTakenRecord>,
    }
    budget = ClusterRecordTakeBackCommand {
        kind: ClusterRecordKind::Scene,
        number: u8::MAX,
        generation_floor: u32::MAX,
        record: Some(ClusterTakenRecord {
            mark: crate::msg::ClusterBirthMark { generation: u32::MAX, nonce: u32::MAX },
            revision: u32::MAX,
            name: crate::msg::payload_test_samples::worst_text64(),
        }),
    };

    pub struct ClusterLampsExecuteCommand {
        pub operation_key: FixedText32,
        pub index: u8,
        pub entries: u8,
        pub request: ClusterLampsRequest,
    }
    budget = ClusterLampsExecuteCommand {
        operation_key: crate::msg::bounded::fixed_text_32(&"k".repeat(32)),
        index: u8::MAX,
        entries: u8::MAX,
        request: ClusterLampsRequest {
            adapter: u8::MAX,
            record: crate::msg::ClusterRecordRef {
                number: u8::MAX,
                mark: crate::msg::ClusterBirthMark { generation: u32::MAX, nonce: u32::MAX },
            },
            lamps: u64::MAX,
            release: true,
        },
    };

    pub struct ClusterLampsUpdateCommand {
        pub series: u64,
        pub index: u8,
        pub frames: u8,
        pub entry: ClusterLampsEntry,
    }
    budget = ClusterLampsUpdateCommand {
        series: u64::MAX,
        index: u8::MAX,
        frames: u8::MAX,
        entry: ClusterLampsEntry {
            adapter: u8::MAX,
            group: u8::MAX,
            record: crate::msg::ClusterRecordRef {
                number: u8::MAX,
                mark: crate::msg::ClusterBirthMark { generation: u32::MAX, nonce: u32::MAX },
            },
            lamps: u64::MAX,
            action: crate::msg::ClusterLampsAction::Take { probed: true },
        },
    };

    pub struct DaliGroupPresenceProbeCommand {
        pub registry_adapter_id: u8,
        pub group_id: u8,
    }
    budget = DaliGroupPresenceProbeCommand {
        registry_adapter_id: u8::MAX,
        group_id: u8::MAX,
    };

    pub struct ClusterPlacementUpdateCommand {
        pub adapter_id: u8,
        pub entity: ClusterPlacementEntity,
        pub setting: ClusterPlacementSetting,
        pub on: bool,
    }
    budget = ClusterPlacementUpdateCommand {
        adapter_id: u8::MAX,
        entity: ClusterPlacementEntity::InputDevice(u8::MAX),
        setting: ClusterPlacementSetting::HaDevice,
        on: true,
    };

    pub struct HomeAssistantDeviceMovedCommand {
        pub adapter_id: u8,
        pub entity: ClusterPlacementEntity,
        pub home: Option<HaHome>,
        pub identity: u32,
    }
    budget = HomeAssistantDeviceMovedCommand {
        adapter_id: u8::MAX,
        entity: ClusterPlacementEntity::InputDevice(u8::MAX),
        home: Some(HaHome::Cluster { tag: u32::MAX }),
        identity: u32::MAX,
    };
    pub struct ClusterSceneSelectHomesCommand {
        pub homes: u8,
    }
    budget = ClusterSceneSelectHomesCommand { homes: u8::MAX };

    pub struct Dali103ApplicationControllerSetCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub enabled: bool,
    }
    budget = Dali103ApplicationControllerSetCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        enabled: true,
    };

    pub struct Dali103ManualConfigSetCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub instance_number: Option<u8>,
        pub part_103: Option<u8>,
        pub part_3xx: Option<u8>,
        pub feature: Option<u8>,
    }
    budget = Dali103ManualConfigSetCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        instance_number: Some(31),
        part_103: Some(u8::MAX),
        part_3xx: Some(u8::MAX),
        feature: Some(u8::MAX),
    };

    pub struct Dali103ButtonStatusReadCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub find_controllers_group: bool,
    }
    budget = Dali103ButtonStatusReadCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        find_controllers_group: true,
    };

    pub struct Dali103ButtonSettingsReadCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103ButtonSettingsReadCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct Dali103ButtonSettingsStageCommand {
        pub registry_adapter_id: u8,
        pub chunk_index: u8,
        pub bytes: ButtonSettingsChunk,
    }
    budget = Dali103ButtonSettingsStageCommand {
        registry_adapter_id: u8::MAX,
        chunk_index: u8::MAX,
        bytes: crate::msg::payload_test_samples::worst_bytes(),
    };

    pub struct Dali103ButtonSettingsWriteCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub base_generation: u16,
        pub application_controller: Option<bool>,
    }
    budget = Dali103ButtonSettingsWriteCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        base_generation: u16::MAX,
        application_controller: Some(true),
    };

    pub struct Dali103EventSetupCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103EventSetupCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct Dali105FirmwareStepCommand {
        pub registry_adapter_id: u8,
        pub step: DeviceFirmwareStep,
    }
    budget = Dali105FirmwareStepCommand {
        registry_adapter_id: u8::MAX,
        step: DeviceFirmwareStep::WORST,
    };

    pub struct Dali105FirmwareBlockCommand {
        pub registry_adapter_id: u8,
        pub block: u32,
        pub from_frame: u8,
    }
    budget = Dali105FirmwareBlockCommand {
        registry_adapter_id: u8::MAX,
        block: u32::MAX,
        from_frame: u8::MAX,
    };

    pub struct KeyActionStageCommand {
        pub registry_adapter_id: u8,
        pub chunk_index: u8,
        pub bytes: ButtonSettingsChunk,
    }
    budget = KeyActionStageCommand {
        registry_adapter_id: u8::MAX,
        chunk_index: u8::MAX,
        bytes: crate::msg::payload_test_samples::worst_bytes(),
    };

    pub struct KeyActionCommitCommand {
        pub key: KeyAddress,
        pub total_len: u16,
        pub awaits_the_button: bool,
        pub own_standin: bool,
        pub room: Option<KeyRoom>,
    }
    budget = KeyActionCommitCommand {
        key: KeyAddress::WORST,
        total_len: u16::MAX,
        awaits_the_button: true,
        own_standin: true,
        room: Some(KeyRoom::WORST),
    };

    pub struct Dali103KeySaveCommand {
        pub key: KeyAddress,
        pub base_generation: Option<u16>,
        pub application_controller: Option<bool>,
        pub writes_the_record: bool,
        pub opens: u8,
    }
    budget = Dali103KeySaveCommand {
        key: KeyAddress::WORST,
        base_generation: Some(u16::MAX),
        application_controller: Some(true),
        writes_the_record: true,
        opens: u8::MAX,
    };

    pub struct Dali103ButtonReplaceCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub new_short_address: u8,
    }
    budget = Dali103ButtonReplaceCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        new_short_address: 62,
    };

    pub struct Dali103ButtonResetCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103ButtonResetCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct ButtonReplacementIntentCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub new_short_address: u8,
    }
    budget = ButtonReplacementIntentCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        new_short_address: 62,
    };

    pub struct KeyActionReleaseCommand {
        pub registry_adapter_id: u8,
    }
    budget = KeyActionReleaseCommand {
        registry_adapter_id: u8::MAX,
    };

    pub struct Dali103ButtonIdentityReadCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103ButtonIdentityReadCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct ButtonFirmwarePackageCommand {
        pub action: ButtonPackageAction,
    }
    budget = ButtonFirmwarePackageCommand {
        action: ButtonPackageAction::Delete,
    };

    pub struct ButtonFirmwareUpdateCommand {
        pub registry_adapter_id: u8,
        pub operation_key: FixedText32,
    }
    budget = ButtonFirmwareUpdateCommand {
        registry_adapter_id: u8::MAX,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct OperationCancelCommand {
        pub operation_key: FixedText32,
    }
    budget = OperationCancelCommand {
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct Dali103KnobRecentreCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103KnobRecentreCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct Dali103ButtonStatisticsReadCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
    }
    budget = Dali103ButtonStatisticsReadCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
    };

    pub struct DaliLampPowerReadCommand {
        pub registry_adapter_id: u8,
        pub scope: DaliTargetScope,
        pub virtual_lamp_id: u8,
        pub group_id: u8,
    }
    budget = DaliLampPowerReadCommand {
        registry_adapter_id: u8::MAX,
        scope: DaliTargetScope::AddressRange,
        virtual_lamp_id: 63,
        group_id: 15,
    };

    pub struct KeyIndicatorCommitCommand {
        pub key: KeyAddress,
        pub shows: Option<KeyIndicatorShows>,
        pub awaits_the_button: bool,
    }
    budget = KeyIndicatorCommitCommand {
        key: KeyAddress::WORST,
        shows: Some(KeyIndicatorShows::Own { channel: Some(u8::MAX) }),
        awaits_the_button: true,
    };

    pub struct KeyOwnStateSetCommand {
        pub registry_adapter_id: u8,
        pub short_address: u8,
        pub instance_number: u8,
        pub on: bool,
    }
    budget = KeyOwnStateSetCommand {
        registry_adapter_id: u8::MAX,
        short_address: 63,
        instance_number: 31,
        on: true,
    };

    pub struct RoomStageCommand {
        pub chunk_index: u8,
        pub bytes: RoomChunk,
    }
    budget = RoomStageCommand {
        chunk_index: u8::MAX,
        bytes: crate::msg::payload_test_samples::worst_bytes(),
    };

    pub struct RoomCommitCommand {
        pub room_id: u8,
        pub total_len: u16,
        pub revision: u32,
        pub seen_revision: Option<u32>,
    }
    budget = RoomCommitCommand {
        room_id: u8::MAX,
        total_len: u16::MAX,
        revision: u32::MAX,
        seen_revision: Some(u32::MAX),
    };

    pub struct RoomDeleteCommand {
        pub room_id: u8,
        pub seen_revision: u32,
    }
    budget = RoomDeleteCommand {
        room_id: u8::MAX,
        seen_revision: u32::MAX,
    };

    pub struct RoomKeyChoiceCommand {
        pub seconds: u8,
    }
    budget = RoomKeyChoiceCommand {
        seconds: u8::MAX,
    };

    pub struct RoomLightCommand {
        pub room_id: u8,
        pub verb: RoomVerb,
    }
    budget = RoomLightCommand {
        room_id: u8::MAX,
        verb: RoomVerb::DimAlternate,
    };

    pub struct RoomKeysForgetCommand {
        pub room_id: u8,
    }
    budget = RoomKeysForgetCommand {
        room_id: u8::MAX,
    };

    pub struct NightSettingsSetCommand {
        pub not_before: u16,
        pub at_latest: u16,
        pub until_weekday: u16,
        pub until_weekend: u16,
        pub dark_minutes: u8,
        pub quiet_minutes: u8,
        pub asks_lamps: bool,
        pub seen_revision: u32,
    }
    budget = NightSettingsSetCommand {
        not_before: u16::MAX,
        at_latest: u16::MAX,
        until_weekday: u16::MAX,
        until_weekend: u16::MAX,
        dark_minutes: u8::MAX,
        quiet_minutes: u8::MAX,
        asks_lamps: true,
        seen_revision: u32::MAX,
    };

    pub struct NightTurnCommand {
        pub begins: bool,
        pub scope: NightScope,
    }
    budget = NightTurnCommand {
        begins: true,
        scope: NightScope::Rooms(u32::MAX),
    };

    pub struct NightAdoptCommand {
        pub begun: NightMarks,
        pub usual_till_evening: u32,
        pub waits_for_dark: NightMarks,
        pub is_over: NightMarks,
        pub is_left: bool,
    }
    budget = NightAdoptCommand {
        begun: NightMarks { house: true, rooms: u32::MAX },
        usual_till_evening: u32::MAX,
        waits_for_dark: NightMarks { house: true, rooms: u32::MAX },
        is_over: NightMarks { house: true, rooms: u32::MAX },
        is_left: true,
    };

    pub struct RoomFadeExecuteCommand {
        pub room_id: u8,
        pub fade: FadeWrite,
        pub operation_key: FixedText32,
    }
    budget = RoomFadeExecuteCommand {
        room_id: u8::MAX,
        fade: FadeWrite::WORST,
        operation_key: crate::msg::payload_test_samples::worst_text32(),
    };

    pub struct TimezoneUpdateCommand {
        pub timezone: FixedText64,
    }
    budget = TimezoneUpdateCommand {
        timezone: crate::msg::payload_test_samples::worst_text64(),
    };
}

pub const NO_EXTENDED_FADE_TIME: &str = "no_extended_fade_time";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FadeWrite {
    pub fade_time_ms: Option<u32>,
    pub extended_fade_time_ms: Option<u32>,
    pub fade_rate: Option<u8>,
}

impl FadeWrite {
    // IEC 62386-102 Table 4
    pub const LONGEST_MS: u32 = 90_500;
    // IEC 62386-102 §9.5.4
    pub const LONGEST_EXTENDED_MS: u32 = 960_000;
    // IEC 62386-102 Table 5
    pub const RATES: core::ops::RangeInclusive<u8> = 1..=15;

    pub const WORST: Self =
        Self { fade_time_ms: Some(u32::MAX), extended_fade_time_ms: Some(u32::MAX), fade_rate: Some(u8::MAX) };

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.fade_time_ms.is_none() && self.extended_fade_time_ms.is_none() && self.fade_rate.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyAddress {
    pub registry_adapter_id: u8,
    pub short_address: u8,
    pub instance_number: u8,
    pub gesture: u8,
}

impl KeyAddress {
    pub const WORST: Self =
        Self { registry_adapter_id: u8::MAX, short_address: 63, instance_number: 31, gesture: u8::MAX };

    #[must_use]
    pub const fn device(&self) -> (u8, u8) {
        (self.registry_adapter_id, self.short_address)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRoom {
    pub room_id: u8,
    pub verb: RoomVerb,
}

impl KeyRoom {
    pub const WORST: Self = Self { room_id: u8::MAX, verb: RoomVerb::DimAlternate };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyIndicatorShows {
    Light,
    Own { channel: Option<u8> },
}

impl FirmwareUpdateBeginCommand {
    pub const URL_MAX_BYTES: usize = 96;
}

pub const RULE_SOURCE_CHUNK_BYTES: usize = 96;

const FNV_OFFSET_BASIS: u32 = 0x811C_9DC5;
const FNV_PRIME: u32 = 0x0100_0193;

#[must_use]
pub fn fnv1a32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(FNV_OFFSET_BASIS, |hash, byte| (hash ^ u32::from(*byte)).wrapping_mul(FNV_PRIME))
}

pub const BUTTON_SETTINGS_CHUNK_BYTES: usize = 59;

pub const BUTTON_COUNTERS: usize = 17;

pub type ButtonCounters = [u32; BUTTON_COUNTERS];

pub type ButtonSettingsChunk = FixedItems<u8, BUTTON_SETTINGS_CHUNK_BYTES>;

pub const ROOM_CHUNK_BYTES: usize = 96;

pub type RoomChunk = FixedItems<u8, ROOM_CHUNK_BYTES>;

pub const MAX_RULES_SOURCE_BYTES: usize = 12_240;

pub const OPERATION_TTL_MS: u32 = 600_000;

pub const DISCOVERY_SCAN_ADDRESSES: u32 = 64;

pub const DISCOVERY_WORST_FRAMES_PER_ADDRESS: u32 = 1 + 15 + 12 + 30 + 1;

pub const DISCOVERY_FRAME_BUDGET_MS: u32 = 500;

pub const DISCOVERY_TTL_MS: u32 =
    DISCOVERY_SCAN_ADDRESSES * DISCOVERY_WORST_FRAMES_PER_ADDRESS * DISCOVERY_FRAME_BUDGET_MS;

pub const CONFIG_WRITE_TTL_MS: u32 = 10_000;

pub const fn operation_ttl_ms(operation_type: OperationType) -> u32 {
    match operation_type {
        OperationType::Discovery => DISCOVERY_TTL_MS,
        OperationType::ConfigWrite => CONFIG_WRITE_TTL_MS,
        OperationType::FirmwareUpdate => FIRMWARE_UPDATE_TTL_MS,
        OperationType::ButtonFirmwareUpdate => BUTTON_FIRMWARE_UPDATE_TTL_MS,
        _ => OPERATION_TTL_MS,
    }
}

pub const FIRMWARE_UPDATE_TTL_MS: u32 = 300_000;
pub const BUTTON_FIRMWARE_UPDATE_TTL_MS: u32 = 86_400_000;
pub const OPERATION_FINISHED_RETENTION_MS: u32 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationKey {
    text: FixedText32,
    resource_len: u8,
}

impl OperationKey {
    #[must_use]
    pub fn of(resource: &str, serial: u64) -> Self {
        let text = super::bounded::fixed_text_32(&format!("{resource}-{serial}"));
        Self { resource_len: stored_len(&text, resource), text }
    }

    #[must_use]
    pub fn whole(text: &str) -> Self {
        let text = super::bounded::fixed_text_32(text);
        Self { resource_len: u8::try_from(text.as_str().len()).unwrap_or(u8::MAX), text }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.text.as_str()
    }
}

fn stored_len(text: &FixedText32, resource: &str) -> u8 {
    u8::try_from(resource.len().min(text.as_str().len())).unwrap_or(u8::MAX)
}

impl OperationBeginCommand {
    pub fn with_defaults(operation_key: &OperationKey, operation_type: OperationType) -> Self {
        Self {
            operation_key: operation_key.text.clone(),
            operation_type,
            ttl_ms: operation_ttl_ms(operation_type),
            finished_retention_ms: OPERATION_FINISHED_RETENTION_MS,
            resource_len: operation_key.resource_len,
        }
    }

    #[must_use]
    pub fn resource(&self) -> &str {
        let key = self.operation_key.as_str();
        key.get(..usize::from(self.resource_len)).unwrap_or(key)
    }

    pub fn wire_config_write(operation_key: &OperationKey) -> Self {
        Self {
            ttl_ms: OPERATION_TTL_MS,
            ..Self::with_defaults(operation_key, OperationType::ConfigWrite)
        }
    }
}

impl PhysicalDeviceOverrideCommand {
    pub const PATCH_NAME: u8 = 1;
    pub const PATCH_DEVICE_TYPE_OVERRIDE: u8 = 4;
    pub const PATCH_COLOR_MODE_OVERRIDE: u8 = 8;
    pub const PATCH_DT8_AUTO_ACTIVATION_REPAIR: u8 = 16;
    pub const PATCH_DT8_RGBWAF_CONTROL_ASSERT: u8 = 32;
}

impl InputDeviceMetadataUpdateCommand {
    pub const PATCH_NAME: u8 = 1 << 0;
    pub const PATCH_HA_EXPOSE: u8 = 1 << 1;
    pub const PATCH_CLEAR_NAME: u8 = 1 << 2;
    pub const PATCH_FORGET: u8 = 1 << 3;
}

impl PoliciesUpdateCommand {
    pub const PATCH_SYSTEM_FAILURE_LEVEL: u8 = 1;
    pub const PATCH_POWER_ON_LEVEL: u8 = 2;
    pub const PATCH_APPLY_ON_DISCOVERY: u8 = 4;
    pub const PATCH_EXCEPTIONS: u8 = 8;
    pub const UNMANAGED: u8 = u8::MAX;
}

impl RedundancySettingsUpdateCommand {
    pub const PATCH_ENABLED: u8 = 1;
    pub const PATCH_ROLE: u8 = 2;
    pub const PATCH_PROBE_INTERVAL_MS: u8 = 4;
    pub const PATCH_TAKEOVER_AFTER_MISSED: u8 = 8;
    pub const PATCH_BOOT_LISTEN_MS: u8 = 16;
    pub const PATCH_PEER_SHORT_ADDRESS: u8 = 32;
    pub const PATCH_PEER_URL: u8 = 64;
}

impl DaliSettingsUpdateCommand {
    pub const PATCH_DT8_AUTO_ACTIVATION_REPAIR: u8 = 1;
    pub const PATCH_DT8_RGBWAF_CONTROL_ASSERT: u8 = 2;
    pub const PATCH_APPLICATION_ACTIVE: u8 = 4;
    pub const PATCH_DEVICE_SHORT_ADDRESS: u8 = 8;
    pub const PATCH_POWER_CYCLE_NOTIFICATION: u8 = 16;
}

impl VirtualLampConfigUpdateCommand {
    pub const PATCH_NAME: u8 = 1;
    pub const PATCH_HA_ENTITY_ENABLED: u8 = 2;
}

impl AdapterSettingsUpdateCommand {
    pub const PATCH_NAME: u8 = 1;
    pub const PATCH_ENABLED: u8 = 2;
}

impl PollerSettingsUpdateCommand {
    pub const PATCH_ENABLED: u16 = 1;
    pub const PATCH_INTERVAL_MS: u16 = 2;
    pub const PATCH_POWER_CYCLE_WATCH: u16 = 4;
    pub const PATCH_ATTRIBUTE_GROUPS_MASK: u16 = 8;
    pub const PATCH_INCLUDE_DT8_COLOR: u16 = 16;
    pub const PATCH_SKIP_UNBOUND_VIRTUAL_LAMPS: u16 = 32;
    pub const PATCH_INCLUDE_ENERGY: u16 = 64;
    pub const PATCH_INCLUDE_DIAGNOSTICS: u16 = 128;
    pub const PATCH_BUTTON_WATCH: u16 = 256;
}

impl DisplaySettingsUpdateCommand {
    pub const PATCH_ENABLED: u8 = 1;
    pub const PATCH_I2C_ADDRESS: u8 = 2;
    pub const PATCH_UPSIDE_DOWN: u8 = 4;
    pub const PATCH_SCREENSAVER_TIMEOUT_S: u8 = 8;
    pub const PATCH_PAGES_MASK: u8 = 16;
}

impl HomeAssistantSettingsUpdateCommand {
    pub const PATCH_ENABLED: u8 = 1;
    pub const PATCH_BROKER_HOST: u8 = 2;
    pub const PATCH_BROKER_PORT: u8 = 4;
    pub const PATCH_PUBLISH_QOS: u8 = 8;
    pub const PATCH_RETAIN_STATE: u8 = 16;
    pub const PATCH_RETAIN_DISCOVERY: u8 = 32;
    pub const PATCH_EXPOSE_INPUT_DEVICES: u8 = 64;
    pub const PATCH_SHOW_CLUSTER: u8 = 128;

    pub const BROKER_HOST_MAX_BYTES: usize = 64;
}

impl HomeAssistantCredentialsUpdateCommand {
    pub const PATCH_BROKER_USERNAME: u8 = 1;
    pub const PATCH_BROKER_PASSWORD: u8 = 2;

    pub const BROKER_USERNAME_MAX_BYTES: usize = 32;
    pub const BROKER_PASSWORD_MAX_BYTES: usize = 48;
}

impl HomeAssistantTopicsUpdateCommand {
    pub const PATCH_DISCOVERY_PREFIX: u8 = 1;
    pub const PATCH_STATE_TOPIC_PREFIX: u8 = 2;

    pub const PREFIX_MAX_BYTES: usize = 32;
}

impl HomeAssistantControllerIdUpdateCommand {
    pub const CONTROLLER_ID_MAX_BYTES: usize = 32;
}

impl GroupMetadataUpdateCommand {
    pub const PATCH_NAME: u8 = 1;
    pub const PATCH_HA_ENTITY_ENABLED: u8 = 2;
}

impl SceneMetadataUpdateCommand {
    pub const PATCH_NAME: u8 = 1;
    pub const PATCH_HA_SELECT_ENABLED: u8 = 2;
}

macro_rules! patch_fields {
    ($name:ident: $bits:ty { $($field:ident = $bit:literal,)+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($field = $bit,)+
        }

        impl $name {
            pub const ALL: [Self; [$($bit),+].len()] = [$(Self::$field),+];

            pub const ALL_BITS: $bits = {
                let mut bits = 0;
                let mut index = 0;
                while index < Self::ALL.len() {
                    bits |= Self::ALL[index].bit();
                    index += 1;
                }
                bits
            };

            pub const fn bit(self) -> $bits {
                1 << self as $bits
            }
        }
    };
}

// IEC 62386-103 §9.6.3
patch_fields! {
    InstancePatchField: u16 {
        InstanceEnabled = 10,
        EventFilter = 1,
        EventPriority = 2,
        InstanceGroup0 = 3,
        InstanceGroup1 = 4,
        InstanceGroup2 = 5,
        TimerShort = 6,
        TimerDouble = 7,
        TimerRepeat = 8,
        TimerStuck = 9,
        EventScheme = 0,
    }
}

impl InstancePatchField {
    pub const INSTANCE_GROUPS: [Self; 3] =
        [Self::InstanceGroup0, Self::InstanceGroup1, Self::InstanceGroup2];
    pub const TIMERS: [Self; 4] =
        [Self::TimerShort, Self::TimerDouble, Self::TimerRepeat, Self::TimerStuck];
}

impl Dali103InstanceConfigureCommand {
    pub const ALL_PATCH_BITS: u16 = InstancePatchField::ALL_BITS;

    pub const fn patches(&self, field: InstancePatchField) -> bool {
        self.patch_mask & field.bit() != 0
    }

    pub fn patch(&mut self, field: InstancePatchField) {
        self.patch_mask |= field.bit();
    }
}

patch_fields! {
    FeedbackPatchField: u8 {
        Timing = 0,
        ActiveBrightness = 1,
        ActiveColour = 2,
        InactiveBrightness = 3,
        InactiveColour = 4,
    }
}

impl Dali103FeedbackConfigureCommand {
    pub const fn patches(&self, field: FeedbackPatchField) -> bool {
        self.patch_mask & field.bit() != 0
    }

    pub const fn value(&self, field: FeedbackPatchField) -> u8 {
        match field {
            FeedbackPatchField::Timing => self.timing,
            FeedbackPatchField::ActiveBrightness => self.active_brightness,
            FeedbackPatchField::ActiveColour => self.active_colour,
            FeedbackPatchField::InactiveBrightness => self.inactive_brightness,
            FeedbackPatchField::InactiveColour => self.inactive_colour,
        }
    }

    pub fn patch(&mut self, field: FeedbackPatchField, value: u8) {
        let slot = match field {
            FeedbackPatchField::Timing => &mut self.timing,
            FeedbackPatchField::ActiveBrightness => &mut self.active_brightness,
            FeedbackPatchField::ActiveColour => &mut self.active_colour,
            FeedbackPatchField::InactiveBrightness => &mut self.inactive_brightness,
            FeedbackPatchField::InactiveColour => &mut self.inactive_colour,
        };
        *slot = value;
        self.patch_mask |= field.bit();
    }
}

patch_fields! {
    ClusterSettingsField: u16 {
        Enabled = 0,
        NodeNumber = 1,
        Port = 2,
        Wire = 3,
        ForwardOperator = 4,
        ForwardHomeAssistant = 5,
        ForwardHcl = 6,
        ForwardForeignMaster = 7,
        AcceptAllLamps = 8,
        SendAllLamps = 9,
        WireProtection = 11,
        ShareInputEvents = 12,
        ForwardRules = 13,
    }
}

impl ClusterSettingsUpdateCommand {
    pub const fn patches(&self, field: ClusterSettingsField) -> bool {
        self.patch_mask & field.bit() != 0
    }

    pub fn patch(&mut self, field: ClusterSettingsField) {
        self.patch_mask |= field.bit();
    }
}

impl DaliRecallSceneCommand {
    pub fn broadcast(registry_adapter_id: u8, scene_id: u8) -> Self {
        Self {
            registry_adapter_id,
            scope: DaliTargetScope::Broadcast,
            virtual_lamp_id: 0,
            short_address: 0,
            group_id: 0,
            scene_id,
            hold_hcl: true,
        }
    }

    pub fn for_group(registry_adapter_id: u8, group_id: u8, scene_id: u8) -> Self {
        Self {
            group_id,
            scope: DaliTargetScope::Group,
            ..Self::broadcast(registry_adapter_id, scene_id)
        }
    }

    pub fn for_virtual_lamp(registry_adapter_id: u8, virtual_lamp_id: u8, scene_id: u8) -> Self {
        Self {
            virtual_lamp_id,
            scope: DaliTargetScope::VirtualLamp,
            ..Self::broadcast(registry_adapter_id, scene_id)
        }
    }
}

impl DaliDimCommand {
    pub fn broadcast(registry_adapter_id: u8, direction: DimDirection) -> Self {
        let (virtual_lamp_id, short_address, group_id) = (0, 0, 0);
        let scope = DaliTargetScope::Broadcast;
        Self { registry_adapter_id, scope, virtual_lamp_id, short_address, group_id, direction, hold_hcl: true }
    }

    pub fn for_group(registry_adapter_id: u8, group_id: u8, direction: DimDirection) -> Self {
        Self { scope: DaliTargetScope::Group, group_id, ..Self::broadcast(registry_adapter_id, direction) }
    }
}

impl DaliStepCommand {
    pub fn broadcast(registry_adapter_id: u8, step: StepKind) -> Self {
        let (virtual_lamp_id, short_address, group_id) = (0, 0, 0);
        let scope = DaliTargetScope::Broadcast;
        Self { registry_adapter_id, scope, virtual_lamp_id, short_address, group_id, step, hold_hcl: true }
    }

    pub fn for_group(registry_adapter_id: u8, group_id: u8, step: StepKind) -> Self {
        Self { scope: DaliTargetScope::Group, group_id, ..Self::broadcast(registry_adapter_id, step) }
    }
}

impl DaliStopFadeCommand {
    pub fn broadcast(registry_adapter_id: u8) -> Self {
        let (virtual_lamp_id, short_address, group_id) = (0, 0, 0);
        Self { registry_adapter_id, scope: DaliTargetScope::Broadcast, virtual_lamp_id, short_address, group_id }
    }

    pub fn for_group(registry_adapter_id: u8, group_id: u8) -> Self {
        Self { scope: DaliTargetScope::Group, group_id, ..Self::broadcast(registry_adapter_id) }
    }
}

impl DaliRecallLevelPresetCommand {
    pub fn broadcast(registry_adapter_id: u8, preset: LevelPreset) -> Self {
        Self {
            registry_adapter_id,
            scope: DaliTargetScope::Broadcast,
            virtual_lamp_id: 0,
            short_address: 0,
            group_id: 0,
            preset,
            hold_hcl: true,
        }
    }

    pub fn for_short(registry_adapter_id: u8, short_address: u8, preset: LevelPreset) -> Self {
        Self { scope: DaliTargetScope::Short, short_address, ..Self::broadcast(registry_adapter_id, preset) }
    }

    pub fn for_group(registry_adapter_id: u8, group_id: u8, preset: LevelPreset) -> Self {
        Self { scope: DaliTargetScope::Group, group_id, ..Self::broadcast(registry_adapter_id, preset) }
    }

    pub fn for_virtual_lamp(registry_adapter_id: u8, virtual_lamp_id: u8, preset: LevelPreset) -> Self {
        Self { scope: DaliTargetScope::VirtualLamp, virtual_lamp_id, ..Self::broadcast(registry_adapter_id, preset) }
    }
}

impl DaliSetTargetStateCommand {
    pub fn for_short(registry_adapter_id: u8, short_address: u8, setpoint: &LightSetpoint) -> Self {
        Self {
            scope: DaliTargetScope::Short,
            virtual_lamp_id: 0,
            short_address,
            group_id: 0,
            setpoint: setpoint.clone(),
            registry_adapter_id,
            hold_hcl: true,
            over_level: None,
        }
    }

    pub fn for_virtual_lamp(
        registry_adapter_id: u8,
        virtual_lamp_id: u8,
        setpoint: &LightSetpoint,
    ) -> Self {
        Self {
            scope: DaliTargetScope::VirtualLamp,
            virtual_lamp_id,
            short_address: 0,
            ..Self::for_short(registry_adapter_id, 0, setpoint)
        }
    }

    pub fn for_group(registry_adapter_id: u8, group_id: u8, setpoint: &LightSetpoint) -> Self {
        Self {
            scope: DaliTargetScope::Group,
            group_id,
            short_address: 0,
            ..Self::for_short(registry_adapter_id, 0, setpoint)
        }
    }

    pub fn broadcast(registry_adapter_id: u8, setpoint: &LightSetpoint) -> Self {
        Self { scope: DaliTargetScope::Broadcast, ..Self::for_short(registry_adapter_id, 0, setpoint) }
    }
}

impl RegistryRuntimeUpdateCommand {
    pub fn internal(registry_adapter_id: u8, update: RuntimeRegistryUpdateEntry) -> Self {
        Self {
            adapter_id: registry_adapter_id,
            update,
        }
    }
}

impl RuntimeRegistryUpdateEntry {
    pub fn sniffer_level(virtual_lamp_id: u8, level: u8, last_seen_ms: u64) -> Self {
        Self {
            virtual_lamps: IdSet::one(virtual_lamp_id),
            short_address: None,
            setpoint: Some(LightSetpoint {
                power: super::kinds::PowerState::On,
                level: Some(level),
                color: Some(super::state::ColorValue::default()),
            }),
            observation: Some(RuntimeObservation::sniffer_timestamped(last_seen_ms)),
            last_dapc_source: None,
            source: RuntimeSource::Sniffer,
            observed_at_mono_ms: None,
            hold_hcl: true,
        }
    }

    pub fn api_short_physical(short_address: u8, setpoint: &LightSetpoint, last_seen_ms: u64) -> Self {
        Self {
            virtual_lamps: IdSet::EMPTY,
            short_address: Some(short_address),
            setpoint: Some(setpoint.clone()),
            observation: Some(RuntimeObservation::api_timestamped(last_seen_ms)),
            last_dapc_source: None,
            source: RuntimeSource::Api,
            observed_at_mono_ms: None,
            hold_hcl: true,
        }
    }

    pub fn api_virtual_lamp_and_short(
        virtual_lamp_id: u8,
        short_address: u8,
        setpoint: &LightSetpoint,
        last_seen_ms: u64,
    ) -> Self {
        Self {
            virtual_lamps: IdSet::one(virtual_lamp_id),
            short_address: Some(short_address),
            setpoint: Some(setpoint.clone()),
            observation: Some(RuntimeObservation::api_timestamped(last_seen_ms)),
            last_dapc_source: None,
            source: RuntimeSource::Api,
            observed_at_mono_ms: None,
            hold_hcl: true,
        }
    }
}

#[cfg(test)]
mod operation_ttl_tests {
    use super::*;

    #[test]
    fn discovery_ttl_covers_the_whole_address_space() {
        let presence = 1;
        let random_address = 5 * 3;
        let verify_attempts = (2 + 1) * 4;
        let verify_rereads = 2 * random_address;
        let withdraw = 1;
        let per_address = presence + random_address + verify_attempts + verify_rereads + withdraw;
        assert_eq!(
            DISCOVERY_WORST_FRAMES_PER_ADDRESS, per_address,
            "the scan's worst-case frame count moved; re-derive DISCOVERY_TTL_MS"
        );
        assert_eq!(
            DISCOVERY_TTL_MS,
            DISCOVERY_SCAN_ADDRESSES * per_address * DISCOVERY_FRAME_BUDGET_MS
        );
        const {
            assert!(
                DISCOVERY_TTL_MS > 350_000 * 2,
                "TTL must clear the measured cost of the phases with room for verify"
            )
        };
    }

    #[test]
    fn the_same_ttl_also_covers_the_part_103_scan() {
        const MAX_INSTANCES: u32 = 32;
        let presence = 1;
        let instance_types = MAX_INSTANCES;
        let feedback_probe = 2 * MAX_INSTANCES;
        let instance_facts = 2 * MAX_INSTANCES;
        let manual_config = 3 * MAX_INSTANCES + 2;
        let declarations = 3;
        let per_device = presence
            + instance_types
            + feedback_probe
            + instance_facts
            + manual_config
            + declarations;
        let worst = DISCOVERY_SCAN_ADDRESSES * per_device;

        const MEASURED_MAX_FRAME_MS: u32 = 100;
        assert!(
            DISCOVERY_TTL_MS > worst * MEASURED_MAX_FRAME_MS,
            "the 103 scan's worst case ({worst} frames) no longer fits the \
             discovery TTL at the measured {MEASURED_MAX_FRAME_MS} ms/frame"
        );
    }

    #[test]
    fn the_ttl_table_answers_for_the_kinds_that_are_not_generic() {
        assert_eq!(operation_ttl_ms(OperationType::Discovery), DISCOVERY_TTL_MS);
        assert_eq!(operation_ttl_ms(OperationType::ConfigWrite), CONFIG_WRITE_TTL_MS);
        assert_eq!(operation_ttl_ms(OperationType::GroupApply), OPERATION_TTL_MS);
        assert_eq!(
            OperationBeginCommand::with_defaults(&OperationKey::whole("k"), OperationType::Discovery).ttl_ms,
            DISCOVERY_TTL_MS,
            "the begin command must carry the kind's budget, not the generic one"
        );
    }

    #[test]
    fn a_begin_names_its_resource_by_length_not_by_its_last_dash() {
        let begin = OperationBeginCommand::with_defaults(&OperationKey::of("pd-attr-0-17", 42), OperationType::AttributeRead);
        assert_eq!((begin.operation_key.as_str(), begin.resource()), ("pd-attr-0-17-42", "pd-attr-0-17"));
        let whole = OperationBeginCommand::with_defaults(&OperationKey::whole("ha-disc"), OperationType::HaDiscoveryPublish);
        assert_eq!(whole.resource(), "ha-disc", "a key given whole is its own resource");
        let long = OperationKey::of("inp-man-0-63-31-and-a-long-tail", u64::MAX);
        let begin = OperationBeginCommand::with_defaults(&long, OperationType::ConfigWrite);
        assert!(begin.resource().len() <= begin.operation_key.as_str().len(), "a resource past the stored text is clamped");
    }

    #[test]
    fn a_config_write_done_on_the_wire_waits_as_long_as_wire_work() {
        let begin = OperationBeginCommand::wire_config_write(&OperationKey::whole("k"));
        assert_eq!(begin.operation_type, OperationType::ConfigWrite);
        assert_eq!(
            begin.ttl_ms, OPERATION_TTL_MS,
            "a gear configuration queued behind a scan must not time out under \
             the registry walk's budget and then land"
        );
    }
}

#[cfg(test)]
mod instance_patch_tests {
    use super::*;

    fn declared_bit(field: InstancePatchField) -> u16 {
        match field {
            InstancePatchField::EventScheme => 0,
            InstancePatchField::EventFilter => 1,
            InstancePatchField::EventPriority => 2,
            InstancePatchField::InstanceGroup0 => 3,
            InstancePatchField::InstanceGroup1 => 4,
            InstancePatchField::InstanceGroup2 => 5,
            InstancePatchField::TimerShort => 6,
            InstancePatchField::TimerDouble => 7,
            InstancePatchField::TimerRepeat => 8,
            InstancePatchField::TimerStuck => 9,
            InstancePatchField::InstanceEnabled => 10,
        }
    }

    #[test]
    fn every_patch_field_keeps_its_declared_bit() {
        for field in InstancePatchField::ALL {
            assert_eq!(field.bit(), 1 << declared_bit(field), "{field:?}");
        }
    }

    #[test]
    fn the_table_writes_the_instance_state_first_and_the_scheme_last() {
        assert_eq!(InstancePatchField::ALL.first(), Some(&InstancePatchField::InstanceEnabled));
        assert_eq!(InstancePatchField::ALL.last(), Some(&InstancePatchField::EventScheme));
    }

    #[test]
    fn group_and_timer_runs_list_their_fields_in_slot_order() {
        let slots = InstancePatchField::INSTANCE_GROUPS
            .into_iter()
            .chain(InstancePatchField::TIMERS);
        for (offset, field) in (3u16..).zip(slots) {
            assert_eq!(declared_bit(field), offset, "{field:?}");
            assert!(InstancePatchField::ALL.contains(&field), "{field:?}");
        }
    }

    #[test]
    fn a_patched_field_reads_back_from_the_mask() {
        let mut cmd = Dali103InstanceConfigureCommand {
            registry_adapter_id: 0,
            short_address: 0,
            instance_number: 0,
            patch_mask: 0,
            event_scheme: 0,
            event_filter: [0; 3],
            event_priority: 0,
            instance_groups: [None; 3],
            timer_multipliers: [None; 4],
            instance_enabled: false,
        };
        cmd.patch(InstancePatchField::TimerRepeat);
        for field in InstancePatchField::ALL {
            assert_eq!(cmd.patches(field), field == InstancePatchField::TimerRepeat, "{field:?}");
        }
    }
}

#[cfg(test)]
mod feedback_patch_tests {
    use super::*;

    fn declared_bit(field: FeedbackPatchField) -> u8 {
        match field {
            FeedbackPatchField::Timing => 0,
            FeedbackPatchField::ActiveBrightness => 1,
            FeedbackPatchField::ActiveColour => 2,
            FeedbackPatchField::InactiveBrightness => 3,
            FeedbackPatchField::InactiveColour => 4,
        }
    }

    #[test]
    fn every_feedback_field_keeps_its_declared_bit() {
        for field in FeedbackPatchField::ALL {
            assert_eq!(field.bit(), 1 << declared_bit(field), "{field:?}");
        }
    }

    #[test]
    fn a_patched_feedback_field_carries_its_own_value_and_bit() {
        for (value, field) in (1u8..).zip(FeedbackPatchField::ALL) {
            let mut cmd = Dali103FeedbackConfigureCommand {
                registry_adapter_id: 0,
                short_address: 0,
                instance_number: 0,
                patch_mask: 0,
                timing: 0,
                active_brightness: 0,
                active_colour: 0,
                inactive_brightness: 0,
                inactive_colour: 0,
                opcode_map: 0,
            };
            cmd.patch(field, value);
            for other in FeedbackPatchField::ALL {
                assert_eq!(cmd.patches(other), other == field, "{field:?} patched {other:?}");
                assert_eq!(cmd.value(other), if other == field { value } else { 0 });
            }
        }
    }
}

#[cfg(test)]
mod ha_width_tests {
    use super::*;
    use crate::msg::bounded::{fixed_text_32, fixed_text_48, fixed_text_64};

    #[test]
    fn the_declared_ha_caps_match_the_fixed_text_widths_they_bound() {
        let long = "x".repeat(256);
        assert_eq!(
            fixed_text_64(&long).len(),
            HomeAssistantSettingsUpdateCommand::BROKER_HOST_MAX_BYTES
        );
        assert_eq!(
            fixed_text_32(&long).len(),
            HomeAssistantCredentialsUpdateCommand::BROKER_USERNAME_MAX_BYTES
        );
        assert_eq!(
            fixed_text_48(&long).len(),
            HomeAssistantCredentialsUpdateCommand::BROKER_PASSWORD_MAX_BYTES
        );
        assert_eq!(
            fixed_text_32(&long).len(),
            HomeAssistantTopicsUpdateCommand::PREFIX_MAX_BYTES
        );
        assert_eq!(
            fixed_text_32(&long).len(),
            HomeAssistantControllerIdUpdateCommand::CONTROLLER_ID_MAX_BYTES
        );
    }
}

#[cfg(test)]
mod scene_target_tests {
    use super::*;

    const LEVEL: u8 = 120;

    fn row(power: Option<PowerState>, level: Option<u8>) -> DaliSceneTargetState {
        DaliSceneTargetState { power, level, color: None }
    }

    #[test]
    fn an_off_row_stores_level_zero_whatever_its_level() {
        assert_eq!(row(Some(PowerState::Off), Some(LEVEL)).stored_level(), 0);
        assert_eq!(row(Some(PowerState::On), Some(LEVEL)).stored_level(), LEVEL);
        assert_eq!(row(None, None).stored_level(), 0);
    }

    #[test]
    fn power_compares_only_through_the_stored_level() {
        let on = row(Some(PowerState::On), Some(LEVEL));
        assert!(on.stores_as(&row(None, Some(LEVEL))), "the wire holds no power field");
        assert!(row(Some(PowerState::Off), Some(LEVEL)).stores_as(&row(None, Some(0))));
        assert!(!on.stores_as(&row(None, Some(LEVEL - 1))));
    }
}
