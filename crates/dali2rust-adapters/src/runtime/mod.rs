mod app_router;
pub mod time_settings;
mod bus_host;
pub use bus_host::NAMED_EVENT_SUBSCRIBERS;
mod display_source;
mod bus_stack;
mod http_bridges;
mod registry_init;
mod workers;

use std::sync::{Arc, Mutex};

use dali2rust_api::http::handlers::static_assets::StaticAsset;
use dali2rust_api::http::router::Router;
use dali2rust_bsp::rust_heap::small_objects_in_psram;
use dali2rust_button_update_runtime::shared::ButtonUpdates;
use dali2rust_button_update_runtime::worker::ButtonUpdateSeams;
use dali2rust_bus::{BusConfig, BusId, BusPublisher, BusSubscriberRx};
pub use dali2rust_cluster_runtime::{
    fixed_boot_epoch, mixed_boot_epoch, wall_clock_now, ClusterComposition, EpochSource,
};
use dali2rust_cluster_runtime::{
    command_refusal, spawn_cluster_worker, ClusterInboxes, ClusterPresence, ClusterPresenceReadPort, ClusterSeams, ClusterWireGroups, ClusterWorkerPorts, ClusterWorkerThreads,
};
use dali2rust_cluster_runtime::http_state::{
    ClusterInfoBridge, ClusterInputsBridge, ClusterLampsBridge, ClusterRegistryPorts, ClusterStatusBridge, OwnLampPorts,
};
use dali2rust_contracts::msg::{ClusterChannelKind, ClusterSourceClass};
use dali2rust_dali_runtime::DaliRuntimeConfig;
pub use dali2rust_display_runtime::{DisplayView, HardwareDisplay};
use dali2rust_platform::dali::DaliTransport;
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_redundancy_runtime::{PersistedConfigMark, WakeOnPersistSliceStore};
pub use dali2rust_registry_runtime::RegistryStore;
use dali2rust_domain::rooms::masters::{LightOfMasters, MasterLightReadPort};
use dali2rust_domain::rooms::RoomSightReadPort;
use dali2rust_rooms_runtime::{spawn_rooms_worker, RoomLightSeams, RoomsStore, RoomsWorkerSeams};
use dali2rust_views::http::rooms_state::RoomsHttpState;
pub use dali2rust_ws_runtime::{
    spawn_ws_worker, RegisterRejected, WsCounters, WsHub, WsHubConfig, WsSink, WsSinkError,
    WsWorkerPorts, MAX_WS_CLIENTS,
};

use crate::dali::transport::bus_unit_wire::controller_identity;

pub use bus_stack::BusStackRuntime;
use app_router::{
    build_app_router, hcl_override_read_port, operation_read_port, HttpBusDispatch, ReadModelPorts,
    RouterParts,
};
use bus_host::spawn_bus_subscribers;
use registry_init::init_registry_slice;
use workers::{
    spawn_bus_workers, BusWiring, HclSchedulerDeps, PollerWorkerDeps, RuntimeCounterHandles,
    WorkerChannels, WorkerSpawnInputs,
};

pub struct StackOptions {
    pub runtime_config: DaliRuntimeConfig,
    pub bus_config: BusConfig,
    pub bus_id: BusId,
    pub adapter_count: u8,
    pub persistence_slices: Option<Arc<dyn SliceStore>>,
    pub heap_stats: Option<Arc<dyn dali2rust_platform::heap::HeapStatsPort>>,
    pub cpu_load: Option<Arc<dyn dali2rust_platform::cpu_load::CpuLoadPort>>,
    pub network_link: Option<Arc<dyn dali2rust_platform::net::NetworkLink>>,
    pub wall_clock: Option<Arc<dali2rust_bsp::wall_clock::SystemWallClock>>,
    pub web_assets: &'static [StaticAsset],
    pub hcl_config: dali2rust_hcl_runtime::HclConfig,
    pub poller_config: dali2rust_poller_runtime::PollerConfig,
    pub mqtt_client: Option<dali2rust_platform::mqtt::MqttClientBundle>,
    pub firmware_update: Option<crate::ota::FirmwareUpdatePorts>,
    pub button_flash: Option<Arc<dyn dali2rust_bsp::slice_store_core::RawFlash>>,
    pub clock: Option<Arc<dyn dali2rust_platform::clock::Clock>>,
    pub cluster: ClusterComposition,
}

impl Default for StackOptions {
    fn default() -> Self {
        Self {
            runtime_config: DaliRuntimeConfig::default(),
            bus_config: BusConfig::default(),
            bus_id: BusId::default(),
            adapter_count: 1,
            persistence_slices: None,
            heap_stats: None,
            cpu_load: None,
            network_link: None,
            wall_clock: None,
            web_assets: &[],
            hcl_config: dali2rust_hcl_runtime::HclConfig::default(),
            poller_config: dali2rust_poller_runtime::PollerConfig::default(),
            mqtt_client: None,
            firmware_update: None,
            button_flash: None,
            clock: None,
            cluster: ClusterComposition::default(),
        }
    }
}

struct PostBootOptions {
    runtime_config: DaliRuntimeConfig,
    gauges: http_bridges::PlatformGauges,
    web_assets: &'static [StaticAsset],
    firmware_update: Option<crate::ota::FirmwareUpdatePorts>,
    clock: Arc<dyn dali2rust_platform::clock::Clock>,
    cluster: ClusterComposition,
}

fn boot_from_options(
    version: &'static str,
    options: StackOptions,
) -> (Box<BootedStack>, PostBootOptions) {
    let (args, rest) = split_options(version, options);
    registry_init::log_internal_free("before workers");
    (boot_stack(args), rest)
}

fn split_options(version: &'static str, options: StackOptions) -> (BootArgs, PostBootOptions) {
    let StackOptions {
        runtime_config,
        bus_config,
        bus_id,
        adapter_count,
        persistence_slices,
        heap_stats,
        cpu_load,
        network_link,
        wall_clock,
        web_assets,
        hcl_config,
        poller_config,
        mqtt_client,
        firmware_update,
        button_flash,
        clock,
        cluster,
    } = options;
    let args = BootArgs {
        version,
        bus_config,
        bus_id,
        adapter_count,
        persistence_slices,
        wall_clock,
        hcl_config,
        poller_config,
        controller_hardware_id: network_link.as_ref().and_then(|l| l.hardware_address()),
        mqtt_client,
        button_flash,
    };
    let clock = clock.unwrap_or_else(|| Arc::new(dali2rust_dali_runtime::StdClock::new()));
    let gauges = http_bridges::PlatformGauges { heap: heap_stats, cpu: cpu_load, link: network_link };
    (args, PostBootOptions { runtime_config, gauges, web_assets, firmware_update, clock, cluster })
}

pub fn build_router_with_bus_and_transport<T: DaliTransport + Send + 'static>(
    version: &'static str,
    transport: Arc<Mutex<T>>,
    hardware_display: HardwareDisplay,
    options: StackOptions,
) -> (Router, Arc<WsHub>, Box<BusStackRuntime>) {
    let (mut booted, rest) = boot_from_options(version, options);
    let cluster = ClusterSlice::open(&rest.cluster, &booted.diagnostics_store);
    let controller_summary = controller_summary_source(&booted, rest.gauges.link.clone(), &cluster.seams);
    let (workers, read_models) =
        spawn_fleet((version, transport, hardware_display), &mut booted, &rest, cluster);
    let _http_side = small_objects_in_psram();
    let router = assemble_router(
        RouterParts {
            rules: rules_http_deps(&booted),
            rooms: rooms_http_state(&booted),
            version,
            adapter_count: booted.adapter_count,
            web_assets: rest.web_assets,
            dispatch: booted.dispatch,
            registry_http: booted.registry.http,
            wall_clock: booted.scheduling.wall_clock,
            persist_timezone: booted.scheduling.persist_timezone,
            read_models,
            controller_summary,
            room_fade: workers::fade_of_rooms(&(Arc::clone(&booted.rooms_store) as _), &booted.diagnostics_store),
        },
        &workers,
    );
    (
        router,
        booted.ws.hub,
        Box::new(BusStackRuntime::new(
            booted.bus.host,
            booted.bus.publisher,
            workers,
        )),
    )
}

fn spawn_fleet<T: DaliTransport + Send + 'static>(
    (version, transport, hardware_display): (&'static str, Arc<Mutex<T>>, HardwareDisplay),
    booted: &mut BootedStack,
    rest: &PostBootOptions,
    slice: ClusterSlice,
) -> (workers::SpawnedWorkers, ReadModelPorts) {
    let WorkerChannels { pipeline, services, ws_ev, cluster, rooms } =
        booted.bus.channels.take().expect("worker inboxes taken twice");
    let ws_ev = ws_ev.attach(&booted.bus.publisher);
    let inputs = worker_inputs(rest, booted, hardware_display, (pipeline, services), &slice);
    let seams = room_light_seams(booted, rest, room_sight(&booted.diagnostics_store, &slice));
    let rooms = spawn_rooms(booted, rooms, seams);
    let (mut workers, counter_handles) = spawn_bus_workers(transport, inputs);
    let cluster_threads = spawn_cluster_slice(booted, rest, &slice.seams, cluster);
    registry_init::log_internal_free("after workers");
    let read_models = boot_read_models(
        version,
        booted,
        rest,
        (counter_handles, slice),
        &rest.clock,
        Arc::clone(&workers.arbitration_transitions),
    );
    workers.ws_worker = Some(spawn_websocket_worker(&booted.ws, ws_ev, &read_models, &booted.registry.deps.store));
    workers.cluster = Some(cluster_threads);
    workers.rooms = Some(rooms);
    (workers, read_models)
}

fn room_sight(store: &Arc<RegistryStore>, cluster: &ClusterSlice) -> Arc<dyn RoomSightReadPort> {
    Arc::new(http_bridges::RoomSightBridge { store: Arc::clone(store), info: Arc::clone(&cluster.info) })
}

fn light_of_masters(booted: &BootedStack, cluster: &ClusterSlice) -> Arc<dyn MasterLightReadPort> {
    let store = &booted.diagnostics_store;
    let rooms = Arc::clone(&booted.rooms_store) as _;
    Arc::new(LightOfMasters { rooms, lamps: Arc::clone(store) as _, sight: room_sight(store, cluster) })
}

fn mqtt_slice(booted: &BootedStack, cluster: &ClusterSlice) -> Option<workers::MqttSlice> {
    let deps = booted.mqtt.lock().expect("mqtt wiring lock").take()?;
    Some(workers::MqttSlice { deps, cluster: mqtt_cluster_ports(cluster), masters: light_of_masters(booted, cluster) })
}

fn room_light_seams(booted: &BootedStack, rest: &PostBootOptions, sight: Arc<dyn RoomSightReadPort>) -> RoomLightSeams {
    RoomLightSeams {
        keys: Arc::clone(&booted.diagnostics_store) as _,
        sight,
        clock: Arc::clone(&rest.clock),
        wall: Arc::clone(&booted.scheduling.wall_clock),
        sun: Arc::new(http_bridges::HomeSun {
            schedules: Arc::clone(&booted.diagnostics_store),
            wall: Arc::clone(&booted.scheduling.wall_clock),
        }),
        says: Arc::clone(&booted.scheduling.hcl.says),
        correlation: Arc::clone(&booted.dispatch.correlation),
        bus_id: booted.bus_id,
    }
}

fn spawn_rooms(booted: &BootedStack, rx: BusSubscriberRx, light: RoomLightSeams) -> std::thread::JoinHandle<()> {
    let seams = RoomsWorkerSeams {
        light,
        store: Arc::clone(&booted.rooms_store),
        lamps: Arc::clone(&booted.diagnostics_store) as _,
        slices: booted.registry.deps.persistence_slices(),
    };
    spawn_rooms_worker(rx, booted.bus.publisher.clone(), seams)
}

fn rooms_http_state(booted: &BootedStack) -> RoomsHttpState {
    let store = &booted.diagnostics_store;
    let rooms = &booted.rooms_store;
    RoomsHttpState {
        rooms: Arc::clone(rooms) as _,
        lamps: Arc::clone(store) as _,
        keys: Arc::clone(store) as _,
        copies: Arc::new(key_actions_bridge(booted)),
        sensors: Arc::new(http_bridges::RoomSensorsBridge { rooms: Arc::clone(rooms), registry: Arc::clone(store) }),
        night: Arc::clone(rooms) as _,
        wall: Arc::clone(&booted.scheduling.wall_clock),
        says: Arc::clone(&booted.scheduling.hcl.says),
    }
}

fn spawn_cluster_slice(
    booted: &BootedStack,
    rest: &PostBootOptions,
    seams: &ClusterSeams,
    inboxes: ClusterInboxes,
) -> ClusterWorkerThreads {
    let store = &booted.diagnostics_store;
    let ports = ClusterWorkerPorts {
        publisher: booted.bus.publisher.clone(),
        bus_id: booted.bus_id,
        settings: Arc::clone(store) as _,
        home_assistant: Arc::clone(store) as _,
        role: Arc::clone(store) as _,
        network: rest.gauges.link.clone(),
        binder: Arc::clone(&rest.cluster.binder),
        presence: Arc::clone(&seams.presence),
        counters: Arc::clone(&seams.counters),
        records: Arc::clone(store) as _,
        parts: Arc::clone(store) as _,
        groups: Arc::clone(store) as _,
        copies: Arc::clone(store) as _,
        adapters: Arc::clone(store) as _,
        info: Arc::clone(&seams.info),
        lamps: Arc::clone(store) as _,
        lamp_cache: Arc::clone(&seams.lamps),
        inputs: Arc::clone(store) as _,
        input_cache: Arc::clone(&seams.inputs),
        switches: Arc::clone(&seams.switches),
    };
    spawn_cluster_worker(inboxes, ports)
}

fn boot_read_models(
    version: &'static str,
    booted: &mut BootedStack,
    rest: &PostBootOptions,
    (counter_handles, cluster): (RuntimeCounterHandles, ClusterSlice),
    clock: &Arc<dyn dali2rust_platform::clock::Clock>,
    transitions: dali2rust_redundancy_runtime::SharedTransitionLog,
) -> ReadModelPorts {
    let _http_side = small_objects_in_psram();
    read_model_ports(ReadModelArgs {
        version,
        role: Arc::clone(&booted.registry.http.role_port),
        clock: Arc::clone(clock),
        publisher: booted.bus.publisher.clone(),
        slots: Arc::clone(&booted.diagnostics_slots),
        counters: counter_handles,
        store: Arc::clone(&booted.diagnostics_store),
        gauges: rest.gauges.clone(),
        redundancy_settings: Arc::clone(&booted.diagnostics_store)
            as Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
        dali_settings: Arc::clone(&booted.diagnostics_store)
            as Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        transitions,
        persisted: Arc::clone(&booted.persisted),
        ota: booted.ota.clone(),
        button_updates: Arc::clone(&booted.button_updates),
        firmware_port: rest.firmware_update.as_ref().map(|p| Arc::clone(&p.port)),
        cluster,
        relay: (booted.bus_id, rest.cluster.relay.clone()),
    })
}

fn controller_summary_source(
    booted: &BootedStack,
    link: Option<Arc<dyn dali2rust_platform::net::NetworkLink>>,
    cluster: &ClusterSeams,
) -> Arc<dyn dali2rust_api::http::handlers::controller::ControllerSummarySource> {
    let _http_side = small_objects_in_psram();
    Arc::new(http_bridges::ControllerSummaryBridge::new(
        Arc::clone(&booted.registry.http.home_assistant_settings_port),
        (Arc::clone(&booted.registry.http.cluster.read), Arc::clone(&cluster.presence) as _),
        Arc::clone(&booted.mqtt_counters),
        link,
    ))
}

#[inline(never)]
fn worker_inputs(
    rest: &PostBootOptions,
    booted: &BootedStack,
    hardware_display: HardwareDisplay,
    (pipeline_channels, service_channels): (workers::PipelineChannels, workers::ServiceChannels),
    cluster: &ClusterSlice,
) -> Box<WorkerSpawnInputs> {
    Box::new(WorkerSpawnInputs {
        runtime_config: rest.runtime_config,
        wiring: bus_wiring(booted.bus_id, &booted.bus.publisher, &booted.dispatch.slots),
        registry: booted.registry.deps.clone(),
        pipeline_channels,
        service_channels,
        hardware_display,
        hcl: booted.scheduling.hcl.clone(),
        poller: booted.scheduling.poller.clone(),
        interactive: Arc::clone(&booted.interactive),
        sniffer_tap: Arc::clone(&booted.ws.tap),
        ws_counters: Arc::clone(booted.ws.hub.counters()),
        mqtt: mqtt_slice(booted, cluster),
        mqtt_counters: Arc::clone(&booted.mqtt_counters),
        rules: rules_worker_deps(booted, cluster),
        correlation: Arc::clone(&booted.scheduling.poller.correlation),
        ota: ota_worker_deps(rest, booted),
        button_update: button_update_seams(rest, booted),
        persisted: Arc::clone(&booted.persisted),
        bus_unit_identity: booted.bus_unit_identity,
        cluster_presence: Arc::clone(&cluster.seams.presence) as _,
        cluster_wire: Arc::new(ClusterWireGroups::new(Arc::clone(&cluster.seams.presence) as _, Arc::clone(&cluster.seams.info) as _)),
    })
}

fn rules_cluster_reader(cluster: &ClusterSlice) -> dali2rust_rules_runtime::ClusterReader {
    let ClusterSlice { seams, info, lamps, .. } = cluster;
    dali2rust_rules_runtime::ClusterReader(Arc::new(http_bridges::RulesClusterBridge {
        info: Arc::clone(info),
        lamps: Arc::clone(lamps),
        lamp_cache: Arc::clone(&seams.lamps) as _,
        input_cache: Arc::clone(&seams.inputs) as _,
        presence: Arc::clone(&seams.presence) as _,
    }))
}

fn rules_worker_deps(booted: &BootedStack, cluster: &ClusterSlice) -> workers::RulesWorkerDeps {
    workers::RulesWorkerDeps {
        store: Arc::clone(&booted.rules.store),
        language: booted.rules.language.clone(),
        slices: booted.registry.deps.persistence_slices(),
        registry: Arc::clone(&booted.diagnostics_store),
        rooms: Arc::clone(&booted.rooms_store) as _,
        night: Arc::clone(&booted.rooms_store) as _,
        wall: Arc::clone(&booted.scheduling.wall_clock),
        correlation: Arc::clone(&booted.dispatch.correlation),
        cluster: rules_cluster_reader(cluster),
    }
}

fn assemble_router(parts: RouterParts, workers: &workers::SpawnedWorkers) -> Router {
    build_app_router(
        parts,
        operation_read_port(Arc::clone(&workers.operation_tracker)),
        hcl_override_read_port(Arc::clone(&workers.hcl_overrides)),
    )
}

fn rules_http_deps(booted: &BootedStack) -> app_router::RulesHttpDeps {
    app_router::RulesHttpDeps {
        state: Arc::new(http_bridges::RulesHttpBridge::new(Arc::clone(
            &booted.rules.store,
        ))),
        language: booted.rules.language.clone(),
        keys: Arc::new(key_actions_bridge(booted)),
    }
}

fn key_actions_bridge(booted: &BootedStack) -> http_bridges::KeyActionsBridge {
    http_bridges::KeyActionsBridge {
        store: Arc::clone(&booted.diagnostics_store),
        rules: Arc::clone(&booted.rules.store),
        rooms: Arc::clone(&booted.rooms_store) as _,
    }
}

#[derive(Clone)]
pub(crate) struct RulesLanguage {
    pub(crate) compiler: Arc<dyn dali2rust_rules_model::RuleCompiler>,
    pub(crate) resolver: Arc<dyn dali2rust_rules_model::NameResolver>,
}

impl RulesLanguage {
    fn of_the_names_in(store: &Arc<RegistryStore>) -> Self {
        Self {
            compiler: Arc::new(dali2rust_rules_lang::RulesLangV1),
            resolver: Arc::new(http_bridges::RegistryNameResolver::new(Arc::clone(store), 0)),
        }
    }
}

struct RulesSlice {
    store: Arc<dali2rust_rules_runtime::RulesStore>,
    language: RulesLanguage,
}

struct BootedStack {
    bus_id: BusId,
    adapter_count: u8,
    bus: bus_host::BusSubscribers,
    dispatch: HttpBusDispatch,
    registry: registry_init::RegistrySlice,
    scheduling: SchedulingDeps,
    diagnostics_store: Arc<RegistryStore>,
    rules: RulesSlice,
    rooms_store: Arc<RoomsStore>,
    diagnostics_slots: Arc<dali2rust_api::confirmation_bridge::PendingConfirmationSlots>,
    interactive: Arc<dali2rust_platform::dali::WireActivity>,
    ws: WsWiring,
    mqtt: Mutex<Option<workers::MqttWorkerDeps>>,
    mqtt_counters: Arc<dali2rust_mqtt_runtime::MqttCounters>,
    ota: OtaShared,
    button_updates: Arc<ButtonUpdates>,
    persisted: Arc<PersistedConfigMark>,
    bus_unit_identity: dali2rust_platform::bus_unit::BusUnitIdentity,
}

#[derive(Clone)]
struct OtaShared {
    state: Arc<dali2rust_ota_runtime::OtaState>,
    hold: Arc<dali2rust_platform::firmware::MaintenanceHold>,
}

impl Default for OtaShared {
    fn default() -> Self {
        Self {
            state: Arc::new(dali2rust_ota_runtime::OtaState::default()),
            hold: Arc::new(dali2rust_platform::firmware::MaintenanceHold::new()),
        }
    }
}

fn button_update_seams(rest: &PostBootOptions, booted: &BootedStack) -> ButtonUpdateSeams {
    ButtonUpdateSeams {
        bus_id: booted.bus_id,
        correlation: Arc::clone(&booted.dispatch.correlation),
        clock: Arc::clone(&rest.clock),
        role: Arc::clone(&booted.registry.deps.store) as _,
        shared: Arc::clone(&booted.button_updates),
    }
}

fn ota_worker_deps(
    rest: &PostBootOptions,
    booted: &BootedStack,
) -> Option<workers::OtaWorkerDeps> {
    Some(workers::OtaWorkerDeps {
        ports: rest.firmware_update.clone()?,
        state: Arc::clone(&booted.ota.state),
        hold: Arc::clone(&booted.ota.hold),
    })
}

struct WsWiring {
    hub: Arc<WsHub>,
    tap: Arc<dali2rust_platform::dali::SnifferTap>,
    sniffer_rx: Mutex<Option<std::sync::mpsc::Receiver<dali2rust_platform::dali::SnifferRecord>>>,
}

fn spawn_websocket_worker(
    ws: &WsWiring,
    ws_ev: workers::WsInbox,
    read_models: &ReadModelPorts,
    store: &Arc<RegistryStore>,
) -> std::thread::JoinHandle<()> {
    spawn_ws_worker(
        ws_ev.rx,
        ws_ev.probe,
        ws.sniffer_rx
            .lock()
            .expect("sniffer receiver")
            .take()
            .expect("sniffer receiver taken twice"),
        Arc::clone(&ws.tap),
        Arc::clone(&ws.hub),
        WsWorkerPorts {
            stats: Arc::clone(&read_models.stats),
            diagnostics: Arc::clone(&read_models.diagnostics),
            health: Arc::clone(&read_models.health),
            cluster: Arc::clone(&read_models.cluster),
            cluster_info: Arc::clone(&read_models.cluster_info),
            cluster_lamps: Arc::clone(&read_models.cluster_lamps),
            cluster_inputs: Arc::clone(&read_models.cluster_inputs),
            button_firmware: Arc::clone(&read_models.button_firmware),
            runtime_states: Arc::clone(store) as _,
        },
        Arc::new(dali2rust_platform::dali::wall_clock_millis),
    )
}

fn wire_websocket() -> WsWiring {
    let (tap, sniffer_rx) =
        dali2rust_platform::dali::SnifferTap::new(workers::SNIFFER_WINDOW_CAPACITY);
    let log_ring = dali2rust_bsp::log_ring::global();
    dali2rust_bsp::log_ring::install_capture_source();
    let hub = WsHub::new(
        WsHubConfig::default(),
        Arc::new(WsCounters::default()),
        Arc::clone(&tap),
        log_ring,
    );
    WsWiring {
        hub,
        tap,
        sniffer_rx: Mutex::new(Some(sniffer_rx)),
    }
}

struct BootArgs {
    version: &'static str,
    bus_config: BusConfig,
    bus_id: BusId,
    adapter_count: u8,
    persistence_slices: Option<Arc<dyn SliceStore>>,
    wall_clock: Option<Arc<dali2rust_bsp::wall_clock::SystemWallClock>>,
    hcl_config: dali2rust_hcl_runtime::HclConfig,
    poller_config: dali2rust_poller_runtime::PollerConfig,
    controller_hardware_id: Option<[u8; 6]>,
    mqtt_client: Option<dali2rust_platform::mqtt::MqttClientBundle>,
    button_flash: Option<Arc<dyn dali2rust_bsp::slice_store_core::RawFlash>>,
}

fn boot_mqtt(
    client: Option<dali2rust_platform::mqtt::MqttClientBundle>,
    adapter_count: u8,
    version: &'static str,
    registry: &registry_init::RegistrySlice,
    bus: &bus_host::BusSubscribers,
    dispatch: &HttpBusDispatch,
    (rules, rooms): (&Arc<dali2rust_rules_runtime::RulesStore>, &Arc<RoomsStore>),
) -> Option<workers::MqttWorkerDeps> {
    wire_mqtt(
        &registry.deps,
        client,
        &bus.publisher.clone(),
        &Arc::clone(&dispatch.correlation),
        (&Arc::new(http_bridges::RulesMqttBridge::new(Arc::clone(rules))), rooms),
        adapter_count,
        version,
    )
}

fn open_rooms(registry: &registry_init::RegistrySlice) -> Arc<RoomsStore> {
    let store = registry.deps.store.as_ref();
    Arc::new(RoomsStore::that_waits_for_the_peer(workers::leads_a_pair(store, store)))
}

fn boot_stack(args: BootArgs) -> Box<BootedStack> {
    registry_init::log_internal_free("composition start");
    let interactive = Arc::new(dali2rust_platform::dali::WireActivity::new());
    let bus = spawn_bus_subscribers(args.bus_config, args.bus_id, Arc::clone(&interactive));
    let dispatch = HttpBusDispatch::for_bus(args.bus_config, args.bus_id, bus.publisher.clone());
    let (clock_wiring, registry, persisted) = boot_clock_and_registry(&args, &bus);
    let rules_store = Arc::new(dali2rust_rules_runtime::RulesStore::new());
    let rooms_store = open_rooms(&registry);
    let mqtt = boot_mqtt(
        args.mqtt_client, args.adapter_count, args.version, &registry, &bus, &dispatch, (&rules_store, &rooms_store),
    );
    let ota = OtaShared::default();
    let button_updates = Arc::new(ButtonUpdates::open(args.button_flash));
    let scheduling = resolve_scheduling_deps(
        (&registry.deps.store, &rooms_store),
        &dispatch.correlation,
        clock_wiring,
        args.hcl_config,
        args.poller_config,
        (&ota.hold, button_updates.hold()),
    );
    Box::new(BootedStack {
        bus_id: args.bus_id,
        adapter_count: args.adapter_count,
        bus,
        diagnostics_slots: Arc::clone(&dispatch.slots),
        dispatch,
        diagnostics_store: Arc::clone(&registry.deps.store),
        rules: RulesSlice { language: RulesLanguage::of_the_names_in(&registry.deps.store), store: rules_store },
        registry,
        scheduling,
        rooms_store,
        interactive,
        ws: wire_websocket(),
        mqtt: Mutex::new(mqtt),
        mqtt_counters: Arc::new(dali2rust_mqtt_runtime::MqttCounters::default()),
        ota,
        button_updates,
        persisted,
        bus_unit_identity: controller_identity(args.version, args.controller_hardware_id),
    })
}

fn wire_mqtt(
    registry: &workers::RegistryDeps,
    bundle: Option<dali2rust_platform::mqtt::MqttClientBundle>,
    publisher: &BusPublisher,
    correlation: &Arc<dali2rust_bus::CorrelationIdAllocator>,
    (rules, rooms): (&Arc<http_bridges::RulesMqttBridge>, &Arc<RoomsStore>),
    adapter_count: u8,
    version: &'static str,
) -> Option<workers::MqttWorkerDeps> {
    let bundle = bundle?;
    let store = &registry.store;
    let settings_watch = Arc::new(dali2rust_registry_runtime::RegistryApplyWatch::new(
        Arc::clone(&registry.counters),
    ));
    let link = bundle.client.link();
    Some(workers::MqttWorkerDeps {
        publisher: publisher.clone(),
        correlation: Arc::clone(correlation),
        client: bundle.client,
        incoming: bundle.incoming,
        link,
        read_port: store.clone(),
        settings: store.clone(),
        settings_watch,
        secret: store.clone(),
        role: store.clone(),
        rule_topics: Arc::clone(rules) as _,
        key_lights: Arc::clone(rules) as _,
        rooms: Arc::clone(rooms) as _,
        night: Arc::clone(rooms) as _,
        version,
        adapter_count,
    })
}

fn boot_clock_and_registry(
    args: &BootArgs,
    bus: &crate::runtime::bus_host::BusSubscribers,
) -> (ClockWiring, registry_init::RegistrySlice, Arc<PersistedConfigMark>) {
    let persisted = Arc::new(args.persistence_slices.clone().map_or_else(PersistedConfigMark::default, PersistedConfigMark::over));
    let slices = watch_persisted_config(args, &bus.publisher, &persisted);
    let clock_wiring = wire_wall_clock(args.wall_clock.clone(), &slices);
    let registry = init_registry_slice(
        args.adapter_count,
        slices,
        &bus.publisher,
        args.controller_hardware_id,
        Arc::clone(&clock_wiring.0),
        Arc::clone(&persisted),
    );
    persisted.edits.follow(Arc::new(http_bridges::OwnWritesBridge(Arc::clone(&registry.deps.store))));
    (clock_wiring, registry, persisted)
}

fn watch_persisted_config(
    args: &BootArgs,
    publisher: &BusPublisher,
    persisted: &Arc<PersistedConfigMark>,
) -> Option<Arc<dyn SliceStore>> {
    let inner = args.persistence_slices.clone()?;
    Some(Arc::new(WakeOnPersistSliceStore::new(
        inner,
        dali2rust_registry_runtime::transferable_slices(args.adapter_count),
        Arc::clone(persisted),
        publisher.clone(),
        args.bus_id,
    )))
}

struct SchedulingDeps {
    hcl: HclSchedulerDeps,
    poller: PollerWorkerDeps,
    wall_clock: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    persist_timezone: dali2rust_api::http::handlers::time::TimezonePersist,
}

type MaintenanceHolds<'a> =
    (&'a Arc<dali2rust_platform::firmware::MaintenanceHold>, &'a Arc<dali2rust_platform::firmware::MaintenanceHold>);

fn resolve_scheduling_deps(
    (store, rooms): (&Arc<RegistryStore>, &Arc<RoomsStore>),
    correlation: &Arc<dali2rust_bus::CorrelationIdAllocator>,
    clock_wiring: ClockWiring,
    hcl_config: dali2rust_hcl_runtime::HclConfig,
    poller_config: dali2rust_poller_runtime::PollerConfig,
    (hold, transfer): MaintenanceHolds<'_>,
) -> SchedulingDeps {
    let (wall_clock, persist_timezone) = clock_wiring;
    let hcl = hcl_deps((store, rooms), &wall_clock, correlation, hcl_config, hold);
    let poller = poller_deps(store, correlation, (hold, transfer), poller_config);
    SchedulingDeps {
        hcl,
        poller,
        wall_clock,
        persist_timezone,
    }
}

type ClockWiring = (
    Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    dali2rust_api::http::handlers::time::TimezonePersist,
);

fn wire_wall_clock(
    provided: Option<Arc<dali2rust_bsp::wall_clock::SystemWallClock>>,
    persistence_slices: &Option<Arc<dyn SliceStore>>,
) -> ClockWiring {
    let clock: Arc<dyn dali2rust_platform::wall_clock::WallClock> = provided
        .map(|clock| clock as Arc<dyn dali2rust_platform::wall_clock::WallClock>)
        .unwrap_or_else(|| Arc::new(dali2rust_bsp::wall_clock::SystemWallClock::new()));
    time_settings::hydrate_timezone(clock.as_ref(), persistence_slices.as_ref());
    let persist = time_settings::timezone_writer(persistence_slices.clone());
    (clock, persist)
}

fn hcl_deps(
    (store, rooms): (&Arc<RegistryStore>, &Arc<RoomsStore>),
    wall_clock: &Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    correlation: &Arc<dali2rust_bus::CorrelationIdAllocator>,
    config: dali2rust_hcl_runtime::HclConfig,
    hold: &Arc<dali2rust_platform::firmware::MaintenanceHold>,
) -> HclSchedulerDeps {
    let waits = workers::leads_a_pair(store.as_ref(), store.as_ref());
    let ledger = dali2rust_hcl_runtime::OverrideLedger::that_waits_for_the_peer(waits);
    let overrides: dali2rust_hcl_runtime::SharedOverrideLedger = Arc::new(Mutex::new(ledger));
    let says = dali2rust_hcl_runtime::SchedulesSay::new(Arc::clone(store) as _, Arc::clone(&overrides), Arc::clone(wall_clock));
    HclSchedulerDeps {
        rooms: Arc::new(http_bridges::LampsInRoomsBridge { rooms: Arc::clone(rooms) as _, lamps: Arc::clone(store) as _ }),
        says: Arc::new(says),
        overrides,
        read_port: Arc::clone(store) as Arc<dyn dali2rust_domain::registry::HclSchedulerReadPort>,
        clock: Arc::clone(wall_clock),
        correlation: Arc::clone(correlation),
        config,
        role: Arc::clone(store) as Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        hold: Arc::clone(hold),
    }
}

fn poller_deps(
    store: &Arc<RegistryStore>,
    correlation: &Arc<dali2rust_bus::CorrelationIdAllocator>,
    (hold, transfer): MaintenanceHolds<'_>,
    config: dali2rust_poller_runtime::PollerConfig,
) -> PollerWorkerDeps {
    PollerWorkerDeps {
        read_port: Arc::clone(store) as Arc<dyn dali2rust_domain::registry::PollerReadPort>,
        buttons: Arc::clone(store) as Arc<dyn dali2rust_domain::registry::ButtonWatchReadPort>,
        correlation: Arc::clone(correlation),
        role: Arc::clone(store) as Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        hold: Arc::clone(hold),
        transfer: Arc::clone(transfer),
        config,
    }
}

fn bus_wiring(
    bus_id: BusId,
    publisher: &dali2rust_bus::BusPublisher,
    slots: &Arc<dali2rust_api::confirmation_bridge::PendingConfirmationSlots>,
) -> BusWiring {
    BusWiring {
        bus_id,
        publisher: publisher.clone(),
        slots: Arc::clone(slots),
    }
}

struct ReadModelArgs {
    version: &'static str,
    role: Arc<dyn dali2rust_views::http::role::ControllerRolePort>,
    clock: Arc<dyn dali2rust_platform::clock::Clock>,
    publisher: dali2rust_bus::BusPublisher,
    slots: Arc<dali2rust_api::confirmation_bridge::PendingConfirmationSlots>,
    counters: RuntimeCounterHandles,
    store: Arc<RegistryStore>,
    gauges: http_bridges::PlatformGauges,
    redundancy_settings: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
    dali_settings: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
    transitions: dali2rust_redundancy_runtime::SharedTransitionLog,
    persisted: Arc<PersistedConfigMark>,
    ota: OtaShared,
    button_updates: Arc<ButtonUpdates>,
    firmware_port: Option<Arc<dyn dali2rust_platform::firmware::FirmwareUpdatePort>>,
    cluster: ClusterSlice,
    relay: (BusId, dali2rust_cluster_runtime::relay::RelayComposition),
}

fn redundancy_bridge(args: &ReadModelArgs) -> http_bridges::RedundancyBridge {
    http_bridges::RedundancyBridge::new(
        Arc::clone(&args.store),
        Arc::clone(&args.redundancy_settings),
        Arc::clone(&args.dali_settings),
        args.counters.clone(),
        Arc::clone(&args.transitions),
        Arc::clone(&args.persisted),
    )
}

fn read_model_ports(args: ReadModelArgs) -> ReadModelPorts {
    let redundancy = Arc::new(redundancy_bridge(&args));
    let uptime = dali2rust_platform::clock::Uptime::start(args.clock);
    let ClusterSlice { seams: cluster, info: cluster_info, lamps: cluster_lamps, inputs: cluster_inputs } = args.cluster;
    let cluster_relay = cluster_relay(&args.publisher, &cluster, args.relay);
    ReadModelPorts {
        diagnostics: Arc::new(http_bridges::DiagnosticsBridge::new(
            uptime.clone(),
            args.publisher.clone(),
            Arc::clone(&args.slots),
            args.counters.clone(),
            Arc::clone(&args.store),
        )),
        redundancy,
        stats_causes: Arc::new(http_bridges::StatsCausesBridge::new(
            args.counters.clone(),
            Arc::clone(&cluster.counters),
        )),
        stats: Arc::new(http_bridges::StatsBridge::new(
            uptime.clone(),
            args.publisher,
            args.slots,
            (args.counters, Arc::clone(&cluster.counters)),
            args.gauges,
        )),
        cluster: Arc::new(ClusterStatusBridge::new(cluster.presence)),
        cluster_info,
        cluster_lamps,
        cluster_inputs,
        cluster_relay,
        button_firmware: Arc::new(http_bridges::ButtonFirmwareBridge::new(args.button_updates, Arc::clone(&args.store))),
        firmware: Arc::new(http_bridges::FirmwareBridge::new(args.ota.state, args.firmware_port)),
        health: Arc::new(dali2rust_views::http::health_state::HealthView::new(
            dali2rust_domain::health::HealthService::new(uptime.clone(), args.version),
            Some(args.role),
        )),
        uptime,
    }
}

fn mqtt_cluster_ports(cluster: &ClusterSlice) -> dali2rust_mqtt_runtime::ClusterHaPorts {
    let presence = &cluster.seams.presence;
    let commands = Arc::new(ClusterCommandGate(Arc::clone(presence)));
    dali2rust_mqtt_runtime::ClusterHaPorts { face: Arc::clone(presence) as _, commands, info: Arc::clone(&cluster.info) }
}

struct ClusterCommandGate(Arc<ClusterPresence>);

impl dali2rust_mqtt_runtime::ClusterCommandGate for ClusterCommandGate {
    fn command_refusal(&self, channel: ClusterChannelKind) -> Option<&'static str> {
        command_refusal(self.0.own_status().mode, ClusterSourceClass::HomeAssistant, channel)
    }
}

struct ClusterSlice {
    seams: ClusterSeams,
    info: Arc<dyn dali2rust_views::http::cluster_info_state::ClusterInfoHttpState>,
    lamps: Arc<dyn dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState>,
    inputs: Arc<dyn dali2rust_views::http::cluster_inputs_state::ClusterInputsHttpState>,
}

impl ClusterSlice {
    fn open(composition: &ClusterComposition, store: &Arc<RegistryStore>) -> Self {
        let seams = ClusterSeams::new(composition);
        let _http_side = small_objects_in_psram();
        let lamps = cluster_lamps_bridge(store, &seams);
        let info = cluster_info_bridge(store, &seams, Arc::clone(&lamps));
        let inputs = cluster_inputs_bridge(store, &seams);
        Self { seams, info, lamps, inputs }
    }
}

fn cluster_info_bridge(
    store: &Arc<RegistryStore>,
    seams: &ClusterSeams,
    lamps: Arc<dyn dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState>,
) -> Arc<dyn dali2rust_views::http::cluster_info_state::ClusterInfoHttpState> {
    let registry = ClusterRegistryPorts {
        settings: Arc::clone(store) as _,
        records: Arc::clone(store) as _,
        parts: Arc::clone(store) as _,
        copies: Arc::clone(store) as _,
        groups: Arc::clone(store) as _,
    };
    let (info, presence) = (Arc::clone(&seams.info) as _, Arc::clone(&seams.presence) as _);
    Arc::new(ClusterInfoBridge::new(registry, (info, lamps), (presence, Arc::clone(&seams.switches) as _)))
}

fn cluster_relay(
    publisher: &dali2rust_bus::BusPublisher,
    seams: &ClusterSeams,
    (bus_id, composition): (BusId, dali2rust_cluster_runtime::relay::RelayComposition),
) -> Arc<dyn dali2rust_domain::cluster_relay::ClusterRelayPort> {
    Arc::new(dali2rust_cluster_runtime::relay::ClusterRelay::new(dali2rust_cluster_runtime::relay::RelayPorts {
        publisher: publisher.clone(),
        bus_id,
        presence: Arc::clone(&seams.presence) as _,
        shown: Arc::clone(&seams.info) as _,
        composition,
        counters: Arc::clone(&seams.counters),
    }))
}

fn cluster_lamps_bridge(
    store: &Arc<RegistryStore>,
    seams: &ClusterSeams,
) -> Arc<dyn dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState> {
    let own = OwnLampPorts {
        settings: Arc::clone(store) as _,
        lamps: Arc::clone(store) as _,
        virtual_lamps: Arc::clone(store) as _,
        parts: Arc::clone(store) as _,
    };
    let (cache, info, presence) = (Arc::clone(&seams.lamps) as _, Arc::clone(&seams.info) as _, Arc::clone(&seams.presence) as _);
    Arc::new(ClusterLampsBridge::new(own, (cache, info), presence))
}

fn cluster_inputs_bridge(
    store: &Arc<RegistryStore>,
    seams: &ClusterSeams,
) -> Arc<dyn dali2rust_views::http::cluster_inputs_state::ClusterInputsHttpState> {
    Arc::new(ClusterInputsBridge {
        settings: Arc::clone(store) as _,
        home_assistant: Arc::clone(store) as _,
        registry: Arc::clone(store) as _,
        cache: Arc::clone(&seams.inputs) as _,
        presence: Arc::clone(&seams.presence) as _,
    })
}

#[derive(Default)]
pub struct HttpTestPorts {
    pub mqtt_client: Option<dali2rust_platform::mqtt::MqttClientBundle>,
    pub network_link: Option<Arc<dyn dali2rust_platform::net::NetworkLink>>,
    pub cpu_load: Option<Arc<dyn dali2rust_platform::cpu_load::CpuLoadPort>>,
    pub poller_config: dali2rust_poller_runtime::PollerConfig,
    pub display_panel: Option<Arc<Mutex<dyn dali2rust_display_runtime::DisplayPanel>>>,
    pub button_flash: Option<Arc<dyn dali2rust_bsp::slice_store_core::RawFlash>>,
    pub clock: Option<Arc<dyn dali2rust_platform::clock::Clock>>,
    pub wall_clock: Option<Arc<dali2rust_bsp::wall_clock::SystemWallClock>>,
    pub cluster: Option<ClusterComposition>,
}

pub fn build_http_test_stack<T: DaliTransport + Send + 'static>(
    version: &'static str,
    transport: Arc<Mutex<T>>,
    config: BusConfig,
    runtime_config: DaliRuntimeConfig,
    persistence_slices: Option<Arc<dyn SliceStore>>,
    web_assets: &'static [StaticAsset],
    ports: HttpTestPorts,
) -> (Router, Arc<WsHub>, Box<BusStackRuntime>) {
    build_router_with_bus_and_transport(
        version,
        transport,
        ports.display_panel.map_or_else(HardwareDisplay::none, HardwareDisplay::panel),
        StackOptions {
            bus_config: config,
            runtime_config,
            hcl_config: dali2rust_hcl_runtime::HclConfig {
                tick_period_ms: 250,
                command_timeout_ms: 500,
            },
            adapter_count: 2,
            persistence_slices,
            web_assets,
            poller_config: ports.poller_config,
            mqtt_client: ports.mqtt_client,
            network_link: ports.network_link,
            cpu_load: ports.cpu_load,
            firmware_update: Some(crate::ota::FirmwareUpdatePorts::host()),
            button_flash: ports.button_flash,
            clock: ports.clock,
            wall_clock: ports.wall_clock,
            cluster: ports.cluster.unwrap_or_default(),
            ..StackOptions::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use dali2rust_api::confirmation_bridge::PendingConfirmationSlots;
    use dali2rust_bus::BusHost;
    use dali2rust_platform::clock::Clock;
    use dali2rust_test_support::SettableClock;

    use super::*;

    const BOOTED_AT_MS: u64 = 1_000;
    const NOW_MS: u64 = 3_250;

    #[test]
    fn diagnostics_and_stats_report_one_uptime_read_off_the_one_clock() {
        let clock = Arc::new(SettableClock::at(BOOTED_AT_MS));
        let (_host, publisher, ()) = BusHost::spawn(BusConfig::default(), |_registry| ());
        let store = Arc::new(RegistryStore::with_adapter_count(1));
        let ports = read_model_ports(ReadModelArgs {
            version: "0.1.0-test",
            role: Arc::new(http_bridges::RoleBridge::new(Arc::clone(&store) as _, Arc::clone(&store) as _)),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            publisher,
            slots: Arc::new(PendingConfirmationSlots::new()),
            counters: RuntimeCounterHandles::default(),
            store: Arc::clone(&store),
            gauges: http_bridges::PlatformGauges::default(),
            redundancy_settings: Arc::clone(&store)
                as Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
            dali_settings: Arc::clone(&store) as Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
            transitions: Arc::default(),
            persisted: Arc::default(),
            button_updates: Arc::new(ButtonUpdates::open(None)),
            ota: OtaShared::default(),
            firmware_port: None,
            cluster: ClusterSlice::open(&ClusterComposition::default(), &store),
            relay: (BusId::default(), dali2rust_cluster_runtime::relay::RelayComposition::default()),
        });

        clock.set(NOW_MS);

        let expected = NOW_MS - BOOTED_AT_MS;
        assert_eq!(ports.diagnostics.diagnostics_dto().uptime_ms, expected);
        assert_eq!(ports.stats.stats_dto().controller.uptime_ms, expected);
        assert_eq!(ports.uptime.elapsed_ms(), expected, "the uptime health and the controller summary are built from");
    }
}
