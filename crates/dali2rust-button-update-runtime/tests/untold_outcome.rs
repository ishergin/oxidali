use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, CorrelationIdAllocator, PublishResult, REQUIRED_PUBLISH_BACKOFF_MS};
use dali2rust_button_update_runtime::shared::ButtonUpdates;
use dali2rust_button_update_runtime::worker::{spawn_button_update_worker, ButtonUpdateSeams, BUTTON_UPDATE_HANDLED_COMMANDS};
use dali2rust_contracts::msg::{
    BusEventPayload, ButtonFirmwarePackageCommand, ButtonPackageAction, OperationWorkerSignal, Origin,
};
use dali2rust_platform::slice_store::StoreError;
use dali2rust_test_support::{
    hold_the_events_ingress_full, recv_event_matching, try_wait_until, ActiveRole, NorFlash, SkippingClock,
};

const WORKFLOW: u64 = 7;
const BUDGET: Duration = Duration::from_secs(20);
const TRIES_BEFORE_THE_WORKER_WAITS: u32 = 2 * REQUIRED_PUBLISH_BACKOFF_MS.len() as u32 + 1;

struct GatedFlash {
    cells: NorFlash,
    erasing: Mutex<mpsc::Sender<()>>,
    go_on: Mutex<mpsc::Receiver<()>>,
}

impl RawFlash for GatedFlash {
    fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        self.cells.read(offset, buf)
    }

    fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
        self.cells.write(offset, bytes)
    }

    fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError> {
        self.erasing.lock().expect("the gate").send(()).expect("the test listens");
        self.go_on.lock().expect("the gate").recv_timeout(BUDGET).expect("the test opens the gate");
        self.cells.erase(offset, len)
    }

    fn crc32(&self, seed: u32, bytes: &[u8]) -> u32 {
        self.cells.crc32(seed, bytes)
    }
}

#[test]
fn an_outcome_the_bus_did_not_take_is_told_again() {
    let (erasing, is_erasing) = mpsc::channel();
    let (go_on, gate) = mpsc::channel();
    let flash = GatedFlash { cells: NorFlash::default(), erasing: Mutex::new(erasing), go_on: Mutex::new(gate) };
    let (_host, publisher, (inbox, events)) = BusHost::spawn(BusConfig::default(), |reg| {
        (reg.subscribe_commands(16, BUTTON_UPDATE_HANDLED_COMMANDS), reg.subscribe_events(64, &["OperationWorkerSignalEvent"]))
    });
    let seams = ButtonUpdateSeams {
        bus_id: BusId::default(),
        correlation: Arc::new(CorrelationIdAllocator::new()),
        clock: Arc::new(SkippingClock::default()),
        role: Arc::new(ActiveRole),
        shared: Arc::new(ButtonUpdates::open(Some(Arc::new(flash)))),
    };
    let _worker = spawn_button_update_worker(inbox, publisher.clone(), seams);
    let delete = ButtonFirmwarePackageCommand { action: ButtonPackageAction::Delete };
    let envelope = dali2rust_contracts::bus::command_envelope(0, WORKFLOW, 0, Some(Origin::Api), delete);
    assert_eq!(publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)), PublishResult::Queued);
    is_erasing.recv_timeout(BUDGET).expect("the worker took the command");

    let ingress = hold_the_events_ingress_full(&publisher);
    let refused = || publisher.counters_snapshot().events.ingress_overflow;
    let before = refused();
    go_on.send(()).expect("the worker waits");
    assert!(try_wait_until(|| refused() > before + TRIES_BEFORE_THE_WORKER_WAITS, BUDGET), "a waiting worker does not try again");
    ingress.release();

    let ours = |event: &BusEventPayload| {
        matches!(event, BusEventPayload::OperationWorkerSignalEvent(signal) if signal.workflow_correlation_id == WORKFLOW)
    };
    let told = recv_event_matching(&events, BUDGET, ours);
    let BusEventPayload::OperationWorkerSignalEvent(signal) = &told.payload else { unreachable!() };
    assert_eq!(signal.signal, OperationWorkerSignal::WorkerSucceeded);
}
