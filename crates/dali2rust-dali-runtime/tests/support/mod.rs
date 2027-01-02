#![allow(dead_code, reason = "Each `tests/*.rs` is its own binary and compiles this whole module, so a helper one binary does not call is \"never used\" from that binary's point of view — the same reason `dali2rust-registry-runtime`'s support module carries this, and the same pressure that produced the local copies in the first place")]

use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, PublishResult,
};
use dali2rust_contracts::msg::{
    BusEventPayload, DaliAttributeGroup, DaliReadAttributesCommand, DaliSetTargetStateCommand,
    DaliTargetScope, ErrorCode, LightSetpoint, MemoryBankReadPreset, OperationWorkerSignal,
    OperationWorkerSignalEvent, Origin, PowerState,
};
use dali2rust_dali_runtime::{
    spawn_dali_worker, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock,
    DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::banks::IdentityRead;
use dali2rust_domain::dali::frame::HoldCause;
use dali2rust_domain::dali::pres::command::DaliCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::dali::db4b::{ButtonSerial, KnownButton};
use dali2rust_domain::key_actions::save::ListeningKey;
use dali2rust_domain::registry::{
    AdapterSnapshot, ButtonSettingsCopy, InputInstanceCopy, InputInstanceTypeReadPort, RegistryReadPort, VirtualLampSnapshot,
};
use dali2rust_platform::dali::{DaliTransport, WireActivity, PHY_TICK_US, TX_ARM_LEAD_TICKS};
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_test_support::{hold_the_events_ingress_full, try_wait_until};

pub const SHORT: u8 = 5;
pub const LEVEL: u8 = 220;
pub const EVENT_BUDGET: Duration = Duration::from_secs(5);
pub const SIGNAL_DEADLINE: Duration = Duration::from_secs(10);
const HELD_INGRESS_RUNS: usize = 5;
const HELD_EVENTS_INGRESS: usize = 4;
const WORKER_INBOX: usize = 16;
const SIGNAL_INBOX: usize = 64;

pub fn on_wire_settle_us(requested_us: u32) -> u32 {
    requested_us + u32::from(TX_ARM_LEAD_TICKS) * PHY_TICK_US
}

pub fn standard_frame(command: StandardCommand) -> u16 {
    DaliCommand::Standard {
        address: DaliAddress::short(SHORT).expect("short"),
        command,
    }
    .to_forward_frame()
    .raw()
}

pub fn dapc_frame() -> u16 {
    standard_frame(StandardCommand::DirectArcPower { level: LEVEL })
}

pub fn read_frame(correlation_id: u64, origin: Origin, groups: DaliAttributeGroup) -> BusFrame {
    read_frame_of(correlation_id, origin, SHORT, groups)
}

pub fn read_frame_of(
    correlation_id: u64,
    origin: Origin,
    short_address: u8,
    groups: DaliAttributeGroup,
) -> BusFrame {
    BusFrame::command(dali2rust_contracts::bus::command_envelope(
        0,
        correlation_id,
        BusId::default().0,
        Some(origin),
        DaliReadAttributesCommand {
            registry_adapter_id: 0,
            short_address,
            attribute_groups_mask: groups.mask_bit(),
            memory_banks: MemoryBankReadPreset::None,
        },
    ))
}

pub fn api_read_frame(correlation_id: u64) -> BusFrame {
    read_frame(correlation_id, Origin::Api, DaliAttributeGroup::RuntimeStatus)
}

pub fn poller_read_frame(correlation_id: u64) -> BusFrame {
    read_frame(
        correlation_id,
        Origin::Poller,
        DaliAttributeGroup::RuntimeStatus,
    )
}

pub fn dt8_read_frame(correlation_id: u64) -> BusFrame {
    read_frame(correlation_id, Origin::Api, DaliAttributeGroup::Dt8Color)
}

pub fn target_state_frame(
    correlation_id: u64,
    origin: Origin,
    scope: DaliTargetScope,
    short_address: u8,
    level: u8,
) -> BusFrame {
    BusFrame::command(dali2rust_contracts::bus::command_envelope(
        0,
        correlation_id,
        BusId::default().0,
        Some(origin),
        DaliSetTargetStateCommand {
            registry_adapter_id: 0,
            scope,
            short_address,
            virtual_lamp_id: 0,
            group_id: 0,
            setpoint: LightSetpoint {
                power: PowerState::On,
                level: Some(level),
                color: None,
            },
            hold_hcl: true,
            over_level: None,
        },
    ))
}

pub fn interactive_target_state_frame(correlation_id: u64) -> BusFrame {
    target_state_frame(
        correlation_id,
        Origin::Api,
        DaliTargetScope::Short,
        SHORT,
        LEVEL,
    )
}

pub fn spawn_mock_worker(
    worker_cmd: BusSubscriberRx,
    transport: &Arc<Mutex<MockDaliTransport>>,
    publisher: &BusPublisher,
    counters: &Arc<DaliWorkerCounters>,
    interactive: Arc<WireActivity>,
) -> std::thread::JoinHandle<()> {
    spawn_dali_worker(
        worker_cmd,
        DaliController::new(Arc::clone(transport), Box::new(StdClock::new())),
        DaliRuntimeConfig::default(),
        Arc::new(RegistryStore::with_adapter_count(1)),
        publisher.clone(),
        BusId::default(),
        Arc::clone(counters),
        interactive,
        Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
    )
}

pub fn spawn_worker_on<T: DaliTransport + Send + 'static>(
    commands: BusSubscriberRx,
    publisher: &BusPublisher,
    transport: &Arc<Mutex<T>>,
    counters: &Arc<DaliWorkerCounters>,
) -> std::thread::JoinHandle<()> {
    spawn_dali_worker(
        commands,
        DaliController::new(Arc::clone(transport), Box::new(StdClock::new())),
        DaliRuntimeConfig::default(),
        Arc::new(RegistryStore::with_adapter_count(1)),
        publisher.clone(),
        BusId::default(),
        Arc::clone(counters),
        Arc::new(WireActivity::new()),
        Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
    )
}

pub fn spawn_signal_bus() -> (BusHost, BusPublisher, BusSubscriberRx, BusSubscriberRx) {
    let (host, publisher, (worker_commands, signals)) = BusHost::spawn(
        BusConfig {
            events_ingress: HELD_EVENTS_INGRESS,
            ..BusConfig::default()
        },
        |reg| {
            (
                reg.subscribe_commands(WORKER_INBOX, DALI_WORKER_HANDLED_COMMANDS),
                reg.subscribe_events(SIGNAL_INBOX, &["OperationWorkerSignalEvent"]),
            )
        },
    );
    (host, publisher, worker_commands, signals)
}

pub fn next_signal(
    signals: &BusSubscriberRx,
    correlation_id: u64,
) -> Option<OperationWorkerSignalEvent> {
    next_signal_within(signals, correlation_id, SIGNAL_DEADLINE)
}

pub fn next_signal_within(
    signals: &BusSubscriberRx,
    correlation_id: u64,
    window: Duration,
) -> Option<OperationWorkerSignalEvent> {
    let deadline = Instant::now() + window;
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())?;
        match signals.recv_timeout(remaining) {
            Ok(BusFrame::Event(envelope)) => match &envelope.payload {
                BusEventPayload::OperationWorkerSignalEvent(body)
                    if body.workflow_correlation_id == correlation_id
                        && envelope.meta.target_adapter_id == BusId::default().0 =>
                {
                    return Some(body.clone())
                }
                _ => {}
            },
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => panic!("signal tap died"),
        }
    }
}

pub struct DemoBusOperation {
    pub frame: fn() -> BusFrame,
    pub correlation_id: u64,
    pub announces_start: bool,
    pub lost: &'static str,
}

pub fn first_conclusive_run(
    run: impl Fn() -> Option<OperationWorkerSignalEvent>,
) -> OperationWorkerSignalEvent {
    (0..HELD_INGRESS_RUNS)
        .find_map(|_| run())
        .expect("inconclusive: the ingress was released too late in every run, so the closing signal was lost as well")
}

pub fn closing_signal_unless_lost_as_well(
    signals: &BusSubscriberRx,
    correlation_id: u64,
    counters: &DaliWorkerCounters,
) -> Option<OperationWorkerSignalEvent> {
    let ended = next_signal(signals, correlation_id);
    let lost = counters.event_publish_failed.load(Ordering::Relaxed);
    assert!(ended.is_some() || lost > 1, "the operation never ended, {lost} required publishes gave up");
    ended
}

fn terminal_signal_on_the_demo_bus(
    operation: &DemoBusOperation,
    hold_the_ingress: bool,
) -> Option<OperationWorkerSignalEvent> {
    let (_host, publisher, worker_commands, signals) = spawn_signal_bus();
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let counters = Arc::new(DaliWorkerCounters::default());
    let _worker = spawn_worker_on(worker_commands, &publisher, &transport, &counters);
    let wire_held = transport.lock().expect("sim");
    let published = publisher.try_publish(BusChannel::Commands, (operation.frame)());
    assert_eq!(published, PublishResult::Queued);
    if operation.announces_start {
        assert_eq!(
            next_signal(&signals, operation.correlation_id).map(|started| started.signal),
            Some(OperationWorkerSignal::WorkerStarted),
            "the operation never started"
        );
    }
    let ingress = hold_the_ingress.then(|| hold_the_events_ingress_full(&publisher));
    drop(wire_held);
    if let Some(ingress) = ingress {
        assert!(
            try_wait_until(
                || counters.event_publish_failed.load(Ordering::Relaxed) > 0,
                SIGNAL_DEADLINE
            ),
            "inconclusive: the events ingress was held full, yet no required publish gave up"
        );
        ingress.release();
    }
    closing_signal_unless_lost_as_well(&signals, operation.correlation_id, &counters)
}

pub fn assert_a_lost_fact_fails_the_operation(operation: &DemoBusOperation) {
    let open = first_conclusive_run(|| terminal_signal_on_the_demo_bus(operation, false));
    assert_eq!(
        open.signal,
        OperationWorkerSignal::WorkerSucceeded,
        "control: with the events ingress open the operation ends {open:?}"
    );
    let held = first_conclusive_run(|| terminal_signal_on_the_demo_bus(operation, true));
    let error = held.error.as_ref().map(|error| (error.code, error.message.as_str()));
    assert_eq!(
        (held.signal, error),
        (
            OperationWorkerSignal::WorkerFailed,
            Some((ErrorCode::CommandsIngressOverload, operation.lost))
        ),
        "the full ingress refused a fact the operation owed the registry, yet it ended \
         {held:?} — a green operation over a registry that never heard it"
    );
}

#[derive(Default)]
pub struct ReadPortDouble {
    pub policy_armed: bool,
    pub known_shorts: Vec<u8>,
    pub bound: Vec<(u8, u8)>,
    pub colour_by_activate_only: Vec<u8>,
    pub identity: IdentityRead,
    pub held_after: Option<HeldAfter>,
    pub hold: HoldSwitch,
}

pub type HoldSwitch = Arc<Mutex<Option<HoldCause>>>;

#[derive(Clone, Copy)]
pub enum SentFrames {
    Of24(usize),
    Of16(usize),
    AfterQueries(usize),
    AtQuery(usize),
}

pub struct HeldAfter {
    pub transport: Arc<Mutex<MockDaliTransport>>,
    pub sent: SentFrames,
    pub passive: bool,
    pub queries: std::sync::atomic::AtomicUsize,
}

impl ReadPortDouble {
    fn held(&self, cause: HoldCause) -> bool {
        let passive = cause == HoldCause::Passive;
        *self.hold.lock().expect("hold lock") == Some(cause) || self.held_after_its_frames(passive)
    }

    fn held_after_its_frames(&self, passive: bool) -> bool {
        self.held_after.as_ref().is_some_and(|held| {
            if held.passive != passive {
                return false;
            }
            let mock = held.transport.lock().expect("mock lock");
            match held.sent {
                SentFrames::Of24(frames) => mock.sent_frames24().len() >= frames,
                SentFrames::Of16(frames) => mock.sent_frames().len() >= frames,
                SentFrames::AfterQueries(queries) => held.queries.fetch_add(1, Ordering::SeqCst) >= queries,
                SentFrames::AtQuery(query) => held.queries.fetch_add(1, Ordering::SeqCst) == query,
            }
        })
    }
}

impl InputInstanceTypeReadPort for ReadPortDouble {
    fn input_instance_type(&self, _adapter_id: u8, _short: u8, _instance: u8) -> Option<u8> {
        None
    }
}

impl RegistryReadPort for ReadPortDouble {
    fn application_controller_active(&self) -> bool {
        !self.held(HoldCause::Passive)
    }

    fn controller_quiescent(&self) -> bool {
        self.held(HoldCause::Quiescent)
    }

    fn virtual_lamp_snapshot(&self, _adapter_id: u8, _virtual_lamp_id: u8) -> VirtualLampSnapshot {
        VirtualLampSnapshot::default()
    }

    fn virtual_lamp_binding_short(&self, _adapter_id: u8, virtual_lamp_id: u8) -> Option<u8> {
        self.bound.iter().find(|(lamp, _)| *lamp == virtual_lamp_id).map(|(_, short)| *short)
    }

    fn physical_dt8_gear_features(&self, _adapter_id: u8, short_address: u8) -> Option<u8> {
        self.colour_by_activate_only.contains(&short_address).then_some(0)
    }

    fn physical_dt8_rgbwaf_control_assert_allowed(&self, _adapter_id: u8, _short: u8) -> bool {
        false
    }

    fn physical_dt8_auto_activation_repair_allowed(&self, _adapter_id: u8, short_address: u8) -> bool {
        self.colour_by_activate_only.contains(&short_address)
    }

    fn apply_on_discovery_armed(&self, _adapter_id: u8) -> bool {
        self.policy_armed
    }

    fn adapter_snapshot(&self, _adapter_id: u8) -> AdapterSnapshot {
        AdapterSnapshot { enabled: true }
    }

    fn known_physical_short_addresses(&self, _adapter_id: u8) -> Vec<u8> {
        self.known_shorts.clone()
    }

    fn first_free_short_address(&self, _adapter_id: u8) -> Option<u8> {
        None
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
        self.identity
    }
}
