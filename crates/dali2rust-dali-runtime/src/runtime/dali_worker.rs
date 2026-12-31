use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use dali2rust_bsp::std_thread_stack;
use dali2rust_bsp::unix_clock::unix_wall_clock_millis;
use dali2rust_bus::{BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx, PublishResult};
use dali2rust_contracts::bus::{
    build_confirmation_envelope, build_confirmation_envelope_violation,
    build_confirmation_envelope_with_product_error,
};
use dali2rust_contracts::msg::DeliveryStatus;
use dali2rust_contracts::msg::{
    BusCommandPayload, CommandEnvelope, ConfirmationEnvelope, DaliProgramGroupMembershipCommand,
    DaliProgramTarget, DaliRecallLastActiveLevelCommand, DaliTargetScope, DiscoveryMode,
    ErrorCode, EventEnvelope, HclTargetScope, LightSetpoint, OperationWorkerSignal, Origin,
    RuntimeSource,
};
use dali2rust_contracts::{is_cluster_repeat, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::commands::dali_command_from_wire;
use dali2rust_domain::dali::commands::DaliResponse;
use dali2rust_domain::dali::ses::{command_priority, TransactionPriority};
use dali2rust_domain::dali::controller::{DaliApplicationController, LineWait, WireFault, WireHold};
use dali2rust_domain::dali::frame::{ForwardFrame, HoldCause};
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::registry::RegistryReadPort;
use dali2rust_domain::rooms::{NoTable, TableLightReadPort};
use dali2rust_platform::dali::WirePriority;

use crate::runtime::config::DaliRuntimeConfig;
use dali2rust_domain::dali::devices::dt8_color::gear_features_automatic_activation;
use dali2rust_domain::dali::dev103::bus_unit::TestFrame;
use dali2rust_domain::dali::dev105::{FirmwareBlockReadPort, NoFirmwareBlocks};

use crate::runtime::required_publish::Kind as PublishKind;
use crate::runtime::executor::arbitration;
use crate::runtime::executor::bus_unit;
use dali2rust_domain::dali::dev103::event::power_notification;
use crate::runtime::executor::bus_health::probe_bus_health;
use crate::runtime::executor::group_presence::probe_group_presence;
use crate::runtime::executor::{
    apply_broadcast_target_state, apply_group_target_state, apply_short_target_state,
    apply_with_sequence_retry, ready_for_color, stage_color_on_all, switch_on_staged, unfinished, AssertRgbwafControl,
    ColorWritePolicy, RepairAutoActivation, AUTO_ACTIVATION_UNRESTORED,
    commission_next_unaddressed_with_retry_budget, detect_device,
    change_short_address, discover_known_control_gear_with_retry_budget, identify_device,
    program_group_membership, replace_device, run_commissioning_step,
    read_attributes,
    read_memory_bank, group_address, send_standard, write_short_attributes, DiscoveredDevice,
    SemanticDaliError, VL_UNBOUND_MESSAGE,
};
use dali2rust_bsp::esp_thread;

mod arbitration_probe;
mod attribute_read;
mod blocked;
mod button_identity;
mod button_replace;
mod button_reset;
mod button_settings;
mod button_statistics;
mod button_status;
mod commissioning;
mod counters;
mod dev103;
mod dev103_manual;
mod device_firmware;
mod event_setup;
mod key_save;
mod lamp_power;
mod discovery;
mod level_transition;
mod membership;
mod memory_bank;
mod of_a_schedule;
mod program_outcome;
mod publish;
mod scene;
mod scheduling;
mod stop_fade;
mod table_light;
mod target_address;
mod target_state;
mod wire;
mod write_attributes;

use arbitration_probe::handle_arbitration_probe;
use attribute_read::handle_read_attributes;
use blocked::{adapter_command_blocked, controller_passive_blocked, controller_quiescent_blocked, GateHolds};
use dev103::{
    handle_103_commission, handle_103_identify, handle_103_instance_configure, handle_103_scan,
};
use commissioning::{
    handle_addressing, handle_commissioning_step, handle_identify_device,
    handle_replace_device,
};
pub use counters::DaliWorkerCounters;
use discovery::handle_discover_devices;
use membership::handle_program_group_membership;
use memory_bank::{
    handle_read_memory_bank, handle_write_memory_luminaire, publish_memory_bank_preset, BankRead,
    MEMORY_BANK_CHUNK_LOST,
};
use program_outcome::{ProgramOutcomeSink, resolve_membership_short};
pub use publish::DALI_WORKER_REQUIRED_EVENTS;
use publish::{
    answer_each_failed, answer_each_ok, answer_each_refused, count_failure, count_lost_fact, Answer, emit_execution_failed,
    emit_execution_failed_with_product_error, fail_operation_over_lost_fact, EXECUTION_FAILED,
    publish_closing_fact_or_fail, publish_confirmation_ok, publish_confirmation_typed,
    publish_event_required, publish_event_typed, publish_operation_worker_signal,
    publish_worker_failed, publish_worker_started, publish_worker_succeeded,
};
use scene::{
    handle_program_scene, handle_recall_last_active_level, handle_recall_scene,
    scene_levels_fixed,
};
use scheduling::run_command_loop;
use lamp_power::handle_lamp_power_read;
use stop_fade::handle_stop_fade;
use level_transition::{handle_level_transition, LevelTransitionRequest};
use table_light::JustTold;
use target_state::handle_set_target_state;
use wire::process_wire_payload;
use write_attributes::handle_write_attributes;

pub struct WorkerSources {
    pub firmware: Arc<dyn FirmwareBlockReadPort>,
    pub table: Arc<dyn TableLightReadPort>,
}

struct WorkerInputs<C> {
    cmd_rx: BusSubscriberRx,
    controller: C,
    runtime_config: DaliRuntimeConfig,
    read_port: Arc<dyn RegistryReadPort>,
    publisher: BusPublisher,
    adapter_id: BusId,
    counters: Arc<DaliWorkerCounters>,
    interactive: Arc<dali2rust_platform::dali::WireActivity>,
    correlation: Arc<dali2rust_bus::CorrelationIdAllocator>,
    sources: WorkerSources,
    settings_stage: button_settings::SettingsStage,
    identifications: button_status::Identifications,
}

#[allow(
    clippy::too_many_arguments,
    reason = "the public entry point of the composition root and the integration tests; each argument is a distinct wired handle"
)]
pub fn spawn_dali_worker<C: DaliApplicationController + Send + 'static>(
    cmd_rx: BusSubscriberRx,
    controller: C,
    runtime_config: DaliRuntimeConfig,
    read_port: Arc<dyn RegistryReadPort>,
    publisher: BusPublisher,
    adapter_id: BusId,
    counters: Arc<DaliWorkerCounters>,
    interactive: Arc<dali2rust_platform::dali::WireActivity>,
    correlation: Arc<dali2rust_bus::CorrelationIdAllocator>,
) -> std::thread::JoinHandle<()> {
    spawn_dali_worker_with_sources(
        cmd_rx,
        controller,
        runtime_config,
        read_port,
        publisher,
        adapter_id,
        counters,
        interactive,
        correlation,
        WorkerSources { firmware: Arc::new(NoFirmwareBlocks), table: Arc::new(NoTable) },
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "the entry point above plus the read ports over what other workers keep"
)]
pub fn spawn_dali_worker_with_sources<C: DaliApplicationController + Send + 'static>(
    cmd_rx: BusSubscriberRx,
    controller: C,
    runtime_config: DaliRuntimeConfig,
    read_port: Arc<dyn RegistryReadPort>,
    publisher: BusPublisher,
    adapter_id: BusId,
    counters: Arc<DaliWorkerCounters>,
    interactive: Arc<dali2rust_platform::dali::WireActivity>,
    correlation: Arc<dali2rust_bus::CorrelationIdAllocator>,
    sources: WorkerSources,
) -> std::thread::JoinHandle<()> {
    let mut inputs = Box::new(WorkerInputs {
        cmd_rx,
        controller,
        runtime_config,
        read_port,
        publisher,
        adapter_id,
        counters,
        interactive,
        correlation,
        sources,
        settings_stage: button_settings::SettingsStage::default(),
        identifications: button_status::Identifications::default(),
    });
    esp_thread::spawn_named_stack(
        c"dali_worker",
        std_thread_stack::COMMAND_WORKER_STACK,
        move || run_command_loop(&mut inputs),
    )
}

#[derive(Clone, Copy)]
struct WorkerEnv<'a> {
    runtime_config: DaliRuntimeConfig,
    read_port: &'a dyn RegistryReadPort,
    publisher: &'a BusPublisher,
    interactive: &'a dali2rust_platform::dali::WireActivity,
    adapter_id: BusId,
    counters: &'a DaliWorkerCounters,
    correlation: &'a dali2rust_bus::CorrelationIdAllocator,
    firmware: &'a dyn FirmwareBlockReadPort,
    table: &'a dyn TableLightReadPort,
    just_told: &'a JustTold,
    settings_stage: &'a button_settings::SettingsStage,
    identifications: &'a button_status::Identifications,
}

#[inline(never)]
fn refused_by_gates(
    ce: &dali2rust_contracts::msg::CommandEnvelope,
    read_port: &dyn RegistryReadPort,
    adapter_id: BusId,
    riders: &[u64],
    publisher: &BusPublisher,
    counters: &DaliWorkerCounters,
) -> bool {
    let answer = Answer { correlation_id: ce.meta.correlation_id, riders };
    controller_passive_blocked(ce, read_port, adapter_id, answer, publisher, counters)
        || controller_quiescent_blocked(ce, read_port, adapter_id, answer, publisher, counters)
        || adapter_command_blocked(ce, read_port, adapter_id, answer, publisher, counters)
}

fn process_one(
    frame: BusFrame,
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    riders: &[u64],
) {
    let BusFrame::Command(ce_arc) = frame else {
        return;
    };
    let ce = ce_arc.as_ref();
    let meta = &ce.meta;
    if BusId(meta.target_adapter_id) != env.adapter_id {
        return;
    }
    let correlation_id = meta.correlation_id;
    let origin = meta.origin;
    if crate::runtime::priority::wire_priority(ce.payload.variant_name(), origin)
        .is_some_and(|priority| priority != WirePriority::Unattended)
    {
        env.interactive.note_activity();
    }
    if refused_by_gates(ce, env.read_port, env.adapter_id, riders, env.publisher, env.counters) {
        return;
    }

    env.counters.commands_handled.fetch_add(1, Ordering::Relaxed);
    dispatch_dali_command(
        &ce.payload,
        controller,
        env,
        Answer { correlation_id, riders },
        origin,
    );
}

dali2rust_contracts::dispatch_bus_commands! {
    pub const DALI_WORKER_HANDLED_COMMANDS;
    fn dispatch_dali_command(
        payload: &BusCommandPayload,
        controller: &mut impl DaliApplicationController,
        env @ &WorkerEnv { read_port, publisher, adapter_id, counters, .. }: &WorkerEnv<'_>,
        Answer { correlation_id, riders }: Answer<'_>,
        origin: Origin,
    );
    payload = payload;
    ignored = { counters.ignored_commands.fetch_add(1, Ordering::Relaxed); };
    DaliCommandPayload(pl) => process_wire_payload(controller, publisher, correlation_id, pl, counters),
    DaliDiscoverDevicesCommand(dc) => handle_discover_devices(controller, env, correlation_id, dc),
    DaliReadAttributesCommand(ar) => handle_read_attributes(controller, env, correlation_id, origin, ar),
    DaliReadMemoryBankCommand(mb) => handle_read_memory_bank(
        controller,
        &BankRead {
            publisher,
            adapter_id,
            correlation_id,
            registry_adapter_id: mb.registry_adapter_id,
            short_address: mb.short_address,
            counters,
        },
        mb,
    ),
    DaliWriteMemoryLuminaireCommand(command) => handle_write_memory_luminaire(
        controller,
        &BankRead {
            publisher,
            adapter_id,
            correlation_id,
            registry_adapter_id: command.registry_adapter_id,
            short_address: command.short_address,
            counters,
        },
        read_port.physical_device_identity(command.registry_adapter_id, command.short_address),
        command,
    ),
    DaliProgramGroupMembershipCommand(command) => handle_program_group_membership(
        controller,
        read_port,
        publisher,
        adapter_id,
        correlation_id,
        command,
        counters,
    ),
    DaliProgramSceneCommand(command) => handle_program_scene(controller, env, correlation_id, command),
    DaliRecallSceneCommand(command) => handle_recall_scene(
        controller,
        env,
        &scene::RecallOutcome {
            publisher,
            adapter_id,
            correlation_id,
            source: RuntimeSource::from_origin(origin).unwrap_or(RuntimeSource::Api),
            counters,
        },
        command,
    ),
    DaliRecallLastActiveLevelCommand(command) =>
        handle_recall_last_active_level(controller, env, correlation_id, origin, command),
    DaliRecallLevelPresetCommand(command) =>
        handle_level_transition(controller, env, correlation_id, origin, &LevelTransitionRequest::from(command)),
    DaliDimCommand(command) =>
        handle_level_transition(controller, env, correlation_id, origin, &LevelTransitionRequest::from(command)),
    DaliStepCommand(command) =>
        handle_level_transition(controller, env, correlation_id, origin, &LevelTransitionRequest::from(command)),
    DaliStopFadeCommand(command) => handle_stop_fade(controller, env, correlation_id, origin, command),
    DaliSetTargetStateCommand(ts) => handle_set_target_state(
        controller,
        env,
        Answer { correlation_id, riders },
        origin,
        ts,
    ),
    DaliWriteAttributesCommand(w) => handle_write_attributes(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        w,
        counters,
    ),
    DaliReplaceDeviceCommand(rp) => handle_replace_device(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        rp,
        counters,
    ),
    DaliCommissioningStepCommand(st) => handle_commissioning_step(
        controller,
        publisher,
        correlation_id,
        st,
        counters,
    ),
    DaliAddressingCommand(ac) => handle_addressing(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        ac,
        counters,
    ),
    DaliIdentifyDeviceCommand(id) => handle_identify_device(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        id,
        counters,
    ),
    Dali103HandoverCommand(h) => handle_handover(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        h,
        counters,
    ),
    Dali103ArbitrationProbeCommand(probe) => handle_arbitration_probe(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        probe,
        counters,
    ),
    Dali103TestFrameCommand(test) => handle_test_frame(controller, publisher, correlation_id, test, counters),
    Dali103PowerNotificationCommand(notification) => {
        handle_power_notification(controller, publisher, correlation_id, notification, counters)
    },
    DaliGroupPresenceProbeCommand(probe) => handle_group_presence_probe(controller, publisher, adapter_id, correlation_id, probe),
    DaliLampPowerReadCommand(read) => handle_lamp_power_read(controller, env, correlation_id, read),
    DaliBusHealthProbeCommand(probe) => handle_bus_health_probe(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        probe,
        counters,
    ),
    Dali103ScanCommand(sc) => handle_103_scan(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        sc,
        counters,
    ),
    Dali103CommissionCommand(cm) => handle_103_commission(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        env.read_port.known_input_short_addresses(cm.registry_adapter_id),
        cm,
        counters,
    ),
    Dali103InstanceConfigureCommand(cfg) => handle_103_instance_configure(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        cfg,
        counters,
    ),
    Dali103FeedbackConfigureCommand(fb) => dev103::handle_103_feedback_configure(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        fb,
        counters,
    ),
    Dali103FeedbackDriveCommand(fd) => dev103::handle_103_feedback_drive(
        controller,
        publisher,
        correlation_id,
        fd,
        counters,
    ),
    Dali103InstanceActionCommand(action) => dev103::handle_103_instance_action(
        controller,
        publisher,
        read_port,
        correlation_id,
        action,
        counters,
    ),
    Dali103IdentifyCommand(id) => handle_103_identify(controller, env, correlation_id, id),
    Dali103ApplicationControllerSetCommand(set) => dev103::handle_103_application_controller_set(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        set,
        counters,
    ),
    Dali103ManualConfigSetCommand(set) => dev103_manual::handle_103_manual_config_set(
        controller,
        publisher,
        adapter_id,
        correlation_id,
        set,
        counters,
    ),
    Dali103ButtonStatusReadCommand(read) => button_status::handle_button_status_read(controller, env, correlation_id, read),
    Dali103ButtonSettingsReadCommand(read) =>
        button_settings::handle_button_settings_read(controller, env, correlation_id, origin, read),
    Dali103ButtonStatisticsReadCommand(read) =>
        button_statistics::handle_button_statistics_read(controller, env, correlation_id, origin, read),
    Dali103ButtonSettingsStageCommand(chunk) => env.settings_stage.put(correlation_id, chunk),
    Dali103ButtonSettingsWriteCommand(write) =>
        button_settings::handle_button_settings_write(controller, env, correlation_id, origin, write),
    Dali103EventSetupCommand(setup) => event_setup::handle_event_setup(controller, env, correlation_id, origin, setup),
    Dali103KeySaveCommand(save) => key_save::handle_key_save(controller, env, correlation_id, origin, save),
    Dali103ButtonReplaceCommand(replace) =>
        button_replace::handle_button_replace(controller, env, correlation_id, origin, replace),
    Dali103ButtonResetCommand(reset) =>
        button_reset::handle_button_reset(controller, env, correlation_id, origin, reset),
    Dali103ButtonIdentityReadCommand(read) =>
        button_identity::handle_button_identity_read(controller, env, correlation_id, read),
    Dali103KnobRecentreCommand(knob) =>
        button_settings::handle_knob_recentre(controller, env, correlation_id, origin, knob),
    Dali105FirmwareStepCommand(step) =>
        device_firmware::handle_firmware_step(controller, env, correlation_id, origin, step),
    Dali105FirmwareBlockCommand(block) =>
        device_firmware::handle_firmware_block(controller, env, correlation_id, origin, block),
}

fn handle_bus_health_probe(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    cmd: &dali2rust_contracts::msg::DaliBusHealthProbeCommand,
    counters: &DaliWorkerCounters,
) {
    let probe = match probe_bus_health(controller, cmd.query_power_failure) {
        Ok(probe) => probe,
        Err(error) => return end_bus_health_probe_without_verdict(publisher, correlation_id, error, counters),
    };
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Poller),
        dali2rust_contracts::msg::DaliBusHealthProbedEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            control_answered: probe.control_answered,
            lamp_failure: probe.lamp_failure,
            power_cycle_seen: probe.power_cycle_seen,
        },
    );
    publish_event_typed(publisher, ev);
}

fn handle_group_presence_probe(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    cmd: &dali2rust_contracts::msg::DaliGroupPresenceProbeCommand,
) {
    let presence = probe_group_presence(controller, cmd.group_id);
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::DaliGroupPresenceProbedEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            group_id: cmd.group_id,
            presence,
        },
    );
    publish_event_typed(publisher, ev);
}

fn end_bus_health_probe_without_verdict(
    publisher: &BusPublisher,
    correlation_id: u64,
    error: SemanticDaliError,
    counters: &DaliWorkerCounters,
) {
    let error = error.held_as_preempted();
    if !error.is_preempted() {
        counters.bus_health_probe_failed.fetch_add(1, Ordering::Relaxed);
    }
    emit_execution_failed_with_product_error(publisher, correlation_id, counters, error.code(), error.message());
}

fn handle_handover(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    cmd: &dali2rust_contracts::msg::Dali103HandoverCommand,
    counters: &DaliWorkerCounters,
) {
    if let Err(error) = arbitration::enable_peer_controller(controller, cmd.peer_short_address) {
        count_failure(counters, error);
        emit_execution_failed_with_product_error(
            publisher,
            correlation_id,
            counters,
            error.code(),
            error.message(),
        );
        return;
    }
    let sent = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Poller),
        dali2rust_contracts::msg::Dali103HandoverSentEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            peer_short_address: cmd.peer_short_address,
        },
    );
    publish_event_typed(publisher, sent);
    stand_down_after_handover(publisher, adapter_id, counters);
    publish_confirmation_ok(publisher, correlation_id, counters);
}

fn stand_down_after_handover(
    publisher: &BusPublisher,
    adapter_id: BusId,
    counters: &DaliWorkerCounters,
) {
    let cmd = dali2rust_contracts::msg::DaliSettingsUpdateCommand {
        patch_mask: dali2rust_contracts::msg::DaliSettingsUpdateCommand::PATCH_APPLICATION_ACTIVE,
        dt8_auto_activation_repair: false,
        dt8_rgbwaf_control_assert: false,
        application_active: false,
        device_short_address: u8::MAX,
        power_cycle_notification: false,
        by_redundancy: true,
    };
    let ce = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        dali2rust_contracts::CORRELATION_NONE,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Poller),
        cmd,
    );
    if publisher.try_publish(
        dali2rust_bus::BusChannel::Commands,
        dali2rust_bus::BusFrame::command(ce),
    ) != dali2rust_bus::PublishResult::Queued
    {
        counters
            .handover_stand_down_failed
            .fetch_add(1, Ordering::Relaxed);
    }
}

fn handle_test_frame(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    correlation_id: u64,
    cmd: &dali2rust_contracts::msg::Dali103TestFrameCommand,
    counters: &DaliWorkerCounters,
) {
    let request = TestFrame { data: cmd.data, dtr: cmd.dtr };
    let sent = bus_unit::send_test_frame(controller, request).map_err(|bus_unit::TestFrameFailed(held)| held);
    confirm_sent(sent, publisher, correlation_id, counters);
}

// IEC 62386-103 §9.12.2
fn handle_power_notification(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    correlation_id: u64,
    cmd: &dali2rust_contracts::msg::Dali103PowerNotificationCommand,
    counters: &DaliWorkerCounters,
) {
    let frame = power_notification(cmd.short_address, cmd.device_groups).as_bytes();
    let sent = controller.send_frame24(frame, false).map(drop).map_err(|error| error.held());
    confirm_sent(sent, publisher, correlation_id, counters);
}

fn confirm_sent(
    sent: Result<(), Option<HoldCause>>,
    publisher: &BusPublisher,
    correlation_id: u64,
    counters: &DaliWorkerCounters,
) {
    match sent {
        Ok(()) => publish_confirmation_ok(publisher, correlation_id, counters),
        Err(Some(cause)) => {
            answer_each_refused(publisher, &[correlation_id], counters, (ErrorCode::Conflict, cause.message()));
        }
        Err(None) => {
            counters.execution_failed.fetch_add(1, Ordering::Relaxed);
            emit_execution_failed(publisher, correlation_id, counters);
        }
    }
}

#[cfg(test)]
mod tests;
