use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, PublishResult};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, CommissioningStep, DaliProgramTarget, DaliTargetScope,
    DeliveryStatus, DiscoveryMode, ErrorCode, GroupMembershipAction, HclTargetScope,
    LightSetpoint, MemoryBankReadPreset, OperationWorkerSignal, PowerState, SceneProgramAction,
};
use dali2rust_contracts::msg::{
    Dali103InstanceAction, DaliSetTargetStateCommand, Origin, RuntimeSource,
};
use dali2rust_contracts::{msg as m, SOURCE_ID_UNSPECIFIED};
use dali2rust_dali_runtime::{spawn_dali_worker, DaliWorkerCounters};
use dali2rust_domain::dali::banks::IdentityRead;
use dali2rust_domain::dali::commands::{DaliCommand, DaliResponse};
use dali2rust_domain::dali::controller::{DaliApplicationController, DaliProductController};
use dali2rust_domain::dali::devices::DeviceType;
use dali2rust_domain::dali::frame::ForwardFrame;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::ses::DaliSession;
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::dali::db4b::{ButtonSerial, KnownButton};
use dali2rust_domain::key_actions::save::ListeningKey;
use dali2rust_domain::registry::{
    AdapterSnapshot, ButtonSettingsCopy, InputInstanceCopy, InputInstanceTypeReadPort, RegistryReadPort, VirtualLampSnapshot,
};
use dali2rust_test_support::bus::{recv_confirmation_for, recv_matching_frame};

const CONFIRMATION_WAIT: Duration = Duration::from_secs(4);
const FRAME_WAIT: Duration = Duration::from_secs(8);

fn setpoint(level: u8) -> LightSetpoint {
    LightSetpoint {
        power: PowerState::On,
        level: Some(level),
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
enum ControllerMode {
    NoAnswer,
    DiscoveryDt6 { short_address: u8 },
    Error,
    PowerOnLevelHeld(u8),
}

struct TestController {
    mode: ControllerMode,
    session: DaliSession,
    sent: Arc<std::sync::Mutex<Vec<DaliCommand>>>,
    sent24: Arc<std::sync::Mutex<Vec<[u8; 3]>>>,
    sent32: Arc<std::sync::Mutex<Vec<[u8; 4]>>>,
}

impl TestController {
    fn new(mode: ControllerMode, sent: Arc<std::sync::Mutex<Vec<DaliCommand>>>) -> Self {
        Self {
            mode,
            session: DaliSession::new(),
            sent,
            sent24: Arc::new(std::sync::Mutex::new(Vec::new())),
            sent32: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }
}

impl DaliProductController for TestController {
    type Error = ();

    fn send_command(&mut self, cmd: &DaliCommand) -> Result<DaliResponse, Self::Error> {
        self.sent.lock().expect("sent lock").push(*cmd);
        match self.mode {
            ControllerMode::NoAnswer => Ok(DaliResponse::NoAnswer),
            ControllerMode::Error => Err(()),
            ControllerMode::DiscoveryDt6 { short_address } => match *cmd {
                DaliCommand::Standard {
                    address: DaliAddress::Short(sa),
                    command: StandardCommand::QueryDeviceType,
                } if sa == short_address => Ok(DaliResponse::Answer(6)),
                DaliCommand::Standard {
                    address: DaliAddress::Short(sa),
                    command: StandardCommand::QueryNextDeviceType,
                } if sa == short_address => Ok(DaliResponse::NoAnswer),
                _ => Ok(DaliResponse::NoAnswer),
            },
            ControllerMode::PowerOnLevelHeld(held) => match *cmd {
                DaliCommand::Standard { command: StandardCommand::QueryPowerOnLevel, .. } => {
                    Ok(DaliResponse::Answer(held))
                }
                _ => Ok(DaliResponse::NoAnswer),
            },
        }
    }

    fn session(&self) -> &DaliSession {
        &self.session
    }
}

impl DaliApplicationController for TestController {
    fn send_raw(
        &mut self,
        _frame: ForwardFrame,
        _expects_backward: bool,
    ) -> Result<DaliResponse, Self::Error> {
        Ok(DaliResponse::NoAnswer)
    }

    fn send_frame24(
        &mut self,
        frame: [u8; 3],
        _expects_backward: bool,
    ) -> Result<DaliResponse, dali2rust_domain::dali::controller::Frame24Fault> {
        self.sent24.lock().expect("sent24 lock").push(frame);
        Ok(DaliResponse::NoAnswer)
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn send_frame32(
        &mut self,
        frame: [u8; 4],
        _expects_backward: bool,
    ) -> Result<DaliResponse, dali2rust_domain::dali::controller::Frame32Fault> {
        self.sent32.lock().expect("sent32 lock").push(frame);
        Ok(DaliResponse::NoAnswer)
    }

    fn supports_frame32(&self) -> bool {
        true
    }
}

#[derive(Default)]
struct TestReadPort {
    enabled: bool,
    known_shorts: Vec<u8>,
    bindings: HashMap<(u8, u8), u8>,
    gear_features: HashMap<(u8, u8), u8>,
    repair_forbidden: std::collections::HashSet<(u8, u8)>,
    passive: bool,
    quiescent: bool,
    instance_types: HashMap<(u8, u8, u8), u8>,
}

impl InputInstanceTypeReadPort for TestReadPort {
    fn input_instance_type(&self, adapter_id: u8, short: u8, instance: u8) -> Option<u8> {
        self.instance_types.get(&(adapter_id, short, instance)).copied()
    }
}

impl RegistryReadPort for TestReadPort {
    fn application_controller_active(&self) -> bool {
        !self.passive
    }

    fn controller_quiescent(&self) -> bool {
        self.quiescent
    }

    fn virtual_lamp_snapshot(&self, _adapter_id: u8, _virtual_lamp_id: u8) -> VirtualLampSnapshot {
        VirtualLampSnapshot::default()
    }

    fn virtual_lamp_binding_short(&self, adapter_id: u8, virtual_lamp_id: u8) -> Option<u8> {
        self.bindings.get(&(adapter_id, virtual_lamp_id)).copied()
    }

    fn physical_dt8_gear_features(&self, adapter_id: u8, short_address: u8) -> Option<u8> {
        self.gear_features.get(&(adapter_id, short_address)).copied()
    }

    fn physical_dt8_rgbwaf_control_assert_allowed(&self, _adapter_id: u8, _short: u8) -> bool {
        false
    }

    fn physical_dt8_auto_activation_repair_allowed(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> bool {
        !self.repair_forbidden.contains(&(adapter_id, short_address))
    }

    fn apply_on_discovery_armed(&self, _adapter_id: u8) -> bool {
        false
    }

    fn adapter_snapshot(&self, _adapter_id: u8) -> AdapterSnapshot {
        AdapterSnapshot {
            enabled: self.enabled,
        }
    }

    fn known_physical_short_addresses(&self, _adapter_id: u8) -> Vec<u8> {
        self.known_shorts.clone()
    }

    fn first_free_short_address(&self, _adapter_id: u8) -> Option<u8> {
        (0..=63).find(|short| !self.known_shorts.contains(short))
    }

    fn button_settings(&self, _adapter_id: u8, _short: u8) -> Option<ButtonSettingsCopy> {
        None
    }

    fn known_button(&self, _adapter_id: u8, _short: u8) -> Option<KnownButton> {
        None
    }

    fn button_replacing(&self, _adapter_id: u8, _short: u8, _newcomer: u8) -> Option<ButtonSerial> {
        None
    }

    fn listening_keys(&self, _adapter_id: u8, _short: u8) -> Vec<ListeningKey> {
        Vec::new()
    }

    fn indicators_are_read(&self, _adapter_id: u8, _short: u8, _fitted: bool) -> bool {
        true
    }

    fn events_are_set_up(&self, _adapter_id: u8, _short: u8, _instances: u8) -> bool {
        false
    }

    fn known_input_short_addresses(&self, _adapter_id: u8) -> u64 {
        0
    }

    fn application_controller_on(&self, _adapter_id: u8, _short: u8) -> Option<bool> {
        None
    }

    fn input_instance_copy(&self, _from: (u8, u8), _to_short: u8, _instance: u8) -> Option<InputInstanceCopy> {
        None
    }

    fn physical_device_identity(&self, _adapter_id: u8, _short: u8) -> IdentityRead {
        IdentityRead::Unread
    }
}

struct WorkerHarness {
    publisher: dali2rust_bus::BusPublisher,
    cmd_tap_rx: std::sync::mpsc::Receiver<BusFrame>,
    conf_rx: std::sync::mpsc::Receiver<BusFrame>,
    ev_rx: std::sync::mpsc::Receiver<BusFrame>,
    counters: Arc<DaliWorkerCounters>,
    sent_commands: Arc<std::sync::Mutex<Vec<DaliCommand>>>,
    sent_frames24: Arc<std::sync::Mutex<Vec<[u8; 3]>>>,
    sent_frames32: Arc<std::sync::Mutex<Vec<[u8; 4]>>>,
    _worker: std::thread::JoinHandle<()>,
    _host: dali2rust_bus::BusHost,
}

impl WorkerHarness {
    fn new(read_port: Arc<dyn RegistryReadPort>, controller_mode: ControllerMode) -> Self {
        let (host, publisher, (worker_cmd, cmd_tap, conf_tap, ev_tap)) = BusHost::spawn(
            BusConfig::default(),
            |reg| {
                (
                    reg.subscribe_commands(32, dali2rust_contracts::msg::COMMAND_VARIANT_NAMES),
                    reg.subscribe_commands(32, dali2rust_contracts::msg::COMMAND_VARIANT_NAMES),
                    reg.subscribe_confirmations(32),
                    reg.subscribe_events(64, dali2rust_contracts::msg::EVENT_VARIANT_NAMES),
                )
            },
        );
        let counters = Arc::new(DaliWorkerCounters::default());
        let sent_commands = Arc::new(std::sync::Mutex::new(Vec::new()));
        let controller = TestController::new(controller_mode, Arc::clone(&sent_commands));
        let sent_frames24 = Arc::clone(&controller.sent24);
        let sent_frames32 = Arc::clone(&controller.sent32);
        let worker = spawn_dali_worker(
            worker_cmd,
            controller,
            dali2rust_dali_runtime::DaliRuntimeConfig::default(),
            read_port,
            publisher.clone(),
            BusId::default(),
            Arc::clone(&counters),
            Arc::new(dali2rust_platform::dali::WireActivity::new()),
            Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
        );
        Self {
            publisher,
            cmd_tap_rx: cmd_tap,
            conf_rx: conf_tap,
            ev_rx: ev_tap,
            counters,
            sent_commands,
            sent_frames24,
            sent_frames32,
            _worker: worker,
            _host: host,
        }
    }

    fn publish(&self, cmd: dali2rust_contracts::msg::CommandEnvelope) {
        assert_eq!(
            self.publisher.try_publish(BusChannel::Commands, BusFrame::command(cmd)),
            PublishResult::Queued
        );
    }

    fn recv_confirmation_for(
        &self,
        correlation_id: u64,
    ) -> std::sync::Arc<dali2rust_contracts::msg::ConfirmationEnvelope> {
        recv_confirmation_for(&self.conf_rx, correlation_id, CONFIRMATION_WAIT)
    }

    fn recv_event_matching(
        &self,
        correlation_id: u64,
        pred: impl Fn(&BusEventPayload) -> bool,
    ) -> std::sync::Arc<dali2rust_contracts::msg::EventEnvelope> {
        recv_matching_frame(&self.ev_rx, FRAME_WAIT, |frame| match frame {
            BusFrame::Event(ev) if ev.meta.correlation_id == correlation_id && pred(&ev.payload) => Some(Arc::clone(ev)),
            _ => None,
        })
    }

    fn recv_command_matching(
        &self,
        correlation_id: u64,
        pred: impl Fn(&BusCommandPayload) -> bool,
    ) -> dali2rust_contracts::msg::CommandEnvelope {
        recv_matching_frame(&self.cmd_tap_rx, FRAME_WAIT, |frame| match frame {
            BusFrame::Command(cmd) if cmd.meta.correlation_id == correlation_id && pred(&cmd.payload) => Some(cmd.as_ref().clone()),
            _ => None,
        })
    }
}

#[test]
fn semantic_short_target_state_publishes_expanded_applied_event_without_runtime_update() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    let short = 9u8;
    let corr = 33u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliSetTargetStateCommand::for_short(0, short, &setpoint(55))));

    let applied_event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
    });
    let BusEventPayload::DaliTargetStateAppliedEvent(body) = &applied_event.payload else {
        panic!("expected applied event");
    };
    assert_eq!(body.scope, DaliTargetScope::Short);
    assert_eq!(body.short_address, Some(short));
    assert_eq!(body.virtual_lamp_id, None);
    assert_eq!(body.setpoint.level, Some(55));
    assert!(body.dapc_applied);
    let original = harness.recv_command_matching(corr, |payload| {
        matches!(payload, BusCommandPayload::DaliSetTargetStateCommand(_))
    });
    assert!(matches!(
        original.payload,
        BusCommandPayload::DaliSetTargetStateCommand(_)
    ));
    assert!(
        harness
            .cmd_tap_rx
            .recv_timeout(Duration::from_millis(50))
            .is_err(),
        "expected no runtime update command from the worker"
    );
    assert_eq!(
        harness
            .sent_commands
            .lock()
            .expect("sent lock")
            .as_slice(),
        &[DaliCommand::Standard {
            address: DaliAddress::short(short).expect("short"),
            command: StandardCommand::DirectArcPower { level: 55 },
        }]
    );
    assert_eq!(
        harness
            .counters
            .semantic_set_target_state_handled
            .load(Ordering::Relaxed),
        1
    );
}

#[test]
fn adapter_disabled_wire_command_returns_named_refusal_confirmation() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort::default()), ControllerMode::NoAnswer);
    let corr = 71u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, None, dali2rust_contracts::msg::DaliCommandPayload { wire_address: 0x01, command: 0xFE, repeat_count: 0, raw_mode: false, raw_expects_backward: false }));

    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed);
    let error = conf.confirmation.error.as_ref().expect("product error");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert_eq!(error.message.as_str(), "adapter_disabled");
    assert_eq!(harness.counters.execution_failed.load(Ordering::Relaxed), 1);
}

fn short_target() -> DaliProgramTarget {
    DaliProgramTarget::Short { short_address: 5 }
}

fn refused_operations() -> Vec<BusCommandPayload> {
    vec![
        m::DaliDiscoverDevicesCommand { mode: DiscoveryMode::RefreshKnown, registry_adapter_id: 0 }.into(),
        m::DaliReadAttributesCommand { registry_adapter_id: 0, short_address: 5, attribute_groups_mask: 1 << 1, memory_banks: MemoryBankReadPreset::None }.into(),
        m::DaliReadMemoryBankCommand { registry_adapter_id: 0, short_address: 5, bank: 1, start: 0, length: 1 }.into(),
        m::DaliWriteAttributesCommand { registry_adapter_id: 0, short_address: 5, fade_time_ms: Some(200), fade_rate: None, power_on_level: None, system_failure_level: None, extended_fade_time_ms: None, tc_coolest_mirek: None, tc_warmest_mirek: None, min_level: None, max_level: None, dimming_curve: None, switching: Default::default(), signals_operation: true, known_device_types: None, refusal_fails: false }.into(),
        m::DaliIdentifyDeviceCommand { registry_adapter_id: 0, short_address: 5, operation_key: Default::default() }.into(),
        m::DaliWriteMemoryLuminaireCommand { registry_adapter_id: 0, short_address: 5, numbers: m::LuminaireNumbers { patch_mask: m::LuminaireNumbers::PATCH_YEAR, year: 24, ..Default::default() }, text: None }.into(),
        m::DaliReplaceDeviceCommand { registry_adapter_id: 0, failed_short_address: 5, replacement_short_address: 6, restore_metadata_and_overrides: false, operation_key: Default::default() }.into(),
        m::DaliAddressingCommand { registry_adapter_id: 0, short_address: 5, new_short_address: 6, verify_after_program: true, operation_key: Default::default() }.into(),
        m::DaliProgramGroupMembershipCommand { registry_adapter_id: 0, target: short_target(), group_id: 1, action: GroupMembershipAction::Add }.into(),
        m::DaliProgramSceneCommand { registry_adapter_id: 0, target: short_target(), scene_id: 3, action: SceneProgramAction::Clear, target_state: None }.into(),
        m::Dali103ScanCommand { registry_adapter_id: 0 }.into(),
        m::Dali103CommissionCommand { registry_adapter_id: 0, include_addressed: false }.into(),
        m::Dali103InstanceConfigureCommand { registry_adapter_id: 0, short_address: 5, instance_number: 0, patch_mask: 1, event_scheme: 2, event_filter: [0; 3], event_priority: 4, instance_groups: [None; 3], timer_multipliers: [None; 4], instance_enabled: true }.into(),
        m::Dali103IdentifyCommand { registry_adapter_id: 0, short_address: 5 }.into(),
        m::Dali103ApplicationControllerSetCommand { registry_adapter_id: 0, short_address: 5, enabled: false }.into(),
        m::Dali103ManualConfigSetCommand { registry_adapter_id: 0, short_address: 5, instance_number: Some(0), part_103: Some(0), part_3xx: None, feature: None }.into(),
        m::Dali103FeedbackConfigureCommand { registry_adapter_id: 0, short_address: 5, instance_number: 0, patch_mask: 1, timing: 0, active_brightness: 0, active_colour: 0, inactive_brightness: 0, inactive_colour: 0, opcode_map: 0 }.into(),
        m::DaliGroupPresenceProbeCommand { registry_adapter_id: 0, group_id: 9 }.into(),
        button_settings_read().into(),
        m::Dali103ButtonStatisticsReadCommand { registry_adapter_id: 0, short_address: 5 }.into(),
        m::Dali103ButtonSettingsStageCommand { registry_adapter_id: 0, chunk_index: 0, bytes: m::ButtonSettingsChunk::new() }.into(),
        m::Dali103ButtonSettingsWriteCommand { registry_adapter_id: 0, short_address: 5, base_generation: 7, application_controller: None }.into(),
        m::Dali103EventSetupCommand { registry_adapter_id: 0, short_address: 5 }.into(),
        m::Dali103KeySaveCommand { key: m::KeyAddress { registry_adapter_id: 0, short_address: 5, instance_number: 0, gesture: 2 }, base_generation: None, application_controller: None, writes_the_record: false, opens: 4 }.into(),
        m::Dali103ButtonReplaceCommand { registry_adapter_id: 0, short_address: 5, new_short_address: 6 }.into(),
        m::Dali103ButtonResetCommand { registry_adapter_id: 0, short_address: 5 }.into(),
    ]
}

fn button_settings_read() -> m::Dali103ButtonSettingsReadCommand {
    m::Dali103ButtonSettingsReadCommand { registry_adapter_id: 0, short_address: 5 }
}

fn refused_requests() -> Vec<BusCommandPayload> {
    vec![
        m::DaliCommandPayload { wire_address: 0x01, command: 0xFE, repeat_count: 0, raw_mode: false, raw_expects_backward: false }.into(),
        m::DaliCommissioningStepCommand { registry_adapter_id: 0, step: CommissioningStep::Terminate, scope: None, short_address: None, search_address: None }.into(),
        m::DaliSetTargetStateCommand::for_virtual_lamp(0, 4, &setpoint(40)).into(),
        m::DaliRecallSceneCommand::broadcast(0, 3).into(),
        m::DaliRecallLastActiveLevelCommand { registry_adapter_id: 0, scope: HclTargetScope::Broadcast, group_id: None }.into(),
        m::DaliStopFadeCommand { registry_adapter_id: 0, scope: DaliTargetScope::Broadcast, virtual_lamp_id: 0, short_address: 0, group_id: 0 }.into(),
        m::DaliRecallLevelPresetCommand::broadcast(0, m::LevelPreset::MaxLevel).into(),
        m::DaliDimCommand { registry_adapter_id: 0, scope: DaliTargetScope::Broadcast, virtual_lamp_id: 0, short_address: 0, group_id: 0, direction: m::DimDirection::Up, hold_hcl: true }.into(),
        m::DaliStepCommand::broadcast(0, m::StepKind::Up).into(),
        m::DaliLampPowerReadCommand { registry_adapter_id: 0, scope: DaliTargetScope::Broadcast, virtual_lamp_id: 0, group_id: 0 }.into(),
        m::Dali103FeedbackDriveCommand { registry_adapter_id: 0, action: 0, short_address: Some(5), feature_number: None, feature_group: None, selected_group: 0, opcode_map: 0 }.into(),
        m::Dali103InstanceActionCommand { registry_adapter_id: 0, short_address: 5, instance_number: 2, action: m::Dali103InstanceAction::CancelHoldTimer }.into(),
        m::Dali103HandoverCommand { registry_adapter_id: 0, peer_short_address: 7 }.into(),
        m::Dali103ArbitrationProbeCommand { registry_adapter_id: 0, audience: m::ProbeAudience::Segment }.into(),
        m::Dali103TestFrameCommand { registry_adapter_id: 0, data: 0b0000_0101, dtr: [0x07, 0xFE, 0x10] }.into(),
        power_notification(),
        m::DaliBusHealthProbeCommand { registry_adapter_id: 0, query_power_failure: false }.into(),
        m::Dali103ButtonStatusReadCommand { registry_adapter_id: 0, short_address: 5, find_controllers_group: true }.into(),
        m::Dali103ButtonIdentityReadCommand { registry_adapter_id: 0, short_address: 5 }.into(),
        m::Dali103KnobRecentreCommand { registry_adapter_id: 0, short_address: 5 }.into(),
        m::Dali105FirmwareStepCommand { registry_adapter_id: 0, step: m::DeviceFirmwareStep::Session(m::FirmwareSessionAction::Cancel) }.into(),
        m::Dali105FirmwareBlockCommand { registry_adapter_id: 0, block: 1, from_frame: 0 }.into(),
    ]
}

const POWER_NOTIFICATION: [u8; 3] = [0xFE, 0xE0, 0x00];

fn power_notification() -> BusCommandPayload {
    m::Dali103PowerNotificationCommand { registry_adapter_id: 0, short_address: None, device_groups: 0 }.into()
}

fn assert_nothing_reached_the_wire(harness: &WorkerHarness, kind: &str) {
    assert!(harness.sent_commands.lock().unwrap().is_empty(), "{kind} sent a 16-bit frame");
    assert!(harness.sent_frames24.lock().unwrap().is_empty(), "{kind} sent a 24-bit frame");
    assert!(harness.sent_frames32.lock().unwrap().is_empty(), "{kind} sent a 32-bit frame");
}

fn assert_refused(code: ErrorCode, message: &str, cause: &str, kind: &str) {
    assert_eq!(code, ErrorCode::Conflict, "{kind}");
    assert_eq!(message, cause, "{kind}");
}

fn envelope_on_adapter_0(corr: u64, payload: BusCommandPayload) -> dali2rust_contracts::msg::CommandEnvelope {
    dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), payload)
}

fn every_operation_is_refused(read_port: TestReadPort, cause: &str, first_corr: u64) {
    let read_port: Arc<dyn RegistryReadPort> = Arc::new(read_port);
    for (corr, payload) in (first_corr..).zip(refused_operations()) {
        let kind = payload.variant_name();
        let harness = WorkerHarness::new(Arc::clone(&read_port), ControllerMode::NoAnswer);
        harness.publish(envelope_on_adapter_0(corr, payload));
        let ev = harness.recv_event_matching(corr, |payload| {
            matches!(payload, BusEventPayload::OperationWorkerSignalEvent(_))
        });
        let BusEventPayload::OperationWorkerSignalEvent(body) = &ev.payload else {
            panic!("expected worker signal");
        };
        assert_eq!(body.signal, OperationWorkerSignal::WorkerFailed, "{kind}");
        let error = body.error.as_ref().expect("a refusal names its cause");
        assert_refused(error.code, error.message.as_str(), cause, kind);
        assert_nothing_reached_the_wire(&harness, kind);
    }
}

fn request_refusal(read_port: Arc<dyn RegistryReadPort>, corr: u64, payload: BusCommandPayload) -> String {
    let kind = payload.variant_name();
    let harness = WorkerHarness::new(read_port, ControllerMode::NoAnswer);
    harness.publish(envelope_on_adapter_0(corr, payload));
    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed, "{kind}");
    let error = conf.confirmation.error.as_ref().expect("a refusal names its cause");
    assert_eq!(error.code, ErrorCode::Conflict, "{kind}");
    assert_nothing_reached_the_wire(&harness, kind);
    error.message.as_str().to_owned()
}

fn every_request_is_refused(read_port: TestReadPort, cause: &str, first_corr: u64) {
    let read_port: Arc<dyn RegistryReadPort> = Arc::new(read_port);
    for (corr, payload) in (first_corr..).zip(refused_requests()) {
        let kind = payload.variant_name();
        assert_eq!(request_refusal(Arc::clone(&read_port), corr, payload), cause, "{kind}");
    }
}

#[test]
fn a_background_reading_of_the_settings_that_failed_ends_by_its_confirmation() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    let read = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        80,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Poller),
        button_settings_read(),
    );
    harness.publish(read);
    assert_eq!(harness.recv_confirmation_for(80).status, DeliveryStatus::ExecutionFailed);
}

#[test]
fn adapter_disabled_semantic_commands_publish_worker_failed_signal() {
    every_operation_is_refused(TestReadPort::default(), "adapter_disabled", 81);
}

#[test]
fn adapter_disabled_requests_are_refused_by_confirmation_before_the_wire() {
    every_request_is_refused(TestReadPort::default(), "adapter_disabled", 121);
}

fn quiescent() -> TestReadPort {
    TestReadPort { enabled: true, quiescent: true, ..Default::default() }
}

#[test]
fn another_controller_s_quiescent_mode_refuses_every_operation_before_the_wire() {
    every_operation_is_refused(quiescent(), "controller_quiescent", 221);
}

#[test]
fn another_controller_s_quiescent_mode_refuses_every_request_the_arbitration_probe_included() {
    every_request_is_refused(quiescent(), "controller_quiescent", 261);
}

#[test]
fn quiescent_mode_is_refused_after_the_passive_gate_and_before_the_adapter_gate() {
    let raw = || m::DaliCommandPayload { wire_address: 0x01, command: 0xFE, repeat_count: 0, raw_mode: false, raw_expects_backward: false }.into();
    let probe = || m::Dali103ArbitrationProbeCommand { registry_adapter_id: 0, audience: m::ProbeAudience::Segment }.into();
    let test_frame = || m::Dali103TestFrameCommand { registry_adapter_id: 0, data: 0b0000_0101, dtr: [0x07, 0xFE, 0x10] }.into();
    let both = Arc::new(TestReadPort { passive: true, ..quiescent() });
    assert_eq!(request_refusal(both.clone(), 301, raw()), "controller_passive");
    assert_eq!(request_refusal(both.clone(), 302, probe()), "controller_quiescent", "the probe a passive controller may send");
    assert_eq!(request_refusal(both.clone(), 304, test_frame()), "controller_quiescent", "the test frame a passive controller may send");
    let sixteen_bit = || m::Dali103TestFrameCommand { registry_adapter_id: 0, data: 0b0010_0101, dtr: [0xA5, 0x5A, 0] }.into();
    assert_eq!(request_refusal(both.clone(), 305, sixteen_bit()), "controller_passive", "a 16-bit test frame is a command");
    assert_eq!(request_refusal(both, 306, power_notification()), "controller_quiescent", "§9.9.3 holds every event");
    let disabled = TestReadPort { enabled: false, ..quiescent() };
    assert_eq!(request_refusal(Arc::new(disabled), 303, raw()), "controller_quiescent");
}

// IEC 62386-103 §9.9.1, §9.12.2
#[test]
fn a_passive_controller_still_sends_its_power_notification() {
    let passive = Arc::new(TestReadPort { enabled: true, passive: true, ..Default::default() });
    let harness = WorkerHarness::new(passive, ControllerMode::NoAnswer);
    harness.publish(envelope_on_adapter_0(307, power_notification()));
    assert_eq!(harness.recv_confirmation_for(307).status, DeliveryStatus::Ok);
    assert_eq!(harness.sent_frames24.lock().unwrap().as_slice(), &[POWER_NOTIFICATION]);
}

// IEC 62386-103 §9.6.2, Table 7, §9.12.2
#[test]
fn a_power_notification_is_encoded_from_the_unit_s_address_and_lowest_group() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    let named = m::Dali103PowerNotificationCommand { registry_adapter_id: 0, short_address: Some(5), device_groups: 0b0110_0100 };
    harness.publish(envelope_on_adapter_0(308, named.into()));
    assert_eq!(harness.recv_confirmation_for(308).status, DeliveryStatus::Ok);
    assert_eq!(harness.sent_frames24.lock().unwrap().as_slice(), &[[0xFE, 0xF1, 0x45]]);
}

#[test]
fn every_command_the_dali_worker_handles_meets_the_adapter_gate() {
    let refused: std::collections::BTreeSet<&str> = refused_operations()
        .iter()
        .chain(refused_requests().iter())
        .map(BusCommandPayload::variant_name)
        .collect();
    let handled: std::collections::BTreeSet<&str> =
        dali2rust_dali_runtime::DALI_WORKER_HANDLED_COMMANDS.iter().copied().collect();
    assert_eq!(
        refused, handled,
        "every command the worker handles drives an adapter's wire, so each one has a \
         disabled-adapter refusal case here"
    );
}

#[test]
fn a_write_that_confirms_nothing_still_publishes_its_outcome() {
    let harness = WorkerHarness::new(
        Arc::new(TestReadPort { enabled: true, ..Default::default() }),
        ControllerMode::NoAnswer,
    );
    let corr = 141u64;
    let write = dali2rust_contracts::msg::DaliWriteAttributesCommand { registry_adapter_id: 0, short_address: 5, fade_time_ms: None, fade_rate: None, power_on_level: Some(200), system_failure_level: None, extended_fade_time_ms: None, tc_coolest_mirek: None, tc_warmest_mirek: None, min_level: None, max_level: None, dimming_curve: None, switching: Default::default(), signals_operation: false, known_device_types: Some([DeviceType::Led.code()].into_iter().collect()), refusal_fails: false };
    harness.publish(envelope_on_adapter_0(corr, write.into()));

    let ev = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliAttributesWrittenEvent(_))
    });
    let BusEventPayload::DaliAttributesWrittenEvent(body) = &ev.payload else {
        panic!("expected the written event");
    };
    assert!(body.confirms_nothing(), "a silent read-back confirms no field");
    let error = body.error.as_ref().expect("the outcome names why nothing landed");
    assert_eq!(error.code, ErrorCode::VerifyUnanswered);
}

const REQUESTED_POWER_ON: u8 = 200;
const HELD_POWER_ON: u8 = 150;

fn power_on_write(refusal_fails: bool) -> BusCommandPayload {
    let led = Some([DeviceType::Led.code()].into_iter().collect());
    m::DaliWriteAttributesCommand { registry_adapter_id: 0, short_address: 5, fade_time_ms: None, fade_rate: None, power_on_level: Some(REQUESTED_POWER_ON), system_failure_level: None, extended_fade_time_ms: None, tc_coolest_mirek: None, tc_warmest_mirek: None, min_level: None, max_level: None, dimming_curve: None, switching: Default::default(), signals_operation: true, known_device_types: led, refusal_fails }.into()
}

fn power_on_queries(harness: &WorkerHarness) -> usize {
    let sent = harness.sent_commands.lock().unwrap();
    sent.iter().filter(|cmd| matches!(cmd, DaliCommand::Standard { command: StandardCommand::QueryPowerOnLevel, .. })).count()
}

#[test]
fn a_level_the_gear_refuses_fails_the_write_only_when_the_command_asks() {
    let attempts = 1 + usize::from(dali2rust_dali_runtime::runtime::executor::PROGRAM_VERIFY_REPAIRS);
    for (corr, refusal_fails) in [(151u64, false), (152u64, true)] {
        let read_port = Arc::new(TestReadPort { enabled: true, ..Default::default() });
        let harness = WorkerHarness::new(read_port, ControllerMode::PowerOnLevelHeld(HELD_POWER_ON));
        harness.publish(envelope_on_adapter_0(corr, power_on_write(refusal_fails)));

        let ev = harness.recv_event_matching(corr, |payload| matches!(payload, BusEventPayload::DaliAttributesWrittenEvent(_)));
        let BusEventPayload::DaliAttributesWrittenEvent(body) = &ev.payload else { panic!("expected the written event") };
        assert_eq!(body.power_on_level, None, "a refused level is not confirmed");
        assert_eq!(power_on_queries(&harness), attempts, "every attempt was answered with another value");
        let ends = |payload: &BusEventPayload| matches!(payload, BusEventPayload::OperationWorkerSignalEvent(s) if s.signal != OperationWorkerSignal::WorkerStarted);
        let BusEventPayload::OperationWorkerSignalEvent(end) = &harness.recv_event_matching(corr, ends).payload else { panic!("expected the terminal signal") };
        let named = body.error.as_ref().map(|error| error.code);
        if refusal_fails {
            assert_eq!(named, Some(ErrorCode::VerifyFailed), "a policy write names the refusal");
            assert_eq!(end.signal, OperationWorkerSignal::WorkerFailed);
        } else {
            assert_eq!(named, None, "write-attributes lets the gear refuse");
            assert_eq!(end.signal, OperationWorkerSignal::WorkerSucceeded, "the operation still succeeds");
        }
    }
}

#[test]
fn virtual_lamp_unbound_emits_failed_event_and_confirmation() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    let corr = 91u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliSetTargetStateCommand::for_virtual_lamp(0, 4, &setpoint(40))));

    let failed_event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliTargetStateFailedEvent(_))
    });
    assert!(matches!(
        failed_event.payload,
        BusEventPayload::DaliTargetStateFailedEvent(_)
    ));
    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed);
    let error = conf.confirmation.error.as_ref().expect("product error");
    assert_eq!(error.code, ErrorCode::VlUnbound);
    assert_eq!(error.message.as_str(), "vl_unbound");
}

#[test]
fn a_lamp_or_an_address_the_wire_refuses_publishes_its_failure_with_the_cause() {
    let mut read_port = TestReadPort { enabled: true, ..Default::default() };
    read_port.bindings.insert((0, 4), 12);
    let read_port: Arc<dyn RegistryReadPort> = Arc::new(read_port);
    let cases = [
        (93u64, DaliSetTargetStateCommand::for_virtual_lamp(0, 4, &setpoint(42)), DaliTargetScope::VirtualLamp, Some(4)),
        (94u64, DaliSetTargetStateCommand::for_short(0, 12, &setpoint(42)), DaliTargetScope::Short, None),
    ];
    for (corr, command, scope, virtual_lamp_id) in cases {
        let harness = WorkerHarness::new(Arc::clone(&read_port), ControllerMode::Error);
        harness.publish(envelope_on_adapter_0(corr, command.into()));

        let failed_event = harness.recv_event_matching(corr, |payload| {
            matches!(payload, BusEventPayload::DaliTargetStateFailedEvent(_))
        });
        let BusEventPayload::DaliTargetStateFailedEvent(body) = &failed_event.payload else {
            panic!("expected the failed event");
        };
        assert_eq!(body.scope, scope);
        assert_eq!(body.virtual_lamp_id, virtual_lamp_id, "{scope:?}");
        assert_eq!(body.short_address, 12, "{scope:?}");
        let conf = harness.recv_confirmation_for(corr);
        assert_eq!(conf.status, DeliveryStatus::ExecutionFailed, "{scope:?}");
        let error = conf.confirmation.error.as_ref().expect("the answer names the cause");
        assert_eq!(error.code, body.error.code, "{scope:?}: the answer and the event agree");
        assert_eq!(harness.counters.execution_failed.load(Ordering::Relaxed), 1, "{scope:?}");
    }
}

#[test]
fn a_step_that_never_reached_the_lamp_publishes_its_failure_with_the_cause() {
    let mut read_port = TestReadPort { enabled: true, ..Default::default() };
    read_port.bindings.insert((0, 4), 12);
    let read_port: Arc<dyn RegistryReadPort> = Arc::new(read_port);
    let step = |scope, virtual_lamp_id| m::DaliStepCommand { registry_adapter_id: 0, scope, virtual_lamp_id, short_address: 0, group_id: 3, step: m::StepKind::OnAndUp, hold_hcl: true };
    let cases = [
        (95u64, step(DaliTargetScope::VirtualLamp, 4), (Some(4), None, 12), None),
        (96u64, step(DaliTargetScope::Group, 0), (None, Some(3), 0), None),
        (97u64, step(DaliTargetScope::VirtualLamp, 5), (Some(5), None, 0), Some(ErrorCode::VlUnbound)),
    ];
    for (corr, command, named, cause) in cases {
        let harness = WorkerHarness::new(Arc::clone(&read_port), ControllerMode::Error);
        harness.publish(envelope_on_adapter_0(corr, command.into()));
        let failed = harness.recv_event_matching(corr, |payload| matches!(payload, BusEventPayload::DaliTargetStateFailedEvent(_)));
        let BusEventPayload::DaliTargetStateFailedEvent(body) = &failed.payload else { panic!("expected the failed event") };
        assert_eq!((body.virtual_lamp_id, body.group_id, body.short_address), named);
        let conf = harness.recv_confirmation_for(corr);
        let error = conf.confirmation.error.as_ref().expect("the answer names the cause");
        assert_eq!(error.code, body.error.code, "the answer and the event agree");
        assert!(cause.is_none_or(|cause| cause == error.code), "{:?}", error.code);
        assert_eq!(harness.counters.execution_failed.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn virtual_lamp_bound_target_state_publishes_expanded_applied_event_without_runtime_update() {
    let mut read_port = TestReadPort {
        enabled: true,
        ..Default::default()
    };
    read_port.bindings.insert((0, 4), 12);
    let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
    let corr = 92u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliSetTargetStateCommand::for_virtual_lamp(0, 4, &setpoint(42))));

    let applied_event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
    });
    let BusEventPayload::DaliTargetStateAppliedEvent(body) = &applied_event.payload else {
        panic!("expected applied event");
    };
    assert_eq!(body.scope, DaliTargetScope::VirtualLamp);
    assert_eq!(body.virtual_lamp_id, Some(4));
    assert_eq!(body.short_address, Some(12));
    assert_eq!(body.setpoint.level, Some(42));
    assert!(body.dapc_applied);
    let original = harness.recv_command_matching(corr, |payload| {
        matches!(payload, BusCommandPayload::DaliSetTargetStateCommand(_))
    });
    assert!(matches!(
        original.payload,
        BusCommandPayload::DaliSetTargetStateCommand(_)
    ));
    assert!(
        harness
            .cmd_tap_rx
            .recv_timeout(Duration::from_millis(50))
            .is_err(),
        "expected no runtime update command from the worker"
    );
    assert_eq!(
        harness
            .sent_commands
            .lock()
            .expect("sent lock")
            .as_slice(),
        &[DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::DirectArcPower { level: 42 },
        }]
    );
    assert_eq!(
        harness
            .counters
            .semantic_set_target_state_handled
            .load(Ordering::Relaxed),
        1
    );
}

fn lamp_recall(corr: u64, virtual_lamp_id: u8, scene_id: u8) -> dali2rust_contracts::msg::CommandEnvelope {
    dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        corr,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Rules),
        dali2rust_contracts::msg::DaliRecallSceneCommand::for_virtual_lamp(0, virtual_lamp_id, scene_id),
    )
}

fn recalled_event(
    harness: &WorkerHarness,
    corr: u64,
) -> dali2rust_contracts::msg::DaliSceneRecalledEvent {
    let ev = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliSceneRecalledEvent(_))
    });
    let BusEventPayload::DaliSceneRecalledEvent(body) = &ev.payload else {
        unreachable!("the predicate selected this variant");
    };
    body.clone()
}

#[test]
fn a_lamp_recall_is_one_go_to_scene_to_the_short_address_it_is_bound_to() {
    let mut read_port = TestReadPort { enabled: true, ..Default::default() };
    read_port.bindings.insert((0, 4), 12);
    let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
    harness.publish(lamp_recall(94, 4, 3));

    let body = recalled_event(&harness, 94);
    assert!(body.error.is_none(), "{body:?}");
    assert_eq!(
        (body.scope, body.short_address, body.scene_id),
        (DaliTargetScope::Short, 12, 3),
        "the fact names the address the frame went to, so the projector reaches that device only"
    );
    assert_eq!(body.virtual_lamp_id, Some(4), "and the lamp that asked, for the display");
    assert_eq!(harness.recv_confirmation_for(94).status, DeliveryStatus::Ok);
    assert_eq!(
        harness.sent_commands.lock().expect("sent lock").as_slice(),
        &[DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::GoToScene { scene: 3 },
        }]
    );
}

#[test]
fn a_lamp_level_recall_names_its_bound_short_and_leaves_the_answer_to_the_registry() {
    let mut read_port = TestReadPort { enabled: true, ..Default::default() };
    read_port.bindings.insert((0, 4), 12);
    let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
    harness.publish(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        99,
        BusId::default().0,
        Some(Origin::Api),
        m::DaliRecallLevelPresetCommand::for_virtual_lamp(0, 4, m::LevelPreset::MaxLevel),
    ));

    let ev = harness.recv_event_matching(99, |payload| {
        matches!(payload, BusEventPayload::DaliLevelTransitionAppliedEvent(_))
    });
    let BusEventPayload::DaliLevelTransitionAppliedEvent(body) = &ev.payload else {
        unreachable!("the predicate selected this variant");
    };
    assert_eq!(
        (body.scope, body.virtual_lamp_id, body.short_address),
        (DaliTargetScope::VirtualLamp, Some(4), Some(12)),
        "the fact names the gear the frame went to, so a rebind before the commit is caught"
    );
    assert!(
        harness.conf_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "a lamp's recall is answered by the registry once it has committed it"
    );
    assert_eq!(
        harness.sent_commands.lock().expect("sent lock").as_slice(),
        &[DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::RecallMaxLevel,
        }]
    );
}

#[test]
fn a_lamp_dim_names_its_bound_short_and_leaves_the_answer_to_the_registry() {
    let mut read_port = TestReadPort { enabled: true, ..Default::default() };
    read_port.bindings.insert((0, 4), 12);
    let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
    harness.publish(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        95,
        BusId::default().0,
        Some(Origin::Rules),
        m::DaliDimCommand {
            registry_adapter_id: 0,
            scope: DaliTargetScope::VirtualLamp,
            virtual_lamp_id: 4,
            short_address: 0,
            group_id: 0,
            direction: m::DimDirection::Down,
            hold_hcl: true,
        },
    ));

    let ev = harness.recv_event_matching(95, |payload| {
        matches!(payload, BusEventPayload::DaliLevelTransitionAppliedEvent(_))
    });
    let BusEventPayload::DaliLevelTransitionAppliedEvent(body) = &ev.payload else {
        unreachable!("the predicate selected this variant");
    };
    assert_eq!(
        (body.scope, body.virtual_lamp_id, body.short_address, body.transition),
        (DaliTargetScope::VirtualLamp, Some(4), Some(12), m::LevelTransition::Down)
    );
    assert!(
        harness.conf_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "a lamp's dim is answered by the registry once it has committed it"
    );
    assert_eq!(
        harness.sent_commands.lock().expect("sent lock").as_slice(),
        &[DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::Down,
        }]
    );
}

#[test]
fn a_recall_fact_names_the_source_that_asked_for_it() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    for (corr, origin, source) in [
        (96u64, Origin::Api, RuntimeSource::Api),
        (97, Origin::Mqtt, RuntimeSource::Mqtt),
        (98, Origin::Rules, RuntimeSource::Rules),
    ] {
        harness.publish(dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            corr,
            BusId::default().0,
            Some(origin),
            dali2rust_contracts::msg::DaliRecallSceneCommand::broadcast(0, 3),
        ));
        assert_eq!(recalled_event(&harness, corr).source, source, "{origin:?}");
    }
}

#[test]
fn an_applied_fact_says_whether_its_command_holds_the_schedule() {
    let mut read_port = TestReadPort { enabled: true, ..Default::default() };
    read_port.bindings.insert((0, 4), 12);
    let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
    let commands = [
        DaliSetTargetStateCommand::for_virtual_lamp(0, 4, &setpoint(42)),
        DaliSetTargetStateCommand::for_short(0, 9, &setpoint(43)),
        DaliSetTargetStateCommand::for_group(0, 3, &setpoint(44)),
        DaliSetTargetStateCommand {
            scope: DaliTargetScope::Broadcast,
            ..DaliSetTargetStateCommand::for_short(0, 0, &setpoint(45))
        },
    ];
    for (offset, command) in (0u64..).zip(commands) {
        for hold_hcl in [false, true] {
            let corr = 200 + offset * 2 + u64::from(hold_hcl);
            harness.publish(dali2rust_contracts::bus::command_envelope(
                SOURCE_ID_UNSPECIFIED,
                corr,
                BusId::default().0,
                Some(dali2rust_contracts::msg::Origin::Rules),
                DaliSetTargetStateCommand { hold_hcl, ..command.clone() },
            ));
            let ev = harness.recv_event_matching(corr, |payload| {
                matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
            });
            let BusEventPayload::DaliTargetStateAppliedEvent(body) = &ev.payload else {
                unreachable!("the predicate selected this variant");
            };
            assert_eq!(body.hold_hcl, hold_hcl, "{:?} hold_hcl={hold_hcl}", command.scope);
        }
    }
    harness.publish(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        210,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Rules),
        dali2rust_contracts::msg::DaliRecallSceneCommand {
            hold_hcl: false,
            ..dali2rust_contracts::msg::DaliRecallSceneCommand::for_virtual_lamp(0, 4, 3)
        },
    ));
    assert!(!recalled_event(&harness, 210).hold_hcl, "a recall fact says it too");
}

#[test]
fn a_recall_on_an_unbound_lamp_reaches_no_wire_and_is_counted() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    harness.publish(lamp_recall(95, 4, 3));

    let body = recalled_event(&harness, 95);
    let error = body.error.as_ref().expect("an unbound lamp is a failed recall");
    assert_eq!(error.message.as_str(), "vl_unbound");
    assert_eq!(
        (body.scope, body.virtual_lamp_id),
        (DaliTargetScope::VirtualLamp, Some(4)),
        "a failed lamp recall has no address, so it names the lamp"
    );
    let conf = harness.recv_confirmation_for(95);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed);
    assert_eq!(
        conf.confirmation.error.as_ref().map(|e| e.message.as_str()),
        Some("vl_unbound")
    );
    assert!(harness.sent_commands.lock().expect("sent lock").is_empty());
    assert_eq!(harness.counters.execution_failed.load(Ordering::Relaxed), 1);
}

#[test]
fn group_target_state_confirms_without_runtime_update() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    let corr = 93u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliSetTargetStateCommand::for_group(0, 3, &setpoint(88))));

    let original = harness.recv_command_matching(corr, |payload| match payload {
        BusCommandPayload::DaliSetTargetStateCommand(body) => body.scope == DaliTargetScope::Group,
        _ => false,
    });
    assert!(matches!(
        original.payload,
        BusCommandPayload::DaliSetTargetStateCommand(_)
    ));

    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::Ok);
    let applied_event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
    });
    let BusEventPayload::DaliTargetStateAppliedEvent(body) = &applied_event.payload else {
        panic!("expected applied event");
    };
    assert_eq!(body.scope, DaliTargetScope::Group);
    assert_eq!(body.group_id, Some(3));
    assert_eq!(body.short_address, None);
    assert_eq!(body.setpoint.level, Some(88));
    assert!(body.dapc_applied);
    assert!(
        harness
            .cmd_tap_rx
            .recv_timeout(Duration::from_millis(50))
            .is_err(),
        "expected no runtime fan-out commands for group target-state"
    );
    assert_eq!(
        harness
            .sent_commands
            .lock()
            .expect("sent lock")
            .as_slice(),
        &[DaliCommand::Standard {
            address: DaliAddress::group(3).expect("group"),
            command: StandardCommand::DirectArcPower { level: 88 },
        }]
    );
}

#[test]
fn group_membership_programming_virtual_lamp_publishes_result_event() {
    let mut read_port = TestReadPort {
        enabled: true,
        ..Default::default()
    };
    read_port.bindings.insert((0, 4), 12);
    let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
    let corr = 94u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliProgramGroupMembershipCommand { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 4 }, group_id: 6, action: GroupMembershipAction::Add }));

    let event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliGroupMembershipProgrammedEvent(_))
    });
    let BusEventPayload::DaliGroupMembershipProgrammedEvent(body) = &event.payload else {
        panic!("expected group membership event");
    };
    assert_eq!(body.registry_adapter_id, 0);
    assert_eq!(body.target, DaliProgramTarget::VirtualLamp { virtual_lamp_id: 4 });
    assert_eq!(body.group_id, 6);
    assert_eq!(body.action, GroupMembershipAction::Add);
    assert_eq!(body.physical_short_address, Some(12));
    assert!(body.error.is_none());
    assert_eq!(body.membership, None);
    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::Ok);
    let sent = harness
        .sent_commands
        .lock()
        .expect("sent lock");
    let drive = [
        DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::AddToGroup { group: 6 },
        },
        DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::QueryGroups0To7,
        },
        DaliCommand::Standard {
            address: DaliAddress::short(12).expect("short"),
            command: StandardCommand::QueryGroups8To15,
        },
    ];
    let drives = 1 + usize::from(dali2rust_dali_runtime::runtime::executor::PROGRAM_VERIFY_REPAIRS);
    let expected: Vec<_> = std::iter::repeat_with(|| drive.iter().cloned())
        .take(drives)
        .flatten()
        .collect();
    assert_eq!(
        sent.as_slice(),
        expected.as_slice(),
        "expected one drive plus the verify-repair budget of drives"
    );
    assert_eq!(
        harness
            .counters
            .semantic_program_group_membership_handled
            .load(Ordering::Relaxed),
        1
    );
}

#[test]
fn group_membership_programming_unbound_virtual_lamp_returns_vl_unbound() {
    let harness = WorkerHarness::new(Arc::new(TestReadPort { enabled: true, ..Default::default() }), ControllerMode::NoAnswer);
    let corr = 95u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliProgramGroupMembershipCommand { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 9 }, group_id: 1, action: GroupMembershipAction::Remove }));

    let event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliGroupMembershipProgrammedEvent(_))
    });
    let BusEventPayload::DaliGroupMembershipProgrammedEvent(body) = &event.payload else {
        panic!("expected group membership event");
    };
    assert_eq!(body.physical_short_address, None);
    assert_eq!(body.error.as_ref().map(|e| e.code), Some(ErrorCode::VlUnbound));
    assert_eq!(
        body.error.as_ref().map(|e| e.message.as_str()),
        Some("vl_unbound")
    );
    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed);
    let error = conf.confirmation.error.as_ref().expect("product error");
    assert_eq!(error.code, ErrorCode::VlUnbound);
    assert_eq!(error.message.as_str(), "vl_unbound");
    assert!(
        harness
            .sent_commands
            .lock()
            .expect("sent lock")
            .is_empty()
    );
}

#[test]
fn refresh_known_discovery_success_and_failure_publish_expected_events() {
    let success_port = Arc::new(TestReadPort {
        enabled: true,
        known_shorts: vec![17],
        ..Default::default()
    });
    let success = WorkerHarness::new(success_port, ControllerMode::DiscoveryDt6 { short_address: 17 });
    success.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, 101, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliDiscoverDevicesCommand { mode: DiscoveryMode::RefreshKnown, registry_adapter_id: 0 }));
    let progress = success.recv_event_matching(101, |payload| {
        matches!(payload, BusEventPayload::DaliDiscoveryProgressEvent(_))
    });
    let BusEventPayload::DaliDiscoveryProgressEvent(body) = &progress.payload else {
        panic!("expected discovery progress");
    };
    assert_eq!(body.short_address, 17);
    let completed = success.recv_event_matching(101, |payload| {
        matches!(payload, BusEventPayload::DaliDiscoveryCompletedEvent(_))
    });
    assert!(matches!(
        completed.payload,
        BusEventPayload::DaliDiscoveryCompletedEvent(_)
    ));

    let fail_port = Arc::new(TestReadPort {
        enabled: true,
        known_shorts: vec![17],
        ..Default::default()
    });
    let failure = WorkerHarness::new(fail_port, ControllerMode::Error);
    failure.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, 102, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliDiscoverDevicesCommand { mode: DiscoveryMode::RefreshKnown, registry_adapter_id: 0 }));
    let failed = failure.recv_event_matching(102, |payload| {
        matches!(payload, BusEventPayload::DaliDiscoveryFailedEvent(_))
    });
    assert!(matches!(
        failed.payload,
        BusEventPayload::DaliDiscoveryFailedEvent(_)
    ));
    let worker_failed = failure.recv_event_matching(102, |payload| match payload {
        BusEventPayload::OperationWorkerSignalEvent(body) => {
            body.signal == OperationWorkerSignal::WorkerFailed
        }
        _ => false,
    });
    let BusEventPayload::OperationWorkerSignalEvent(body) = &worker_failed.payload else {
        panic!("expected worker failed signal");
    };
    assert_eq!(
        body.error.as_ref().map(|e| e.code),
        Some(ErrorCode::OperationFailed)
    );
}

#[test]
fn the_worker_stamps_an_applied_fact_from_the_shared_monotonic_scale() {
    let harness = WorkerHarness::new(
        Arc::new(TestReadPort { enabled: true, ..Default::default() }),
        ControllerMode::NoAnswer,
    );
    let before = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
    let corr = 91u64;
    harness.publish(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::DaliSetTargetStateCommand::for_short(0, 9, &setpoint(55))));

    let applied_event = harness.recv_event_matching(corr, |payload| {
        matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
    });
    let BusEventPayload::DaliTargetStateAppliedEvent(body) = &applied_event.payload else {
        panic!("expected applied event");
    };
    let after = dali2rust_bsp::monotonic_clock::observation_stamp_ms();

    assert!(
        body.applied_at_mono_ms >= before && body.applied_at_mono_ms <= after,
        "producer stamp {} outside [{before}, {after}] — it must come from \
         the same process-wide scale the registry compares against",
        body.applied_at_mono_ms
    );
}

#[test]
fn a_passive_controller_refuses_wire_commands_with_a_named_cause() {
    let passive: Arc<dyn RegistryReadPort> = Arc::new(TestReadPort {
        enabled: true,
        passive: true,
        ..Default::default()
    });

    let harness = WorkerHarness::new(Arc::clone(&passive), ControllerMode::NoAnswer);
    harness.publish(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        181,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::Dali103ScanCommand { registry_adapter_id: 0 },
    ));
    let ev = harness.recv_event_matching(181, |payload| {
        matches!(payload, BusEventPayload::OperationWorkerSignalEvent(_))
    });
    let BusEventPayload::OperationWorkerSignalEvent(body) = &ev.payload else {
        panic!("expected worker signal");
    };
    assert_eq!(body.signal, OperationWorkerSignal::WorkerFailed);
    let error = body.error.as_ref().expect("a failure names its cause");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert_eq!(error.message.as_str(), "controller_passive");
    assert!(
        harness.counters.tx_suppressed_passive.load(std::sync::atomic::Ordering::Relaxed) >= 1,
        "a passive controller that merely looks broken is this counter unread"
    );
    assert!(
        harness.sent_commands.lock().unwrap().is_empty(),
        "passive means NO forward frame, not a refused one after the fact"
    );
}

#[test]
fn a_select_feedback_drive_is_one_frame() {
    let harness = WorkerHarness::new(
        Arc::new(TestReadPort { enabled: true, ..Default::default() }),
        ControllerMode::NoAnswer,
    );
    let corr = 191;
    harness.publish(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        corr,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::Dali103FeedbackDriveCommand {
            registry_adapter_id: 0,
            action: 2,
            short_address: None,
            feature_number: None,
            feature_group: Some(7),
            selected_group: 4,
            opcode_map: 0,
        },
    ));
    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::Ok, "a drive that went out confirms ok");
    assert_eq!(
        harness.sent_frames24.lock().unwrap().as_slice(),
        &[[0xFF, 0xA7, 0x24]],
        "broadcast, feature-at-instance-group 7, SELECT(4) — and nothing else"
    );
}

#[test]
fn a_passive_controller_refuses_a_feedback_drive_on_the_confirmation() {
    let harness = WorkerHarness::new(
        Arc::new(TestReadPort { enabled: true, passive: true, ..Default::default() }),
        ControllerMode::NoAnswer,
    );
    let corr = 193;
    harness.publish(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        corr,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::Dali103FeedbackDriveCommand {
            registry_adapter_id: 0,
            action: 0,
            short_address: Some(3),
            feature_number: Some(0),
            feature_group: None,
            selected_group: 0,
            opcode_map: 0,
        },
    ));
    let conf = harness.recv_confirmation_for(corr);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed);
    let error = conf.confirmation.error.as_ref().expect("a refusal names its cause");
    assert_eq!(error.message.as_str(), "controller_passive");
    assert!(harness.sent_frames24.lock().unwrap().is_empty());
}

const SENSOR_SHORT: u8 = 5;
const SENSOR_INSTANCE: u8 = 2;
const BUTTON_INSTANCE: u8 = 0;

fn sensor_read_port() -> TestReadPort {
    TestReadPort {
        enabled: true,
        instance_types: HashMap::from([
            ((0, SENSOR_SHORT, SENSOR_INSTANCE), instance_type::OCCUPANCY),
            ((0, SENSOR_SHORT, BUTTON_INSTANCE), instance_type::PUSH_BUTTON),
        ]),
        ..Default::default()
    }
}

fn instance_action(
    instance_number: u8,
    action: Dali103InstanceAction,
) -> BusCommandPayload {
    dali2rust_contracts::msg::Dali103InstanceActionCommand {
        registry_adapter_id: 0,
        short_address: SENSOR_SHORT,
        instance_number,
        action,
    }
    .into()
}

#[test]
fn an_occupancy_sensor_takes_each_instance_action_as_one_24_bit_frame() {
    let harness = WorkerHarness::new(Arc::new(sensor_read_port()), ControllerMode::NoAnswer);
    let actions = [
        (201u64, Dali103InstanceAction::CancelHoldTimer),
        (202, Dali103InstanceAction::CatchMovement),
    ];
    for (corr, action) in actions {
        harness.publish(envelope_on_adapter_0(corr, instance_action(SENSOR_INSTANCE, action)));
        let conf = harness.recv_confirmation_for(corr);
        assert_eq!(conf.status, DeliveryStatus::Ok, "{action:?}");
    }
    assert_eq!(
        harness.sent_frames24.lock().unwrap().as_slice(),
        &[[0x0B, 0x02, 0x24], [0x0B, 0x02, 0x20]],
        "short 5, instance 2: CANCEL HOLD TIMER then CATCH MOVEMENT, each sent once"
    );
    assert!(harness.sent_commands.lock().unwrap().is_empty(), "no 16-bit frame");
}

#[test]
fn an_instance_that_is_not_known_as_an_occupancy_sensor_is_refused_by_name() {
    let unknown_instance = 7;
    for (corr, instance) in [(211u64, BUTTON_INSTANCE), (212, unknown_instance)] {
        let harness = WorkerHarness::new(Arc::new(sensor_read_port()), ControllerMode::NoAnswer);
        let cancel = instance_action(instance, Dali103InstanceAction::CancelHoldTimer);
        harness.publish(envelope_on_adapter_0(corr, cancel));
        let conf = harness.recv_confirmation_for(corr);
        assert_eq!(conf.status, DeliveryStatus::ExecutionFailed, "instance {instance}");
        let error = conf.confirmation.error.as_ref().expect("a refusal names its cause");
        assert_eq!(error.code, ErrorCode::Conflict);
        assert_eq!(error.message.as_str(), "input_instance_not_occupancy");
        assert_nothing_reached_the_wire(&harness, "an instance action");
    }
}

#[test]
fn a_passive_controller_refuses_an_instance_action_on_the_confirmation() {
    let passive = TestReadPort { passive: true, ..sensor_read_port() };
    let harness = WorkerHarness::new(Arc::new(passive), ControllerMode::NoAnswer);
    harness.publish(envelope_on_adapter_0(
        221,
        instance_action(SENSOR_INSTANCE, Dali103InstanceAction::CatchMovement),
    ));
    let conf = harness.recv_confirmation_for(221);
    assert_eq!(conf.status, DeliveryStatus::ExecutionFailed);
    let error = conf.confirmation.error.as_ref().expect("a refusal names its cause");
    assert_eq!(error.message.as_str(), "controller_passive");
    assert_nothing_reached_the_wire(&harness, "an instance action");
}

#[test]
fn a_background_read_the_gates_refuse_is_answered_by_the_poller_s_own_discipline() {
    let lamp = m::DaliReadAttributesCommand { registry_adapter_id: 0, short_address: 5, attribute_groups_mask: 1 << 1, memory_banks: MemoryBankReadPreset::None };
    let button = m::Dali103ButtonSettingsReadCommand { registry_adapter_id: 0, short_address: 5 };
    let gates = || {
        [
            (TestReadPort::default(), "adapter_disabled"),
            (TestReadPort { enabled: true, passive: true, ..Default::default() }, "controller_passive"),
            (quiescent(), "controller_quiescent"),
        ]
    };
    let reads = [m::BusCommandPayload::from(lamp), button.into()];
    let refused = reads.into_iter().flat_map(|read| gates().map(|gate| (read.clone(), gate)));
    for (corr, (read, (read_port, cause))) in (321..).zip(refused) {
        let harness = WorkerHarness::new(Arc::new(read_port), ControllerMode::NoAnswer);
        let ce = dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Poller), read);
        harness.publish(ce);
        let conf = harness.recv_confirmation_for(corr);
        let error = conf.confirmation.error.as_ref().expect("a refusal names its cause");
        assert_eq!((error.code, error.message.as_str()), (ErrorCode::Conflict, cause));
        assert_nothing_reached_the_wire(&harness, cause);
    }
}
