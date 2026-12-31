use std::sync::Arc;

use dali2rust_api::confirmation_bridge::PendingConfirmationSlots;
use dali2rust_api::http::app::{AppBuilder, RouteKey};
use dali2rust_api::http::dispatcher::{ApiBusContext, CorrelationIdAllocator};
use dali2rust_api::http::handlers::night::{NightHandler, NightRoute};
use dali2rust_api::http::handlers::room_fade::{RoomFadeHandler, RoomFadeRoute};
use dali2rust_api::http::handlers::rooms::{RoomsHandler, RoomsRoute};
use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::adapters::{
    AdapterGetHandler, AdapterPatchHandler, AdaptersListHandler,
};
use dali2rust_api::http::handlers::controller::ControllerSummaryHandler;
use dali2rust_api::http::handlers::groups::{
    GroupApplyHandler, GroupGetHandler, GroupMembershipMatrixGetHandler,
    GroupMembershipMatrixWriteHandler, GroupPatchHandler,
    GroupTargetStateHandler, GroupsListHandler,
};
use dali2rust_api::http::handlers::hcl::{
    HclScheduleCreateHandler, HclScheduleDeleteHandler, HclScheduleDetailHandler,
    HclScheduleListHandler, HclSchedulePatchHandler,
};
use dali2rust_api::http::handlers::hcl_override::{HclHoldsGetHandler, HclOverrideDeleteHandler, HclOverrideGetHandler};
use dali2rust_api::http::handlers::json_command::{
    DaliCommandMapper, JsonCommandHandler, LevelMapper, RawMapper,
};
use dali2rust_api::http::handlers::operations::{OperationGetHandler, OperationsListHandler};
use dali2rust_api::http::handlers::commissioning::{
    CommissioningAddressChangeHandler, CommissioningIdentifyHandler, CommissioningReplacementHandler,
    CommissioningStepHandler,
};
use dali2rust_api::http::handlers::master_switches::{MasterSwitchesHandler, MasterSwitchesRoute};
use dali2rust_api::http::handlers::memory_luminaire::PhysicalDeviceMemoryLuminaireHandler;
use dali2rust_api::http::handlers::physical_devices::{
    AdapterDiscoveryRunsHandler, PhysicalDeviceAttributeReadsHandler,
    PhysicalDeviceAttributesHandler, PhysicalDeviceDeleteHandler, PhysicalDeviceGetHandler, PhysicalDeviceMemoryBanksHandler,
    PhysicalDevicePatchHandler, PhysicalDeviceTargetStateHandler,
    PhysicalDeviceWriteAttributesHandler, PhysicalDevicesListHandler,
};
use dali2rust_api::http::handlers::settings_home_assistant::{
    HomeAssistantDiscoveryPublishHandler, HomeAssistantSettingsGetHandler,
    HomeAssistantSettingsPatchHandler,
};
use dali2rust_api::http::handlers::config_transfer::{
    ConfigManifestHandler, ConfigSliceHandler,
};
use dali2rust_api::http::handlers::policies::{
    PoliciesApplyHandler, PoliciesGetHandler, PoliciesPatchHandler,
};
use dali2rust_api::http::handlers::redundancy::{
    RedundancyConfigChangedHandler, RedundancyGetHandler, RedundancySwitchoverHandler,
};
use dali2rust_api::http::handlers::settings_dali::{
    DaliSettingsGetHandler, DaliSettingsPatchHandler,
};
use dali2rust_api::http::handlers::cluster::{ClusterSettingsGetHandler, ClusterSettingsPatchHandler};
use dali2rust_views::http::cluster_status_state::ClusterStatusHttpState;
use dali2rust_views::http::redundancy_state::RedundancyHttpState;
use dali2rust_views::http::rooms_state::RoomsHttpState;
use dali2rust_api::http::handlers::cluster_status::{ClusterNodeForgetHandler, ClusterStatusGetHandler};
use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_views::http::cluster_info_state::ClusterInfoHttpState;
use dali2rust_api::http::handlers::button_firmware::{
    ButtonFirmwareButtonsHandler, ButtonFirmwareGetHandler, ButtonPackageHandler, ButtonPackagePartHandler, ButtonUpdateHandler,
};
use dali2rust_api::http::handlers::operations::OperationCancelHandler;
use dali2rust_views::http::button_firmware_state::ButtonFirmwareHttpState;
use dali2rust_views::http::cluster_inputs_state::ClusterInputsHttpState;
use dali2rust_api::http::handlers::cluster_commands::{ClusterCommandDeps, ClusterCommandHandler, ClusterCommandRoute};
use dali2rust_api::http::handlers::cluster_info::{
    ClusterInfoGetHandler, ClusterInputsHandler, ClusterNodeInputsHandler, ClusterNodePartsHandler,
};
use dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState;
use dali2rust_api::http::handlers::cluster_lamp_commands::ClusterLampTargetStateHandler;
use dali2rust_api::http::handlers::cluster_lamps::{ClusterLampsHandler, ClusterLampsRoute};
use dali2rust_api::http::handlers::cluster_part_relay::ClusterNodePartWriteHandler;
use dali2rust_api::http::handlers::cluster_parts::{ClusterPartDeps, ClusterPartHandler, ClusterPartRoute};
use dali2rust_api::http::handlers::cluster_relay::ClusterRelayDeps;
use dali2rust_api::http::handlers::channel_group_guard::{ChannelGroupGuard, GuardedGroupRoute};
use dali2rust_api::http::handlers::cluster_channel_lamps::{
    ClusterChannelLampsDeps, ClusterChannelLampsHandler, ClusterNodeChannelLampsHandler,
};
use dali2rust_api::http::handlers::cluster_group_map::ClusterNodeGroupMapHandler;
use dali2rust_api::http::handlers::cluster_records::{
    ClusterRecordDeps, ClusterRecordHandler, ClusterRecordRoute,
};
use dali2rust_api::http::handlers::settings_display::{
    DisplaySettingsGetHandler, DisplaySettingsPatchHandler,
};
use dali2rust_api::http::handlers::settings_redundancy::{
    RedundancySettingsGetHandler, RedundancySettingsPatchHandler,
};
use dali2rust_api::http::handlers::settings_poller::{
    PollerSettingsGetHandler, PollerSettingsPatchHandler,
};
use dali2rust_api::http::handlers::static_assets::{StaticAsset, StaticAssetHandler};
use dali2rust_api::http::handlers::scenes::{
    SceneApplyHandler, SceneGetHandler, SceneMatrixGetHandler, SceneMatrixWriteHandler,
    ScenePatchHandler, SceneRecallHandler, ScenesListHandler,
};
use dali2rust_api::http::handlers::virtual_lamps::{
    VirtualLampBindingDeleteHandler, VirtualLampBindingPutHandler, VirtualLampDeleteHandler,
    VirtualLampGetHandler,
    VirtualLampPatchHandler, VirtualLampTargetStateHandler, VirtualLampsListHandler,
};
use dali2rust_api::http::router::Router;
use dali2rust_views::http::stats_state::StatsHttpState;
use dali2rust_bus::{BusConfig, BusId, BusPublisher};
use dali2rust_domain::registry::{HclHoldsPort, HclOverrideReadPort, OperationReadPort};
use dali2rust_domain::rooms::RoomFadeReadPort;
use dali2rust_operations_runtime::OperationTrackerHttpRead;
use dali2rust_platform::clock::Uptime;

use super::http_bridges::{ClusterHttpPorts, RegistryHttpPorts};
use dali2rust_api::http::handlers::input_device_keys::{InputDeviceKeysHandler, InputDeviceKeysRoute};
use dali2rust_views::http::key_actions::KeyActionsHttpState;
use dali2rust_api::http::handlers::input_devices::{
    ButtonResource, InputDeviceAction, InputDeviceActionHandler, InputDeviceBus, InputDeviceButtonGetHandler, InputDeviceGetHandler,
    InputDeviceListHandler,
};
use dali2rust_api::http::handlers::rules::{
    RulesAction, RulesConfirmation, RulesHandler, RulesHandlerShared,
};
use dali2rust_api::http::handlers::firmware::{FirmwareGetHandler, FirmwareUpdateHandler};

pub(crate) struct ReadModelPorts {
    pub diagnostics: Arc<dyn dali2rust_views::http::diagnostics_state::DiagnosticsHttpState>,
    pub stats: Arc<dyn StatsHttpState>,
    pub stats_causes: Arc<dyn dali2rust_views::http::stats_causes_state::StatsCausesHttpState>,
    pub redundancy: Arc<dyn dali2rust_views::http::redundancy_state::RedundancyHttpState>,
    pub health: Arc<dyn dali2rust_views::http::health_state::HealthHttpState>,
    pub firmware: Arc<dyn dali2rust_views::http::firmware_state::FirmwareHttpState>,
    pub cluster: Arc<dyn dali2rust_views::http::cluster_status_state::ClusterStatusHttpState>,
    pub cluster_info: Arc<dyn ClusterInfoHttpState>,
    pub cluster_lamps: Arc<dyn ClusterLampsHttpState>,
    pub cluster_inputs: Arc<dyn ClusterInputsHttpState>,
    pub button_firmware: Arc<dyn ButtonFirmwareHttpState>,
    pub cluster_relay: Arc<dyn dali2rust_domain::cluster_relay::ClusterRelayPort>,
    pub uptime: Uptime,
}

pub(crate) struct HttpBusDispatch {
    pub publisher: BusPublisher,
    pub slots: Arc<PendingConfirmationSlots>,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub bus_id: BusId,
    pub confirmation_timeout_ms: u64,
}

impl HttpBusDispatch {
    pub(crate) fn for_bus(bus_config: BusConfig, bus_id: BusId, publisher: BusPublisher) -> Self {
        Self {
            publisher,
            slots: Arc::new(PendingConfirmationSlots::with_capacity(
                bus_config.confirmation_slots,
            )),
            correlation: Arc::new(CorrelationIdAllocator::new()),
            bus_id,
            confirmation_timeout_ms: bus_config.confirmation_timeout_ms,
        }
    }
}

type MutationCtor<S, W, H> = fn(
    BusPublisher,
    Arc<PendingConfirmationSlots>,
    Arc<CorrelationIdAllocator>,
    Arc<S>,
    Arc<W>,
    BusId,
    u64,
) -> H;

type TargetStateCtor<S, H> = fn(
    BusPublisher,
    Arc<PendingConfirmationSlots>,
    Arc<CorrelationIdAllocator>,
    Arc<S>,
    BusId,
    u64,
) -> H;

type ApplyCtor<S, H> =
    fn(BusPublisher, Arc<CorrelationIdAllocator>, Arc<S>, Arc<dyn OperationReadPort>, BusId) -> H;

fn mutation<S: ?Sized, W: ?Sized, H: ApiHandler + 'static>(
    bus: &HttpBusDispatch,
    state: &Arc<S>,
    watch: &Arc<W>,
    make: MutationCtor<S, W, H>,
) -> Box<dyn ApiHandler> {
    Box::new(make(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(state),
        Arc::clone(watch),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    ))
}

type ConfigWriteCtor<S, H> = fn(BusPublisher, Arc<CorrelationIdAllocator>, Arc<S>, BusId) -> H;

fn config_write<S: ?Sized, H: ApiHandler + 'static>(
    bus: &HttpBusDispatch,
    state: &Arc<S>,
    make: ConfigWriteCtor<S, H>,
) -> Box<dyn ApiHandler> {
    Box::new(make(
        bus.publisher.clone(),
        Arc::clone(&bus.correlation),
        Arc::clone(state),
        bus.bus_id,
    ))
}

type MutationWithWallCtor<S, W, H> = fn(
    BusPublisher,
    Arc<PendingConfirmationSlots>,
    Arc<CorrelationIdAllocator>,
    Arc<S>,
    Arc<W>,
    Arc<dyn dali2rust_platform::clock::UnixTimeMs>,
    BusId,
    u64,
) -> H;

fn mutation_with_wall<S: ?Sized, W: ?Sized, H: ApiHandler + 'static>(
    bus: &HttpBusDispatch,
    state: &Arc<S>,
    watch: &Arc<W>,
    wall: &Arc<dyn dali2rust_platform::clock::UnixTimeMs>,
    make: MutationWithWallCtor<S, W, H>,
) -> Box<dyn ApiHandler> {
    Box::new(make(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(state),
        Arc::clone(watch),
        Arc::clone(wall),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    ))
}

fn target_state<S: ?Sized, H: ApiHandler + 'static>(
    bus: &HttpBusDispatch,
    state: &Arc<S>,
    make: TargetStateCtor<S, H>,
) -> Box<dyn ApiHandler> {
    Box::new(make(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(state),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    ))
}

type TargetStateWithWallCtor<S, H> = fn(
    BusPublisher,
    Arc<PendingConfirmationSlots>,
    Arc<CorrelationIdAllocator>,
    Arc<S>,
    Arc<dyn dali2rust_platform::clock::UnixTimeMs>,
    BusId,
    u64,
) -> H;

fn target_state_with_wall<S: ?Sized, H: ApiHandler + 'static>(
    bus: &HttpBusDispatch,
    state: &Arc<S>,
    wall: &Arc<dyn dali2rust_platform::clock::UnixTimeMs>,
    make: TargetStateWithWallCtor<S, H>,
) -> Box<dyn ApiHandler> {
    Box::new(make(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(state),
        Arc::clone(wall),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    ))
}

fn apply<S: ?Sized, H: ApiHandler + 'static>(
    bus: &HttpBusDispatch,
    state: &Arc<S>,
    op_read: &Arc<dyn OperationReadPort>,
    make: ApplyCtor<S, H>,
) -> Box<dyn ApiHandler> {
    Box::new(make(
        bus.publisher.clone(),
        Arc::clone(&bus.correlation),
        Arc::clone(state),
        Arc::clone(op_read),
        bus.bus_id,
    ))
}

fn read<S: ?Sized, H: ApiHandler + 'static>(
    state: &Arc<S>,
    make: fn(Arc<S>) -> H,
) -> Box<dyn ApiHandler> {
    Box::new(make(Arc::clone(state)))
}

pub(super) struct RouterParts {
    pub(super) version: &'static str,
    pub(super) adapter_count: u8,
    pub(super) web_assets: &'static [StaticAsset],
    pub(super) dispatch: HttpBusDispatch,
    pub(super) registry_http: RegistryHttpPorts,
    pub(super) wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    pub(super) persist_timezone: dali2rust_api::http::handlers::time::TimezonePersist,
    pub(super) read_models: ReadModelPorts,
    pub(super) controller_summary:
        Arc<dyn dali2rust_api::http::handlers::controller::ControllerSummarySource>,
    pub(super) rules: RulesHttpDeps,
    pub(super) rooms: RoomsHttpState,
    pub(super) room_fade: Arc<dyn RoomFadeReadPort>,
}

pub(super) fn build_app_router(
    parts: RouterParts,
    op_read: Arc<dyn OperationReadPort>,
    hcl_ledger: Arc<dali2rust_hcl_runtime::HclOverrideLedgerRead>,
) -> Router {
    let (bus, registry, adapter_count) = (&parts.dispatch, &parts.registry_http, parts.adapter_count);
    let redundancy_read = Arc::clone(&parts.read_models.redundancy);
    let cluster_info = Arc::clone(&parts.read_models.cluster_info);
    let cluster_lamps = Arc::clone(&parts.read_models.cluster_lamps);
    let presence = Arc::clone(&parts.read_models.cluster);
    let relay = relay_deps(bus, Arc::clone(&parts.read_models.cluster_relay), &op_read);
    let uptime = parts.read_models.uptime.clone();
    let button_firmware = Arc::clone(&parts.read_models.button_firmware);
    let base = AppBuilder::new(Arc::clone(&parts.read_models.health))
        .with_role_port(Arc::clone(&registry.role_port));
    let builder = wire_read_models(base, parts.read_models, bus);
    let summary = parts.controller_summary;
    let builder = wire_controller_and_adapters(builder, parts.version, adapter_count, bus, registry, uptime, summary);
    let builder = wire_dali_command_handlers(builder, bus);
    let builder = wire_operations(builder, bus, &op_read);
    let builder = wire_button_firmware(builder, bus, &button_firmware, &op_read);
    let builder = wire_physical_devices(builder, adapter_count, bus, registry, &op_read);
    let builder = wire_commissioning(builder, adapter_count, bus, registry, &op_read);
    let builder = wire_applies(builder, bus, registry, &op_read);
    let builder = wire_hcl(builder, bus, registry, &hcl_ledger, &op_read);
    let builder = wire_input_devices(builder, bus, registry, &op_read);
    let builder = wire_input_device_keys(builder, bus, registry, &parts.rules.keys);
    let builder = wire_rules(builder, bus, &parts.rules);
    let builder = wire_night(wire_rooms(builder, bus, &parts.rooms), bus, &parts.rooms);
    let builder = wire_master_switches(builder, bus, &parts.rooms);
    let builder = wire_room_fade(builder, bus, (&parts.rooms, &parts.room_fade), &op_read);
    let builder = wire_settings_and_lamps(builder, bus, registry, (&redundancy_read, &presence));
    let builder = wire_cluster_records(builder, bus, &registry.cluster, (&cluster_info, &relay, &cluster_lamps));
    let builder = wire_cluster_lamp_commands(builder, bus, registry, (&cluster_info, &cluster_lamps));
    let builder = wire_time(builder, parts.wall_clock, parts.persist_timezone);
    wire_web_ui(builder, parts.web_assets).build()
}

#[inline(never)]
fn wire_time(
    builder: AppBuilder,
    wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    persist_timezone: dali2rust_api::http::handlers::time::TimezonePersist,
) -> AppBuilder {
    builder
        .with_handler(
            RouteKey::Time,
            Box::new(dali2rust_api::http::handlers::TimeHandler::new(
                Arc::clone(&wall_clock),
                Arc::clone(&persist_timezone),
            )),
        )
        .with_handler(
            RouteKey::TimeSet,
            Box::new(dali2rust_api::http::handlers::TimeHandler::new(
                wall_clock,
                persist_timezone,
            )),
        )
}

#[inline(never)]
fn wire_read_models(
    builder: AppBuilder,
    read_models: ReadModelPorts,
    bus: &HttpBusDispatch,
) -> AppBuilder {
    let builder = wire_firmware(builder, bus, &read_models.firmware);
    let builder = wire_cluster_status(builder, bus, &read_models.cluster);
    let builder = wire_cluster_info(builder, bus, &read_models.cluster_info);
    let builder = wire_cluster_lamps(builder, &read_models.cluster_lamps);
    let builder = builder.with_handler(RouteKey::ClusterNodeInputsList, read(&read_models.cluster_inputs, ClusterNodeInputsHandler::new));
    let builder = builder.with_handler(RouteKey::ClusterInputsList, read(&read_models.cluster_inputs, ClusterInputsHandler::new));
    builder
        .with_handler(
            RouteKey::Diagnostics,
            Box::new(
                dali2rust_api::http::handlers::diagnostics::DiagnosticsHandler::new(
                    read_models.diagnostics,
                ),
            ),
        )
        .with_handler(
            RouteKey::Stats,
            Box::new(dali2rust_api::http::handlers::stats::StatsHandler::new(
                read_models.stats,
            )),
        )
        .with_handler(
            RouteKey::StatsCauses,
            Box::new(dali2rust_api::http::handlers::stats::StatsCausesHandler::new(
                read_models.stats_causes,
            )),
        )
}

#[inline(never)]
fn wire_controller_and_adapters(
    builder: AppBuilder,
    version: &'static str,
    adapter_count: u8,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    uptime: Uptime,
    controller_summary: Arc<dyn dali2rust_api::http::handlers::controller::ControllerSummarySource>,
) -> AppBuilder {
    builder
        .with_handler(
            RouteKey::Controller,
            Box::new(ControllerSummaryHandler::new(
                version,
                adapter_count,
                uptime,
                controller_summary,
            )),
        )
        .with_handler(RouteKey::AdaptersList, read(&registry.adapter_state, AdaptersListHandler::new))
        .with_handler(RouteKey::AdapterGet, read(&registry.adapter_state, AdapterGetHandler::new))
        .with_handler(RouteKey::AdapterPatch, Box::new(AdapterPatchHandler::new(
            bus.publisher.clone(),
            Arc::clone(&bus.slots),
            Arc::clone(&bus.correlation),
            Arc::clone(&registry.adapter_state),
            Arc::clone(&registry.adapter_apply_watch),
            bus.bus_id,
            bus.confirmation_timeout_ms,
        )))
}

#[inline(never)]
fn wire_dali_command_handlers(builder: AppBuilder, bus: &HttpBusDispatch) -> AppBuilder {
    let args = (
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    );
    builder
        .with_handler(RouteKey::DaliCommand, Box::new(JsonCommandHandler::<DaliCommandMapper>::new(
            args.0.clone(),
            args.1.clone(),
            args.2.clone(),
            args.3,
            args.4,
        )))
        .with_handler(RouteKey::DaliLevel, Box::new(JsonCommandHandler::<LevelMapper>::new(
            args.0.clone(),
            args.1.clone(),
            args.2.clone(),
            args.3,
            args.4,
        )))
        .with_handler(RouteKey::DaliRaw, Box::new(JsonCommandHandler::<RawMapper>::new(
            args.0, args.1, args.2, args.3, args.4,
        )))
}

#[inline(never)]
fn wire_operations(builder: AppBuilder, bus: &HttpBusDispatch, op_read: &Arc<dyn OperationReadPort>) -> AppBuilder {
    let cancel = OperationCancelHandler::new(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(op_read),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    );
    builder
        .with_handler(RouteKey::OperationCancel, Box::new(cancel))
        .with_handler(RouteKey::OperationGet, read(op_read, OperationGetHandler::new))
        .with_handler(RouteKey::OperationsList, read(op_read, OperationsListHandler::new))
}

fn wire_physical_device_reads(
    builder: AppBuilder,
    registry: &RegistryHttpPorts,
    wall: &Arc<dyn dali2rust_platform::clock::UnixTimeMs>,
) -> AppBuilder {
    builder
        .with_handler(
            RouteKey::PhysicalDevicesList,
            Box::new(PhysicalDevicesListHandler::new(
                Arc::clone(&registry.physical_state),
                Arc::clone(wall),
            )),
        )
        .with_handler(
            RouteKey::PhysicalDeviceGet,
            Box::new(PhysicalDeviceGetHandler::new(
                Arc::clone(&registry.physical_state),
                Arc::clone(wall),
            )),
        )
        .with_handler(
            RouteKey::PhysicalDeviceAttributes,
            Box::new(PhysicalDeviceAttributesHandler::new(
                Arc::clone(&registry.physical_state),
                Arc::clone(wall),
            )),
        )
        .with_handler(
            RouteKey::PhysicalDeviceMemoryBanks,
            Box::new(PhysicalDeviceMemoryBanksHandler::new(
                Arc::clone(&registry.physical_state),
                Arc::clone(wall),
            )),
        )
}

#[inline(never)]
fn wire_physical_devices(
    builder: AppBuilder,
    adapter_count: u8,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let wall: Arc<dyn dali2rust_platform::clock::UnixTimeMs> =
        Arc::new(dali2rust_bsp::unix_clock::StdUnixTimeMs);
    let builder = wire_physical_device_reads(builder, registry, &wall)
        .with_handler(
            RouteKey::PhysicalDevicePatch,
            mutation_with_wall(bus, &registry.physical_state, &registry.pd_apply_watch, &wall, PhysicalDevicePatchHandler::new),
        )
        .with_handler(
            RouteKey::PhysicalDeviceDelete,
            mutation(bus, &registry.physical_state, &registry.pd_apply_watch, PhysicalDeviceDeleteHandler::new),
        )
        .with_handler(
            RouteKey::PhysicalDeviceTargetState,
            target_state_with_wall(bus, &registry.physical_state, &wall, PhysicalDeviceTargetStateHandler::new),
        );
    wire_physical_device_diagnostics(builder, adapter_count, bus, registry, op_read)
}

#[inline(never)]
fn wire_commissioning(
    builder: AppBuilder,
    adapter_count: u8,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let builder = wire_commissioning_operations(builder, bus, registry, op_read);
    wire_commissioning_expert(builder, adapter_count, bus, op_read)
}

#[inline(never)]
fn wire_commissioning_operations(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    builder
        .with_handler(
            RouteKey::CommissioningIdentify,
            Box::new(CommissioningIdentifyHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
                Arc::clone(&registry.physical_state),
                Arc::clone(op_read),
            )),
        )
        .with_handler(
            RouteKey::CommissioningAddressChanges,
            Box::new(CommissioningAddressChangeHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
                Arc::clone(&registry.physical_state),
                Arc::clone(op_read),
            )),
        )
        .with_handler(
            RouteKey::CommissioningReplacements,
            Box::new(CommissioningReplacementHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
                Arc::clone(&registry.vl_state),
                Arc::clone(op_read),
            )),
        )
}

#[inline(never)]
fn wire_commissioning_expert(
    builder: AppBuilder,
    adapter_count: u8,
    bus: &HttpBusDispatch,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    builder.with_handler(
        RouteKey::CommissioningSteps,
        Box::new(CommissioningStepHandler::new(
            bus.publisher.clone(),
            Arc::clone(&bus.slots),
            Arc::clone(&bus.correlation),
            bus.bus_id,
            adapter_count,
            Arc::clone(op_read),
            bus.confirmation_timeout_ms,
        )),
    )
}

#[inline(never)]
fn wire_physical_device_diagnostics(
    builder: AppBuilder,
    adapter_count: u8,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    builder
        .with_handler(RouteKey::PhysicalDeviceWriteAttrs, Box::new(
            PhysicalDeviceWriteAttributesHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
                Arc::clone(&registry.physical_state),
            ),
        ))
        .with_handler(RouteKey::PhysicalDeviceLuminaireWrite, Box::new(
            PhysicalDeviceMemoryLuminaireHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
                Arc::clone(&registry.physical_state),
            ),
        ))
        .with_handler(RouteKey::AdapterDiscoveryRuns, Box::new(AdapterDiscoveryRunsHandler::new(
            bus.publisher.clone(),
            Arc::clone(&bus.correlation),
            bus.bus_id,
            adapter_count,
            Arc::clone(op_read),
        )))
        .with_handler(RouteKey::PhysicalDeviceAttributeReads, Box::new(
            PhysicalDeviceAttributeReadsHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
                Arc::clone(&registry.physical_state),
            ),
        ))
}

#[inline(never)]
fn wire_virtual_lamps(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
) -> AppBuilder {
    builder
        .with_handler(RouteKey::VirtualLampsList, read(&registry.vl_state, VirtualLampsListHandler::new))
        .with_handler(RouteKey::VirtualLampGet, read(&registry.vl_state, VirtualLampGetHandler::new))
        .with_handler(
            RouteKey::VirtualLampPatch,
            mutation(bus, &registry.vl_state, &registry.vl_patch_watch, VirtualLampPatchHandler::new),
        )
        .with_handler(
            RouteKey::VirtualLampBindingPut,
            mutation(bus, &registry.vl_state, &registry.vl_binding_watch, VirtualLampBindingPutHandler::new),
        )
        .with_handler(
            RouteKey::VirtualLampBindingDelete,
            mutation(bus, &registry.vl_state, &registry.vl_binding_watch, VirtualLampBindingDeleteHandler::new),
        )
        .with_handler(
            RouteKey::VirtualLampDelete,
            mutation(bus, &registry.vl_state, &registry.vl_patch_watch, VirtualLampDeleteHandler::new),
        )
        .with_handler(
            RouteKey::VirtualLampTargetState,
            target_state(bus, &registry.vl_state, VirtualLampTargetStateHandler::new),
        )
}

const PATCH_ROWS: GuardedGroupRoute = GuardedGroupRoute::Matrix { full_replace: false };
const PUT_ROWS: GuardedGroupRoute = GuardedGroupRoute::Matrix { full_replace: true };

#[inline(never)]
fn wire_groups(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let state = &registry.group_state;
    let channel_groups = &registry.cluster.channel_groups;
    let guard = |route, inner| -> Box<dyn ApiHandler> { Box::new(ChannelGroupGuard::new(Arc::clone(channel_groups), inner, route)) };
    builder
        .with_handler(RouteKey::GroupsList, read(state, GroupsListHandler::new))
        .with_handler(RouteKey::GroupGet, read(state, GroupGetHandler::new))
        .with_handler(RouteKey::GroupPatch, guard(GuardedGroupRoute::Name, mutation(bus, state, &registry.group_metadata_watch, GroupPatchHandler::new)))
        .with_handler(RouteKey::GroupMembershipMatrixGet, read(state, GroupMembershipMatrixGetHandler::new))
        .with_handler(RouteKey::GroupMembershipMatrixPatch, guard(PATCH_ROWS, config_write(bus, state, GroupMembershipMatrixWriteHandler::patch)))
        .with_handler(RouteKey::GroupMembershipMatrixPut, guard(PUT_ROWS, config_write(bus, state, GroupMembershipMatrixWriteHandler::put)))
        .with_handler(RouteKey::GroupApply, apply(bus, state, op_read, GroupApplyHandler::new))
        .with_handler(RouteKey::GroupTargetState, target_state(bus, state, GroupTargetStateHandler::new))
}

#[inline(never)]
fn wire_scenes(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let state = &registry.scene_state;
    builder
        .with_handler(RouteKey::ScenesList, read(state, ScenesListHandler::new))
        .with_handler(RouteKey::SceneGet, read(state, SceneGetHandler::new))
        .with_handler(RouteKey::ScenePatch, mutation(bus, state, &registry.scene_metadata_watch, ScenePatchHandler::new))
        .with_handler(RouteKey::SceneMatrixGet, read(state, SceneMatrixGetHandler::new))
        .with_handler(RouteKey::SceneMatrixPatch, config_write(bus, state, SceneMatrixWriteHandler::patch))
        .with_handler(RouteKey::SceneMatrixPut, config_write(bus, state, SceneMatrixWriteHandler::put))
        .with_handler(RouteKey::SceneApply, apply(bus, state, op_read, SceneApplyHandler::new))
        .with_handler(RouteKey::SceneRecall, target_state(bus, state, SceneRecallHandler::new))
}

fn api_bus_context(bus: &HttpBusDispatch) -> ApiBusContext {
    ApiBusContext {
        publisher: bus.publisher.clone(),
        slots: Arc::clone(&bus.slots),
        correlation: Arc::clone(&bus.correlation),
        bus_id: bus.bus_id,
        timeout_ms: bus.confirmation_timeout_ms,
    }
}

const ROOMS_ROUTES: [(RouteKey, RoomsRoute); 7] = [
    (RouteKey::RoomsList, RoomsRoute::List),
    (RouteKey::RoomCreate, RoomsRoute::Create),
    (RouteKey::RoomGet, RoomsRoute::Get),
    (RouteKey::RoomPut, RoomsRoute::Put),
    (RouteKey::RoomDelete, RoomsRoute::Delete),
    (RouteKey::RoomKeyChoicePut, RoomsRoute::KeyChoiceBegin),
    (RouteKey::RoomKeyChoiceDelete, RoomsRoute::KeyChoiceEnd),
];

const NIGHT_ROUTES: [(RouteKey, NightRoute); 5] = [
    (RouteKey::NightGet, NightRoute::Get),
    (RouteKey::NightPut, NightRoute::Put),
    (RouteKey::NightBegin, NightRoute::Begin),
    (RouteKey::NightEnd, NightRoute::End),
    (RouteKey::RedundancyNight, NightRoute::ForThePeer),
];

const MASTER_SWITCHES_ROUTES: [(RouteKey, MasterSwitchesRoute); 6] = [
    (RouteKey::MasterSwitchesList, MasterSwitchesRoute::List),
    (RouteKey::MasterSwitchCreate, MasterSwitchesRoute::Create),
    (RouteKey::MasterSwitchGet, MasterSwitchesRoute::Get),
    (RouteKey::MasterSwitchPut, MasterSwitchesRoute::Put),
    (RouteKey::MasterSwitchDelete, MasterSwitchesRoute::Delete),
    (RouteKey::MasterSwitchTurn, MasterSwitchesRoute::Turn),
];

#[inline(never)]
fn wire_master_switches(builder: AppBuilder, bus: &HttpBusDispatch, state: &RoomsHttpState) -> AppBuilder {
    let handler = |route| Box::new(MasterSwitchesHandler::new(api_bus_context(bus), state.clone(), route));
    MASTER_SWITCHES_ROUTES.iter().fold(builder, |builder, (key, route)| builder.with_handler(*key, handler(*route)))
}

#[inline(never)]
fn wire_night(builder: AppBuilder, bus: &HttpBusDispatch, state: &RoomsHttpState) -> AppBuilder {
    let handler = |route| Box::new(NightHandler::new(api_bus_context(bus), state.clone(), route));
    NIGHT_ROUTES.iter().fold(builder, |builder, (key, route)| builder.with_handler(*key, handler(*route)))
}

#[inline(never)]
fn wire_rooms(builder: AppBuilder, bus: &HttpBusDispatch, state: &RoomsHttpState) -> AppBuilder {
    let handler = |route| Box::new(RoomsHandler::new(api_bus_context(bus), state.clone(), route));
    ROOMS_ROUTES.iter().fold(builder, |builder, (key, route)| builder.with_handler(*key, handler(*route)))
}

#[inline(never)]
fn wire_room_fade(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    (state, fade): (&RoomsHttpState, &Arc<dyn RoomFadeReadPort>),
    operations: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let handler = |route| {
        let (state, fade, operations) = (state.clone(), Arc::clone(fade), Arc::clone(operations));
        Box::new(RoomFadeHandler { bus: api_bus_context(bus), state, fade, operations, route })
    };
    builder
        .with_handler(RouteKey::RoomFadeGet, handler(RoomFadeRoute::Get))
        .with_handler(RouteKey::RoomFadeWrite, handler(RoomFadeRoute::Write))
}

#[inline(never)]
fn wire_hcl(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    ledger: &Arc<dali2rust_hcl_runtime::HclOverrideLedgerRead>,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let state = &registry.hcl_state;
    let ctx = api_bus_context(bus);
    wire_hcl_overrides(builder, state, ledger, ctx.clone())
        .with_handler(RouteKey::HclSchedulesList, read(state, HclScheduleListHandler::new))
        .with_handler(RouteKey::HclScheduleGet, read(state, HclScheduleDetailHandler::new))
        .with_handler(
            RouteKey::HclScheduleCreate,
            Box::new(HclScheduleCreateHandler::new(Arc::clone(state), Arc::clone(op_read), ctx.clone())),
        )
        .with_handler(
            RouteKey::HclSchedulePatch,
            Box::new(HclSchedulePatchHandler::new(Arc::clone(state), ctx.clone())),
        )
        .with_handler(
            RouteKey::HclScheduleDelete,
            Box::new(HclScheduleDeleteHandler::new(Arc::clone(state), ctx)),
        )
}

fn wire_hcl_overrides(
    builder: AppBuilder,
    state: &Arc<dyn dali2rust_views::http::hcl_state::HclScheduleHttpState>,
    ledger: &Arc<dali2rust_hcl_runtime::HclOverrideLedgerRead>,
    ctx: ApiBusContext,
) -> AppBuilder {
    let overrides = Arc::clone(ledger) as Arc<dyn HclOverrideReadPort>;
    let holds = Arc::clone(ledger) as Arc<dyn HclHoldsPort>;
    builder
        .with_handler(RouteKey::RedundancyHclHolds, Box::new(HclHoldsGetHandler::new(holds)))
        .with_handler(
            RouteKey::HclOverrideGet,
            Box::new(HclOverrideGetHandler::new(Arc::clone(state), overrides)),
        )
        .with_handler(
            RouteKey::HclOverrideDelete,
            Box::new(HclOverrideDeleteHandler::new(Arc::clone(state), ctx)),
        )
}

#[inline(never)]
fn wire_input_devices(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let state = &registry.input_device_state;
    let wall: Arc<dyn dali2rust_platform::clock::UnixTimeMs> =
        Arc::new(dali2rust_bsp::unix_clock::StdUnixTimeMs);
    let builder = builder
        .with_handler(
            RouteKey::InputDevicesList,
            Box::new(InputDeviceListHandler::new(Arc::clone(state), Arc::clone(&wall))),
        )
        .with_handler(
            RouteKey::InputDeviceGet,
            Box::new(InputDeviceGetHandler::new(Arc::clone(state), Arc::clone(&wall))),
        )
        .with_handler(
            RouteKey::InputDeviceButtonGet,
            Box::new(InputDeviceButtonGetHandler::new(Arc::clone(state), ButtonResource::Button)),
        )
        .with_handler(
            RouteKey::InputDeviceButtonSettingsGet,
            Box::new(InputDeviceButtonGetHandler::new(Arc::clone(state), ButtonResource::Settings)),
        )
        .with_handler(
            RouteKey::InputDeviceButtonStatisticsGet,
            Box::new(InputDeviceButtonGetHandler::new(Arc::clone(state), ButtonResource::Statistics)),
        );
    wire_input_device_actions(builder, bus, registry, op_read)
}

#[inline(never)]
fn wire_input_device_actions(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let state = &registry.input_device_state;
    let action = |kind: InputDeviceAction| -> Box<InputDeviceActionHandler> {
        Box::new(InputDeviceActionHandler::new(input_device_bus(bus), Arc::clone(state), Arc::clone(op_read), kind))
    };
    INPUT_DEVICE_ACTION_ROUTES
        .iter()
        .fold(builder, |builder, (route, kind)| builder.with_handler(*route, action(*kind)))
}

fn input_device_bus(bus: &HttpBusDispatch) -> InputDeviceBus {
    InputDeviceBus {
        publisher: bus.publisher.clone(),
        bus_id: bus.bus_id,
        correlation: Arc::clone(&bus.correlation),
        slots: Arc::clone(&bus.slots),
        timeout_ms: bus.confirmation_timeout_ms,
        wall: Arc::new(dali2rust_bsp::unix_clock::StdUnixTimeMs),
    }
}

#[inline(never)]
fn wire_input_device_keys(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    keys: &Arc<dyn KeyActionsHttpState>,
) -> AppBuilder {
    const ROUTES: [(RouteKey, InputDeviceKeysRoute); 5] = [
        (RouteKey::InputDeviceKeysList, InputDeviceKeysRoute::List),
        (RouteKey::InputDeviceKeyGet, InputDeviceKeysRoute::Get),
        (RouteKey::InputDeviceKeyPut, InputDeviceKeysRoute::Put),
        (RouteKey::InputDeviceKeyDelete, InputDeviceKeysRoute::Delete),
        (RouteKey::InputDeviceKeyIndicatorPut, InputDeviceKeysRoute::PutIndicator),
    ];
    let handler = |route| -> Box<InputDeviceKeysHandler> {
        let devices = Arc::clone(&registry.input_device_state);
        Box::new(InputDeviceKeysHandler::new(input_device_bus(bus), devices, Arc::clone(keys), route))
    };
    ROUTES.into_iter().fold(builder, |builder, (key, route)| builder.with_handler(key, handler(route)))
}

const INPUT_DEVICE_ACTION_ROUTES: [(RouteKey, InputDeviceAction); 16] = [
    (RouteKey::InputDevicesScan, InputDeviceAction::Scan),
    (RouteKey::InputDevicesCommission, InputDeviceAction::Commission),
    (RouteKey::InputDeviceIdentify, InputDeviceAction::Identify),
    (RouteKey::InputDeviceApplicationController, InputDeviceAction::SetApplicationController),
    (RouteKey::InputDeviceManualConfig, InputDeviceAction::SetDeviceManualConfig),
    (RouteKey::InputDeviceInstanceManualConfig, InputDeviceAction::SetInstanceManualConfig),
    (RouteKey::InputDeviceInstancePatch, InputDeviceAction::ConfigureInstance),
    (RouteKey::InputDeviceFeedbackPatch, InputDeviceAction::ConfigureFeedback),
    (RouteKey::InputDevicePatch, InputDeviceAction::PatchMetadata),
    (RouteKey::InputDeviceDelete, InputDeviceAction::Forget),
    (RouteKey::InputDeviceButtonSettingsRefresh, InputDeviceAction::RefreshButtonSettings),
    (RouteKey::InputDeviceButtonStatisticsRefresh, InputDeviceAction::RefreshButtonStatistics),
    (RouteKey::InputDeviceButtonSettingsPut, InputDeviceAction::WriteButtonSettings),
    (RouteKey::InputDeviceEventSetup, InputDeviceAction::SetUpEvents),
    (RouteKey::InputDeviceButtonReplace, InputDeviceAction::ReplaceButton),
    (RouteKey::InputDeviceButtonFactoryReset, InputDeviceAction::ResetButton),
];

pub(crate) struct RulesHttpDeps {
    pub state: Arc<dyn dali2rust_views::http::rules_state::RulesHttpState>,
    pub compiler: Arc<dyn dali2rust_rules_model::RuleCompiler>,
    pub resolver: Arc<dyn dali2rust_rules_model::NameResolver>,
    pub keys: Arc<dyn KeyActionsHttpState>,
}

#[inline(never)]
fn wire_rules(builder: AppBuilder, bus: &HttpBusDispatch, deps: &RulesHttpDeps) -> AppBuilder {
    let shared = Arc::new(RulesHandlerShared::new(
        Arc::clone(&deps.state),
        Arc::clone(&deps.compiler),
        Arc::clone(&deps.resolver),
        bus.publisher.clone(),
        bus.bus_id,
        Arc::clone(&bus.correlation),
        RulesConfirmation {
            slots: Arc::clone(&bus.slots),
            timeout_ms: bus.confirmation_timeout_ms,
        },
    ));
    let handler = |action: RulesAction| -> Box<RulesHandler> {
        Box::new(RulesHandler::new(Arc::clone(&shared), action))
    };
    builder
        .with_handler(RouteKey::RulesGet, handler(RulesAction::Get))
        .with_handler(RouteKey::RulesParse, handler(RulesAction::Parse))
        .with_handler(RouteKey::RulesPut, handler(RulesAction::Put))
        .with_handler(RouteKey::RulesRulePatch, handler(RulesAction::PatchRule))
        .with_handler(RouteKey::RulesRuleRun, handler(RulesAction::RunRule))
}

#[inline(never)]
fn wire_firmware(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    firmware: &Arc<dyn dali2rust_views::http::firmware_state::FirmwareHttpState>,
) -> AppBuilder {
    builder
        .with_handler(RouteKey::Firmware, read(firmware, FirmwareGetHandler::new))
        .with_handler(
            RouteKey::FirmwareUpdates,
            Box::new(FirmwareUpdateHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                Arc::clone(firmware),
                bus.bus_id,
            )),
        )
}

#[inline(never)]
fn wire_button_firmware(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    state: &Arc<dyn ButtonFirmwareHttpState>,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let package = || -> Box<dyn ApiHandler> {
        Box::new(ButtonPackageHandler::new(bus.publisher.clone(), Arc::clone(&bus.correlation), bus.bus_id, Arc::clone(state)))
    };
    let part = ButtonPackagePartHandler::new(bus.publisher.clone(), Arc::clone(&bus.correlation), bus.bus_id, Arc::clone(state));
    let update = ButtonUpdateHandler::new(
        bus.publisher.clone(),
        Arc::clone(&bus.correlation),
        bus.bus_id,
        Arc::clone(state),
        Arc::clone(op_read),
    );
    builder
        .with_handler(RouteKey::ButtonFirmware, read(state, ButtonFirmwareGetHandler::new))
        .with_handler(RouteKey::ButtonFirmwareButtons, read(state, ButtonFirmwareButtonsHandler::new))
        .with_handler(RouteKey::ButtonFirmwarePartPut, Box::new(part))
        .with_handler(RouteKey::ButtonFirmwarePackagePost, package())
        .with_handler(RouteKey::ButtonFirmwarePackageDelete, package())
        .with_handler(RouteKey::ButtonFirmwareUpdates, Box::new(update))
}

#[inline(never)]
fn wire_settings_poller(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
) -> AppBuilder {
    let state = &registry.poller_state;
    builder
        .with_handler(RouteKey::SettingsPollerGet, read(state, PollerSettingsGetHandler::new))
        .with_handler(
            RouteKey::SettingsPollerPatch,
            mutation(bus, state, &registry.poller_apply_watch, PollerSettingsPatchHandler::new),
        )
}

#[inline(never)]
fn wire_settings_dali(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
) -> AppBuilder {
    let state = &registry.dali_settings_state;
    builder
        .with_handler(RouteKey::SettingsDaliGet, read(state, DaliSettingsGetHandler::new))
        .with_handler(
            RouteKey::SettingsDaliPatch,
            mutation(bus, state, &registry.dali_settings_apply_watch, DaliSettingsPatchHandler::new),
        )
}

#[inline(never)]
fn wire_settings_display(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
) -> AppBuilder {
    let ports = &registry.display;
    builder
        .with_handler(RouteKey::SettingsDisplayGet, read(&ports.state, DisplaySettingsGetHandler::new))
        .with_handler(
            RouteKey::SettingsDisplayPatch,
            mutation(bus, &ports.state, &ports.apply_watch, DisplaySettingsPatchHandler::new),
        )
}

#[inline(never)]
fn wire_cluster_status(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    status: &Arc<dyn dali2rust_views::http::cluster_status_state::ClusterStatusHttpState>,
) -> AppBuilder {
    let forget = ClusterNodeForgetHandler::new(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        bus.bus_id,
        bus.confirmation_timeout_ms,
    );
    builder
        .with_handler(RouteKey::ClusterStatusGet, read(status, ClusterStatusGetHandler::new))
        .with_handler(RouteKey::ClusterNodeForget, Box::new(forget))
}

#[inline(never)]
fn wire_cluster(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    presence: &Arc<dyn ClusterStatusHttpState>,
) -> AppBuilder {
    let ports = &registry.cluster;
    let patch = ClusterSettingsPatchHandler::new(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(&ports.state),
        Arc::clone(&ports.apply_watch),
        bus.bus_id,
        bus.confirmation_timeout_ms,
        Arc::clone(presence),
    );
    builder
        .with_handler(RouteKey::ClusterSettingsGet, read(&ports.state, ClusterSettingsGetHandler::new))
        .with_handler(RouteKey::ClusterSettingsPatch, Box::new(patch))
}

#[inline(never)]
fn wire_cluster_info(builder: AppBuilder, bus: &HttpBusDispatch, info: &Arc<dyn ClusterInfoHttpState>) -> AppBuilder {
    let parts = |kind| -> Box<dyn ApiHandler> { Box::new(ClusterNodePartsHandler::new(Arc::clone(info), kind)) };
    let builder = builder
        .with_handler(RouteKey::ClusterInfoGet, read(info, ClusterInfoGetHandler::new))
        .with_handler(RouteKey::ClusterNodeGroupMapGet, read(info, ClusterNodeGroupMapHandler::new))
        .with_handler(RouteKey::ClusterNodeChannelPartsList, parts(ClusterRecordKind::Channel))
        .with_handler(RouteKey::ClusterNodeScenePartsList, parts(ClusterRecordKind::Scene));
    wire_cluster_commands(builder, bus, info)
}

#[inline(never)]
fn wire_cluster_lamps(builder: AppBuilder, lamps: &Arc<dyn ClusterLampsHttpState>) -> AppBuilder {
    let route = |route| -> Box<dyn ApiHandler> { Box::new(ClusterLampsHandler::new(Arc::clone(lamps), route)) };
    builder
        .with_handler(RouteKey::ClusterLampsList, route(ClusterLampsRoute::Nodes))
        .with_handler(RouteKey::ClusterNodeLampsList, route(ClusterLampsRoute::NodeLamps))
        .with_handler(RouteKey::ClusterNodeLampGet, route(ClusterLampsRoute::NodeLamp))
}

#[inline(never)]
fn wire_cluster_commands(builder: AppBuilder, bus: &HttpBusDispatch, info: &Arc<dyn ClusterInfoHttpState>) -> AppBuilder {
    let deps = cluster_command_deps(bus, info);
    let handler = |route| -> Box<dyn ApiHandler> { Box::new(ClusterCommandHandler::new(Arc::clone(&deps), route)) };
    builder
        .with_handler(RouteKey::ClusterChannelTargetState, handler(ClusterCommandRoute::ChannelTargetState))
        .with_handler(RouteKey::ClusterSceneRecall, handler(ClusterCommandRoute::SceneRecall))
}

fn cluster_command_deps(bus: &HttpBusDispatch, info: &Arc<dyn ClusterInfoHttpState>) -> Arc<ClusterCommandDeps> {
    Arc::new(ClusterCommandDeps {
        publisher: bus.publisher.clone(),
        slots: Arc::clone(&bus.slots),
        correlation: Arc::clone(&bus.correlation),
        cluster: Arc::clone(info),
        bus_id: bus.bus_id,
        timeout_ms: bus.confirmation_timeout_ms,
    })
}

#[inline(never)]
fn wire_cluster_lamp_commands(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    (info, lamps): (&Arc<dyn ClusterInfoHttpState>, &Arc<dyn ClusterLampsHttpState>),
) -> AppBuilder {
    let own = target_state(bus, &registry.vl_state, VirtualLampTargetStateHandler::new);
    let handler = ClusterLampTargetStateHandler::new(cluster_command_deps(bus, info), Arc::clone(lamps), own);
    builder.with_handler(RouteKey::ClusterNodeLampTargetState, Box::new(handler))
}

const CLUSTER_RECORD_ROUTES: [(RouteKey, ClusterRecordKind, ClusterRecordRoute); 10] = [
    (RouteKey::ClusterChannelsList, ClusterRecordKind::Channel, ClusterRecordRoute::List),
    (RouteKey::ClusterChannelCreate, ClusterRecordKind::Channel, ClusterRecordRoute::Create),
    (RouteKey::ClusterChannelGet, ClusterRecordKind::Channel, ClusterRecordRoute::Get),
    (RouteKey::ClusterChannelRename, ClusterRecordKind::Channel, ClusterRecordRoute::Rename),
    (RouteKey::ClusterChannelDelete, ClusterRecordKind::Channel, ClusterRecordRoute::Delete),
    (RouteKey::ClusterScenesList, ClusterRecordKind::Scene, ClusterRecordRoute::List),
    (RouteKey::ClusterSceneCreate, ClusterRecordKind::Scene, ClusterRecordRoute::Create),
    (RouteKey::ClusterSceneGet, ClusterRecordKind::Scene, ClusterRecordRoute::Get),
    (RouteKey::ClusterSceneRename, ClusterRecordKind::Scene, ClusterRecordRoute::Rename),
    (RouteKey::ClusterSceneDelete, ClusterRecordKind::Scene, ClusterRecordRoute::Delete),
];

#[inline(never)]
fn relay_deps(
    bus: &HttpBusDispatch,
    relay: Arc<dyn dali2rust_domain::cluster_relay::ClusterRelayPort>,
    operations: &Arc<dyn OperationReadPort>,
) -> Arc<ClusterRelayDeps> {
    Arc::new(ClusterRelayDeps {
        publisher: bus.publisher.clone(),
        bus_id: bus.bus_id,
        correlation: Arc::clone(&bus.correlation),
        relay,
        operations: Arc::clone(operations),
    })
}

type ClusterWiring<'a> = (&'a Arc<dyn ClusterInfoHttpState>, &'a Arc<ClusterRelayDeps>, &'a Arc<dyn ClusterLampsHttpState>);

fn wire_cluster_records(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    ports: &ClusterHttpPorts,
    (cluster, relay, cluster_lamps): ClusterWiring<'_>,
) -> AppBuilder {
    let deps = Arc::new(ClusterRecordDeps {
        publisher: bus.publisher.clone(),
        slots: Arc::clone(&bus.slots),
        correlation: Arc::clone(&bus.correlation),
        state: Arc::clone(&ports.records),
        cluster: Arc::clone(cluster),
        apply_watch: Arc::clone(&ports.apply_watch),
        relay: Arc::clone(relay),
        bus_id: bus.bus_id,
        timeout_ms: bus.confirmation_timeout_ms,
    });
    let builder = CLUSTER_RECORD_ROUTES.into_iter().fold(builder, |builder, (key, kind, route)| {
        builder.with_handler(key, Box::new(ClusterRecordHandler::new(Arc::clone(&deps), kind, route)))
    });
    wire_cluster_parts(builder, bus, ports, (cluster, relay, cluster_lamps))
}

const CLUSTER_PART_ROUTES: [(RouteKey, ClusterRecordKind, ClusterPartRoute); 8] = [
    (RouteKey::ClusterChannelPartsList, ClusterRecordKind::Channel, ClusterPartRoute::List),
    (RouteKey::ClusterChannelPartGet, ClusterRecordKind::Channel, ClusterPartRoute::Get),
    (RouteKey::ClusterChannelPartPut, ClusterRecordKind::Channel, ClusterPartRoute::Put),
    (RouteKey::ClusterChannelPartDelete, ClusterRecordKind::Channel, ClusterPartRoute::Delete),
    (RouteKey::ClusterScenePartsList, ClusterRecordKind::Scene, ClusterPartRoute::List),
    (RouteKey::ClusterScenePartGet, ClusterRecordKind::Scene, ClusterPartRoute::Get),
    (RouteKey::ClusterScenePartPut, ClusterRecordKind::Scene, ClusterPartRoute::Put),
    (RouteKey::ClusterScenePartDelete, ClusterRecordKind::Scene, ClusterPartRoute::Delete),
];

const CLUSTER_NODE_PART_ROUTES: [(RouteKey, ClusterRecordKind, ClusterPartRoute); 4] = [
    (RouteKey::ClusterNodeChannelPartPut, ClusterRecordKind::Channel, ClusterPartRoute::Put),
    (RouteKey::ClusterNodeChannelPartDelete, ClusterRecordKind::Channel, ClusterPartRoute::Delete),
    (RouteKey::ClusterNodeScenePartPut, ClusterRecordKind::Scene, ClusterPartRoute::Put),
    (RouteKey::ClusterNodeScenePartDelete, ClusterRecordKind::Scene, ClusterPartRoute::Delete),
];

fn wire_cluster_parts(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    ports: &ClusterHttpPorts,
    (cluster, relay, cluster_lamps): ClusterWiring<'_>,
) -> AppBuilder {
    let lamps = Arc::new(ClusterChannelLampsDeps {
        publisher: bus.publisher.clone(),
        bus_id: bus.bus_id,
        correlation: Arc::clone(&bus.correlation),
        lamps: Arc::clone(&ports.lamps),
        operations: Arc::clone(&relay.operations),
        cluster_lamps: Arc::clone(cluster_lamps),
        cluster: Arc::clone(cluster),
    });
    let builder = wire_channel_lamps(builder, &lamps, (cluster, relay));
    let deps = Arc::new(ClusterPartDeps {
        publisher: bus.publisher.clone(),
        slots: Arc::clone(&bus.slots),
        correlation: Arc::clone(&bus.correlation),
        state: Arc::clone(&ports.parts),
        cluster: Arc::clone(cluster),
        apply_watch: Arc::clone(&ports.apply_watch),
        lamps,
        bus_id: bus.bus_id,
        timeout_ms: bus.confirmation_timeout_ms,
    });
    let builder = CLUSTER_PART_ROUTES.into_iter().fold(builder, |builder, (key, kind, route)| {
        builder.with_handler(key, Box::new(ClusterPartHandler::new(Arc::clone(&deps), kind, route)))
    });
    CLUSTER_NODE_PART_ROUTES.into_iter().fold(builder, |builder, (key, kind, route)| {
        let own = Box::new(ClusterPartHandler::new(Arc::clone(&deps), kind, route));
        let relayed = ClusterNodePartWriteHandler::new(Arc::clone(relay), Arc::clone(cluster), own, (kind, route));
        builder.with_handler(key, Box::new(relayed))
    })
}

fn wire_channel_lamps(
    builder: AppBuilder,
    lamps: &Arc<ClusterChannelLampsDeps>,
    (cluster, relay): (&Arc<dyn ClusterInfoHttpState>, &Arc<ClusterRelayDeps>),
) -> AppBuilder {
    let own = || ClusterChannelLampsHandler::new(Arc::clone(lamps));
    let relayed = ClusterNodeChannelLampsHandler::new(Arc::clone(relay), Arc::clone(cluster), own());
    builder
        .with_handler(RouteKey::ClusterChannelLampsPut, Box::new(own()))
        .with_handler(RouteKey::ClusterNodeChannelLampsPut, Box::new(relayed))
}

#[inline(never)]
fn wire_settings_and_lamps(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    (redundancy_read, presence): (&Arc<dyn RedundancyHttpState>, &Arc<dyn ClusterStatusHttpState>),
) -> AppBuilder {
    let builder = wire_settings_poller(builder, bus, registry);
    let builder = wire_settings_dali(builder, bus, registry);
    let builder = wire_settings_display(builder, bus, registry);
    let builder = wire_cluster(builder, bus, registry, presence);
    let builder = wire_redundancy(builder, bus, registry, redundancy_read);
    let builder = wire_policies(builder, bus, registry);
    let builder = wire_config_transfer(builder, bus, &registry.config_transfer);
    let builder = wire_settings_home_assistant(builder, bus, registry);
    wire_virtual_lamps(builder, bus, registry)
}

#[inline(never)]
fn wire_config_transfer(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    transfer: &Arc<dyn dali2rust_views::http::config_transfer::ConfigTransferPort>,
) -> AppBuilder {
    let slice = || {
        Box::new(ConfigSliceHandler::new(
            Arc::clone(transfer),
            bus.publisher.clone(),
            Arc::clone(&bus.correlation),
            bus.bus_id,
        ))
    };
    builder
        .with_handler(
            RouteKey::ConfigManifest,
            Box::new(ConfigManifestHandler::new(Arc::clone(transfer))),
        )
        .with_handler(RouteKey::ConfigSlice, slice())
        .with_handler(RouteKey::ConfigSlicePut, slice())
}

#[inline(never)]
fn wire_policies(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
) -> AppBuilder {
    let state = &registry.policies_state;
    builder
        .with_handler(RouteKey::PoliciesGet, read(state, PoliciesGetHandler::new))
        .with_handler(
            RouteKey::PoliciesPatch,
            mutation(
                bus,
                state,
                &registry.policies_apply_watch,
                PoliciesPatchHandler::new,
            ),
        )
}

#[inline(never)]
fn wire_applies(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    let builder = wire_groups(builder, bus, registry, op_read);
    let builder = wire_scenes(builder, bus, registry, op_read);
    wire_policy_apply(builder, bus, registry, op_read)
}

#[inline(never)]
fn wire_policy_apply(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    op_read: &Arc<dyn OperationReadPort>,
) -> AppBuilder {
    builder.with_handler(
        RouteKey::PoliciesApply,
        Box::new(PoliciesApplyHandler::new(
            bus.publisher.clone(),
            Arc::clone(&bus.correlation),
            Arc::clone(&registry.policies_state),
            bus.bus_id,
            REDUNDANCY_REGISTRY_ADAPTER_ID,
            Arc::clone(op_read),
        )),
    )
}

#[inline(never)]
fn wire_redundancy(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    redundancy_state: &Arc<dyn dali2rust_views::http::redundancy_state::RedundancyHttpState>,
) -> AppBuilder {
    let state = &registry.redundancy_settings_state;
    builder
        .with_handler(
            RouteKey::SettingsRedundancyGet,
            read(state, RedundancySettingsGetHandler::new),
        )
        .with_handler(
            RouteKey::SettingsRedundancyPatch,
            mutation(
                bus,
                state,
                &registry.redundancy_settings_apply_watch,
                RedundancySettingsPatchHandler::new,
            ),
        )
        .with_handler(
            RouteKey::Redundancy,
            read(redundancy_state, RedundancyGetHandler::new),
        )
        .with_handler(
            RouteKey::RedundancySwitchover,
            switchover_handler(bus, registry, redundancy_state),
        )
        .with_handler(
            RouteKey::RedundancyConfigChanged,
            Box::new(RedundancyConfigChangedHandler::new(bus.publisher.clone(), bus.bus_id)),
        )
}

fn switchover_handler(
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
    redundancy_state: &Arc<dyn dali2rust_views::http::redundancy_state::RedundancyHttpState>,
) -> Box<RedundancySwitchoverHandler> {
    Box::new(RedundancySwitchoverHandler::new(
        bus.publisher.clone(),
        Arc::clone(&bus.slots),
        Arc::clone(&bus.correlation),
        Arc::clone(redundancy_state),
        Arc::clone(&registry.redundancy_settings_state),
        bus.bus_id,
        REDUNDANCY_REGISTRY_ADAPTER_ID,
        bus.confirmation_timeout_ms,
    ))
}

pub(crate) const REDUNDANCY_REGISTRY_ADAPTER_ID: u8 = 0;

#[inline(never)]
fn wire_settings_home_assistant(
    builder: AppBuilder,
    bus: &HttpBusDispatch,
    registry: &RegistryHttpPorts,
) -> AppBuilder {
    let state = &registry.home_assistant_state;
    builder
        .with_handler(
            RouteKey::SettingsHomeAssistantGet,
            read(state, HomeAssistantSettingsGetHandler::new),
        )
        .with_handler(
            RouteKey::SettingsHomeAssistantPatch,
            mutation(
                bus,
                state,
                &registry.home_assistant_apply_watch,
                HomeAssistantSettingsPatchHandler::new,
            ),
        )
        .with_handler(
            RouteKey::SettingsHomeAssistantDiscoveryPublish,
            Box::new(HomeAssistantDiscoveryPublishHandler::new(
                bus.publisher.clone(),
                Arc::clone(&bus.correlation),
                bus.bus_id,
            )),
        )
}

#[inline(never)]
fn wire_web_ui(builder: AppBuilder, web_assets: &'static [StaticAsset]) -> AppBuilder {
    if web_assets.is_empty() {
        return builder;
    }
    builder
        .with_handler(RouteKey::WebUiRoot, Box::new(StaticAssetHandler::new(web_assets)))
        .with_handler(RouteKey::WebUiFallback, Box::new(StaticAssetHandler::new(web_assets)))
}

pub(crate) fn operation_read_port(
    tracker: Arc<std::sync::Mutex<dali2rust_operations_runtime::OperationTrackerInner>>,
) -> Arc<dyn OperationReadPort> {
    Arc::new(OperationTrackerHttpRead(tracker))
}

pub(crate) fn hcl_override_read_port(
    ledger: dali2rust_hcl_runtime::SharedOverrideLedger,
) -> Arc<dali2rust_hcl_runtime::HclOverrideLedgerRead> {
    Arc::new(dali2rust_hcl_runtime::HclOverrideLedgerRead::new(ledger))
}
