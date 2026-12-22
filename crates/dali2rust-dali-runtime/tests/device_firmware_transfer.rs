mod support;

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, PublishResult};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, Dali105FirmwareBlockCommand, Dali105FirmwareStepCommand, DeliveryStatus,
    DeviceCommandScope, DeviceFirmwareAction, DeviceFirmwareAnswer, DeviceFirmwareStep, ErrorCode,
    FirmwareBlockOutcome, FirmwareSessionAction, Origin,
};
use dali2rust_dali_runtime::runtime::executor::dev103_button::{recognise_buttons, ButtonVerdict};
use dali2rust_dali_runtime::{
    spawn_dali_worker_with_firmware_blocks, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock,
    WireArrivalObserver, DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::dev105::{FirmwareBlockReadPort, NoFirmwareBlocks, BLOCK_BYTES_MAX, BLOCK_NUMBER_MAX};
use dali2rust_domain::dali::ses::DaliPriority;
use dali2rust_gear_model::firmware_image::Image;
use dali2rust_platform::dali::{DaliTransport, Frame24Error, Frame32Error, TransferOutcome, WireActivity};
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_test_support::{recv_confirmation_for, recv_event_matching};

use support::{interactive_target_state_frame, EVENT_BUDGET};

const BUTTON: u8 = 2;
const PANEL: u8 = 0;
const OLD_VERSION: [u8; 2] = [1, 0];
const NEW_VERSION: [u8; 2] = [1, 7];
const PAGES: usize = 3;
const NOT_STORED: u32 = PAGES as u32 + 1;
const FRAMES_PER_BLOCK: u8 = 49;
const BEGIN_BLOCK: u8 = 0xCB;
const BLOCK_DATA: u8 = 0xBD;
const QUERY_BLOCK_FAULT: [u8; 4] = [0xBF, 0xFB, 0x08, 0x00];
const QUERY_RUNNING: [u8; 4] = [0xBF, 0xFB, 0x07, 0x00];
const LAMP_CORRELATION: u64 = 900;

struct StoredPackage(Vec<Vec<u8>>);

impl FirmwareBlockReadPort for StoredPackage {
    fn read_block(&self, _registry_adapter_id: u8, block: u32, out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize> {
        let stored = self.0.get(block as usize)?;
        out[..stored.len()].copy_from_slice(stored);
        Some(stored.len())
    }
}

struct EveryBlock;

impl FirmwareBlockReadPort for EveryBlock {
    fn read_block(&self, _registry_adapter_id: u8, _block: u32, _out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize> {
        Some(BLOCK_BYTES_MAX)
    }
}

type Disturbance = Box<dyn FnMut([u8; 4], usize) -> Option<[u8; 4]> + Send>;

struct Wire {
    sim: SimDaliTransport,
    sent: Vec<([u8; 4], u32)>,
    disturb: Disturbance,
}

impl DaliTransport for Wire {
    type Error = <SimDaliTransport as DaliTransport>::Error;

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        self.sim.exchange_frame_with_settle(frame, expects_backward, min_idle_us)
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        self.sim.exchange_frame24_with_settle(frame, expects_backward, min_idle_us)
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn exchange_frame32_with_settle(
        &mut self,
        frame: [u8; 4],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame32Error<Self::Error>> {
        self.sent.push((frame, min_idle_us));
        let carried = (self.disturb)(frame, self.sent.len()).unwrap_or(frame);
        self.sim.exchange_frame32_with_settle(carried, expects_backward, min_idle_us)
    }

    fn supports_frame32(&self) -> bool {
        true
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

struct Harness {
    wire: Arc<Mutex<Wire>>,
    publisher: BusPublisher,
    events: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    correlation: u64,
    _worker: JoinHandle<()>,
    _host: BusHost,
}

impl Harness {
    fn new(firmware: Arc<dyn FirmwareBlockReadPort>) -> Self {
        let interactive = Arc::new(WireActivity::new());
        let observer = Arc::new(WireArrivalObserver::new(Arc::clone(&interactive), BusId::default()));
        let (host, publisher, (commands, events, confirmations)) =
            BusHost::spawn_with_command_observer(BusConfig::default(), Some(observer), |reg| {
                (
                    reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
                    reg.subscribe_events(64, dali2rust_contracts::msg::EVENT_VARIANT_NAMES),
                    reg.subscribe_confirmations(16),
                )
            });
        let wire = Wire { sim: SimDaliTransport::demo_bus(), sent: Vec::new(), disturb: Box::new(|_, _| None) };
        let wire = Arc::new(Mutex::new(wire));
        let worker = spawn_dali_worker_with_firmware_blocks(
            commands,
            DaliController::new(Arc::clone(&wire), Box::new(StdClock::new())),
            DaliRuntimeConfig::default(),
            Arc::new(RegistryStore::with_adapter_count(1)),
            publisher.clone(),
            BusId::default(),
            Arc::new(DaliWorkerCounters::default()),
            interactive,
            Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
            firmware,
        );
        Self { wire, publisher, events, confirmations, correlation: 0, _worker: worker, _host: host }
    }

    fn with_package() -> Self {
        Self::new(Arc::new(StoredPackage(Image::new(NEW_VERSION, PAGES, true).package())))
    }

    fn publish(&mut self, payload: BusCommandPayload) -> u64 {
        self.correlation += 1;
        let envelope = dali2rust_contracts::bus::command_envelope(
            0, self.correlation, BusId::default().0, Some(Origin::Api), payload,
        );
        assert_eq!(self.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)), PublishResult::Queued);
        self.correlation
    }

    fn fact(&mut self, payload: BusCommandPayload) -> BusEventPayload {
        let correlation = self.publish(payload);
        let fact = recv_event_matching(&self.events, EVENT_BUDGET, |event| {
            matches!(event, BusEventPayload::Dali105FirmwareStepEvent(_) | BusEventPayload::Dali105FirmwareBlockEvent(_))
        });
        assert_eq!(fact.meta.correlation_id, correlation);
        fact.payload.clone()
    }

    fn step(&mut self, step: DeviceFirmwareStep) -> DeviceFirmwareAnswer {
        let command = Dali105FirmwareStepCommand { registry_adapter_id: 0, step };
        match self.fact(command.into()) {
            BusEventPayload::Dali105FirmwareStepEvent(fact) if fact.step == step => fact.answer,
            other => panic!("{step:?} ended with {other:?}"),
        }
    }

    fn device(&mut self, short: u8, action: DeviceFirmwareAction) -> DeviceFirmwareAnswer {
        self.step(DeviceFirmwareStep::Device { scope: DeviceCommandScope::Short(short), action })
    }

    fn session(&mut self, action: FirmwareSessionAction) -> DeviceFirmwareAnswer {
        self.step(DeviceFirmwareStep::Session(action))
    }

    fn block_from(&mut self, block: u32, from_frame: u8) -> FirmwareBlockOutcome {
        let command = Dali105FirmwareBlockCommand { registry_adapter_id: 0, block, from_frame };
        match self.fact(command.into()) {
            BusEventPayload::Dali105FirmwareBlockEvent(fact) if fact.block == block => fact.outcome,
            other => panic!("block {block} ended with {other:?}"),
        }
    }

    fn block(&mut self, block: u32) -> FirmwareBlockOutcome {
        self.block_from(block, 0)
    }

    fn started() -> Self {
        let mut harness = Self::with_package();
        assert!(harness.device(BUTTON, DeviceFirmwareAction::StartTransfer).is_yes());
        assert_eq!(harness.block(0), FirmwareBlockOutcome::Accepted);
        harness
    }

    fn refusal(&mut self, payload: BusCommandPayload) -> (ErrorCode, String) {
        let correlation = self.publish(payload);
        let confirmation = recv_confirmation_for(&self.confirmations, correlation, EVENT_BUDGET);
        assert_eq!(confirmation.status, DeliveryStatus::ExecutionFailed);
        let error = confirmation.confirmation.error.as_ref().expect("a refusal names its cause");
        (error.code, error.message.as_str().to_owned())
    }

    fn disturb(&self, disturb: impl FnMut([u8; 4], usize) -> Option<[u8; 4]> + Send + 'static) {
        let mut wire = self.wire.lock().expect("wire");
        wire.sent.clear();
        wire.disturb = Box::new(disturb);
    }

    fn sent(&self) -> Vec<[u8; 4]> {
        self.wire.lock().expect("wire").sent.iter().map(|(frame, _)| *frame).collect()
    }

    fn installed_version(&self) -> Option<[u8; 2]> {
        let mut controller = DaliController::new(Arc::clone(&self.wire), Box::new(StdClock::new()));
        let mut version = None;
        recognise_buttons(&mut controller, &[BUTTON], &mut |_, verdict| {
            if let ButtonVerdict::Button(readout) = verdict {
                version = readout.identity.firmware;
            }
        })
        .expect("the button is readable");
        version
    }
}

#[test]
fn a_package_crosses_the_bus_block_by_block_and_the_device_restarts_on_it() {
    let mut harness = Harness::started();
    assert_eq!(harness.session(FirmwareSessionAction::Finish), DeviceFirmwareAnswer::Value(0xFF), "pages are missing");
    for block in 1..=PAGES as u32 {
        assert_eq!(harness.block(block), FirmwareBlockOutcome::Accepted, "block {block}");
    }
    assert_eq!(harness.session(FirmwareSessionAction::Finish), DeviceFirmwareAnswer::Silence, "nothing is missing");
    assert_eq!(harness.installed_version(), Some(OLD_VERSION), "the device runs its old image until the restart");
    harness.device(BUTTON, DeviceFirmwareAction::Restart);
    assert_eq!(harness.installed_version(), Some(NEW_VERSION));
}

#[test]
fn a_cancelled_transfer_leaves_the_device_as_it_was() {
    let mut harness = Harness::started();
    assert_eq!(harness.block(1), FirmwareBlockOutcome::Accepted);
    assert_eq!(harness.session(FirmwareSessionAction::Cancel), DeviceFirmwareAnswer::Silence);
    assert_eq!(harness.session(FirmwareSessionAction::QueryRunning), DeviceFirmwareAnswer::Silence);
    assert_eq!(harness.installed_version(), Some(OLD_VERSION));
}

#[test]
fn a_block_is_begun_twice_carried_whole_and_then_judged() {
    let mut harness = Harness::started();
    harness.disturb(|_, _| None);
    assert_eq!(harness.block(1), FirmwareBlockOutcome::Accepted);
    let sent = harness.sent();
    let (begin, rest) = sent.split_at(2);
    let (data, questions) = rest.split_at(usize::from(FRAMES_PER_BLOCK));
    assert_eq!(begin, [[BEGIN_BLOCK, 0, 0, 1]; 2]);
    assert!(data.iter().all(|frame| frame[0] == BLOCK_DATA), "{data:02X?}");
    assert_eq!(questions, [QUERY_BLOCK_FAULT, QUERY_RUNNING]);
}

// IEC 62386-101 §9.4
#[test]
fn every_data_frame_waits_out_the_settle_of_priority_five() {
    let mut harness = Harness::started();
    harness.disturb(|_, _| None);
    assert_eq!(harness.block(1), FirmwareBlockOutcome::Accepted);
    let wire = harness.wire.lock().expect("wire");
    let data: Vec<u32> = wire.sent.iter().filter(|(frame, _)| frame[0] == BLOCK_DATA).map(|(_, idle)| *idle).collect();
    assert_eq!(data.len(), usize::from(FRAMES_PER_BLOCK));
    assert!(
        data.iter().all(|&idle| support::on_wire_settle_us(idle) >= DaliPriority::PeriodicQuery.min_settle_us()),
        "{data:?}"
    );
}

#[test]
fn a_damaged_block_is_faulty_and_the_same_block_goes_again() {
    let mut harness = Harness::started();
    harness.disturb(|frame, sent| (sent == 20).then_some([frame[0], !frame[1], frame[2], frame[3]]));
    assert_eq!(harness.block(1), FirmwareBlockOutcome::Faulty);
    assert_eq!(harness.block(1), FirmwareBlockOutcome::Accepted);
}

#[test]
fn a_block_nobody_receives_is_not_taken_for_an_accepted_one() {
    let mut harness = Harness::with_package();
    assert_eq!(harness.block(0), FirmwareBlockOutcome::NobodyReceives);
    assert_eq!(harness.device(PANEL, DeviceFirmwareAction::StartTransfer), DeviceFirmwareAnswer::Silence);
    assert_eq!(harness.device(PANEL, DeviceFirmwareAction::QueryFeatures), DeviceFirmwareAnswer::Silence);
    assert_eq!(harness.device(BUTTON, DeviceFirmwareAction::QueryFeatures), DeviceFirmwareAnswer::Value(1));
}

#[test]
fn an_operator_command_pauses_a_block_which_then_goes_on_from_its_next_frame() {
    let mut harness = Harness::started();
    let publisher = harness.publisher.clone();
    harness.disturb(move |_, sent| {
        if sent == 12 {
            let lamp = interactive_target_state_frame(LAMP_CORRELATION);
            assert_eq!(publisher.try_publish(BusChannel::Commands, lamp), PublishResult::Queued);
        }
        None
    });
    assert_eq!(harness.block(1), FirmwareBlockOutcome::Paused { next_frame: 10 });
    assert_eq!(harness.sent().len(), 12);
    let applied = recv_event_matching(&harness.events, EVENT_BUDGET, |event| {
        matches!(event, BusEventPayload::DaliTargetStateAppliedEvent(_))
    });
    assert_eq!(applied.meta.correlation_id, LAMP_CORRELATION);

    harness.disturb(|_, _| None);
    assert_eq!(harness.block_from(1, 10), FirmwareBlockOutcome::Accepted);
    assert_eq!(harness.sent().len(), usize::from(FRAMES_PER_BLOCK) - 10 + 2);
}

#[test]
fn a_block_that_is_not_stored_is_refused_before_the_wire() {
    let stored = Dali105FirmwareBlockCommand { registry_adapter_id: 0, block: 1, from_frame: 0 };
    let refused = [
        (Harness::with_package(), Dali105FirmwareBlockCommand { block: NOT_STORED, ..stored.clone() }, "no_firmware_block"),
        (Harness::new(Arc::new(NoFirmwareBlocks)), stored.clone(), "no_firmware_block"),
        (
            Harness::new(Arc::new(EveryBlock)),
            Dali105FirmwareBlockCommand { block: BLOCK_NUMBER_MAX + 1, ..stored.clone() },
            "no_firmware_block",
        ),
        (
            Harness::with_package(),
            Dali105FirmwareBlockCommand { from_frame: FRAMES_PER_BLOCK + 1, ..stored },
            "no_such_frame_of_the_block",
        ),
    ];
    for (mut harness, command, cause) in refused {
        assert_eq!(harness.refusal(command.into()), (ErrorCode::Conflict, cause.to_owned()));
        assert!(harness.sent().is_empty(), "{cause}");
    }
}

#[test]
fn an_address_no_device_can_have_is_refused_before_the_wire() {
    let mut harness = Harness::with_package();
    let step = DeviceFirmwareStep::Device {
        scope: DeviceCommandScope::Short(0x5F),
        action: DeviceFirmwareAction::StartTransfer,
    };
    let refusal = harness.refusal(Dali105FirmwareStepCommand { registry_adapter_id: 0, step }.into());
    assert_eq!(refusal, (ErrorCode::Conflict, "invalid_short_address".to_owned()));
    assert!(harness.sent().is_empty(), "the address of the session commands went out instead");
}
