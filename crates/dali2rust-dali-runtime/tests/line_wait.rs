use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, CorrelationIdAllocator, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, ColorMode, ColorValue, DaliGroupPresenceProbeCommand, DaliSetTargetStateCommand,
    DaliTargetScope, DeliveryStatus, LightSetpoint, PowerState,
};
use dali2rust_dali_runtime::{
    spawn_dali_worker, DaliController, DaliRuntimeConfig, DaliWorkerCounters, DALI_WORKER_HANDLED_COMMANDS,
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
}

impl DaliTransport for BusyLine {
    type Error = <MockDaliTransport as DaliTransport>::Error;

    fn exchange_frame_with_settle(&mut self, frame: u16, asks: bool, idle_us: u32) -> Result<TransferOutcome, Self::Error> {
        let now_ms = self.now_ms.fetch_add(TRY_MS, Ordering::SeqCst) + TRY_MS;
        if self.free_every_ms.is_none_or(|every| now_ms % every != 0) {
            return Ok(TransferOutcome::Overtaken);
        }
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

fn run_on(free_every_ms: Option<u64>, command: BusCommandPayload) -> Ran {
    let (_host, publisher, (commands, confirmations, facts)) = BusHost::spawn(BusConfig::default(), |reg| {
        (
            reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
            reg.subscribe_confirmations(16),
            reg.subscribe_events(16, &["DaliGroupPresenceProbedEvent"]),
        )
    });
    let now_ms = Arc::new(AtomicU64::new(0));
    let line = BusyLine { inner: MockDaliTransport::new(), now_ms: Arc::clone(&now_ms), free_every_ms };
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
        Arc::new(WireActivity::new()),
        Arc::new(CorrelationIdAllocator::new()),
    );
    let frame = BusFrame::command(command_envelope(0, 1, BusId::default().0, None, command));
    assert_eq!(publisher.try_publish(BusChannel::Commands, frame), PublishResult::Queued);
    let mut answer = None;
    wait_until(
        || {
            answer = confirmations.try_recv().or_else(|_| facts.try_recv()).ok();
            answer.is_some()
        },
        PATIENCE,
    );
    let sent = transport.lock().expect("line").inner.sent_frames().len();
    Ran { took_ms: now_ms.load(Ordering::SeqCst), sent, answer: answer.expect("an answer") }
}

#[test]
fn a_lamp_command_on_a_busy_line_is_answered_before_its_client_gives_up() {
    let color = ColorValue { mode: ColorMode::Cct, color_temperature_kelvin: 2_700, ..ColorValue::default() };
    let command = DaliSetTargetStateCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Short,
        short_address: 5,
        virtual_lamp_id: 0,
        group_id: 0,
        setpoint: LightSetpoint { power: PowerState::On, level: Some(100), color: Some(color) },
        hold_hcl: true,
    };
    let deadline = BusConfig::default().confirmation_timeout_ms;
    for free_every_ms in [None, Some(FREE_EVERY_MS)] {
        let ran = run_on(free_every_ms, command.clone().into());
        assert!(ran.took_ms < deadline, "free every {free_every_ms:?}: {} ms of {deadline}", ran.took_ms);
        let BusFrame::Confirmation(answer) = ran.answer else {
            panic!("a lamp command ends with a confirmation");
        };
        assert_ne!(answer.status, DeliveryStatus::Ok);
    }
}

#[test]
fn a_background_job_waits_anew_for_each_of_its_frames() {
    let ran = run_on(Some(FREE_EVERY_MS), DaliGroupPresenceProbeCommand { registry_adapter_id: 0, group_id: 9 }.into());
    assert_eq!((ran.sent, ran.took_ms), (2, 2 * FREE_EVERY_MS));
}
