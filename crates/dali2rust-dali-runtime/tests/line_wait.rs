use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, CorrelationIdAllocator, PublishResult,
};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ColorMode, ColorValue, DaliDiscoverDevicesCommand,
    DaliGroupPresenceProbeCommand,
    DaliSetTargetStateCommand, DaliTargetScope, DeliveryStatus, DiscoveryMode, LightSetpoint, PowerState,
};
use dali2rust_dali_runtime::{
    spawn_dali_worker, DaliController, DaliRuntimeConfig, DaliWorkerCounters, WireArrivalObserver,
    DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_platform::clock::Clock;
use dali2rust_platform::dali::{DaliTransport, TransferOutcome, WireActivity};
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_test_support::wait_until;

const TRY_MS: u64 = 30;
const FREE_EVERY_MS: u64 = 1_080;
const PATIENCE: Duration = Duration::from_secs(5);

struct LineClock(Arc<AtomicU64>);

impl Clock for LineClock {
    fn monotonic_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct BusyLine {
    inner: MockDaliTransport,
    now_ms: Arc<AtomicU64>,
    free_every_ms: Option<u64>,
    comes_behind: Option<(BusPublisher, BusFrame)>,
    asked_at_ms: u64,
}

impl BusyLine {
    fn let_the_next_command_come(&mut self, now_ms: u64) {
        if let Some((publisher, frame)) = self.comes_behind.take() {
            assert_eq!(publisher.try_publish(BusChannel::Commands, frame), PublishResult::Queued);
            self.asked_at_ms = now_ms;
        }
    }
}

impl DaliTransport for BusyLine {
    type Error = <MockDaliTransport as DaliTransport>::Error;

    fn exchange_frame_with_settle(&mut self, frame: u16, asks: bool, idle_us: u32) -> Result<TransferOutcome, Self::Error> {
        let now_ms = self.now_ms.fetch_add(TRY_MS, Ordering::SeqCst) + TRY_MS;
        if self.free_every_ms.is_none_or(|every| now_ms % every != 0) {
            return Ok(TransferOutcome::Overtaken);
        }
        self.let_the_next_command_come(now_ms);
        self.inner.exchange_frame_with_settle(frame, asks, idle_us)
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

struct Ran {
    took_ms: u64,
    sent: usize,
    answer: BusFrame,
}

fn frame_of(command: BusCommandPayload) -> BusFrame {
    BusFrame::command(command_envelope(0, 1, BusId::default().0, None, command))
}

fn run_on(free_every_ms: Option<u64>, command: BusCommandPayload, behind: Option<BusCommandPayload>) -> Ran {
    let activity = Arc::new(WireActivity::new());
    let observer = Arc::new(WireArrivalObserver::new(Arc::clone(&activity), BusId::default()));
    let inboxes = BusHost::spawn_with_command_observer(BusConfig::default(), Some(observer), |reg| {
        (
            reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
            reg.subscribe_confirmations(16),
            reg.subscribe_events(16, &["DaliGroupPresenceProbedEvent", "DaliTargetStateAppliedEvent"]),
        )
    });
    let (_host, publisher, (commands, confirmations, facts)) = inboxes;
    let now_ms = Arc::new(AtomicU64::new(0));
    let line = BusyLine {
        inner: MockDaliTransport::new(),
        now_ms: Arc::clone(&now_ms),
        free_every_ms,
        comes_behind: behind.map(|command| (publisher.clone(), frame_of(command))),
        asked_at_ms: 0,
    };
    let transport = Arc::new(Mutex::new(line));
    let controller = DaliController::new(Arc::clone(&transport), Box::new(LineClock(Arc::clone(&now_ms))));
    let _worker = spawn_dali_worker(
        commands,
        controller,
        DaliRuntimeConfig::default(),
        Arc::new(RegistryStore::with_adapter_count(1)),
        publisher.clone(),
        BusId::default(),
        Arc::new(DaliWorkerCounters::default()),
        activity,
        Arc::new(CorrelationIdAllocator::new()),
    );
    assert_eq!(publisher.try_publish(BusChannel::Commands, frame_of(command)), PublishResult::Queued);
    let mut answer = None;
    wait_until(
        || {
            answer = confirmations.try_recv().or_else(|_| facts.try_recv()).ok();
            answer.is_some()
        },
        PATIENCE,
    );
    let line = transport.lock().expect("line");
    Ran {
        took_ms: now_ms.load(Ordering::SeqCst) - line.asked_at_ms,
        sent: line.inner.sent_frames().len(),
        answer: answer.expect("an answer"),
    }
}

fn light(color: Option<ColorValue>) -> BusCommandPayload {
    DaliSetTargetStateCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Short,
        short_address: 5,
        virtual_lamp_id: 0,
        group_id: 0,
        setpoint: LightSetpoint { power: PowerState::On, level: Some(100), color },
        hold_hcl: true,
        over_level: None,
    }
    .into()
}

#[test]
fn a_lamp_command_on_a_busy_line_is_answered_before_its_client_gives_up() {
    let color = ColorValue { mode: ColorMode::Cct, color_temperature_kelvin: 2_700, ..ColorValue::default() };
    let deadline = BusConfig::default().confirmation_timeout_ms;
    for free_every_ms in [None, Some(FREE_EVERY_MS)] {
        let ran = run_on(free_every_ms, light(Some(color)), None);
        assert!(ran.took_ms < deadline, "free every {free_every_ms:?}: {} ms of {deadline}", ran.took_ms);
        let BusFrame::Confirmation(answer) = ran.answer else {
            panic!("a lamp command ends with a confirmation");
        };
        assert_ne!(answer.status, DeliveryStatus::Ok);
    }
}

#[test]
fn a_background_job_waits_anew_for_each_of_its_frames() {
    let ran = run_on(Some(FREE_EVERY_MS), DaliGroupPresenceProbeCommand { registry_adapter_id: 0, group_id: 9 }.into(), None);
    assert_eq!((ran.sent, ran.took_ms), (2, 2 * FREE_EVERY_MS));
}

#[test]
fn an_operator_behind_a_scan_that_cannot_yield_is_served_before_the_client_gives_up() {
    let scan = DaliDiscoverDevicesCommand { mode: DiscoveryMode::ScanKnownShortAddresses, registry_adapter_id: 0 };
    let ran = run_on(Some(FREE_EVERY_MS), scan.into(), Some(light(None)));
    let BusFrame::Event(told) = ran.answer else {
        panic!("a lamp command that was carried out ends with its event");
    };
    assert!(matches!(told.payload, BusEventPayload::DaliTargetStateAppliedEvent(_)));
    assert!(ran.took_ms < BusConfig::default().confirmation_timeout_ms, "{} ms", ran.took_ms);
}
