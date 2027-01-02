use core::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use dali2rust_bsp::rust_heap::small_objects_in_psram;
use dali2rust_button_update_runtime::package::PackageInfo;
use dali2rust_button_update_runtime::record::{ButtonProgress, UpdateRecord};
use dali2rust_button_update_runtime::shared::{ButtonUpdates, Progress, UpdateOrder};
use dali2rust_button_update_runtime::store::UploadFault;
use dali2rust_contracts::msg::ButtonIdentity;
use dali2rust_domain::dali::dev103::{instance_type, MAX_SHORT_ADDRESS};
use dali2rust_views::http::button_firmware_state::{
    version_text, ButtonCandidateDto, ButtonFirmwareDto, ButtonFirmwareHttpState, ButtonPackageDto, ButtonParticipantDto,
    ButtonUpdateDto, ButtonUpdateOrder, UploadRefusal,
};
use dali2rust_views::http::hex_id::HexId;
use dali2rust_api::confirmation_bridge::PendingConfirmationSlots;
use dali2rust_api::http::handlers::channel_group_guard::{ChannelGroupsHttpState, ChannelGroupsHttpStateBridge};
use dali2rust_views::http::cluster_status_state::{
    ClusterIgnoredDto, ClusterNodeDto, ClusterOwnDto, ClusterStatusHttpState, ClusterWireOwnerDto,
    MAX_CLUSTER_STATUS_IGNORED,
};
use dali2rust_views::http::cluster_info_state::{
    ClusterGroupMap, ClusterInfoHttpState, ClusterInfoNodeDto, ClusterInfoSource, ClusterPartLink, CLUSTER_BLOCK_UNSETTLED,
    CLUSTER_NODE_CONTESTED,
};
use dali2rust_views::http::cluster_lamps_state::{
    ha_identity_dto, lamp_channels, ClusterLampAddressDto, ClusterLampChannelDto, ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto,
};
use dali2rust_views::http::physical_device_state::XY_FULL_SCALE;
use dali2rust_views::http::ha_device::ha_device_name;
use dali2rust_views::http::virtual_lamp_state::{virtual_lamp_view_to_dto, VirtualLampDto};
use dali2rust_cluster_runtime::frame::{LampCapabilities, LampState};
use dali2rust_cluster_runtime::lamps::{observation_age_ms, CachedLampView, ClusterLampsReadPort, HeldLampInfo};
use dali2rust_contracts::msg::ErrorCode;
use dali2rust_domain::registry::{
    lamp_device_type_name, override_source_name, CapabilityFlagsView, ChannelPartLit, ClusterGroupLitView,
    ClusterLampReadPort, ColorTemperatureRangeView, HaPlacementReadPort, LastDapcSourceView, PhysicalDeviceStateView, RuntimeErrorView,
    VirtualLampReadPort, VirtualLampView,
};
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_domain::rooms::presence::ToldLast;
use dali2rust_domain::rooms::sensors::{DaliSensor, SunReadPort};
use dali2rust_domain::rooms::{
    LampSet, LampsInRoomsReadPort, NoOrdinaryAction, ReachedGear, RoomLamp, RoomLampsReadPort, RoomSightReadPort, RoomsReadPort, RoomsTrouble,
    SchedulesSayReadPort, Sight, SwitchOn, TableLight, TableLightReadPort, ToldLight,
};
use dali2rust_platform::liveness::monotonic_ms;
use dali2rust_views::http::cluster_parts_state::{
    cluster_part_view_to_dto, ClusterPartDto, ClusterPartsHttpState, ClusterPartsHttpStateBridge,
};
use dali2rust_views::http::cluster_records_state::{
    cluster_record_view_to_dto, ClusterRecordDto, ClusterRecordsHttpState, ClusterRecordsHttpStateBridge,
};
use dali2rust_views::http::cluster_settings_state::{
    ClusterSettingsApplyWatch, ClusterSettingsApplyWatchBridge, ClusterSettingsHttpState,
    ClusterSettingsHttpStateBridge,
};
use dali2rust_views::http::dali_settings_state::{
    DaliSettingsApplyWatch, DaliSettingsApplyWatchBridge, DaliSettingsHttpState,
    DaliSettingsHttpStateBridge,
};
use dali2rust_views::http::display_settings_state::{
    DisplaySettingsApplyWatch, DisplaySettingsApplyWatchBridge, DisplaySettingsHttpState,
    DisplaySettingsHttpStateBridge,
};
use dali2rust_views::http::diagnostics_state::{
    ApplyOrchestratorDto, BusCountersDto, ConfirmationBridgeDto, DaliWireDto, DaliWorkerDto,
    DiagnosticsDto, DiagnosticsHttpState, HclSchedulerDto, MqttBridgeDto, OperationTrackerDto,
    PersistenceDto, PhySnifferDto, PollerDto, ProjectorDto, RulesWorkerDto, SnifferTranslatorDto,
    WebSocketDto,
};
use dali2rust_views::http::home_assistant_settings_state::{
    HomeAssistantSettingsApplyWatch, HomeAssistantSettingsApplyWatchBridge,
    HomeAssistantPlacementHttpStateBridge, HomeAssistantSettingsHttpState,
};
use dali2rust_views::http::policies_state::{
    PoliciesApplyWatch, PoliciesApplyWatchBridge, PoliciesHttpState, PoliciesHttpStateBridge,
};
use dali2rust_views::http::poller_settings_state::{
    PollerSettingsApplyWatch, PollerSettingsApplyWatchBridge, PollerSettingsHttpState,
    PollerSettingsHttpStateBridge,
};
use dali2rust_views::http::redundancy_settings_state::{
    RedundancySettingsApplyWatch, RedundancySettingsApplyWatchBridge, RedundancySettingsHttpState,
    RedundancySettingsHttpStateBridge,
};
use dali2rust_views::http::stats_causes_state::{
    StatsBusBusyCausesDto, StatsCausesDto, StatsCausesHttpState, StatsIgnoredEventCausesDto,
    StatsCrossedCommandCausesDto, StatsOperationFailureCausesDto, StatsProbeEndingCausesDto, StatsRunAbortCausesDto,
};
use dali2rust_views::http::stats_state::{
    StatsBusDto, StatsClusterDto, StatsControllerDto, StatsCpuDto, StatsDaliBackwardDto, StatsDaliConsoleDto, StatsDaliDto,
    StatsDaliReadbackDto, StatsDaliTaskTimingDto, StatsHclDto, StatsHttpState, StatsInputDto,
    StatsMqttDto,
    StatsNetworkDto, StatsOperationsDto, StatsReportDto, StatsRuleCountDto, StatsRulesDto,
    StatsWebSocketDto,
};
use dali2rust_views::http::{
    physical_device_state::PhysicalDeviceHttpState, redundancy_state as rs, AdapterHttpState,
    AdapterHttpStateBridge, AdapterSettingsApplyWatch, AdapterSettingsApplyWatchBridge,
    GroupHttpState, GroupHttpStateBridge, GroupMetadataApplyWatch, GroupMetadataApplyWatchBridge,
    HclScheduleHttpState, HclScheduleHttpStateBridge, PhysicalDeviceHttpStateBridge,
    PhysicalDevicePatchWatch, PhysicalDevicePatchWatchBridge, SceneHttpState, SceneHttpStateBridge,
    SceneMetadataApplyWatch, SceneMetadataApplyWatchBridge, VirtualLampBindingApplyWatch,
    VirtualLampBindingApplyWatchBridge, VirtualLampHttpState, VirtualLampHttpStateBridge,
    VirtualLampPatchWatch, VirtualLampPatchWatchBridge,
};
use dali2rust_views::http::config_transfer::{ImportRefusal, SliceManifestEntry, SliceVersion};
use dali2rust_bus::BusPublisher;
use dali2rust_cluster_runtime::info::{ClusterInfoReadPort, InfoHeldView, Naming};
use dali2rust_cluster_runtime::presence::{IgnoredReason, OwnMode, WireOwner, MAX_HEARD_BOARDS};
use dali2rust_cluster_runtime::{
    command_refusal, own_standing, BlockState, ClusterCounters, ClusterPresenceReadPort, HomeReads, IgnoredView, NodeView, OwnStatus,
    RecordStanding,
};
use dali2rust_contracts::msg::{ClusterChannelKind, ClusterRecordKind, ClusterRecordRef, ClusterSourceClass};
use dali2rust_domain::registry::{
    cluster_node_of, AdapterReadPort, ClusterCopyReadPort, ClusterPartKeys, ClusterPartReadPort, ClusterRecordNumbers,
    ClusterRecordReadPort, ClusterRecordView, ClusterSettingsReadPort, ClusterSwitchReadPort, ClusterSwitchView, ClusterWire,
    ControllersGroupReadPort, RegistryReadPort,
};
use dali2rust_operations_runtime::{ApplyOrchestratorCounters, OperationTrackerCounters};
use dali2rust_platform::clock::Uptime;
use dali2rust_platform::cpu_load::{CpuLoad, CpuLoadPort};
use dali2rust_platform::heap::{HeapStats, HeapStatsPort};
use dali2rust_platform::net::{ipv4_text, node_name, LinkStats, NetworkLink};
use dali2rust_mqtt_runtime::MqttCounters;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_registry_runtime::{
    CopyRefusal, ForeignSliceOwner, ImportStageRefusal, InputDeviceSummary, RefusedCopy, StagedSlice,
    PersistenceCounters, RegistryApplyWatch, RegistryStore, RegistryWorkerCounters,
};
use dali2rust_ws_runtime::WsCounters;

use super::registry_init::RegistryHttpReadPorts;
use super::workers::RuntimeCounterHandles;

pub(crate) struct RulesHttpBridge {
    store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>,
}

impl RulesHttpBridge {
    pub fn new(store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>) -> Self {
        Self { store }
    }
}

impl dali2rust_views::http::rules_state::RulesHttpState for RulesHttpBridge {
    fn document(&self) -> dali2rust_views::http::rules_state::RulesDocumentView {
        let doc = self.store.document();
        dali2rust_views::http::rules_state::RulesDocumentView {
            source: doc.source,
            lang_id: doc.lang_id,
            revision: doc.revision,
            compiled: doc.compiled,
            diagnostic: doc.diagnostic,
        }
    }

    fn revision(&self) -> u32 {
        self.store.revision()
    }

    fn has_rule(&self, name: &str) -> bool {
        self.store.has_rule(name)
    }

    fn does_not_compile(&self) -> bool {
        self.store.does_not_compile()
    }

    fn rule_runtime(&self) -> Vec<dali2rust_views::http::rules_state::RuleRuntimeView> {
        self.store
            .rule_runtime()
            .into_iter()
            .map(|row| dali2rust_views::http::rules_state::RuleRuntimeView {
                name: row.name,
                fire_count: row.fire_count,
                last_fired_at_ms: row.last_fired_at_ms,
                last_latency_ms: row.last_latency_ms,
                last_outcome: row.last_outcome.as_str(),
                last_error: row.last_error,
            })
            .collect()
    }
}

pub(crate) struct RulesMqttBridge {
    store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>,
}

impl RulesMqttBridge {
    pub(crate) fn new(store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>) -> Self {
        Self { store }
    }
}

impl dali2rust_mqtt_runtime::RuleTopicsReadPort for RulesMqttBridge {
    fn rule_topics_generation(&self) -> u32 {
        self.store.generation()
    }

    fn rule_topics(&self) -> Vec<String> {
        self.store.mqtt_topics()
    }
}

impl dali2rust_mqtt_runtime::KeyLightsReadPort for RulesMqttBridge {
    fn key_is_lit(&self, adapter_id: u8, short_address: u8, instance_number: u8) -> Option<bool> {
        self.store.own_state_of(&InputRef { adapter_id, device_short_address: short_address, instance_number })
    }
}

pub(crate) struct RegistryHttpPorts {
    pub read_port: Arc<dyn RegistryReadPort>,
    pub input_device_state: Arc<dyn dali2rust_views::http::input_device_state::InputDeviceHttpState>,
    pub adapter_state: Arc<dyn AdapterHttpState>,
    pub group_state: Arc<dyn GroupHttpState>,
    pub physical_state: Arc<dyn PhysicalDeviceHttpState>,
    pub vl_state: Arc<dyn VirtualLampHttpState>,
    pub scene_state: Arc<dyn SceneHttpState>,
    pub hcl_state: Arc<dyn HclScheduleHttpState>,
    pub poller_state: Arc<dyn PollerSettingsHttpState>,
    pub dali_settings_state: Arc<dyn DaliSettingsHttpState>,
    pub home_assistant_state: Arc<dyn HomeAssistantSettingsHttpState>,
    pub adapter_apply_watch: Arc<dyn AdapterSettingsApplyWatch>,
    pub group_metadata_watch: Arc<dyn GroupMetadataApplyWatch>,
    pub scene_metadata_watch: Arc<dyn SceneMetadataApplyWatch>,
    pub pd_apply_watch: Arc<dyn PhysicalDevicePatchWatch>,
    pub vl_patch_watch: Arc<dyn VirtualLampPatchWatch>,
    pub vl_binding_watch: Arc<dyn VirtualLampBindingApplyWatch>,
    pub poller_apply_watch: Arc<dyn PollerSettingsApplyWatch>,
    pub dali_settings_apply_watch: Arc<dyn DaliSettingsApplyWatch>,
    pub redundancy_settings_state: Arc<dyn RedundancySettingsHttpState>,
    pub role_port: Arc<dyn dali2rust_views::http::role::ControllerRolePort>,
    pub redundancy_settings_apply_watch: Arc<dyn RedundancySettingsApplyWatch>,
    pub policies_state: Arc<dyn PoliciesHttpState>,
    pub policies_apply_watch: Arc<dyn PoliciesApplyWatch>,
    pub config_transfer: Arc<dyn dali2rust_views::http::config_transfer::ConfigTransferPort>,
    pub home_assistant_apply_watch: Arc<dyn HomeAssistantSettingsApplyWatch>,
    pub home_assistant_settings_port:
        Arc<dyn dali2rust_domain::registry::HomeAssistantSettingsReadPort>,
    pub display: DisplayHttpPorts,
    pub cluster: ClusterHttpPorts,
}

pub(crate) struct ClusterHttpPorts {
    pub state: Arc<dyn ClusterSettingsHttpState>,
    pub apply_watch: Arc<dyn ClusterSettingsApplyWatch>,
    pub read: Arc<dyn dali2rust_domain::registry::ClusterSettingsReadPort>,
    pub records: Arc<dyn ClusterRecordsHttpState>,
    pub parts: Arc<dyn ClusterPartsHttpState>,
    pub lamps: Arc<dyn dali2rust_domain::registry::ClusterLampsApplyReadPort>,
    pub channel_groups: Arc<dyn ChannelGroupsHttpState>,
}

fn role_and_cluster(
    read: &RegistryHttpReadPorts,
    counters: &Arc<RegistryWorkerCounters>,
) -> (Arc<dyn dali2rust_views::http::role::ControllerRolePort>, ClusterHttpPorts) {
    let role: Arc<dyn dali2rust_views::http::role::ControllerRolePort> =
        Arc::new(RoleBridge::new(Arc::clone(&read.dali_settings_role), Arc::clone(&read.redundancy)));
    let settings = Arc::clone(&read.cluster);
    let cluster = ClusterHttpPorts {
        state: Arc::new(ClusterSettingsHttpStateBridge::new(Arc::clone(&settings), Arc::clone(&role))),
        apply_watch: Arc::new(ClusterSettingsApplyWatchBridge::new(apply_watch(counters))),
        read: settings,
        records: Arc::new(ClusterRecordsHttpStateBridge::new(Arc::clone(&read.cluster_records))),
        parts: Arc::new(ClusterPartsHttpStateBridge::new(Arc::clone(&read.cluster_parts))),
        lamps: Arc::clone(&read.cluster_lamps),
        channel_groups: Arc::new(ChannelGroupsHttpStateBridge::new(Arc::clone(&read.cluster_parts), Arc::clone(&read.group))),
    };
    (role, cluster)
}

pub(crate) struct DisplayHttpPorts {
    pub state: Arc<dyn DisplaySettingsHttpState>,
    pub apply_watch: Arc<dyn DisplaySettingsApplyWatch>,
}

fn display_http_ports(
    read: Arc<dyn dali2rust_domain::registry::DisplaySettingsReadPort>,
    counters: &Arc<RegistryWorkerCounters>,
) -> DisplayHttpPorts {
    DisplayHttpPorts {
        state: Arc::new(DisplaySettingsHttpStateBridge::new(read)),
        apply_watch: Arc::new(DisplaySettingsApplyWatchBridge::new(apply_watch(counters))),
    }
}

fn transfer_port(
    store: &Arc<RegistryStore>,
    transfer: TransferSeams,
) -> Arc<dyn dali2rust_views::http::config_transfer::ConfigTransferPort> {
    Arc::new(SliceTransferBridge::new(Arc::clone(store), transfer))
}

#[derive(Clone)]
pub(crate) struct TransferSeams {
    pub slices: Option<Arc<dyn dali2rust_platform::slice_store::SliceStore>>,
    pub adapter_count: u8,
    pub persisted: Arc<dali2rust_redundancy_runtime::PersistedConfigMark>,
}

pub(crate) struct ForeignSliceBridge {
    slices: Arc<dyn SliceStore>,
    wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
}

impl ForeignSliceBridge {
    pub(crate) fn new(
        slices: Arc<dyn SliceStore>,
        wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    ) -> Self {
        Self { slices, wall_clock }
    }
}

impl ForeignSliceOwner for ForeignSliceBridge {
    fn validate(&self, key: SliceKey, bytes: &[u8]) -> Result<(), String> {
        match key {
            SliceKey::ControllerSettings => crate::runtime::time_settings::validate_settings_slice(bytes),
            SliceKey::Rules { bank } => dali2rust_rules_runtime::runtime::persistence::validate_bank(bank, bytes)
                .map_err(str::to_string),
            SliceKey::Rooms => dali2rust_rooms_runtime::validate_rooms_slice(bytes),
            other => Err(format!("no owner reads {}", other.label())),
        }
    }

    fn imported(&self, key: SliceKey) {
        if key == SliceKey::ControllerSettings {
            crate::runtime::time_settings::hydrate_timezone(self.wall_clock.as_ref(), Some(&self.slices));
        }
    }
}

fn apply_watch(counters: &Arc<RegistryWorkerCounters>) -> Arc<RegistryApplyWatch> {
    Arc::new(RegistryApplyWatch::new(Arc::clone(counters)))
}

pub(crate) fn wire_registry_http_ports(
    worker_read_port: Arc<dyn RegistryReadPort>,
    store: Arc<RegistryStore>,
    http_read: RegistryHttpReadPorts,
    c: &Arc<RegistryWorkerCounters>,
    transfer: TransferSeams,
) -> RegistryHttpPorts {
    let _http_side = small_objects_in_psram();
    let (role_port, cluster) = role_and_cluster(&http_read, c);
    let placement: Arc<dyn HaPlacementReadPort> = Arc::clone(&store) as _;
    RegistryHttpPorts {
        read_port: worker_read_port,
        config_transfer: transfer_port(&store, transfer),
        home_assistant_settings_port: Arc::clone(&http_read.home_assistant),
        input_device_state: Arc::new(InputDeviceHttpStateBridge::new(store)),
        adapter_state: Arc::new(AdapterHttpStateBridge::new(http_read.adapter)),
        group_state: Arc::new(GroupHttpStateBridge::new(http_read.group)),
        physical_state: Arc::new(PhysicalDeviceHttpStateBridge::new(http_read.physical)),
        vl_state: Arc::new(VirtualLampHttpStateBridge::new(http_read.vl)),
        scene_state: Arc::new(SceneHttpStateBridge::new(http_read.scene)),
        hcl_state: Arc::new(HclScheduleHttpStateBridge::new(http_read.hcl)),
        poller_state: Arc::new(PollerSettingsHttpStateBridge::new(http_read.poller)),
        dali_settings_state: Arc::new(DaliSettingsHttpStateBridge::new(http_read.dali_settings)),
        home_assistant_state: Arc::new(HomeAssistantPlacementHttpStateBridge::new(http_read.home_assistant, placement)),
        adapter_apply_watch: Arc::new(AdapterSettingsApplyWatchBridge::new(apply_watch(c))),
        group_metadata_watch: Arc::new(GroupMetadataApplyWatchBridge::new(apply_watch(c))),
        scene_metadata_watch: Arc::new(SceneMetadataApplyWatchBridge::new(apply_watch(c))),
        pd_apply_watch: Arc::new(PhysicalDevicePatchWatchBridge::new(apply_watch(c))),
        vl_patch_watch: Arc::new(VirtualLampPatchWatchBridge::new(apply_watch(c))),
        vl_binding_watch: Arc::new(VirtualLampBindingApplyWatchBridge::new(apply_watch(c))),
        poller_apply_watch: Arc::new(PollerSettingsApplyWatchBridge::new(apply_watch(c))),
        dali_settings_apply_watch: Arc::new(DaliSettingsApplyWatchBridge::new(apply_watch(c))),
        redundancy_settings_state: Arc::new(RedundancySettingsHttpStateBridge::new(
            http_read.redundancy,
        )),
        cluster,
        role_port,
        redundancy_settings_apply_watch: Arc::new(RedundancySettingsApplyWatchBridge::new(
            apply_watch(c),
        )),
        policies_state: Arc::new(PoliciesHttpStateBridge::new(http_read.policies)),
        policies_apply_watch: Arc::new(PoliciesApplyWatchBridge::new(apply_watch(c))),
        home_assistant_apply_watch: Arc::new(HomeAssistantSettingsApplyWatchBridge::new(
            apply_watch(c),
        )),
        display: display_http_ports(http_read.display, c),
    }
}

pub(crate) struct DiagnosticsBridge {
    uptime: Uptime,
    publisher: BusPublisher,
    slots: Arc<PendingConfirmationSlots>,
    counters: RuntimeCounterHandles,
    store: Arc<RegistryStore>,
}

impl DiagnosticsBridge {
    pub(crate) fn new(
        uptime: Uptime,
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        counters: RuntimeCounterHandles,
        store: Arc<RegistryStore>,
    ) -> Self {
        Self {
            uptime,
            publisher,
            slots,
            counters,
            store,
        }
    }
}

macro_rules! declare_counter_mapping {
    (
        $(
            $(#[$meta:meta])*
            $name:ident ( $c:ident : $src:ty ) -> $dto:ident {
                $( $field:ident $( <- $from:ident )? $( = $expr:expr )? ),* $(,)?
            }
        )*
    ) => {
        $(
            $(#[$meta])*
            fn $name($c: &$src) -> $dto {
                $dto { $( $field: declare_counter_mapping!(@v $c $field $(<- $from)? $(= $expr)?), )* }
            }
        )*
    };
    (@v $c:ident $field:ident = $expr:expr) => { $expr };
    (@v $c:ident $field:ident <- $from:ident) => { $c.$from.load(Relaxed) };
    (@v $c:ident $field:ident) => { $c.$field.load(Relaxed) };
}

declare_counter_mapping! {
    stats_mqtt_dto(c: MqttCounters) -> StatsMqttDto {
        connected = c.is_connected(), publishes_total, publish_failures_total, rule_messages_total,
        rule_messages_coalesced_total, rule_messages_lost_total, subscriptions_refused_total,
        own_topics_refused_total, cluster_commands_refused_total,
    }

    stats_hcl_dto(c: dali2rust_hcl_runtime::HclSchedulerCounters) -> StatsHclDto {
        ticks_cut_total <- ticks_cut,
    }

    stats_websocket_dto(c: WsCounters) -> StatsWebSocketDto {
        clients, events_sent_total, events_dropped_total, send_failures_total,
    }

    stats_backward_dto(c: dali2rust_platform::dali::PhySnifferCounters) -> StatsDaliBackwardDto {
        backward_undecodable_total <- backward_undecodable,
        backward_frame_size_total <- backward_frame_size,
        backward_incomplete_total <- backward_incomplete,
        backward_early_rejected_total <- backward_early_rejected,
        backward_late_rejected_total <- backward_late_rejected,
        backward_multi_answer_total <- backward_multi_answer,
        backward_resolved_late_total <- backward_resolved_late,
    }

    stats_readback_dto(c: dali2rust_platform::dali::DaliWireCounters) -> StatsDaliReadbackDto {
        readback_groups_corrected_total <- readback_groups_corrected,
        readback_colour_features_corrected_total <- readback_colour_features_corrected,
        readback_extended_fade_corrected_total <- readback_extended_fade_corrected,
        program_repairs_total <- program_repairs,
    }

    stats_cluster_dto(c: ClusterCounters) -> StatsClusterDto {
        datagrams_sent_total, send_failures_total, bind_failures_total, datagrams_received_total,
        receive_failures_total, own_frames_dropped_total, other_cluster_frames_total,
        unknown_version_frames_total, rejected_frames_total, duplicates_total, stale_link_frames_total,
        sequence_gaps_total, withheld_standby_total, boards_evicted_total, info_sets_sent_total,
        info_sets_taken_total, info_sets_abandoned_total, info_pages_ignored_total, info_pages_stale_total,
        info_elements_skipped_total, commands_sent_total, commands_delayed_total, commands_superseded_total,
        relative_verbs_dropped_total, commands_received_total, commands_executed_total, commands_rejected_total,
        commands_dropped_not_member_total, commands_dropped_duplicate_total, commands_dropped_not_running_total,
        commands_dropped_unsupported_total, commands_dropped_no_part_total, commands_dropped_accept_off_total,
        commands_dropped_not_wire_owner_total, commands_dropped_executed_on_wire_total, commands_forwarded_total,
        forwards_skipped_cluster_origin_total, forwards_skipped_source_off_total, forwards_skipped_not_sent_total,
        forwards_skipped_wire_total, foreign_forwarded_total, foreign_held_total, foreign_cancelled_total,
        foreign_hold_full_total, wire_notes_sent_total, wire_notes_taken_total,
        copies_stored_total = 0, records_taken_back_total = 0, input_events_sent_total, input_events_received_total,
        input_events_unaddressed_total, input_events_unsent_total, input_events_dropped_total,
        lamp_commands_dropped_not_shared_total, lamp_commands_refused_total, relays_sent_total,
        relays_refused_total, relays_unreachable_total, relays_unknown_open,
    }
    dali_worker_dto(c: dali2rust_dali_runtime::DaliWorkerCounters) -> DaliWorkerDto {
        invalid_command, execution_failed, confirmation_publish_failed,
        event_publish_failed, evidence_publish_failed, event_publish_retried,
        event_publish_backoff_ms, target_state_superseded, read_attributes_contended_aborts,
        read_attributes_transport_aborts, read_attributes_preempted,
        write_attributes_preempted, read_attributes_device_absent,
        read_attributes_sequence_incomplete, discovery_device_type_degraded,
        bus_health_probe_failed, memory_bank_short_reads,
        input_scans_completed, input_devices_addressed, input_config_rejected,
        tx_suppressed_passive, ignored_commands,
    }

    sniffer_translator_dto(c: dali2rust_fanout_runtime::SnifferTranslatorCounters) -> SnifferTranslatorDto {
        observed_published, unknown_seen, special_tracked, dt8_staged, backward_ignored,
        publish_failed, input_events_typed, input_events_generic,
        input_events_ambiguous_scheme, input_lifecycle, fact_publish_retried,
        bus_unit_reports,
    }

    rules_worker_dto(c: dali2rust_rules_runtime::RulesWorkerCounters) -> RulesWorkerDto {
        commits_applied, commits_rejected, enable_toggles, hydrate_failed,
        persist_failed, ignored_commands, effects_published, effects_ingress_rejected,
        effects_skipped_dark, log_lines, activations_published,
    }

    projector_dto(c: dali2rust_fanout_runtime::ProjectorCounters) -> ProjectorDto {
        runtime_updates_published, runtime_updates_retried,
        group_expansions, scene_expansions, broadcast_expansions,
        coalesced_observed, skipped_unknown_observed, skipped_unbound, publish_failed,
        ignored_events,
    }

    apply_orchestrator_dto(c: ApplyOrchestratorCounters) -> ApplyOrchestratorDto {
        runs_started, cells_published, skips_published, cell_retries, outcome_timeouts,
        ingress_backoffs, runs_aborted, terminal_signal_publish_failed, ignored_commands,
    }

    operations_dto(c: OperationTrackerCounters) -> OperationTrackerDto {
        pending_outcomes_expired, ignored_commands, ignored_events,
    }

    persistence_dto(c: PersistenceCounters) -> PersistenceDto {
        flush_success_total, flush_error_total, no_space_total, hydrate_loaded_total,
        hydrate_default_total, hydrate_error_total, unread_slices,
    }

    hcl_scheduler_dto(c: dali2rust_hcl_runtime::HclSchedulerCounters) -> HclSchedulerDto {
        ticks, ticks_time_unsynced, commands_published, commands_dropped_cap,
        command_timeouts, command_failures, ingress_rejections,
        overrides_started, overrides_cleared, overrides_reset, ignored_commands,
        ignored_events,
    }

    poller_dto(c: dali2rust_poller_runtime::PollerCounters) -> PollerDto {
        cycles_total, reads_published, reads_completed, reads_failed, reads_preempted,
        reads_absent, outstanding_expired, skipped_inbox_full, duty_deferred,
        interactive_deferred, targets_excluded, window_deferred, device_cooldowns,
        health_probes_published, health_probes_invalid, health_probes_clear,
        health_probes_one_failure, health_probes_several_failures, health_probes_expired,
        health_probes_power_failure, sweeps, sweep_reads,
        ignored_events,
    }

    phy_sniffer_dto(c: dali2rust_platform::dali::PhySnifferCounters) -> PhySnifferDto {
        frames, backward8, forward16, forward24, forward32, decode_failed, unsupported_len, dropped,
        answer_table_torn, answer_decode_overrun,
    }

    dali_wire_dto(c: dali2rust_platform::dali::DaliWireCounters) -> DaliWireDto {
        transactions_started, transactions_completed,
        transactions_by_class = load_array(&c.transactions_by_class), transaction_reopened,
        transaction_should_exceedances, transaction_budget_exceeded, transaction_leaks,
        frames_sent_by_priority = load_array(&c.frames_sent_by_priority), p1_window_late,
        bus_releases, bus_acquire_timeout, collisions, foreign_in_window,
        corrupted_in_window, exchange_retries, retry_exhausted,
        send_twice_over_transmitter_max, send_twice_split, bus_power_down_active,
        bus_power_down_entries, system_failure_active, system_failure_entries,
        wire_ticks_total, wire_ticks_active, wire_ticks_tx, load_permille,
        load_own_permille,
    }

    websocket_dto(c: WsCounters) -> WebSocketDto {
        clients, events_sent_total, events_dropped_total, events_coalesced_total,
        state_pause_ms, state_oldest_peak_ms, inbox_overflow_total, upgrades_rejected_total, sniffer_records_total,
        sniffer_dropped_total, logs_lines_total, logs_dropped_total,
    }

    stats_bus_busy_causes_dto(c: dali2rust_platform::dali::DaliWireCounters) -> StatsBusBusyCausesDto {
        rejected_total <- bus_busy_rejected,
        voided_total <- bus_busy_voided,
        acquire_deadline_total <- bus_busy_acquire_deadline,
        power_down_total <- bus_busy_power_down,
    }

    stats_run_abort_causes_dto(c: ApplyOrchestratorCounters) -> StatsRunAbortCausesDto {
        ended_total <- runs_aborted_ended,
        deadline_total <- runs_aborted_deadline,
        closed_total <- runs_aborted_closed,
    }

    stats_operation_failure_causes_dto(c: OperationTrackerCounters) -> StatsOperationFailureCausesDto {
        undelivered_total <- failed_undelivered,
        reported_total <- failed_reported,
    }

    stats_probe_ending_causes_dto(c: dali2rust_poller_runtime::PollerCounters) -> StatsProbeEndingCausesDto {
        refused_total <- health_probes_refused,
        no_verdict_total <- health_probes_no_verdict,
    }

    stats_ignored_event_causes_dto(c: dali2rust_fanout_runtime::ProjectorCounters) -> StatsIgnoredEventCausesDto {
        nothing_to_project_total <- ignored_nothing_to_project,
        unresolved_total <- ignored_unresolved,
    }

    stats_crossed_command_causes_dto(c: ClusterCounters) -> StatsCrossedCommandCausesDto {
        overtaken_total <- commands_overtaken_total,
        run_again_total <- commands_run_again_total,
    }

    mqtt_dto(c: dali2rust_mqtt_runtime::MqttCounters) -> MqttBridgeDto {
        connected = c.is_connected(), connects_total,
        publish_failures_total, commands_received_total, commands_dropped_total,
        commands_unroutable_total, commands_ingress_rejected_total,
        discovery_published_total, discovery_failed_total,
        terminal_event_publish_failed_total, terminal_event_publish_retried_total,
        bus_discarded_total, bus_coalesced_total, bus_backlog_peak,
        state_pause_ms, state_oldest_peak_ms, rule_publishes_dropped_total,
    }
}

fn load_array<const N: usize>(counters: &[core::sync::atomic::AtomicU32; N]) -> [u32; N] {
    core::array::from_fn(|index| counters[index].load(Relaxed))
}

pub(crate) struct ControllerSummaryBridge {
    settings: Arc<dyn dali2rust_domain::registry::HomeAssistantSettingsReadPort>,
    cluster: Arc<dyn dali2rust_domain::registry::ClusterSettingsReadPort>,
    face: Arc<dyn dali2rust_domain::registry::ClusterFaceReadPort>,
    counters: Arc<dali2rust_mqtt_runtime::MqttCounters>,
    link: Option<Arc<dyn NetworkLink>>,
}

type ClusterSummaryPorts =
    (Arc<dyn dali2rust_domain::registry::ClusterSettingsReadPort>, Arc<dyn dali2rust_domain::registry::ClusterFaceReadPort>);

impl ControllerSummaryBridge {
    pub(crate) fn new(
        settings: Arc<dyn dali2rust_domain::registry::HomeAssistantSettingsReadPort>,
        (cluster, face): ClusterSummaryPorts,
        counters: Arc<dali2rust_mqtt_runtime::MqttCounters>,
        link: Option<Arc<dyn NetworkLink>>,
    ) -> Self {
        Self { settings, cluster, face, counters, link }
    }
}

impl dali2rust_api::http::handlers::controller::ControllerSummarySource for ControllerSummaryBridge {
    fn facts(&self) -> dali2rust_api::http::handlers::controller::ControllerFacts {
        let view = self.settings.home_assistant_settings_view();
        let link = self.link.as_deref();
        dali2rust_api::http::handlers::controller::ControllerFacts {
            broker_url: view.broker_url_view(),
            ha_enabled: view.enabled,
            installation_id: view.controller_id,
            ha_connected: self.counters.is_connected(),
            ha_own_topics_refused: self.counters.own_topics_refused(),
            ha_cluster_face: self.face.cluster_face(),
            cluster_enabled: self.cluster.cluster_settings_view().enabled,
            mac: link.and_then(|l| l.hardware_address()),
            hostname: link.and_then(|l| l.hostname()),
            ipv4: link.and_then(|l| l.status().ipv4),
        }
    }
}

fn stats_rules_dto(counters: &RuntimeCounterHandles) -> StatsRulesDto {
    let c = &counters.rules_engine;
    StatsRulesDto {
        activations_total: c.activations_total.load(Relaxed),
        activations_dry: c.activations_dry.load(Relaxed),
        suppressed_cooldown: c.suppressed_cooldown.load(Relaxed),
        suppressed_disabled: c.suppressed_disabled.load(Relaxed),
        conditions_rejected: c.conditions_rejected.load(Relaxed),
        partial_outcomes: c.partial_outcomes.load(Relaxed),
        chain_depth_exceeded: c.chain_depth_exceeded.load(Relaxed),
        effects_emitted: c.effects_emitted.load(Relaxed),
        actions_failed: c.actions_failed.load(Relaxed),
        effects_unbound: counters.rules.effects_unbound.load(Relaxed),
        cluster_commands_published: counters.rules.cluster_commands_published.load(Relaxed),
        hcl_switches_coalesced: counters.registry.command.hcl_switches_coalesced.load(Relaxed),
        continuations_scheduled: c.continuations_scheduled.load(Relaxed),
        continuations_fired: c.continuations_fired.load(Relaxed),
        continuations_dropped: c.continuations_dropped.load(Relaxed),
        continuations_pending: c.continuations_pending.load(Relaxed),
        timers_active: c.timers_active.load(Relaxed),
        ticks_time_unsynced: c.ticks_time_unsynced.load(Relaxed),
        rules_loaded: c.rules_loaded.load(Relaxed),
        vars_in_use: c.vars_in_use.load(Relaxed),
        latency_p50_ms: c.latency_p50_ms.load(Relaxed),
        latency_p95_ms: c.latency_p95_ms.load(Relaxed),
        latency_max_ms: c.latency_max_ms.load(Relaxed),
        stats: rule_stat_rows(c),
    }
}

fn rule_stat_rows(cells: &dali2rust_rules_runtime::RulesEngineCells) -> Vec<StatsRuleCountDto> {
    let rows = cells.stat_counts().into_iter();
    rows.map(|row| StatsRuleCountDto { name: row.name, count: row.count }).collect()
}

fn stats_input_dto(counters: &RuntimeCounterHandles) -> StatsInputDto {
    let load = |c: &std::sync::atomic::AtomicU32| c.load(std::sync::atomic::Ordering::Relaxed);
    let translator = &counters.sniffer_translator;
    let worker = &counters.dali_worker;
    let registry = &counters.registry;
    StatsInputDto {
        frames24_rx: load(&counters.phy_sniffer.forward24),
        events_typed: load(&translator.input_events_typed),
        events_generic: load(&translator.input_events_generic),
        events_typed_from_registry: load(&translator.input_events_typed_from_registry),
        events_ambiguous_scheme: load(&translator.input_events_ambiguous_scheme),
        events_unattributed: load(&registry.events.input_events_unattributed),
        lifecycle_events: load(&translator.input_lifecycle),
        scans_completed: load(&worker.input_scans_completed),
        devices_addressed: load(&worker.input_devices_addressed),
        config_rejected: load(&worker.input_config_rejected),
        addresses_contended: load(&worker.input_addresses_contended),
        presence_reprobed: load(&worker.input_presence_reprobed),
        readbacks_applied: load(&registry.events.input_instance_readbacks_applied),
    }
}

pub(crate) struct StatsBridge {
    uptime: Uptime,
    publisher: BusPublisher,
    slots: Arc<PendingConfirmationSlots>,
    counters: RuntimeCounterHandles,
    cluster: Arc<ClusterCounters>,
    heap: Option<Arc<dyn HeapStatsPort>>,
    cpu: Option<Arc<dyn CpuLoadPort>>,
    link: Option<Arc<dyn NetworkLink>>,
}

impl StatsBridge {
    pub(crate) fn new(
        uptime: Uptime,
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        (counters, cluster): (RuntimeCounterHandles, Arc<ClusterCounters>),
        platform: PlatformGauges,
    ) -> Self {
        Self {
            uptime,
            publisher,
            slots,
            counters,
            cluster,
            heap: platform.heap,
            cpu: platform.cpu,
            link: platform.link,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct PlatformGauges {
    pub(crate) heap: Option<Arc<dyn HeapStatsPort>>,
    pub(crate) cpu: Option<Arc<dyn CpuLoadPort>>,
    pub(crate) link: Option<Arc<dyn NetworkLink>>,
}

fn stats_network_dto(s: LinkStats) -> StatsNetworkDto {
    StatsNetworkDto {
        rx_packets_total: s.rx_packets,
        tx_packets_total: s.tx_packets,
        rx_dropped_total: s.rx_dropped,
        tx_dropped_total: s.tx_dropped,
        rx_ring_overruns_total: s.rx_ring_overruns,
        rx_fifo_overflows_total: s.rx_fifo_overflows,
        link_up_events_total: s.link_up_events,
    }
}

fn stats_controller_dto(uptime_ms: u64, heap: Option<HeapStats>, cpu: Option<CpuLoad>) -> StatsControllerDto {
    StatsControllerDto {
        uptime_ms,
        free_heap_bytes: heap.map(|h| h.free_bytes),
        internal_free_bytes: heap.map(|h| h.internal_free_bytes),
        internal_largest_block_bytes: heap.map(|h| h.internal_largest_block_bytes),
        internal_min_free_bytes: heap.map(|h| h.internal_min_free_bytes),
        internal_total_bytes: heap.map(|h| h.internal_total_bytes),
        internal_allocated_blocks: heap.map(|h| h.internal_allocated_blocks),
        rust_internal_live_bytes: heap.map(|h| h.rust_internal_live_bytes),
        rust_internal_peak_bytes: heap.map(|h| h.rust_internal_peak_bytes),
        rust_psram_live_bytes: heap.map(|h| h.rust_psram_live_bytes),
        rust_psram_peak_bytes: heap.map(|h| h.rust_psram_peak_bytes),
        cpu: cpu.map(stats_cpu_dto),
    }
}

fn stats_cpu_dto(load: CpuLoad) -> StatsCpuDto {
    let ([core0_permille, core1_permille], [core0_peak_permille, core1_peak_permille]) =
        (load.load_permille, load.peak_permille);
    StatsCpuDto { core0_permille, core1_permille, core0_peak_permille, core1_peak_permille }
}

fn stats_bus_dto(c: &dali2rust_bus::BusCounters, confirmation_timeouts: u32) -> StatsBusDto {
    StatsBusDto {
        commands_published_total: c.commands.publish_attempted,
        events_published_total: c.events.publish_attempted,
        commands_ingress_overflow_total: c.commands.ingress_overflow,
        confirmation_timeouts_total: confirmation_timeouts,
    }
}

fn stats_dali_dto(h: &RuntimeCounterHandles) -> StatsDaliDto {
    let c = &h.dali_worker;
    StatsDaliDto {
        commands_executed_total: c.commands_handled.load(Relaxed),
        errors_total: c.errors_total(),
        target_state_superseded_total: c.target_state_superseded.load(Relaxed),
        wire_load_permille: h.dali_wire.load_permille.load(Relaxed),
        wire_load_own_permille: h.dali_wire.load_own_permille.load(Relaxed),
        collision_restarts_total: h.dali_wire.collision_restarts.load(Relaxed),
        foreign_frames_total: h.phy_sniffer.foreign_frames_total(),
        foreign_verbs_projected_total: h.projector.transitions_expanded.load(Relaxed),
        foreign_dimming_unprojected_total: h.sniffer_translator.dimming_unprojectable.load(Relaxed),
        foreign_scene_writes_total: h.sniffer_translator.scene_writes_observed.load(Relaxed),
        foreign_unaddressed_ignored_total: h.sniffer_translator.unaddressed_ignored.load(Relaxed),
        backward: stats_backward_dto(&h.phy_sniffer),
        console: stats_console_dto(),
        isr_ticks_deficit_raw_total: h.phy_sniffer.isr_ticks_deficit_raw.load(Relaxed),
        isr_ticks_surplus_raw_total: h.phy_sniffer.isr_ticks_surplus_raw.load(Relaxed),
        isr_ticks_lost_total: h.phy_sniffer.isr_ticks_lost.load(Relaxed),
        isr_ticks_extra_total: h.phy_sniffer.isr_ticks_extra.load(Relaxed),
        isr_late_ticks_total: h.phy_sniffer.isr_late_ticks.load(Relaxed),
        isr_max_gap_us: h.phy_sniffer.isr_max_gap_us.load(Relaxed),
        task_timing: stats_task_timing_dto(h),
        readback: stats_readback_dto(&h.dali_wire),
    }
}

fn stats_console_dto() -> StatsDaliConsoleDto {
    let console = crate::log::console_counters();
    StatsDaliConsoleDto {
        console_log_dropped_total: console.dropped.load(Relaxed),
        console_log_busy_total: console.busy.load(Relaxed),
        console_log_truncated_total: console.truncated.load(Relaxed),
        console_log_unavailable_total: console.unavailable.load(Relaxed),
        console_uart_errors_total: console.uart_errors.load(Relaxed),
    }
}

fn stats_task_timing_dto(h: &RuntimeCounterHandles) -> StatsDaliTaskTimingDto {
    let s = &h.phy_sniffer;
    let flush = dali2rust_platform::dali::persist_flush_stats();
    let gate = dali2rust_platform::dali::persist_gate_stats();
    StatsDaliTaskTimingDto {
        answer_staged_total: s.answer_staged.load(Relaxed),
        answer_over_backward_total: s.answer_over_backward.load(Relaxed),
        answer_table_behind_total: s.answer_table_behind.load(Relaxed),
        answer_table_publish_max_ticks: s.answer_table_publish_max_ticks.load(Relaxed),
        sniff_poll_late_total: s.sniff_poll_late.load(Relaxed),
        sniff_poll_gap_max_us: s.sniff_poll_gap_max_us.load(Relaxed),
        persist_flush_total: flush.flushes,
        persist_flush_slow_total: flush.slow,
        persist_flush_ms_total: flush.ms_total,
        persist_flush_max_ms: flush.max_ms,
        persist_gate_waits_total: gate.waits,
        persist_gate_timeouts_total: gate.timeouts,
    }
}

fn stats_operations_dto(c: &OperationTrackerCounters) -> StatsOperationsDto {
    let totals = c.totals();
    StatsOperationsDto {
        running: totals.in_flight(),
        succeeded_total: totals.succeeded,
        failed_total: totals.failed,
        timed_out_total: totals.timed_out,
        cancelled_total: totals.cancelled,
    }
}

impl StatsHttpState for StatsBridge {
    fn stats_dto(&self) -> StatsReportDto {
        let mut dto = StatsReportDto::default();
        self.stats_dto_into(&mut dto);
        dto
    }

    fn stats_dto_into(&self, out: &mut StatsReportDto) {
        let uptime_ms = self.uptime.elapsed_ms();
        let (heap, cpu) = (self.heap.as_ref().map(|h| h.snapshot()), self.cpu.as_ref().and_then(|c| c.snapshot()));
        out.controller = stats_controller_dto(uptime_ms, heap, cpu);
        out.bus = stats_bus_dto(
            &self.publisher.counters_snapshot(),
            self.slots.confirmation_timeouts_load(),
        );
        out.dali = stats_dali_dto(&self.counters);
        out.operations = stats_operations_dto(&self.counters.operation_tracker);
        out.websocket = stats_websocket_dto(&self.counters.websocket);
        out.mqtt = stats_mqtt_dto(&self.counters.mqtt);
        out.input = stats_input_dto(&self.counters);
        out.hcl = stats_hcl_dto(&self.counters.hcl_scheduler);
        out.rules = stats_rules_dto(&self.counters);
        out.cluster = stats_cluster_dto(&self.cluster);
        let registry = &self.counters.registry.command;
        out.cluster.copies_stored_total = registry.cluster_copies_stored.load(Relaxed);
        out.cluster.records_taken_back_total = registry.cluster_records_taken_back.load(Relaxed);
        out.network = self.link.as_ref().map(|l| stats_network_dto(l.stats()));
    }
}

pub(crate) struct StatsCausesBridge {
    counters: RuntimeCounterHandles,
    cluster: Arc<ClusterCounters>,
}

impl StatsCausesBridge {
    pub(crate) fn new(counters: RuntimeCounterHandles, cluster: Arc<ClusterCounters>) -> Self {
        Self { counters, cluster }
    }
}

impl StatsCausesHttpState for StatsCausesBridge {
    fn stats_causes_dto(&self) -> StatsCausesDto {
        let c = &self.counters;
        StatsCausesDto {
            dali_bus_busy: stats_bus_busy_causes_dto(&c.dali_wire),
            apply_runs_aborted: stats_run_abort_causes_dto(&c.apply_orchestrator),
            operations_failed: stats_operation_failure_causes_dto(&c.operation_tracker),
            health_probes: stats_probe_ending_causes_dto(&c.poller),
            projector_ignored: stats_ignored_event_causes_dto(&c.projector),
            cluster_commands_crossed: stats_crossed_command_causes_dto(&self.cluster),
        }
    }
}

fn manifest_entries(
    store: &RegistryStore,
    transfer: &TransferSeams,
) -> Vec<SliceManifestEntry> {
    let edits = &transfer.persisted.edits;
    let Some(slices) = transfer.slices.as_ref() else {
        return Vec::new();
    };
    store
        .slice_manifest(slices.as_ref(), transfer.adapter_count)
        .into_iter()
        .map(|row| edits.manifest_row(row.name, (row.bytes, row.crc32)))
        .collect()
}

pub(crate) struct SliceTransferBridge {
    store: Arc<RegistryStore>,
    transfer: TransferSeams,
}

impl SliceTransferBridge {
    pub(crate) fn new(store: Arc<RegistryStore>, transfer: TransferSeams) -> Self {
        Self { store, transfer }
    }

    fn key(&self, name: &str) -> Option<SliceKey> {
        dali2rust_registry_runtime::slice_key_from_name(name, self.transfer.adapter_count)
    }

    fn accepted_key(&self, name: &str) -> Option<SliceKey> {
        self.transfer.slices.as_ref()?;
        self.key(name)
    }

    fn staged(&self, slice: dali2rust_redundancy_runtime::PulledSlice) -> Option<StagedSlice> {
        let key = self.accepted_key(&slice.name)?;
        Some(StagedSlice { key, bytes: slice.bytes })
    }
}

impl dali2rust_views::http::config_transfer::ConfigTransferPort for SliceTransferBridge {
    fn slice_manifest(&self) -> Vec<SliceManifestEntry> {
        manifest_entries(&self.store, &self.transfer)
    }

    fn export_slice(&self, name: &str) -> Option<Vec<u8>> {
        let slices = self.transfer.slices.as_ref()?;
        let key = self.key(name)?;
        let bytes = self.store.export_slice(slices.as_ref(), key)?;
        self.transfer.persisted.edits.note_served(name, &bytes);
        Some(bytes)
    }

    fn stage_import(
        &self,
        workflow: u64,
        name: &str,
        bytes: &[u8],
    ) -> Result<(), ImportRefusal> {
        if self.transfer.slices.is_none() {
            return Err(ImportRefusal::PersistenceDisabled);
        }
        let key = self.key(name).ok_or(ImportRefusal::UnknownSlice)?;
        let staged = vec![StagedSlice { key, bytes: bytes.to_vec() }];
        self.store
            .stage_import(workflow, staged)
            .map_err(|ImportStageRefusal::Busy| ImportRefusal::ImportBusy)
    }

    fn discard_import(&self, workflow: u64) {
        self.store.discard_import(workflow);
    }
}

impl dali2rust_redundancy_runtime::ReplicationSink for SliceTransferBridge {
    fn local_digests(&self) -> Vec<dali2rust_redundancy_runtime::SliceDigest> {
        manifest_entries(&self.store, &self.transfer)
            .into_iter()
            .map(dali2rust_redundancy_runtime::SliceDigest::from)
            .collect()
    }

    fn accepts(&self, name: &str) -> bool {
        self.accepted_key(name).is_some()
    }

    fn family(&self, name: &str) -> String {
        self.key(name).map_or_else(|| name.to_string(), |key| key.family().label())
    }

    fn stage(&self, pulled: Vec<dali2rust_redundancy_runtime::PulledSlice>) -> bool {
        let stored = |over: SliceVersion| (over.bytes, over.crc32);
        let over = pulled.iter().map(|slice| Some((self.accepted_key(&slice.name)?, slice.over.map(stored)))).collect();
        let staged: Option<Vec<StagedSlice>> =
            pulled.into_iter().map(|slice| self.staged(slice)).collect();
        staged.zip(over).is_some_and(|(staged, over)| {
            self.store
                .stage_import_over(dali2rust_contracts::CORRELATION_NONE, staged, over)
                .is_ok()
        })
    }

    fn discard_staged(&self) {
        self.store.discard_import(dali2rust_contracts::CORRELATION_NONE);
    }

    fn refused(&self) -> Vec<rs::RefusedSliceDto> {
        refused_copies(&self.store)
    }

    fn keep_refused_among(&self, offered: &[dali2rust_redundancy_runtime::SliceDigest]) {
        let named = |copy: &RefusedCopy, row: &dali2rust_redundancy_runtime::SliceDigest| {
            row.name == copy.key.label() && (row.bytes, row.crc32) == (Some(copy.version.0), copy.version.1)
        };
        self.store.keep_refused_copies(|copy| offered.iter().any(|row| named(copy, row)));
    }
}

fn refused_copies(store: &RegistryStore) -> Vec<rs::RefusedSliceDto> {
    let row = |copy: RefusedCopy| rs::RefusedSliceDto {
        slice: copy.key.label(),
        version: SliceVersion { bytes: copy.version.0, crc32: copy.version.1 },
        why: match copy.why {
            CopyRefusal::Unreadable => rs::RefusalReason::Unreadable,
            CopyRefusal::DeviceUnknown => rs::RefusalReason::DeviceUnknown,
            CopyRefusal::DeviceInUse => rs::RefusalReason::DeviceInUse,
        },
    };
    store.refused_copies().into_iter().map(row).collect()
}

pub(crate) struct OwnWritesBridge(pub Arc<RegistryStore>);

impl dali2rust_redundancy_runtime::OwnWritesPort for OwnWritesBridge {
    fn stands_by(&self) -> bool {
        self.0.stands_by()
    }

    fn writes_in_the_lead(&self) -> bool {
        self.0.writes_in_the_lead()
    }

    fn a_user_changed(&self, key: SliceKey) -> bool {
        self.0.a_user_changed(key)
    }
}

pub(crate) struct RoleBridge {
    dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
    redundancy: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
}

impl RoleBridge {
    pub(crate) fn new(
        dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        redundancy: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
    ) -> Self {
        Self { dali, redundancy }
    }
}

impl dali2rust_views::http::role::ControllerRolePort for RoleBridge {
    fn is_active(&self) -> bool {
        self.dali.dali_settings_view().application_active
    }

    fn quiescent_remaining_ms(&self) -> Option<u32> {
        self.dali.quiescent_remaining_ms()
    }

    fn takes_configuration_from_its_peer(&self) -> bool {
        let settings = self.redundancy.redundancy_settings_view();
        dali2rust_domain::registry::should_pull(settings.enabled, self.is_active(), &settings.peer_url)
    }
}

pub(crate) struct RedundancyBridge {
    store: Arc<RegistryStore>,
    settings: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
    dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
    counters: RuntimeCounterHandles,
    transitions: dali2rust_redundancy_runtime::SharedTransitionLog,
    persisted: Arc<dali2rust_redundancy_runtime::PersistedConfigMark>,
}

fn arbitration_dto(
    supervisor: &dali2rust_redundancy_runtime::ArbitrationSupervisorCounters,
    answers: dali2rust_platform::arbitration::ArbitrationAnswerCounters,
    worker: &dali2rust_dali_runtime::DaliWorkerCounters,
) -> dali2rust_views::http::redundancy_state::RedundancyArbitrationDto {
    dali2rust_views::http::redundancy_state::RedundancyArbitrationDto {
        defended: supervisor.defended.load(Relaxed),
        worker_stale: supervisor.stood_down_worker_stale.load(Relaxed),
        answered: answers.answered,
        suppressed: answers.suppressed_lease,
        cell_busy: answers.cell_busy,
        aborted: answers.aborted,
        window_closed: answers.window_closed,
        late: answers.out_of_window,
        probe_failed: worker.arbitration_probe_failed.load(Relaxed),
        handover_incomplete: worker.handover_stand_down_failed.load(Relaxed),
    }
}

fn role_name(standby: bool) -> &'static str {
    if standby {
        dali2rust_views::http::redundancy_settings_state::ROLE_STANDBY
    } else {
        dali2rust_views::http::redundancy_settings_state::ROLE_PRIMARY
    }
}

impl RedundancyBridge {
    pub(crate) fn new(
        store: Arc<RegistryStore>,
        settings: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
        dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        counters: RuntimeCounterHandles,
        transitions: dali2rust_redundancy_runtime::SharedTransitionLog,
        persisted: Arc<dali2rust_redundancy_runtime::PersistedConfigMark>,
    ) -> Self {
        Self {
            store,
            settings,
            dali,
            counters,
            transitions,
            persisted,
        }
    }

    fn arbitration_row(&self) -> dali2rust_views::http::redundancy_state::RedundancyArbitrationDto {
        arbitration_dto(
            &self.counters.arbitration_supervisor,
            self.counters.answer_inputs.counters(),
            &self.counters.dali_worker,
        )
    }

    fn probe_row(&self) -> dali2rust_views::http::redundancy_state::RedundancyProbeDto {
        let worker = &self.counters.arbitration_worker;
        dali2rust_views::http::redundancy_state::RedundancyProbeDto {
            published: worker.probes_published.load(Relaxed),
            ingress_rejected: worker.probes_ingress_rejected.load(Relaxed),
            owned: worker.probes_owned.load(Relaxed),
            unowned: worker.probes_unowned.load(Relaxed),
        }
    }

    fn replication_row(
        &self,
        view: &dali2rust_domain::registry::RedundancySettingsView,
        active: bool,
    ) -> dali2rust_views::http::redundancy_state::RedundancyReplicationDto {
        let c = &self.counters.replication;
        let edits = &self.persisted.edits;
        let (conflicts, conflict_slices) = edits.conflicts();
        dali2rust_views::http::redundancy_state::RedundancyReplicationDto {
            passes: c.passes.load(Relaxed),
            peer_unreachable: c.peer_unreachable.load(Relaxed),
            pulled: c.slices_pulled.load(Relaxed),
            rejected: c.slices_rejected.load(Relaxed),
            reload_publish_failed: c.reload_publish_failed.load(Relaxed),
            wakes_sent: c.wakes_sent.load(Relaxed),
            wakes_failed: c.wakes_failed.load(Relaxed),
            wakes_received: c.wakes_received.load(Relaxed),
            pending: edits.pending(),
            not_taken: edits.not_taken(view, active),
            conflicts,
            conflict_slices,
            refused: refused_copies(&self.store),
        }
    }
}

impl dali2rust_views::http::redundancy_state::RedundancyHttpState for RedundancyBridge {
    fn redundancy_state_dto(&self) -> dali2rust_views::http::redundancy_state::RedundancyStateDto {
        let view = self.settings.redundancy_settings_view();
        let active = self.dali.dali_settings_view().application_active;
        let now = dali2rust_platform::liveness::monotonic_ms();
        let inputs = &self.counters.answer_inputs;
        let worker = &self.counters.arbitration_worker;
        let outside = worker.answered_outside_the_group.load(Relaxed);
        let controllers = self.store.controllers_group(super::workers::SNIFFER_REGISTRY_ADAPTER_ID);
        rs::RedundancyStateDto {
            now_ms: now,
            controllers_group: controllers.number,
            controllers_group_confirmed: controllers.confirmed,
            armed_buttons: controllers.armed().collect(),
            takeover_blocked_by: controllers.takeover_blocked_by(view.enabled && view.standby_role, outside),
            answering: inputs.is_answering(now),
            lease_remaining_ms: inputs.lease_remaining_ms(now),
            quiescent_remaining_ms: self.dali.quiescent_remaining_ms(),
            enabled: view.enabled,
            peer_url_set: !view.peer_url.is_empty(),
            role: role_name(view.standby_role),
            active,
            arbitration: self.arbitration_row(),
            probes: self.probe_row(),
            takeovers: worker.takeovers.load(Relaxed),
            stand_downs: worker.stand_downs.load(Relaxed),
            role_publish_failed: worker.role_publish_failed.load(Relaxed),
            ignored_events: worker.ignored_events.load(Relaxed),
            replication: self.replication_row(&view, active),
            peer_version: self.counters.replication.peer_version.get(),
            transitions: self.transition_rows(),
        }
    }
}

impl RedundancyBridge {
    fn transition_rows(
        &self,
    ) -> Vec<dali2rust_views::http::redundancy_state::RedundancyTransitionDto> {
        let Ok(rows) = self.transitions.lock() else {
            return Vec::new();
        };
        rows.iter()
            .rev()
            .map(|r| rs::RedundancyTransitionDto {
                now_active: r.now_active,
                reason: rs::transition_reason_name(r.reason),
                detected_at_ms: r.detected_at_ms,
                completed_at_ms: r.completed_at_ms,
                took_ms: r.took_ms(),
                last_peer_answer_ms: r.last_peer_answer_ms,
                missed_probes: r.missed_probes,
            })
            .collect()
    }
}

impl DiagnosticsHttpState for DiagnosticsBridge {
    fn diagnostics_dto_into(&self, out: &mut DiagnosticsDto) {
        out.uptime_ms = self.uptime.elapsed_ms();
        out.bus = BusCountersDto::from(&self.publisher.counters_snapshot());
        out.confirmation_bridge = ConfirmationBridgeDto {
            unmatched: self.slots.unmatched_confirmations_load(),
        };
        out.dali_worker = dali_worker_dto(&self.counters.dali_worker);
        out.sniffer_translator = sniffer_translator_dto(&self.counters.sniffer_translator);
        out.projector = projector_dto(&self.counters.projector);
        out.rules = rules_worker_dto(&self.counters.rules);
        out.apply_orchestrator = apply_orchestrator_dto(&self.counters.apply_orchestrator);
        out.operations = operations_dto(&self.counters.operation_tracker);
        out.registry = dali2rust_views::http::diagnostics_state::RegistryDto {
            runtime_updates_superseded: self
                .counters
                .registry
                .command
                .runtime_updates_superseded
                .load(Relaxed),
            config_write_signal_publish_failed: self
                .counters
                .registry
                .command
                .config_write_signal_publish_failed
                .load(Relaxed),
            ignored_events: self.counters.registry.events.ignored_events.load(Relaxed),
        };
        out.persistence = persistence_dto(self.store.persistence_counters());
        out.phy_sniffer = phy_sniffer_dto(&self.counters.phy_sniffer);
        out.dali_wire = dali_wire_dto(&self.counters.dali_wire);
        out.hcl = hcl_scheduler_dto(&self.counters.hcl_scheduler);
        out.poller = poller_dto(&self.counters.poller);
        out.websocket = websocket_dto(&self.counters.websocket);
        out.mqtt = mqtt_dto(&self.counters.mqtt);
    }

    fn diagnostics_dto(&self) -> DiagnosticsDto {
        let mut dto = DiagnosticsDto::default();
        self.diagnostics_dto_into(&mut dto);
        dto
    }
}

use dali2rust_domain::dali::db4b::Settings;
use dali2rust_views::http::button_settings::ButtonSettingsDto;
use dali2rust_views::http::button_statistics::ButtonStatisticsDto;
use dali2rust_views::http::input_device_state::{
    button_link_name, instance_type_name, opcode_map_name, DeviceManualConfigDto, FeedbackDto, InputButtonDto, InputDeviceDto, InstanceManualConfigDto, InputDeviceHttpState,
    InputDeviceSummaryDto, InstanceDto, InstanceRuntimeDto, ReadValueDto, PRODUCT_DB4B,
};

pub(crate) struct InputDeviceHttpStateBridge {
    store: Arc<RegistryStore>,
}

impl InputDeviceHttpStateBridge {
    pub(crate) fn new(store: Arc<RegistryStore>) -> Self {
        Self { store }
    }

    fn is_redundancy_peer(&self, adapter_id: u8, short_address: u8) -> bool {
        let peer = dali2rust_domain::registry::RedundancySettingsReadPort::redundancy_settings_view(
            self.store.as_ref(),
        )
        .peer_device_short_address;
        adapter_id == super::app_router::REDUNDANCY_REGISTRY_ADAPTER_ID && peer == Some(short_address)
    }
}

impl InputDeviceHttpState for InputDeviceHttpStateBridge {
    fn adapter_count(&self) -> u8 {
        AdapterReadPort::adapter_count(self.store.as_ref())
    }

    fn list(&self, adapter_id: u8) -> Vec<InputDeviceSummaryDto> {
        self.store
            .input_device_summaries(adapter_id)
            .into_iter()
            .map(summary_dto)
            .collect()
    }

    fn detail(&self, adapter_id: u8, short_address: u8) -> Option<InputDeviceDto> {
        let detail = self.store.input_device_detail(adapter_id, short_address)?;
        let s = detail.summary;
        let (device_capabilities, device_status, version_number) =
            (s.device_capabilities, s.device_status, s.version_number);
        Some(InputDeviceDto {
            summary: summary_dto(s),
            notes: detail.notes,
            device_capabilities,
            device_status,
            version_number,
            now_ms: 0,
            nvm_settling_until_ms: detail.nvm_settling_until_ms,
            manual_config_changed_at_ms: detail.manual_config_changed_at_ms,
            manual_config: DeviceManualConfigDto {
                device: detail.manual_config.part_103,
                feature: detail.manual_config.feature,
                read_at_ms: detail.manual_config.read_at_ms,
            },
            redundancy_peer: self.is_redundancy_peer(adapter_id, short_address),
            instances: detail.instances.iter().map(instance_dto).collect(),
        })
    }

    fn button(&self, adapter_id: u8, short_address: u8) -> Option<InputButtonDto> {
        let presence = self.store.button_presence(adapter_id, short_address)?;
        let button = self.store.input_device_button(adapter_id, short_address)?;
        let changed_elsewhere = self.store.button_changed_elsewhere(adapter_id, short_address);
        Some(InputButtonDto { changed_elsewhere, ..InputButtonDto::new(&button, presence) })
    }

    fn button_settings(&self, adapter_id: u8, short_address: u8) -> Option<ButtonSettingsDto> {
        let acts = self.store.button_presence(adapter_id, short_address)?.fallback_armed;
        Some(ButtonSettingsDto::new(self.store.input_device_button_settings(adapter_id, short_address), acts))
    }

    fn button_record(&self, adapter_id: u8, short_address: u8) -> Option<Settings> {
        self.store.input_device_button_settings(adapter_id, short_address).map(|copy| copy.settings)
    }

    fn button_statistics(&self, adapter_id: u8, short_address: u8) -> Option<ButtonStatisticsDto> {
        self.store.input_device_button(adapter_id, short_address)?;
        Some(ButtonStatisticsDto::new(self.store.button_statistics(adapter_id, short_address)))
    }

    fn revision(&self) -> u32 {
        self.store.input_devices_revision()
    }
}

fn summary_dto(s: InputDeviceSummary) -> InputDeviceSummaryDto {
    InputDeviceSummaryDto {
        adapter_id: s.adapter_id,
        short_address: s.short_address,
        product: s.button.map(|_| PRODUCT_DB4B),
        link: s.button.and_then(|presence| presence.link).map(button_link_name),
        name: s.name,
        present: s.present,
        instance_count: s.instance_count,
        first_instance_type: s.first_instance_type,
        ha_expose: s.ha_expose,
        ha_device: ha_device_name(s.ha_on_cluster),
        last_seen_ms: s.last_seen_ms,
        last_event_at_ms: s.last_event_at_ms,
    }
}

fn feedback_dto(view: &dali2rust_registry_runtime::InstanceView) -> FeedbackDto {
    let map = view.feedback_map();
    FeedbackDto {
        probed: view.feedback_probe.is_some(),
        present: map.is_some(),
        opcode_map: map.map(opcode_map_name),
        capability: view.feedback_capability.value,
        colour_capability: view.feedback_colour_capability.value,
        timing: view.feedback_timing.value,
        active_brightness: view.feedback_active_brightness.value,
        active_colour: view.feedback_active_colour.value,
        inactive_brightness: view.feedback_inactive_brightness.value,
        inactive_colour: view.feedback_inactive_colour.value,
    }
}

const fn instance_manual_config_dto(
    held: &dali2rust_registry_runtime::ManualConfigRead,
) -> InstanceManualConfigDto {
    InstanceManualConfigDto {
        instance_103: held.part_103,
        instance_3xx: held.part_3xx,
        feature: held.feature,
        read_at_ms: held.read_at_ms,
    }
}

fn read_values<T: Copy>(values: &[dali2rust_registry_runtime::ReadValue<T>]) -> Vec<ReadValueDto<T>> {
    values.iter().map(|v| ReadValueDto::new(v.value, v.read_at_ms)).collect()
}

fn instance_dto(view: &dali2rust_registry_runtime::InstanceView) -> InstanceDto {
    InstanceDto {
        instance_number: view.instance_number,
        instance_type: view.instance_type,
        instance_type_name: view.instance_type.and_then(instance_type_name),
        instance_status: view.instance_status,
        resolution: view.resolution,
        event_scheme: ReadValueDto::new(view.event_scheme.value, view.event_scheme.read_at_ms),
        event_scheme_confirmed: view.event_scheme_confirmed(),
        event_filter: ReadValueDto::new(
            view.event_filter.value.map(|bytes| bytes.to_vec()),
            view.event_filter.read_at_ms,
        ),
        event_priority: ReadValueDto::new(
            view.event_priority.value,
            view.event_priority.read_at_ms,
        ),
        instance_groups: read_values(&view.instance_groups),
        timers: read_values(&view.timers),
        manual_config_active: view.manual_config_active,
        manual_config: instance_manual_config_dto(&view.manual_config),
        feedback: feedback_dto(view),
        runtime: InstanceRuntimeDto::new(
            view.instance_type,
            view.last_event_info,
            view.last_event_at_ms,
            view.event_count,
            view.input_value,
        ),
    }
}

use dali2rust_contracts::msg::{KeyAddress, KeyRoom};
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::mode::may_act_itself;
use dali2rust_domain::key_actions::save::{push_of, ButtonCopy, ButtonNow, KeyEvents, KeyNow};
use dali2rust_domain::key_actions::standin::{standin_in, standin_of, Standin};
use dali2rust_domain::key_actions::{KeyAction, KeyGesture};
use dali2rust_registry_runtime::{InstanceView, KeyRow};
use dali2rust_rules_model::{key_rules, rule_text, KeyOrigin};
use dali2rust_rules_runtime::{KeySource, RulesStore};
use dali2rust_views::http::key_actions::{KeyActionsHttpState, KeyDetailDto, KeyDto, NoRoomAction};
use dali2rust_views::http::key_indicators::KeyIndicatorDto;
use dali2rust_rooms_runtime::RoomsStore;
use dali2rust_views::http::rooms_state::{ButtonCopiesHttpState, RoomSensorsHttpState};

const PRIMARY_ADAPTER: u8 = 0;
const DOUBLE_TIMER_SLOT: usize = 1;

pub(crate) struct KeyActionsBridge {
    pub(crate) store: Arc<RegistryStore>,
    pub(crate) rules: Arc<RulesStore>,
    pub(crate) rooms: Arc<dyn RoomsReadPort>,
}

impl KeyActionsBridge {

    fn instances(&self, adapter_id: u8, short_address: u8) -> Vec<InstanceView> {
        let detail = self.store.input_device_detail(adapter_id, short_address);
        let instances = detail.map(|detail| detail.instances).unwrap_or_default();
        instances.into_iter().filter(|instance| instance.instance_type.is_some_and(KeyGesture::is_made_at)).collect()
    }

    fn followed(&self, row: &KeyRow, acts_itself: bool) -> KeyAction {
        let led = row.room.filter(|_| !acts_itself);
        let renewed = led.and_then(|room| self.rooms.rooms_table().rooms.renewed_action(&room));
        renewed.unwrap_or_else(|| row.action.clone())
    }

    fn button(&self, key: &KeyAddress, gesture: KeyGesture, row: Option<&KeyRow>) -> Option<ButtonNow> {
        let (adapter_id, short_address) = key.device();
        let copy = self.store.input_device_button_settings(adapter_id, short_address)?;
        let presence = self.store.button_presence(adapter_id, short_address)?;
        let standin = standin_in(&copy.settings, key.instance_number, gesture);
        let lost = |target| self.store.wire_target(adapter_id, target).is_none();
        let unknown = |target| !self.store.has_a_lamp_for(adapter_id, target);
        let acts_itself = may_act_itself(presence.fallback_armed, &copy.settings);
        let action = row.map(|row| self.followed(row, acts_itself));
        Some(ButtonNow {
            generation: copy.generation,
            settings: copy.settings,
            controllers_group: presence.controllers_group.or(copy.settings.controllers_group()),
            names_an_unknown_lamp: standin.as_ref().is_some_and(|standin| standin.targets().any(unknown)),
            application_controller: presence.fallback_armed,
            standin,
            follower: action.as_ref().and_then(|action| self.standin_of(adapter_id, action)),
            loses_targets: action.is_some_and(|action| action.every_target().any(lost)),
        })
    }

    fn now_of(&self, key: &KeyAddress, gesture: KeyGesture, instances: &[InstanceView]) -> KeyNow {
        let events_at = |number: u8| instances.iter().find(|at| at.instance_number == number).map(events_of).unwrap_or_default();
        let row = self.store.key_row(key);
        let button = self.button(key, gesture, row.as_ref());
        let own_standin = row.as_ref().is_some_and(|row| row.own_standin);
        let (action, room) = row.map(|row| (row.action, row.room)).unzip();
        let push_events = if gesture.is_a_turn() { events_at(push_of(key.instance_number)) } else { KeyEvents::default() };
        KeyNow { events: events_at(key.instance_number), push_events, button, own_standin, action, room: room.flatten() }
    }

    fn row(&self, key: &KeyAddress, gesture: KeyGesture, (instance, all): (&InstanceView, &[InstanceView])) -> KeyDto {
        let source = KeySource {
            key: input_of(key),
            instance_groups: instance.instance_groups.map(|group| group.value.flatten()),
            own_node: Some(self.own_node()),
        };
        let rules = self.rules.rules_started_by(&source, gesture);
        KeyDto::new(key, gesture, &self.now_of(key, gesture, all), rules)
    }

    fn has_push(&self, adapter_id: u8, short_address: u8) -> bool {
        let copy = self.store.input_device_button_settings(adapter_id, short_address);
        copy.is_some_and(|copy| copy.settings.port_mode().has_push())
    }

    fn rule_text(&self, key: &KeyAddress, gesture: KeyGesture) -> Option<String> {
        let KeyRow { action, room, .. } = self.store.key_row(key)?;
        if room.is_some() {
            return None;
        }
        text_of(key, gesture, &action, self.store.adapter_count())
    }
}

fn text_of(key: &KeyAddress, gesture: KeyGesture, action: &KeyAction, adapter_count: u8) -> Option<String> {
    let event = gesture.button()?;
    let KeyAddress { short_address, instance_number, .. } = *key;
    let name = format!("key s{short_address}-i{instance_number} {}", event.name());
    let adapters: Vec<u8> = (0..adapter_count).collect();
    let origin = KeyOrigin { key: input_of(key), event, name: &name, adapters: &adapters, clock_is_set: true };
    rule_text(&key_rules(&origin, action), PRIMARY_ADAPTER)
}

impl KeyActionsHttpState for KeyActionsBridge {
    fn each_key(&self, adapter_id: u8, short_address: u8, tell: &mut dyn FnMut(KeyDto)) {
        let instances = self.instances(adapter_id, short_address);
        let has_push = self.has_push(adapter_id, short_address);
        for instance in &instances {
            let made = |gesture: &KeyGesture| {
                instance.instance_type == Some(gesture.instance_type()) && (has_push || *gesture != KeyGesture::PushAndTurn)
            };
            for gesture in KeyGesture::all().filter(made) {
                let key = address(adapter_id, short_address, instance.instance_number, gesture);
                tell(self.row(&key, gesture, (instance, &instances)));
            }
        }
    }

    fn key(&self, key: &KeyAddress, gesture: KeyGesture) -> Option<KeyDetailDto> {
        let (adapter_id, short_address) = key.device();
        let instances = self.instances(adapter_id, short_address);
        let instance = instances.iter().find(|instance| instance.instance_number == key.instance_number)?;
        Some(KeyDetailDto { key: self.row(key, gesture, (instance, &instances)), rule_text: self.rule_text(key, gesture) })
    }

    fn now(&self, key: &KeyAddress, gesture: KeyGesture) -> KeyNow {
        let (adapter_id, short_address) = key.device();
        self.now_of(key, gesture, &self.instances(adapter_id, short_address))
    }

    fn standin_of(&self, adapter_id: u8, action: &KeyAction) -> Option<Standin> {
        standin_of(action, &|target| self.store.wire_target(adapter_id, target))
    }

    fn room_action(&self, led: &KeyRoom) -> Result<KeyAction, NoRoomAction> {
        let table = self.rooms.rooms_table();
        if table.trouble == Some(RoomsTrouble::Unreadable) {
            return Err(NoRoomAction::Unreadable);
        }
        table.rooms.ordinary_action(led).map_err(|none| match none {
            NoOrdinaryAction::NoSuchRoom => NoRoomAction::Unknown,
            NoOrdinaryAction::NothingToDo => NoRoomAction::NothingToDo,
        })
    }

    fn own_node(&self) -> u8 {
        self.store.cluster_settings_view().node_number
    }

    fn indicators(&self, adapter_id: u8, short_address: u8) -> Vec<KeyIndicatorDto> {
        let shown = |(place, indicator): (KeyPlace, KeyIndicator)| {
            let key = InputRef { adapter_id, device_short_address: short_address, instance_number: place.instance_number };
            KeyIndicatorDto::new(place.instance_number, &indicator, self.rules.indicator_lit(&key, &indicator))
        };
        self.store.key_indicators_of((adapter_id, short_address)).into_iter().map(shown).collect()
    }
}

impl KeyActionsBridge {
    fn held_by_the_button(&self, key: &KeyAddress) -> Option<KeyNow> {
        let gesture = KeyGesture::from_code(key.gesture)?;
        let row = self.store.key_row(key)?;
        let button = self.button(key, gesture, Some(&row))?;
        let KeyRow { action, own_standin, room } = row;
        Some(KeyNow { action: Some(action), own_standin, room, button: Some(button), ..KeyNow::default() })
    }
}

impl ButtonCopiesHttpState for KeyActionsBridge {
    fn copy_in_the_button(&self, key: &KeyAddress) -> Option<ButtonCopy> {
        self.held_by_the_button(key)?.copy_in_the_button()
    }

    fn is_left_in_the_button(&self, key: &KeyAddress) -> bool {
        self.held_by_the_button(key).is_some_and(|now| now.is_left_in_the_button())
    }
}

fn address(registry_adapter_id: u8, short_address: u8, instance_number: u8, gesture: KeyGesture) -> KeyAddress {
    KeyAddress { registry_adapter_id, short_address, instance_number, gesture: gesture.code() }
}

const fn input_of(key: &KeyAddress) -> InputRef {
    InputRef {
        adapter_id: key.registry_adapter_id,
        device_short_address: key.short_address,
        instance_number: key.instance_number,
    }
}

fn events_of(instance: &InstanceView) -> KeyEvents {
    KeyEvents {
        scheme: instance.event_scheme.value,
        filter: instance.event_filter.value.map(|[buttons, ..]| buttons),
        double_timer: instance.timers[DOUBLE_TIMER_SLOT].value,
    }
}

use dali2rust_domain::registry::{GROUP_COUNT, VIRTUAL_LAMP_COUNT};
use dali2rust_rules_model::limits::{MAX_GROUP_ID, MAX_LAMP_ID};
use dali2rust_rules_model::{DeviceRef, GroupRef, InputDeviceRef, LampRef, NameResolver, SceneRef};
use dali2rust_views::http::firmware_state::{FirmwareStateDto, FirmwareUpdateDto};

const _: () = assert!(MAX_LAMP_ID as u16 + 1 == VIRTUAL_LAMP_COUNT as u16);
const _: () = assert!(MAX_GROUP_ID as u16 + 1 == GROUP_COUNT as u16);

pub struct RegistryNameResolver {
    store: Arc<RegistryStore>,
    primary_adapter: u8,
}

impl RegistryNameResolver {
    #[must_use]
    pub fn new(store: Arc<RegistryStore>, primary_adapter: u8) -> Self {
        Self { store, primary_adapter }
    }
}

impl NameResolver for RegistryNameResolver {
    fn primary_adapter(&self) -> u8 {
        self.primary_adapter
    }

    fn adapter_exists(&self, adapter_id: u8) -> bool {
        self.store.adapter_id_exists(adapter_id)
    }

    fn resolve_lamp(&self, name: &str) -> Vec<LampRef> {
        self.store
            .virtual_lamps_named(name)
            .into_iter()
            .map(|(adapter_id, id)| LampRef { adapter_id, id: u16::from(id) })
            .collect()
    }

    fn resolve_group(&self, name: &str) -> Vec<GroupRef> {
        self.store
            .groups_named(name)
            .into_iter()
            .map(|(adapter_id, id)| GroupRef { adapter_id, id: u16::from(id) })
            .collect()
    }

    fn resolve_device(&self, name: &str) -> Vec<DeviceRef> {
        self.store
            .physical_devices_named(name)
            .into_iter()
            .map(|(adapter_id, short_address)| DeviceRef { adapter_id, short_address })
            .collect()
    }

    fn resolve_input_device(&self, name: &str) -> Vec<InputDeviceRef> {
        self.store
            .input_devices_named(name)
            .into_iter()
            .map(|(adapter_id, device_short_address)| InputDeviceRef {
                adapter_id,
                device_short_address,
            })
            .collect()
    }

    fn resolve_scene(&self, name: &str) -> Vec<SceneRef> {
        self.store
            .scenes_named(name)
            .into_iter()
            .map(|(adapter_id, id)| SceneRef { adapter_id, id })
            .collect()
    }
}

pub(crate) struct RulesWorldBridge {
    store: Arc<dali2rust_registry_runtime::RegistryStore>,
    wall: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    hcl: dali2rust_hcl_runtime::HclRulesView,
}

impl RulesWorldBridge {
    pub(crate) fn new(
        store: Arc<dali2rust_registry_runtime::RegistryStore>,
        wall: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
        hcl: dali2rust_hcl_runtime::HclRulesView,
    ) -> Self {
        Self { store, wall, hcl }
    }
}

fn rules_hcl_target(key: dali2rust_hcl_runtime::TargetKey) -> dali2rust_rules_model::LightTarget {
    match key.scope {
        dali2rust_contracts::msg::HclTargetScope::Broadcast => {
            dali2rust_rules_model::LightTarget::Broadcast { adapter_id: key.adapter_id }
        }
        dali2rust_contracts::msg::HclTargetScope::Group => {
            dali2rust_rules_model::LightTarget::Group(dali2rust_rules_model::GroupRef {
                adapter_id: key.adapter_id,
                id: u16::from(key.group_id),
            })
        }
    }
}

impl dali2rust_rules_runtime::RulesWorldPort for RulesWorldBridge {
    fn now_ms(&self) -> u64 {
        dali2rust_bsp::monotonic_clock::monotonic_millis()
    }

    fn unix_ms(&self) -> u64 {
        dali2rust_platform::clock::UnixTimeMs::unix_millis(&dali2rust_bsp::unix_clock::StdUnixTimeMs)
    }

    fn wall(&self) -> Option<dali2rust_rules_runtime::runtime::engine::WallTime> {
        self.wall.local().map(Into::into)
    }

    fn sun(&self) -> Option<dali2rust_rules_runtime::runtime::engine::SunTimes> {
        let sun = self.hcl.sun(self.wall.local()?)?;
        Some(dali2rust_rules_runtime::runtime::engine::SunTimes {
            sunrise_min: sun.sunrise,
            sunset_min: sun.sunset,
        })
    }

    fn controller_active(&self) -> bool {
        self.store.application_controller_active()
    }

    fn lamps(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::LampState> {
        self.store
            .rules_lamp_rows()
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::LampState {
                adapter_id: row.adapter_id,
                id: row.id,
                is_on: row.is_on,
                level: row.level,
                cct_kelvin: row.cct_kelvin,
                last_level: row.last_level,
                bound: row.bound,
                power_known: row.power_known,
                limits: row.limits,
            })
            .collect()
    }

    fn groups(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::GroupState> {
        self.store
            .rules_group_rows()
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::GroupState {
                adapter_id: row.adapter_id,
                id: row.id,
                any_on: row.any_on,
                all_off: row.all_off(),
                members: row.members,
                power_known: row.power_known,
            })
            .collect()
    }

    fn devices(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::DeviceState> {
        let now = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
        self.store
            .rules_device_rows(now)
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::DeviceState {
                adapter_id: row.adapter_id,
                short_address: row.short_address,
                online: row.online,
            })
            .collect()
    }

    fn inputs(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::InputState> {
        let now = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
        self.store
            .rules_input_rows(now)
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::InputState {
                adapter_id: row.adapter_id,
                short_address: row.short_address,
                instance_number: row.instance_number,
                instance_type: row.instance_type,
                occupied: row.occupied,
                light: row.light,
                position: row.position,
                last_event_age_ms: row.last_event_age_ms,
                counts_detents: row.counts_detents,
                has_push: row.has_push,
                is_absent: row.is_absent,
                acts_itself: row.acts_itself,
            })
            .collect()
    }

    fn hcl(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::HclTargetState> {
        self.hcl
            .target_statuses()
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::HclTargetState {
                target: rules_hcl_target(row.target),
                enabled: row.enabled,
                overridden: row.overridden,
            })
            .collect()
    }

    fn hcl_schedules(&self) -> Vec<String> {
        self.store.hcl_schedule_ids()
    }

    fn input_instance_groups(
        &self,
        adapter_id: u8,
        short_address: u8,
        instance_number: u8,
    ) -> [Option<u8>; 3] {
        self.store.input_instance_groups(adapter_id, short_address, instance_number)
    }
}

pub struct FirmwareBridge {
    state: Arc<dali2rust_ota_runtime::OtaState>,
    port: Option<Arc<dyn dali2rust_platform::firmware::FirmwareUpdatePort>>,
}

impl FirmwareBridge {
    pub fn new(
        state: Arc<dali2rust_ota_runtime::OtaState>,
        port: Option<Arc<dyn dali2rust_platform::firmware::FirmwareUpdatePort>>,
    ) -> Self {
        Self { state, port }
    }
}

impl dali2rust_views::http::firmware_state::FirmwareHttpState for FirmwareBridge {
    fn firmware_dto(&self) -> dali2rust_views::http::firmware_state::FirmwareStateDto {
        let slot = match &self.port {
            Some(port) => port.slot(),
            None => dali2rust_platform::firmware::FirmwareSlot::new("", false, false),
        };
        let snapshot = self.state.snapshot(slot);
        FirmwareStateDto {
            running_slot: slot.label_str().to_string(),
            ota_capable: slot.ota_capable,
            pending_verify: slot.pending_verify,
            update: FirmwareUpdateDto {
                state: snapshot.phase.as_str(),
                url: snapshot.url.as_str().to_string(),
                downloaded_bytes: snapshot.downloaded_bytes,
                total_bytes: snapshot.total_bytes,
                percent: snapshot.percent(),
                error: snapshot.error.map(|e| e.as_str()),
            },
        }
    }
}

const _: () = assert!(MAX_CLUSTER_STATUS_IGNORED == MAX_HEARD_BOARDS);

pub(crate) struct ClusterStatusBridge {
    port: Arc<dyn ClusterPresenceReadPort>,
}

impl ClusterStatusBridge {
    pub(crate) fn new(port: Arc<dyn ClusterPresenceReadPort>) -> Self {
        Self { port }
    }
}

impl ClusterStatusHttpState for ClusterStatusBridge {
    fn own(&self) -> ClusterOwnDto {
        own_dto(&self.port.own_status())
    }

    fn node(&self, node: u8) -> Option<ClusterNodeDto> {
        self.port.heard_node(node).map(|view| node_dto(&view))
    }

    fn ignored(&self, index: usize) -> Option<ClusterIgnoredDto> {
        self.port.ignored_board(index).map(|view| ignored_dto(&view))
    }

    fn neighbour_names_wire(&self, node: u8, wire: u8) -> bool {
        self.port.neighbour_names_wire(node, wire)
    }
}

fn own_dto(status: &OwnStatus) -> ClusterOwnDto {
    ClusterOwnDto {
        state: mode_name(status.mode),
        node_number: status.node,
        wire: status.wire,
        board: status.mac.map(node_name),
        boot_epoch: status.boot_epoch,
        wire_owner: wire_owner_dto(status),
        split_pair: status.faults.split_pair,
        wire_chain: status.faults.wire_chain,
        unprotected_wire: status.faults.unprotected_wire,
        number_held_by: status.number.holder().map(node_name),
        yields_number: status.number.yields(),
        block: block_name(status.block),
        home_assistant_face: status.face.into(),
    }
}

const fn block_name(block: BlockState) -> &'static str {
    match block {
        BlockState::Off => "off",
        BlockState::Passive => "passive",
        BlockState::Listening => "listening",
        BlockState::Contested => "contested",
        BlockState::Settled => "settled",
    }
}

fn wire_owner_dto(status: &OwnStatus) -> Option<ClusterWireOwnerDto> {
    match status.wire_owner {
        WireOwner::Nobody => None,
        WireOwner::ThisNode => Some(ClusterWireOwnerDto {
            node: status.node,
            board: status.mac.map(node_name).unwrap_or_default(),
            this_node: true,
        }),
        WireOwner::Board { node, mac } => {
            Some(ClusterWireOwnerDto { node, board: node_name(mac), this_node: false })
        }
    }
}

fn node_dto(view: &NodeView) -> ClusterNodeDto {
    ClusterNodeDto {
        node: view.node,
        board: node_name(view.mac),
        address: ipv4_text(view.source),
        installation: view.installation.as_str().to_owned(),
        wire: view.wire,
        wire_protection: view.wire_protection,
        home_assistant_face: view.ha_face,
        cluster_lamps: view.flags.map(|flags| flags.cluster_lamps),
        share_input_events: view.flags.map(|flags| flags.share_input_events),
        heard: view.live,
        age_ms: view.age_ms,
        sequence_gaps: view.sequence_gaps,
        split: view.split,
    }
}

fn ignored_dto(view: &IgnoredView) -> ClusterIgnoredDto {
    let other_cluster = view.reason == IgnoredReason::OtherCluster;
    ClusterIgnoredDto {
        board: node_name(view.mac),
        address: ipv4_text(view.source),
        node: view.node,
        reason: reason_name(view.reason),
        cluster_name: other_cluster.then(|| view.cluster_name.as_str().to_owned()),
        age_ms: view.age_ms,
    }
}

const fn mode_name(mode: OwnMode) -> &'static str {
    match mode {
        OwnMode::Off => "off",
        OwnMode::NoAddress => "no_address",
        OwnMode::BindFailed => "bind_failed",
        OwnMode::Standby => "standby",
        OwnMode::Listening => "listening",
        OwnMode::Waiting => "waiting",
        OwnMode::Running => "running",
    }
}

const fn reason_name(reason: IgnoredReason) -> &'static str {
    match reason {
        IgnoredReason::OtherCluster => "other_cluster",
        IgnoredReason::Waiting => "waiting",
        IgnoredReason::NumberHeld => "number_held",
    }
}

pub(crate) struct ClusterRegistryPorts {
    pub settings: Arc<dyn ClusterSettingsReadPort>,
    pub records: Arc<dyn ClusterRecordReadPort>,
    pub parts: Arc<dyn ClusterPartReadPort>,
    pub copies: Arc<dyn ClusterCopyReadPort>,
    pub groups: Arc<dyn dali2rust_domain::registry::ClusterGroupMapReadPort>,
}

pub(crate) struct ClusterInfoBridge {
    registry: ClusterRegistryPorts,
    info: Arc<dyn ClusterInfoReadPort>,
    lamps: Arc<dyn ClusterLampsHttpState>,
    presence: Arc<dyn ClusterPresenceReadPort>,
    switches: Arc<dyn ClusterSwitchReadPort>,
}

enum Home {
    Own,
    Other(ClusterInfoSource),
}

impl ClusterInfoBridge {
    pub(crate) fn new(
        registry: ClusterRegistryPorts,
        (info, lamps): (Arc<dyn ClusterInfoReadPort>, Arc<dyn ClusterLampsHttpState>),
        (presence, switches): (Arc<dyn ClusterPresenceReadPort>, Arc<dyn ClusterSwitchReadPort>),
    ) -> Self {
        Self { registry, info, lamps, presence, switches }
    }

    fn known_by_its_switch(&self, view: ClusterRecordView) -> ClusterRecordView {
        let held = self.switches.cluster_switch(view.number);
        let is_switch = view.kind == ClusterRecordKind::Channel && held.is_some_and(|held| held.record.mark == view.mark);
        ClusterRecordView { holds: if is_switch { ClusterChannelKind::Switch } else { view.holds }, ..view }
    }

    fn own_node(&self) -> u8 {
        self.registry.settings.cluster_settings_view().node_number
    }

    fn home(&self, node: u8) -> Home {
        if node == self.own_node() {
            return Home::Own;
        }
        let heard = self.presence.heard_node(node).filter(|view| view.live).map(|view| view.mac);
        Home::Other(neighbour_source(heard, self.info.info_held(node).map(|held| held.mac)))
    }

    fn own_info(&self, node: u8) -> ClusterInfoNodeDto {
        let (channels, channel_parts) = self.own_counts(ClusterRecordKind::Channel);
        let (scenes, scene_parts) = self.own_counts(ClusterRecordKind::Scene);
        let source = ClusterInfoSource::Own;
        ClusterInfoNodeDto { node, source, set: None, age_ms: None, channels, scenes, channel_parts, scene_parts, skipped: 0 }
    }

    fn own_counts(&self, kind: ClusterRecordKind) -> (u8, u8) {
        let records = self.registry.records.cluster_record_numbers(kind).iter().count();
        let parts = self.registry.parts.cluster_part_keys(kind).iter().count();
        (saturating_u8(records), saturating_u8(parts))
    }
}

fn neighbour_source(heard: Option<[u8; 6]>, held: Option<[u8; 6]>) -> ClusterInfoSource {
    match (heard, held) {
        (Some(board), Some(sender)) if board != sender => ClusterInfoSource::Stale,
        (Some(_), _) => ClusterInfoSource::Cached,
        (None, _) => ClusterInfoSource::Stale,
    }
}

const fn part_link(standing: RecordStanding) -> ClusterPartLink {
    match standing {
        RecordStanding::Live => ClusterPartLink::Live,
        RecordStanding::Orphan => ClusterPartLink::Orphan,
        RecordStanding::Unknown => ClusterPartLink::Unknown,
    }
}

fn saturating_u8(count: usize) -> u8 {
    u8::try_from(count).unwrap_or(u8::MAX)
}

fn cached_info(held: InfoHeldView, source: ClusterInfoSource) -> ClusterInfoNodeDto {
    ClusterInfoNodeDto {
        node: held.node,
        source,
        set: Some(held.set),
        age_ms: Some(held.age_ms),
        channels: held.channels,
        scenes: held.scenes,
        channel_parts: held.channel_parts,
        scene_parts: held.scene_parts,
        skipped: held.skipped,
    }
}

impl ClusterInfoHttpState for ClusterInfoBridge {
    fn node_info(&self, node: u8) -> Option<ClusterInfoNodeDto> {
        match self.home(node) {
            Home::Own => Some(self.own_info(node)),
            Home::Other(source) => self.info.info_held(node).map(|held| cached_info(held, source)),
        }
    }

    fn record(&self, node: u8, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordDto> {
        match self.home(node) {
            Home::Own => self.registry.records.cluster_record(kind, number).map(cluster_record_view_to_dto),
            Home::Other(source) => {
                let view = self.known_by_its_switch(self.info.info_record(node, kind, number)?);
                Some(ClusterRecordDto { source, ..cluster_record_view_to_dto(view) })
            }
        }
    }

    fn record_numbers(&self, node: u8, kind: ClusterRecordKind) -> ClusterRecordNumbers {
        match self.home(node) {
            Home::Own => self.registry.records.cluster_record_numbers(kind),
            Home::Other(_) => self.info.info_record_numbers(node, kind),
        }
    }

    fn part(&self, node: u8, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartDto> {
        let view = match self.home(node) {
            Home::Own => self.registry.parts.cluster_part(kind, adapter, local),
            Home::Other(_) => self.info.info_part(node, kind, adapter, local),
        };
        view.map(cluster_part_view_to_dto)
    }

    fn part_keys(&self, node: u8, kind: ClusterRecordKind) -> ClusterPartKeys {
        match self.home(node) {
            Home::Own => self.registry.parts.cluster_part_keys(kind),
            Home::Other(_) => self.info.info_part_keys(node, kind),
        }
    }

    fn copy_at(&self, kind: ClusterRecordKind, index: usize) -> Option<ClusterRecordDto> {
        let view = self.registry.copies.cluster_copy_at(kind, index)?;
        Some(ClusterRecordDto { source: ClusterInfoSource::Copy, ..cluster_record_view_to_dto(view) })
    }

    fn link(&self, kind: ClusterRecordKind, record: ClusterRecordRef, held_here: bool) -> ClusterPartLink {
        if cluster_node_of(record.number) == self.own_node() {
            let block = self.presence.own_status().block;
            return part_link(own_standing(&*self.registry.records, block, kind, record));
        }
        let naming = if held_here { Naming::Held } else { Naming::Seen };
        part_link(HomeReads { presence: &*self.presence, info: &*self.info }.standing(kind, record, naming))
    }

    fn wire(&self, node: u8) -> Option<u8> {
        if node == self.own_node() {
            let settings = self.registry.settings.cluster_settings_view();
            return Some(match settings.wire {
                ClusterWire::Own => settings.node_number,
                ClusterWire::SameAs(wire) => wire,
            });
        }
        self.presence.heard_node(node).map(|view| view.wire)
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        let status = self.presence.own_status();
        record_write_block(status.block, status.node, self.own_node())
    }

    fn own_number(&self) -> u8 {
        self.own_node()
    }

    fn relay_home(&self) -> Option<u8> {
        let status = self.presence.own_status();
        (status.block == BlockState::Settled && status.node == self.own_node()).then_some(status.node)
    }

    fn group_map(&self, node: u8, adapter: u8) -> Option<ClusterGroupMap> {
        match self.home(node) {
            Home::Own => {
                let held = self.registry.groups.group_occupancy(adapter)?;
                Some(ClusterGroupMap { occupied: held.occupied(), held: Some(held) })
            }
            Home::Other(_) => self.info.info_group_map(node, adapter).map(|occupied| ClusterGroupMap { occupied, held: None }),
        }
    }

    fn group_name(&self, node: u8, adapter: u8, group: u8) -> Option<dali2rust_contracts::msg::FixedText64> {
        match self.home(node) {
            Home::Own => self.registry.groups.group_name(adapter, group),
            Home::Other(_) => self.info.info_group_name(node, adapter, group),
        }
    }

    fn part_lit(&self, node: u8, adapter: u8, group: u8, channel: ClusterRecordRef) -> ChannelPartLit {
        self.lamps.part_lit(node, adapter, group, channel)
    }

    fn channel_tombstone(&self, node: u8, number: u8) -> Option<dali2rust_contracts::msg::ClusterBirthMark> {
        match self.home(node) {
            Home::Own => self.registry.records.cluster_tombstone(ClusterRecordKind::Channel, number),
            Home::Other(_) => self.info.info_tombstone(node, number),
        }
    }

    fn scene_select_homes(&self, node: u8) -> u8 {
        match self.home(node) {
            Home::Own => self.info.own_scene_select_homes(node),
            Home::Other(_) => self.info.info_scene_select_homes(node),
        }
    }

    fn held_scene_select_homes(&self) -> u8 {
        self.info.held_scene_select_homes()
    }

    fn info_behind(&self, node: u8) -> bool {
        node != self.own_node() && self.info.info_behind(node)
    }

    fn switch(&self, number: u8) -> Option<ClusterSwitchView> {
        self.switches.cluster_switch(number)
    }
}

const fn record_write_block(block: BlockState, block_node: u8, numbered: u8) -> Result<u8, &'static str> {
    match block {
        BlockState::Listening => Err(CLUSTER_BLOCK_UNSETTLED),
        BlockState::Contested => Err(CLUSTER_NODE_CONTESTED),
        BlockState::Settled if block_node != numbered => Err(CLUSTER_BLOCK_UNSETTLED),
        BlockState::Settled => Ok(block_node),
        BlockState::Off | BlockState::Passive => Ok(numbered),
    }
}


const LAMP_ADAPTER: u8 = dali2rust_cluster_runtime::lamps::LAMP_ADAPTERS - 1;

const UNKNOWN_LAMP_TEXT: &str = "unknown";

pub(crate) struct OwnLampPorts {
    pub settings: Arc<dyn ClusterSettingsReadPort>,
    pub lamps: Arc<dyn ClusterLampReadPort>,
    pub virtual_lamps: Arc<dyn VirtualLampReadPort>,
    pub parts: Arc<dyn ClusterPartReadPort>,
}

pub(crate) struct ClusterLampsBridge {
    own: OwnLampPorts,
    cache: Arc<dyn ClusterLampsReadPort>,
    info: Arc<dyn ClusterInfoReadPort>,
    presence: Arc<dyn ClusterPresenceReadPort>,
}

impl ClusterLampsBridge {
    pub(crate) fn new(
        own: OwnLampPorts,
        (cache, info): (Arc<dyn ClusterLampsReadPort>, Arc<dyn ClusterInfoReadPort>),
        presence: Arc<dyn ClusterPresenceReadPort>,
    ) -> Self {
        Self { own, cache, info, presence }
    }

    fn channels(&self, node: u8, lamp: u8) -> Vec<ClusterLampChannelDto> {
        let kind = ClusterRecordKind::Channel;
        if node == self.own_node() {
            let keys = self.own.parts.cluster_part_keys(kind);
            let parts = keys.iter().filter_map(|(adapter, local)| self.own.parts.cluster_part(kind, adapter, local));
            return lamp_channels(parts, LAMP_ADAPTER, lamp);
        }
        let keys = self.info.info_part_keys(node, kind);
        let parts = keys.iter().filter_map(|(adapter, local)| self.info.info_part(node, kind, adapter, local));
        lamp_channels(parts, LAMP_ADAPTER, lamp)
    }

    fn source(&self, node: u8, mac: [u8; 6], fresh: bool) -> ClusterInfoSource {
        if heard_fresh(self.presence.as_ref(), node, mac, fresh) {
            ClusterInfoSource::Cached
        } else {
            ClusterInfoSource::Stale
        }
    }

    fn own_lamp(&self, node: u8, lamp: u8) -> Option<ClusterLampDto> {
        let state = self.own.lamps.cluster_lamp_state(LAMP_ADAPTER, lamp)?;
        let mut dto = virtual_lamp_view_to_dto(self.own.virtual_lamps.virtual_lamp_view(LAMP_ADAPTER, lamp));
        let shared = dto.cluster_lamp.take().unwrap_or(false);
        let identity = self.own.lamps.cluster_ha_identity();
        let home_assistant = dto.ha_entity_enabled.then(|| {
            ha_identity_dto(&identity.controller_id, &identity.discovery_prefix, LAMP_ADAPTER, lamp)
        });
        Some(ClusterLampDto {
            cluster_address: ClusterLampAddressDto { node, adapter: LAMP_ADAPTER, lamp },
            source: ClusterInfoSource::Own,
            bound: dto.binding.is_some(),
            shared,
            observation_age_ms: state.observed_at_ms.map(|at_ms| observation_age_ms(monotonic_ms(), at_ms)),
            home_assistant,
            lamp: dto,
            channels: self.channels(node, lamp),
        })
    }

    fn cached_lamp(&self, view: CachedLampView) -> Option<ClusterLampDto> {
        let source = self.source(view.node, view.mac, view.fresh);
        let shown = view.state.filter(|_| source == ClusterInfoSource::Cached);
        let info = view.info.as_ref()?;
        let identity = self.cache.cached_identity(view.node).filter(|_| info.ha_entity);
        let home_assistant = identity.map(|identity| {
            ha_identity_dto(&identity.controller_id, &identity.discovery_prefix, view.adapter, view.lamp)
        });
        Some(ClusterLampDto {
            cluster_address: ClusterLampAddressDto { node: view.node, adapter: view.adapter, lamp: view.lamp },
            source,
            lamp: VirtualLampDto { cluster_lamp: None, ha_device: None, ..virtual_lamp_view_to_dto(cached_virtual_lamp(&view, info, shown)) },
            bound: info.bound,
            shared: info.shared,
            observation_age_ms: shown.and_then(|state| state.age_ms),
            home_assistant,
            channels: self.channels(view.node, view.lamp),
        })
    }

    fn cached_node(&self, node: u8) -> Option<ClusterLampsNodeDto> {
        let held = self.cache.lamps_held(node)?;
        let heard = self.presence.heard_node(node);
        Some(ClusterLampsNodeDto {
            node,
            source: self.source(node, held.mac, held.fresh),
            lamps: held.lamps,
            state_set: held.state_set,
            info_set: held.info_set,
            age_ms: held.state_heard_ms_ago,
            sequence_gaps: heard.filter(|view| view.mac == held.mac).map(|view| view.sequence_gaps),
        })
    }
}

fn cached_virtual_lamp(view: &CachedLampView, info: &HeldLampInfo, shown: Option<LampState>) -> VirtualLampView {
    VirtualLampView {
        adapter_id: view.adapter,
        virtual_lamp_id: view.lamp,
        name: info.name.as_str().to_owned(),
        device_type_effective: lamp_device_type_name(info.device_type).to_owned(),
        device_type_source: override_source_name(info.device_type_overridden).to_owned(),
        color_mode_effective: info.color_mode.rest_name().to_owned(),
        color_mode_source: override_source_name(info.color_mode_overridden).to_owned(),
        binding_short: None,
        ha_entity_enabled: info.ha_entity,
        cluster_lamp: info.shared,
        ha_on_cluster: false,
        state: shown.map_or_else(unknown_lamp_state, cached_state_view),
        capabilities: cached_capabilities(info.capabilities),
        color_temperature_range: cached_kelvin_range(info),
    }
}

fn unknown_lamp_state() -> PhysicalDeviceStateView {
    PhysicalDeviceStateView { power: UNKNOWN_LAMP_TEXT.to_owned(), color_mode: UNKNOWN_LAMP_TEXT.to_owned(), ..PhysicalDeviceStateView::default() }
}

fn cached_state_view(state: LampState) -> PhysicalDeviceStateView {
    let colour = state.colour;
    PhysicalDeviceStateView {
        power: state.power.rest_name().to_owned(),
        level: state.level,
        color_mode: colour.mode.rest_name().to_owned(),
        color_temperature_kelvin: colour.kelvin,
        xy: colour.xy.map(|[x, y]| (f64::from(x) / XY_FULL_SCALE, f64::from(y) / XY_FULL_SCALE)),
        rgb: colour.rgb.map(|[r, g, b]| (r, g, b)),
        waf: colour.waf.map(|[w, a, f]| (w, a, f)),
        status: None,
        failure_status: None,
        value_source: state.source,
        last_seen_ms: None,
        last_dapc_source: LastDapcSourceView::Unknown,
        error: state.absent.then_some(RuntimeErrorView { code: ErrorCode::DeviceAbsent }),
    }
}

const fn cached_capabilities(caps: LampCapabilities) -> CapabilityFlagsView {
    let LampCapabilities { brightness, cct, xy, rgb, rgbwaf, scenes, groups } = caps;
    CapabilityFlagsView { brightness, cct, xy, rgb, rgbwaf, scenes, groups }
}

fn cached_kelvin_range(info: &HeldLampInfo) -> Option<ColorTemperatureRangeView> {
    info.kelvin_range.map(|range| ColorTemperatureRangeView { min_kelvin: range.min, max_kelvin: range.max })
}

impl ClusterLampsHttpState for ClusterLampsBridge {
    fn lamps_node(&self, node: u8) -> Option<ClusterLampsNodeDto> {
        if node != self.own_node() {
            return self.cached_node(node);
        }
        let lamps = u8::try_from(self.own.lamps.cluster_lamp_ids(LAMP_ADAPTER).count_ones()).unwrap_or(u8::MAX);
        let source = ClusterInfoSource::Own;
        Some(ClusterLampsNodeDto { node, source, lamps, state_set: None, info_set: None, age_ms: None, sequence_gaps: None })
    }

    fn lamp_ids(&self, node: u8) -> u64 {
        if node == self.own_node() {
            self.own.lamps.cluster_lamp_ids(LAMP_ADAPTER)
        } else {
            self.cache.cached_lamp_ids(node, LAMP_ADAPTER)
        }
    }

    fn lamp(&self, node: u8, lamp: u8) -> Option<ClusterLampDto> {
        if node == self.own_node() {
            return self.own_lamp(node, lamp);
        }
        self.cache.cached_lamp(node, LAMP_ADAPTER, lamp).and_then(|view| self.cached_lamp(view))
    }

    fn part_lit(&self, node: u8, adapter: u8, group: u8, channel: ClusterRecordRef) -> ChannelPartLit {
        if node == self.own_node() {
            return ChannelPartLit::own(self.own.lamps.cluster_group_lit(adapter, group));
        }
        let Some(part) = self.cache.cached_part(node, adapter, group).filter(|part| part.state.channel == channel) else {
            return ChannelPartLit::UNHEARD;
        };
        let state = part.state;
        let lit = ClusterGroupLitView { commanded: state.commanded, lit: state.lit, known: state.known, members: state.members };
        ChannelPartLit { lit: Some(lit), fresh: self.source(node, part.mac, part.fresh) == ClusterInfoSource::Cached }
    }

    fn own_node(&self) -> u8 {
        self.own.settings.cluster_settings_view().node_number
    }

    fn command_refusal(&self) -> Option<&'static str> {
        command_refusal(self.presence.own_status().mode, ClusterSourceClass::Operator, ClusterChannelKind::Lamps)
    }
}

use dali2rust_views::http::cluster_inputs_state::{
    ClusterInputDeviceDto, ClusterInputInstanceDto, ClusterInputOwnerDto, ClusterInputRuntimeDto, ClusterInputsHttpState,
    ClusterInputsNodeDto,
};
use dali2rust_cluster_runtime::inputs::{CachedInstance, ClusterInputsReadPort, HeldDevice, InputsHeldView};
use dali2rust_cluster_runtime::presence::elapsed_ms;
use dali2rust_domain::registry::{ClusterInputReadPort, HomeAssistantSettingsReadPort, InputDeviceView, InputInstanceView};

pub(crate) struct ClusterInputsBridge {
    pub(crate) settings: Arc<dyn ClusterSettingsReadPort>,
    pub(crate) home_assistant: Arc<dyn HomeAssistantSettingsReadPort>,
    pub(crate) registry: Arc<dyn ClusterInputReadPort>,
    pub(crate) cache: Arc<dyn ClusterInputsReadPort>,
    pub(crate) presence: Arc<dyn ClusterPresenceReadPort>,
}

impl ClusterInputsBridge {
    fn own(&self, node: u8) -> bool {
        node == self.settings.cluster_settings_view().node_number
    }

    fn cached_source(&self, held: &InputsHeldView) -> ClusterInfoSource {
        if heard_fresh(self.presence.as_ref(), held.node, held.mac, held.fresh) {
            ClusterInfoSource::Cached
        } else {
            ClusterInfoSource::Stale
        }
    }

    fn source(&self, node: u8) -> Option<ClusterInfoSource> {
        if self.own(node) {
            return Some(ClusterInfoSource::Own);
        }
        self.cache.inputs_held(node).map(|held| self.cached_source(&held))
    }

    fn own_key(&self, index: usize) -> Option<(u8, u8)> {
        self.registry.input_device_keys().iter().nth(index)
    }

    fn own_summary(&self, node: u8) -> ClusterInputsNodeDto {
        let count = self.registry.input_device_keys().iter().count();
        ClusterInputsNodeDto {
            node,
            source: ClusterInfoSource::Own,
            set: None,
            age_ms: None,
            device_count: u8::try_from(count).unwrap_or(u8::MAX),
        }
    }

    fn cached_summary(&self, held: &InputsHeldView) -> ClusterInputsNodeDto {
        ClusterInputsNodeDto {
            node: held.node,
            source: self.cached_source(held),
            set: Some(held.set),
            age_ms: Some(held.heard_ms_ago),
            device_count: held.devices,
        }
    }

    fn own_device(&self, node: u8, view: &InputDeviceView) -> ClusterInputDeviceDto {
        let expose = self.home_assistant.home_assistant_settings_view().expose_input_devices;
        ClusterInputDeviceDto {
            node,
            source: ClusterInfoSource::Own,
            adapter_id: view.adapter_id,
            short_address: view.short_address,
            name: named(view.name.as_str()),
            present: view.present,
            instance_count: view.instance_count,
            ha_entity: expose && view.ha_expose,
        }
    }
}

fn named(name: &str) -> Option<String> {
    (!name.is_empty()).then(|| name.to_owned())
}

fn cached_device(node: u8, source: ClusterInfoSource, held: &HeldDevice) -> ClusterInputDeviceDto {
    ClusterInputDeviceDto {
        node,
        source,
        adapter_id: held.adapter,
        short_address: held.device,
        name: named(held.name.as_str()),
        present: held.present,
        instance_count: held.instances,
        ha_entity: held.ha_entity,
    }
}

fn own_instance(view: &InputInstanceView, now_ms: u32) -> ClusterInputInstanceDto {
    ClusterInputInstanceDto {
        instance_number: view.instance_number,
        instance_type: view.instance_type,
        instance_type_name: view.instance_type.and_then(instance_type_name),
        instance_groups: view.groups,
        runtime: ClusterInputRuntimeDto::new(
            view.instance_type,
            view.last_event_info,
            view.input_value,
            view.last_event_mono_ms.map(|at_ms| elapsed_ms(now_ms, at_ms)),
        ),
    }
}

fn cached_instance(held: &CachedInstance) -> ClusterInputInstanceDto {
    ClusterInputInstanceDto {
        instance_number: held.instance,
        instance_type: held.instance_type,
        instance_type_name: held.instance_type.and_then(instance_type_name),
        instance_groups: held.groups,
        runtime: ClusterInputRuntimeDto::new(
            held.instance_type,
            held.last.map(|last| last.event_info),
            held.last.and_then(|last| last.value),
            held.last.map(|last| last.age_ms),
        ),
    }
}

impl ClusterInputsHttpState for ClusterInputsBridge {
    fn inputs_node(&self, node: u8) -> Option<ClusterInputsNodeDto> {
        if self.own(node) {
            return Some(self.own_summary(node));
        }
        self.cache.inputs_held(node).map(|held| self.cached_summary(&held))
    }

    fn input_owner(&self, node: u8) -> Option<ClusterInputOwnerDto> {
        if self.own(node) {
            let home = self.home_assistant.home_assistant_settings_view();
            return Some(ClusterInputOwnerDto { controller_id: home.controller_id, discovery_prefix: home.discovery_prefix });
        }
        let owner = self.cache.cached_input_owner(node)?;
        Some(ClusterInputOwnerDto {
            controller_id: owner.controller_id.as_str().to_owned(),
            discovery_prefix: owner.discovery_prefix.as_str().to_owned(),
        })
    }

    fn input_device(&self, node: u8, index: usize) -> Option<ClusterInputDeviceDto> {
        if self.own(node) {
            let (adapter, short) = self.own_key(index)?;
            return self.registry.input_device_view(adapter, short).map(|view| self.own_device(node, &view));
        }
        let source = self.source(node)?;
        self.cache.cached_input_device(node, index).map(|held| cached_device(node, source, &held))
    }

    fn input_instance(&self, node: u8, device_index: usize, index: usize) -> Option<ClusterInputInstanceDto> {
        if self.own(node) {
            let (adapter, short) = self.own_key(device_index)?;
            return self.registry.input_instance_view(adapter, short, index).map(|view| own_instance(&view, monotonic_ms()));
        }
        self.cache.cached_input_instance(node, device_index, index).map(|held| cached_instance(&held))
    }
}

use dali2rust_views::http::cluster_info_state::ClusterView;
use dali2rust_cluster_runtime::inputs::{DEVICE_SLOTS, INSTANCE_SLOTS};
use dali2rust_contracts::msg::{ClusterBirthMark, PowerState, RulesPartialCause};
use dali2rust_domain::dali::dev103::OccupancyEvent;
use dali2rust_rules_model::{InputRef, ReadScope};
use dali2rust_rules_runtime::{
    ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, LinkedGroups, OwnPart, OwnParts,
    RulesClusterPort, MAX_OWN_PARTS,
};

pub(crate) fn heard_fresh(presence: &dyn ClusterPresenceReadPort, node: u8, mac: [u8; 6], fresh: bool) -> bool {
    fresh && presence.heard_node(node).is_some_and(|view| view.live && view.mac == mac)
}

pub(crate) struct RulesClusterBridge {
    pub info: Arc<dyn ClusterInfoHttpState>,
    pub lamps: Arc<dyn ClusterLampsHttpState>,
    pub lamp_cache: Arc<dyn ClusterLampsReadPort>,
    pub input_cache: Arc<dyn ClusterInputsReadPort>,
    pub presence: Arc<dyn ClusterPresenceReadPort>,
}

const fn reads_channels(mode: dali2rust_cluster_runtime::presence::OwnMode) -> bool {
    mode.bound()
}

const fn rules_record_ref(record: &ClusterRecordDto) -> ClusterRecordRef {
    let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
    ClusterRecordRef { number: record.number, mark }
}

fn rules_lamp_reading(view: &CachedLampView) -> Option<ClusterLampReading> {
    let state = view.state.filter(|state| !state.absent)?;
    let is_on = match state.power {
        PowerState::On => true,
        PowerState::Off => false,
        PowerState::Unknown => return None,
    };
    Some(ClusterLampReading { is_on, level: state.level, kelvin: state.colour.kelvin })
}

fn rules_input_reading(held: &CachedInstance) -> ClusterInputReading {
    let value = held.last.and_then(|last| last.value);
    let reading_of = |kind| (held.instance_type == Some(kind)).then_some(value).flatten();
    ClusterInputReading {
        occupied: reading_of(instance_type::OCCUPANCY).and_then(OccupancyEvent::from_info).map(|event| event.occupied),
        light: reading_of(instance_type::LIGHT_SENSOR),
    }
}

impl RulesClusterBridge {
    fn refusal_of(&self, channel: ClusterChannelKind) -> Option<RulesPartialCause> {
        let named = command_refusal(self.presence.own_status().mode, ClusterSourceClass::Rules, channel)?;
        Some(RulesPartialCause::from_name(named).unwrap_or(RulesPartialCause::ClusterSendFailed))
    }

    fn live(&self, node: u8) -> ClusterRead<()> {
        let heard = self.presence.heard_node(node).is_some_and(|view| view.live);
        heard.then_some(()).ok_or(RulesPartialCause::ClusterNodeSilent)
    }

    fn record(&self, kind: ClusterRecordKind, number: u8) -> ClusterRead<ClusterRecordDto> {
        ClusterView::read(self.info.as_ref()).record(kind, number).ok_or(RulesPartialCause::ClusterTargetUnknown)
    }

    fn cached_instance(&self, node: u8, input: InputRef) -> Option<CachedInstance> {
        let device = (0..DEVICE_SLOTS).find(|index| {
            self.input_cache.cached_input_device(node, *index).is_some_and(|held| {
                held.adapter == input.adapter_id && held.device == input.device_short_address
            })
        })?;
        (0..INSTANCE_SLOTS)
            .filter_map(|index| self.input_cache.cached_input_instance(node, device, index))
            .find(|held| held.instance == input.instance_number)
    }
}

impl RulesClusterPort for RulesClusterBridge {
    fn own_node(&self) -> u8 {
        self.lamps.own_node()
    }

    fn refusal(&self) -> Option<RulesPartialCause> {
        self.refusal_of(ClusterChannelKind::Lamps)
    }

    fn channel_refusal(&self, number: u8) -> Option<RulesPartialCause> {
        self.refusal_of(ClusterView::read(self.info.as_ref()).channel_kind(number))
    }

    fn lamp(&self, node: u8, adapter: u8, lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
        self.live(node)?;
        let view = self.lamp_cache.cached_lamp(node, adapter, lamp).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let fresh = heard_fresh(self.presence.as_ref(), node, view.mac, view.fresh);
        Ok(rules_lamp_reading(&view).filter(|_| fresh))
    }

    fn lamp_shared(&self, node: u8, adapter: u8, lamp: u8) -> Option<bool> {
        Some(self.lamp_cache.cached_lamp(node, adapter, lamp)?.info?.shared)
    }

    fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]) {
        let view = ClusterView::read(self.info.as_ref());
        for (slot, &(number, reads)) in out.iter_mut().zip(wanted) {
            *slot = channel_reading(&view, number, reads);
        }
    }

    fn scene(&self, number: u8) -> ClusterRead<ClusterRecordRef> {
        self.record(ClusterRecordKind::Scene, number).map(|record| rules_record_ref(&record))
    }

    fn input(&self, node: u8, input: InputRef) -> ClusterRead<ClusterInputReading> {
        self.live(node)?;
        let held = self.input_cache.inputs_held(node).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let instance = self.cached_instance(node, input).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let fresh = heard_fresh(self.presence.as_ref(), node, held.mac, held.fresh);
        Ok(if fresh { rules_input_reading(&instance) } else { ClusterInputReading::default() })
    }

    fn own_parts(&self, kind: ClusterRecordKind, number: u8) -> OwnParts {
        let mut parts = [None; MAX_OWN_PARTS];
        let view = ClusterView::read(self.info.as_ref());
        let own = view.node_parts(self.own_node(), kind).filter(|held| held.part.record.number == number);
        let local = own.filter_map(|held| Some(OwnPart { adapter: held.part.adapter, local: held.part.group.or(held.part.scene)? }));
        for (slot, part) in parts.iter_mut().zip(local) {
            *slot = Some(part);
        }
        parts
    }

    fn part_nodes(&self, kind: ClusterRecordKind, number: u8) -> u8 {
        ClusterView::read(self.info.as_ref()).part_nodes(kind, number)
    }

    fn linked_groups(&self) -> LinkedGroups {
        let mut linked = LinkedGroups::default();
        if reads_channels(self.presence.own_status().mode) {
            for (adapter, group, channel) in ClusterView::read(self.info.as_ref()).own_group_channels() {
                linked.link(adapter, group, channel);
            }
        }
        linked
    }
}

fn channel_reading(view: &ClusterView<'_>, number: u8, reads: ReadScope) -> ClusterRead<ClusterChannelReading> {
    let Some(record) = view.record(ClusterRecordKind::Channel, number) else {
        let held = view.switch(number).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        return Ok(ClusterChannelReading { record: held.record, on: held.on });
    };
    let on = view.lamps_on(&record, reads == ReadScope::Reachable);
    Ok(ClusterChannelReading { record: rules_record_ref(&record), on })
}

pub(crate) struct TableLightBridge {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub registry: Arc<RegistryStore>,
    pub night: Arc<dyn NightReadPort>,
    pub says: Arc<dyn SchedulesSayReadPort>,
}

impl TableLightReadPort for TableLightBridge {
    fn light_of(&self, switch_on: SwitchOn, just_told: &[ToldLight]) -> TableLight {
        let table = self.rooms.rooms_table();
        if table.rooms.held().is_empty() {
            return TableLight::AsTold;
        }
        let reached = self.registry.gear_reached_by((switch_on.adapter_id, switch_on.address), just_told);
        let says = if table.rooms.asks_the_schedules() { self.says.schedules_say(0) } else { Vec::new() };
        table.rooms.light_of((&self.registry.room_lamps(), self.night.night().rooms, &says), switch_on, &reached)
    }

    fn outside_the_rooms(&self, adapter_id: u8, address: DaliAddress) -> Option<Vec<ReachedGear>> {
        let table = self.rooms.rooms_table();
        if table.rooms.held().is_empty() {
            return None;
        }
        let reached = self.registry.gear_reached_by((adapter_id, address), &[]);
        table.rooms.left_outside(&self.registry.room_lamps(), adapter_id, &reached)
    }

    fn is_left_at(&self, level: u8, gear: (u8, DaliAddress), just_told: &[ToldLight]) -> bool {
        self.registry.is_left_at(level, gear, just_told)
    }
}

pub(crate) struct LampsInRoomsBridge {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
}

impl LampsInRoomsReadPort for LampsInRoomsBridge {
    fn lamps_in_rooms(&self) -> LampSet {
        let table = self.rooms.rooms_table();
        if table.rooms.held().is_empty() {
            return LampSet::default();
        }
        table.rooms.lamps_in_rooms(&self.lamps.room_lamps())
    }
}

pub(crate) struct RoomSightBridge {
    pub store: Arc<RegistryStore>,
    pub info: Arc<dyn ClusterInfoHttpState>,
}

impl RoomSightReadPort for RoomSightBridge {
    fn sight(&self, channels: &[u8]) -> Sight {
        let mut sight = self.store.room_sight();
        if channels.is_empty() {
            return sight;
        }
        let view = ClusterView::read(self.info.as_ref());
        for number in channels {
            match channel_reading(&view, *number, ReadScope::Reachable).ok().and_then(|reading| reading.on) {
                Some(true) => sight.lit_channels.push(*number),
                Some(false) => {}
                None => sight.unknown_channels.push(*number),
            }
        }
        sight
    }

    fn slowest_fade_ms(&self, lamps: &LampSet) -> u32 {
        self.store.slowest_fade_ms(lamps)
    }

    fn levels(&self, lamps: &LampSet) -> Vec<(RoomLamp, u8)> {
        self.store.lit_levels(lamps)
    }

    fn channel(&self, number: u8) -> Option<ClusterRecordRef> {
        let view = ClusterView::read(self.info.as_ref());
        channel_reading(&view, number, ReadScope::Reachable).ok().map(|reading| reading.record)
    }

    fn is_the_wire_ours(&self) -> bool {
        self.store.application_controller_active() && !self.store.controller_quiescent()
    }
}

pub(crate) struct HomeSun {
    pub schedules: Arc<RegistryStore>,
    pub wall: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
}

impl SunReadPort for HomeSun {
    fn is_down(&self) -> Option<bool> {
        let local = self.wall.local()?;
        Some(dali2rust_hcl_runtime::sun_over_home(self.schedules.as_ref(), local)?.is_down_at(local.minutes_since_midnight))
    }
}

pub(crate) struct RoomSensorsBridge {
    pub rooms: Arc<RoomsStore>,
    pub registry: Arc<RegistryStore>,
}

impl RoomSensorsHttpState for RoomSensorsBridge {
    fn told_last(&self, room: u8) -> Vec<ToldLast> {
        self.rooms.told_last(room)
    }

    fn is_a_topic_of_the_bridge(&self, topic: &str) -> bool {
        dali2rust_mqtt_runtime::is_a_topic_of_the_bridge(&self.registry.home_assistant_settings_view(), topic)
    }

    fn tells_occupancy(&self, sensor: &DaliSensor) -> bool {
        self.registry.input_instance_type(sensor.adapter_id, sensor.short_address, sensor.instance) == Some(instance_type::OCCUPANCY)
    }

    fn knows_where_home_is(&self) -> bool {
        dali2rust_hcl_runtime::knows_where_home_is(self.registry.as_ref())
    }
}

pub(crate) struct ButtonFirmwareBridge {
    updates: Arc<ButtonUpdates>,
    store: Arc<RegistryStore>,
}

fn button_package_dto(info: &PackageInfo) -> ButtonPackageDto {
    ButtonPackageDto {
        id: HexId(info.session),
        version: version_text(info.version),
        image_bytes: info.image_bytes(),
        gtin: gtin_text(info.gtin),
        hardware_from: version_text(info.hardware.first),
        hardware_to: version_text(info.hardware.last),
    }
}

fn gtin_text(gtin: [u8; 6]) -> String {
    gtin.iter().fold(0, |number, byte| number << u8::BITS | u64::from(*byte)).to_string()
}

fn button_update_dto(progress: &Progress) -> ButtonUpdateDto {
    let record = &progress.record;
    let participant = |button: &ButtonProgress| ButtonParticipantDto {
        short_address: button.short_address,
        from_version: button.from_version.map(version_text),
        state: button.state.as_str(),
    };
    ButtonUpdateDto {
        operation_id: record.operation_key.clone(),
        adapter_id: record.adapter_id,
        version: version_text(record.version),
        phase: record.phase.as_str(),
        percent: record.percent(),
        seconds_left: progress.pace.seconds_left(),
        participants: record.buttons.iter().map(participant).collect(),
    }
}

fn upload_refusal(fault: UploadFault) -> UploadRefusal {
    match fault {
        UploadFault::PartsMissing => UploadRefusal::Unfinished(fault.as_str()),
        _ => UploadRefusal::Damaged(fault.as_str()),
    }
}

impl ButtonFirmwareBridge {
    pub(crate) fn new(updates: Arc<ButtonUpdates>, store: Arc<RegistryStore>) -> Self {
        Self { updates, store }
    }

    fn candidate(&self, adapter_id: u8, short_address: u8) -> Option<ButtonCandidateDto> {
        let identity = self.store.input_device_button(adapter_id, short_address)?.identity;
        Some(ButtonCandidateDto {
            adapter_id,
            short_address,
            serial: HexId(identity.serial),
            firmware_version: identity.firmware.map(version_text),
            obstacle: self.obstacle(&identity),
            in_update: self.is_in_the_update(adapter_id, short_address, &identity),
        })
    }

    fn is_in_the_update(&self, adapter_id: u8, short_address: u8, identity: &ButtonIdentity) -> bool {
        let chose = |record: &UpdateRecord| record.adapter_id == adapter_id && record.chose(short_address, identity.serial);
        self.updates.progress().is_some_and(|progress| chose(&progress.record))
    }

    fn obstacle(&self, identity: &ButtonIdentity) -> Option<&'static str> {
        let package = self.updates.package.info()?;
        package.suits(identity).err().map(|misfit| misfit.as_str())
    }
}

impl ButtonFirmwareHttpState for ButtonFirmwareBridge {
    fn button_firmware(&self) -> ButtonFirmwareDto {
        ButtonFirmwareDto {
            package: self.updates.package.info().as_ref().map(button_package_dto),
            update: self.updates.progress().as_ref().map(button_update_dto),
        }
    }

    fn is_updating(&self) -> bool {
        self.updates.unfinished().is_some()
    }

    fn candidates(&self) -> Vec<ButtonCandidateDto> {
        let adapters = 0..self.store.adapter_count();
        let places = adapters.flat_map(|adapter| (0..=MAX_SHORT_ADDRESS).map(move |short| (adapter, short)));
        places.filter_map(|(adapter, short)| self.candidate(adapter, short)).collect()
    }

    fn place_order(&self, order: ButtonUpdateOrder) {
        let buttons = order.buttons.iter().map(|button| (button.short_address, button.serial.0)).collect();
        self.updates.place_order(UpdateOrder { operation_key: order.operation_id, package: order.package.0, buttons });
    }

    fn put_part(&self, part: usize, bytes: &[u8]) -> Result<(), UploadRefusal> {
        self.updates.package.put_part(part, bytes).map_err(upload_refusal)
    }

    fn check_upload(&self, size_bytes: usize, crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
        self.updates.package.seal(size_bytes, crc32).map(|info| button_package_dto(&info)).map_err(upload_refusal)
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::Ordering::Relaxed;
    use std::sync::{Arc, Mutex};

    use super::{
        arbitration_dto, neighbour_source, reads_channels, record_write_block, rules_lamp_reading, stats_readback_dto,
        SliceTransferBridge,
    };
    use dali2rust_views::http::cluster_info_state::ClusterInfoSource;
    use dali2rust_views::http::cluster_info_state::{CLUSTER_BLOCK_UNSETTLED, CLUSTER_NODE_CONTESTED};
    use dali2rust_cluster_runtime::BlockState;
    use dali2rust_cluster_runtime::presence::OwnMode;
    use dali2rust_views::http::config_transfer::ConfigTransferPort;
    use dali2rust_bsp::slice_store_files::InMemorySliceStore;
    use dali2rust_platform::slice_store::{SliceKey, SliceStore};
    use dali2rust_redundancy_runtime::{PulledSlice, ReplicationSink};
    use dali2rust_registry_runtime::{InputDeviceSummary, RegistryStore, StagedSlice};
    use dali2rust_test_support::write_slice;
    use dali2rust_contracts::msg::{ButtonLink, ButtonPresence, HclTargetScope, PowerState};
    use dali2rust_rules_model::{GroupRef, LightTarget};
    use crate::dali::transport::mock::MockDaliTransport;
    use dali2rust_contracts::msg::GroupMembershipAction;
    use dali2rust_dali_runtime::runtime::controller::DaliController;
    use dali2rust_dali_runtime::runtime::executor::program_group_membership;
    use dali2rust_dali_runtime::StdClock;
    use dali2rust_domain::dali::commands::{DaliCommand, StandardCommand};
    use dali2rust_domain::dali::dev103::ButtonEvent;
    use dali2rust_domain::dali::types::DaliAddress;
    use dali2rust_domain::key_actions::{KeyAction, KeyEffect};
    use dali2rust_platform::arbitration::ArbitrationAnswerCounters;
    use dali2rust_platform::dali::DaliWireCounters;

    const SHORT: u8 = 4;
    const GROUP: u8 = 3;
    const ADAPTERS: u8 = 1;

    #[test]
    fn leaving_home_has_a_rule_only_where_one_line_is_all_there_is() {
        let key = super::address(0, SHORT, 1, ButtonEvent::ShortPress.into());
        let leaving = KeyAction { targets: Vec::new(), effect: KeyEffect::AllOff };
        let text = |adapters| super::text_of(&key, ButtonEvent::ShortPress.into(), &leaving, adapters);
        assert!(text(1).is_some_and(|text| text.contains("broadcast.off()")), "{:?}", text(1));
        assert_eq!(text(2), None, "a rule cannot name the second line, and half of the action is another action");
    }

    #[test]
    fn every_stats_cause_reads_its_own_part() {
        let handles = super::RuntimeCounterHandles::default();
        let cluster = Arc::new(super::ClusterCounters::default());
        let parts = [
            &handles.dali_wire.bus_busy_rejected,
            &handles.dali_wire.bus_busy_voided,
            &handles.dali_wire.bus_busy_acquire_deadline,
            &handles.dali_wire.bus_busy_power_down,
            &handles.apply_orchestrator.runs_aborted_ended,
            &handles.apply_orchestrator.runs_aborted_deadline,
            &handles.apply_orchestrator.runs_aborted_closed,
            &handles.operation_tracker.failed_undelivered,
            &handles.operation_tracker.failed_reported,
            &handles.poller.health_probes_refused,
            &handles.poller.health_probes_no_verdict,
            &handles.projector.ignored_nothing_to_project,
            &handles.projector.ignored_unresolved,
            &cluster.commands_overtaken_total,
            &cluster.commands_run_again_total,
        ];
        for (value, part) in (1..).zip(parts) {
            part.store(value, Relaxed);
        }
        let dto = dali2rust_views::http::stats_causes_state::StatsCausesHttpState::stats_causes_dto(
            &super::StatsCausesBridge::new(handles, Arc::clone(&cluster)),
        );
        let (busy, aborted, failed) = (dto.dali_bus_busy, dto.apply_runs_aborted, dto.operations_failed);
        let read = [
            busy.rejected_total,
            busy.voided_total,
            busy.acquire_deadline_total,
            busy.power_down_total,
            aborted.ended_total,
            aborted.deadline_total,
            aborted.closed_total,
            failed.undelivered_total,
            failed.reported_total,
            dto.health_probes.refused_total,
            dto.health_probes.no_verdict_total,
            dto.projector_ignored.nothing_to_project_total,
            dto.projector_ignored.unresolved_total,
            dto.cluster_commands_crossed.overtaken_total,
            dto.cluster_commands_crossed.run_again_total,
        ];
        assert_eq!(read, core::array::from_fn(|index| index as u32 + 1));
    }

    fn cached_lamp(power: PowerState) -> dali2rust_cluster_runtime::lamps::CachedLampView {
        let state = dali2rust_cluster_runtime::frame::LampState {
            lamp: 0,
            power,
            level: Some(0),
            colour: dali2rust_cluster_runtime::frame::LampColour::default(),
            age_ms: None,
            source: None,
            absent: false,
        };
        dali2rust_cluster_runtime::lamps::CachedLampView {
            node: 1,
            adapter: 0,
            lamp: 0,
            mac: [0; 6],
            state: Some(state),
            info: None,
            fresh: true,
        }
    }

    #[test]
    fn a_neighbour_lamp_whose_power_is_unknown_reads_as_unknown_to_the_rules() {
        assert_eq!(rules_lamp_reading(&cached_lamp(PowerState::Unknown)), None);
        assert_eq!(rules_lamp_reading(&cached_lamp(PowerState::Off)).map(|reading| reading.is_on), Some(false));
        assert_eq!(rules_lamp_reading(&cached_lamp(PowerState::On)).map(|reading| reading.is_on), Some(true));
    }

    #[test]
    fn a_linked_group_reads_its_channel_only_while_the_cluster_socket_is_bound() {
        for mode in [OwnMode::Off, OwnMode::NoAddress, OwnMode::BindFailed] {
            assert!(!reads_channels(mode), "{mode:?} hears no neighbour: the group reads its own wire");
        }
        for mode in [OwnMode::Standby, OwnMode::Listening, OwnMode::Waiting, OwnMode::Running] {
            assert!(reads_channels(mode), "{mode:?} hears or will hear the neighbours");
        }
    }

    #[test]
    fn a_set_sent_by_another_board_than_the_one_heard_at_its_number_is_stale() {
        const KEEPER: [u8; 6] = [2, 0, 0, 0, 0, 1];
        const LEAVER: [u8; 6] = [2, 0, 0, 0, 0, 2];
        assert_eq!(neighbour_source(Some(KEEPER), Some(KEEPER)), ClusterInfoSource::Cached);
        assert_eq!(neighbour_source(Some(KEEPER), Some(LEAVER)), ClusterInfoSource::Stale, "the board that left for another number");
        assert_eq!(neighbour_source(Some(KEEPER), None), ClusterInfoSource::Cached);
        assert_eq!(neighbour_source(None, Some(KEEPER)), ClusterInfoSource::Stale);
    }

    #[test]
    fn a_block_settled_for_another_node_number_issues_no_number() {
        assert_eq!(record_write_block(BlockState::Settled, 2, 2), Ok(2));
        assert_eq!(record_write_block(BlockState::Settled, 2, 3), Err(CLUSTER_BLOCK_UNSETTLED));
        assert_eq!(record_write_block(BlockState::Listening, 3, 3), Err(CLUSTER_BLOCK_UNSETTLED));
        assert_eq!(record_write_block(BlockState::Contested, 3, 3), Err(CLUSTER_NODE_CONTESTED));
        assert_eq!(record_write_block(BlockState::Passive, 2, 3), Ok(3));
    }
    const KNOWN_SLICE: &str = "poller_settings";
    const OTHER_KNOWN_SLICE: &str = "hcl_schedules";
    const SLICE_BYTES: [u8; 3] = [1, 2, 3];
    const SLICE_BYTES_CRC32: u32 = 0x55BC_801D;
    const UNKNOWN_SLICE: &str = "no_such_slice";
    const OTHER_WORKFLOW: u64 = 77;

    fn frame(command: StandardCommand) -> u16 {
        let address = DaliAddress::short(SHORT).expect("short address");
        DaliCommand::Standard { address, command }.to_forward_frame().raw()
    }

    fn script_group_add(mock: &MockDaliTransport, readback: u8) {
        let add = frame(StandardCommand::AddToGroup { group: GROUP });
        mock.expect_forward_frame(add);
        mock.expect_forward_frame(add);
        mock.expect_forward_frame_with_backward(frame(StandardCommand::QueryGroups0To7), Some(readback));
        mock.expect_forward_frame_with_backward(frame(StandardCommand::QueryGroups8To15), Some(0));
    }

    #[test]
    fn a_repair_the_group_programme_spends_reaches_program_repairs_total_and_no_other_field() {
        let mock = MockDaliTransport::new();
        script_group_add(&mock, 0);
        script_group_add(&mock, 1 << GROUP);
        let transport = Arc::new(Mutex::new(mock));
        let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
        let wire = Arc::new(DaliWireCounters::default());
        controller.set_wire_counters(Arc::clone(&wire));

        program_group_membership(&mut controller, SHORT, GROUP, GroupMembershipAction::Add)
            .expect("the second drive converges");

        let row = stats_readback_dto(&wire);
        let got = [
            row.readback_groups_corrected_total,
            row.readback_colour_features_corrected_total,
            row.readback_extended_fade_corrected_total,
            row.program_repairs_total,
        ];
        assert_eq!(got, [0, 0, 0, 1]);
        assert_eq!(transport.lock().expect("mock lock").scripted_exchanges_remaining(), 0);
    }

    #[test]
    fn every_arbitration_field_reads_its_own_producer() {
        let supervisor = dali2rust_redundancy_runtime::ArbitrationSupervisorCounters::default();
        supervisor.defended.store(1, Relaxed);
        supervisor.stood_down_worker_stale.store(2, Relaxed);
        let answers = ArbitrationAnswerCounters {
            answered: 3,
            suppressed_lease: 4,
            cell_busy: 5,
            aborted: 6,
            window_closed: 7,
            out_of_window: 8,
        };
        let worker = dali2rust_dali_runtime::DaliWorkerCounters::default();
        worker.arbitration_probe_failed.store(9, Relaxed);
        worker.handover_stand_down_failed.store(10, Relaxed);

        let row = arbitration_dto(&supervisor, answers, &worker);
        let got = [
            row.defended,
            row.worker_stale,
            row.answered,
            row.suppressed,
            row.cell_busy,
            row.aborted,
            row.window_closed,
            row.late,
            row.probe_failed,
            row.handover_incomplete,
        ];
        assert_eq!(got, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    }

    fn seams(slices: Option<Arc<dyn SliceStore>>) -> super::TransferSeams {
        super::TransferSeams { slices, adapter_count: ADAPTERS, persisted: Arc::default() }
    }

    fn sink_over(slices: Option<Arc<dyn SliceStore>>) -> (SliceTransferBridge, Arc<RegistryStore>) {
        let store = Arc::new(RegistryStore::with_adapter_count(ADAPTERS));
        (SliceTransferBridge::new(Arc::clone(&store), seams(slices)), store)
    }

    fn pulled(name: &str) -> PulledSlice {
        PulledSlice { name: name.to_string(), bytes: SLICE_BYTES.to_vec(), over: None }
    }

    fn store_is_free_for_a_stage(store: &RegistryStore) -> bool {
        let probe = StagedSlice { key: SliceKey::PollerSettings, bytes: Vec::new() };
        let free = store.stage_import(OTHER_WORKFLOW, vec![probe]).is_ok();
        store.discard_import(OTHER_WORKFLOW);
        free
    }

    #[test]
    fn a_pulled_set_holding_a_name_accepts_would_refuse_stages_nothing() {
        let slices: Arc<dyn SliceStore> = Arc::new(InMemorySliceStore::new());
        let (sink, store) = sink_over(Some(slices));
        assert!(sink.accepts(KNOWN_SLICE));
        assert!(!sink.accepts(UNKNOWN_SLICE));

        assert!(!sink.stage(vec![pulled(KNOWN_SLICE), pulled(UNKNOWN_SLICE)]));

        assert!(store_is_free_for_a_stage(&store), "the known slice was not staged beside the unknown one");
    }

    #[test]
    fn what_accepts_approves_is_staged_and_holds_the_stage_until_discarded() {
        let slices: Arc<dyn SliceStore> = Arc::new(InMemorySliceStore::new());
        let (sink, store) = sink_over(Some(slices));

        assert!(sink.stage(vec![pulled(KNOWN_SLICE), pulled(OTHER_KNOWN_SLICE)]));
        assert!(!store_is_free_for_a_stage(&store));
        sink.discard_staged();
        assert!(store_is_free_for_a_stage(&store));
    }

    #[test]
    fn a_sink_without_slice_storage_accepts_and_stages_nothing() {
        let (sink, store) = sink_over(None);
        assert!(!sink.accepts(KNOWN_SLICE));
        assert!(sink.local_digests().is_empty());

        assert!(!sink.stage(vec![pulled(KNOWN_SLICE)]));

        assert!(store_is_free_for_a_stage(&store));
    }

    #[test]
    fn an_input_device_summary_keeps_each_field_in_its_own_place() {
        let answers = |link| ButtonPresence { link, paused_by: None, fallback_armed: None, controllers_group: None };
        let summary = InputDeviceSummary {
            adapter_id: 1,
            device_capabilities: Some(2),
            device_status: Some(3),
            version_number: Some(4),
            short_address: 5,
            name: Some("hall".to_string()),
            present: true,
            instance_count: 6,
            first_instance_type: Some(7),
            ha_expose: false,
            ha_on_cluster: true,
            last_seen_ms: Some(8),
            last_event_at_ms: Some(9),
            button: Some(answers(Some(ButtonLink::NotAnswering))),
        };
        let unwatched = super::summary_dto(InputDeviceSummary { button: Some(answers(None)), ..summary.clone() });
        assert_eq!((unwatched.product, unwatched.link), (Some("db4b"), None));
        let panel = super::summary_dto(InputDeviceSummary { button: None, ..summary.clone() });
        assert_eq!((panel.product, panel.link), (None, None));
        let dto = super::summary_dto(summary);
        assert_eq!((dto.product, dto.link), (Some("db4b"), Some("not_answering")));
        assert_eq!((dto.adapter_id, dto.short_address, dto.instance_count), (1, 5, 6));
        assert_eq!((dto.present, dto.ha_expose, dto.first_instance_type), (true, false, Some(7)));
        assert_eq!((dto.last_seen_ms, dto.last_event_at_ms), (Some(8), Some(9)));
        assert_eq!(dto.name.as_deref(), Some("hall"));
        assert_eq!(dto.ha_device, "cluster");
    }

    #[test]
    fn the_replication_digests_are_the_manifest_the_transfer_port_serves() {
        let backing = Arc::new(InMemorySliceStore::new());
        write_slice(&*backing, SliceKey::PollerSettings, &SLICE_BYTES);
        let slices: Arc<dyn SliceStore> = backing;
        let (sink, store) = sink_over(Some(Arc::clone(&slices)));
        let transfer = SliceTransferBridge::new(store, seams(Some(slices)));

        let digests = sink.local_digests();
        let served = transfer.slice_manifest();
        let digest_of = |name: &str| digests.iter().find(|d| d.name == name).map(|d| (d.bytes, d.crc32));
        let served_of = |name: &str| served.iter().find(|row| row.name == name).map(|row| (row.bytes, row.crc32));

        let written = Some((Some(SLICE_BYTES.len()), SLICE_BYTES_CRC32));
        assert_eq!(served_of(KNOWN_SLICE), written, "the port serves the written length and its CRC-32");
        assert_eq!(digest_of(KNOWN_SLICE), written, "the digest names the same written slice");
        let never_written = Some((None, 0));
        assert_eq!(served_of(OTHER_KNOWN_SLICE), never_written, "a slice never written has no bytes");
        assert_eq!(digest_of(OTHER_KNOWN_SLICE), never_written, "and no digest of bytes");
        assert_eq!((served_of(UNKNOWN_SLICE), digest_of(UNKNOWN_SLICE)), (None, None));
    }

    #[test]
    fn a_held_broadcast_and_group_zero_reach_the_rules_world_as_different_targets() {
        let key = |scope, group_id| dali2rust_hcl_runtime::TargetKey { adapter_id: 1, scope, group_id };
        assert_eq!(
            super::rules_hcl_target(key(HclTargetScope::Broadcast, 0)),
            LightTarget::Broadcast { adapter_id: 1 }
        );
        assert_eq!(
            super::rules_hcl_target(key(HclTargetScope::Group, 0)),
            LightTarget::Group(GroupRef { adapter_id: 1, id: 0 })
        );
        assert_eq!(
            super::rules_hcl_target(key(HclTargetScope::Group, 9)),
            LightTarget::Group(GroupRef { adapter_id: 1, id: 9 })
        );
    }
}
