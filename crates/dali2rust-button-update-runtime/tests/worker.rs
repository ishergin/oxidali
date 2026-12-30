use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator, PublishResult,
};
use dali2rust_button_update_runtime::record::{ButtonState, Phase, UpdateRecord};
use dali2rust_button_update_runtime::shared::{ButtonUpdates, UpdateOrder};
use dali2rust_button_update_runtime::store::PACKAGE_PART_BYTES;
use dali2rust_button_update_runtime::worker::{
    spawn_button_update_worker, ButtonUpdateSeams, BUTTON_UPDATE_HANDLED_COMMANDS, BUTTON_UPDATE_HANDLED_EVENTS,
};
use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ButtonFirmwarePackageCommand, ButtonFirmwareUpdateCommand, ButtonPackageAction,
    fixed_text_32, DaliSettingsChangedEvent, DeliveryStatus, DeviceFirmwareAction, DeviceFirmwareStep, FixedText32, OperationCancelCommand, OperationWorkerSignal, Origin,
};
use dali2rust_dali_runtime::{
    spawn_dali_worker_with_sources, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock,
    WorkerSources, DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::dev105::{FirmwareBlockReadPort, BLOCK_BYTES_MAX};
use dali2rust_domain::registry::{DaliSettingsReadPort, DaliSettingsView};
use dali2rust_domain::rooms::NoTable;
use dali2rust_gear_model::firmware_image::Image;
use dali2rust_platform::dali::WireActivity;
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_test_support::{
    recv_command_matching, recv_confirmation_for, recv_event_matching, try_wait_until, NorFlash, SkippingClock,
};

const BUTTON: u8 = 2;
const SERIAL: [u8; 8] = [0xDB, 0x4B, 0x42, 0x7A, 0x90, 0x13, 0x5C, 0xE8];
const NEWCOMER: [u8; 8] = [0xDB, 0x4B, 9, 9, 9, 9, 9, 9];
const NEW: [u8; 2] = [1, 1];
const PAGES: usize = 250;
const KEY: &str = "btn-fw-0-7";
const BUDGET: Duration = Duration::from_secs(20);
const TRIAL: Duration = Duration::from_secs(30 * 60);
const LEFT_SESSION_RETRY: Duration = Duration::from_secs(10);
const UPDATE: u64 = 7_000;
const CANCEL: u64 = 8_000;
const PACKAGE: u64 = 9_000;

struct GatedBlocks {
    blocks: Arc<ButtonUpdates>,
    parked_at: Mutex<Option<u32>>,
    opened: Condvar,
}

impl GatedBlocks {
    fn open(&self) {
        *self.parked_at.lock().expect("the gate") = None;
        self.opened.notify_all();
    }
}

impl FirmwareBlockReadPort for GatedBlocks {
    fn read_block(&self, adapter: u8, block: u32, out: &mut [u8; BLOCK_BYTES_MAX]) -> Option<usize> {
        let gate = self.parked_at.lock().expect("the gate");
        drop(self.opened.wait_while(gate, |parked_at| *parked_at == Some(block)).expect("the gate"));
        self.blocks.read_block(adapter, block, out)
    }
}

struct Role(AtomicBool);

impl DaliSettingsReadPort for Role {
    fn dali_settings_view(&self) -> DaliSettingsView {
        DaliSettingsView { application_active: self.0.load(Ordering::SeqCst), ..DaliSettingsView::default() }
    }
}

struct Board {
    role: Arc<Role>,
    flash: Arc<NorFlash>,
    wire: Arc<Mutex<SimDaliTransport>>,
    clock: Arc<SkippingClock>,
}

struct Controller {
    shared: Arc<ButtonUpdates>,
    publisher: BusPublisher,
    commands: BusSubscriberRx,
    events: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    updates: JoinHandle<()>,
    _dali: JoinHandle<()>,
    gate: Arc<GatedBlocks>,
    host: BusHost,
}

impl Board {
    fn new() -> Self {
        Self { role: Arc::new(Role(AtomicBool::new(true))), flash: Arc::default(), wire: Arc::new(Mutex::new(SimDaliTransport::demo_bus().unpaced())), clock: Arc::default() }
    }

    fn holding(version: [u8; 2]) -> Self {
        let board = Self::new();
        let updates = ButtonUpdates::open(Some(Arc::clone(&board.flash) as _));
        upload(&updates, &board.flash, version);
        updates.package.keep_the_upload().expect("kept");
        board
    }

    fn start(&self) -> Controller {
        self.start_parked_at(None)
    }

    fn start_parked_at(&self, block: Option<u32>) -> Controller {
        let (host, publisher, (inbox, dali, commands, events, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_all_kinds_named(64, BUTTON_UPDATE_HANDLED_COMMANDS, BUTTON_UPDATE_HANDLED_EVENTS, "button_update"),
                reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
                reg.subscribe_commands(64, &["OperationBeginCommand", "Dali105FirmwareStepCommand"]),
                reg.subscribe_events(1024, &["OperationWorkerSignalEvent", "ButtonFirmwareChangedEvent"]),
                reg.subscribe_confirmations(64),
            )
        });
        let correlation = Arc::new(CorrelationIdAllocator::new());
        let shared = Arc::new(ButtonUpdates::open(Some(Arc::clone(&self.flash) as _)));
        let gate = Arc::new(GatedBlocks { blocks: Arc::clone(&shared), parked_at: Mutex::new(block), opened: Condvar::new() });
        let _dali = spawn_dali_worker_with_sources(
            dali,
            DaliController::new(Arc::clone(&self.wire), Box::new(StdClock::new())),
            DaliRuntimeConfig::default(),
            Arc::new(RegistryStore::with_adapter_count(1)),
            publisher.clone(),
            BusId::default(),
            Arc::new(DaliWorkerCounters::default()),
            Arc::new(WireActivity::new()),
            Arc::clone(&correlation),
            WorkerSources { firmware: Arc::clone(&gate) as _, table: Arc::new(NoTable) },
        );
        let seams = ButtonUpdateSeams {
            bus_id: BusId::default(),
            correlation,
            clock: Arc::clone(&self.clock) as _,
            role: Arc::clone(&self.role) as _,
            shared: Arc::clone(&shared),
        };
        let updates = spawn_button_update_worker(inbox, publisher.clone(), seams);
        Controller { shared, publisher, commands, events, confirmations, updates, _dali, gate, host }
    }
}

fn upload(updates: &ButtonUpdates, flash: &NorFlash, version: [u8; 2]) {
    upload_image(updates, flash, &Image::new(version, PAGES, true));
}

fn upload_image(updates: &ButtonUpdates, flash: &NorFlash, image: &Image) {
    let bytes = image.package().concat();
    for (part, chunk) in bytes.chunks(PACKAGE_PART_BYTES).enumerate() {
        updates.package.put_part(part, chunk).expect("a part");
    }
    updates.package.seal(bytes.len(), flash.crc32(0, &bytes)).expect("a good package");
}

fn key(text: &str) -> FixedText32 {
    fixed_text_32(text)
}

impl Controller {
    fn publish(&self, correlation: u64, payload: impl Into<BusCommandPayload>) {
        let envelope = dali2rust_contracts::bus::command_envelope(0, correlation, 0, Some(Origin::Api), payload);
        assert_eq!(self.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)), PublishResult::Queued);
    }

    fn ask_for_an_update(&self) {
        let package = self.shared.package.info().map_or([0; 8], |package| package.session);
        self.order(UPDATE, UpdateOrder { operation_key: KEY.into(), package, buttons: vec![(BUTTON, SERIAL)] });
    }

    fn order(&self, workflow: u64, order: UpdateOrder) {
        let operation_key = key(&order.operation_key);
        self.shared.place_order(order);
        self.publish(workflow, ButtonFirmwareUpdateCommand { registry_adapter_id: 0, operation_key });
    }

    fn package(&self, workflow: u64, action: ButtonPackageAction) -> (OperationWorkerSignal, Option<String>) {
        self.publish(workflow, ButtonFirmwarePackageCommand { action });
        self.signal(workflow)
    }

    fn wake(&self) {
        let changed = DaliSettingsChangedEvent {
            dt8_auto_activation_repair: false,
            dt8_rgbwaf_control_assert: false,
            application_active: true,
            application_active_moved_by: 0,
        };
        let envelope = dali2rust_contracts::bus::event_envelope(0, 1, 0, Some(Origin::Internal), changed);
        assert_eq!(self.publisher.try_publish(BusChannel::Events, BusFrame::event(envelope)), PublishResult::Queued);
    }

    fn begin(&self) {
        self.ask_for_an_update();
        assert_eq!(self.signal(UPDATE), (OperationWorkerSignal::WorkerStarted, None));
    }

    fn cancel(&self, operation: &str) -> Option<String> {
        self.publish(CANCEL, OperationCancelCommand { operation_key: key(operation) });
        let answer = recv_confirmation_for(&self.confirmations, CANCEL, BUDGET);
        let cause = answer.confirmation.error.as_ref().map(|error| error.message.as_str().to_owned());
        assert_eq!(cause.is_none(), answer.status == DeliveryStatus::Ok);
        cause
    }

    fn signal(&self, workflow: u64) -> (OperationWorkerSignal, Option<String>) {
        let ours = |event: &BusEventPayload| {
            matches!(event, BusEventPayload::OperationWorkerSignalEvent(signal) if signal.workflow_correlation_id == workflow)
        };
        let event = recv_event_matching(&self.events, BUDGET, ours);
        let BusEventPayload::OperationWorkerSignalEvent(signal) = &event.payload else { unreachable!() };
        (signal.signal, signal.error.as_ref().map(|error| error.message.as_str().to_owned()))
    }

    fn record(&self) -> UpdateRecord {
        self.shared.progress().expect("an update").record
    }

    fn wait_for(&self, reached: impl Fn(&UpdateRecord) -> bool) {
        let there = || self.shared.progress().is_some_and(|progress| reached(&progress.record));
        assert!(try_wait_until(there, BUDGET), "{:?}", self.record());
    }

    fn sent_all_but(&self, blocks: u32) {
        let sent = || self.shared.progress().is_some_and(|progress| progress.pace.blocks_left == blocks);
        assert!(try_wait_until(sent, BUDGET), "{:?}", self.record());
    }

    fn cut_off(self) {
        drop(self.host);
        self.updates.join().expect("the worker ends with its bus");
        self.gate.open();
    }
}

#[test]
fn an_update_goes_through_the_bus_and_ends_with_the_verdict_of_the_second_read() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(110));
    controller.begin();
    controller.sent_all_but(141);
    assert!(controller.shared.hold().engaged(), "the lamps are not polled during the transfer");
    controller.gate.open();
    controller.wait_for(|record| record.phase == Phase::Trying);
    assert_eq!(controller.record().buttons[0].state, ButtonState::Trying);
    assert!(!controller.shared.hold().engaged(), "the bus is free again");
    assert!(controller.started_a_transfer());
    board.clock.skip(TRIAL);
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerSucceeded, None));
    let ended = controller.record();
    assert_eq!((ended.phase, ended.buttons[0].state, ended.buttons[0].from_version), (Phase::Completed, ButtonState::Updated, Some([1, 0])));
}

#[test]
fn the_progress_is_told_by_the_percent_and_not_by_the_block() {
    let board = Board::holding(NEW);
    let controller = board.start();
    controller.begin();
    controller.wait_for(|record| record.phase == Phase::Trying);
    let told = controller.events.try_iter().filter(|frame| {
        matches!(frame, BusFrame::Event(event) if matches!(event.payload, BusEventPayload::ButtonFirmwareChangedEvent(_)))
    });
    assert!((80..=110).contains(&told.count()));
}

#[test]
fn a_controller_restarted_in_the_middle_goes_on_under_the_same_operation() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(110));
    controller.begin();
    controller.sent_all_but(141);
    controller.cut_off();
    let restarted = board.start_parked_at(Some(97));
    assert_eq!(restarted.record().next_block, 97, "three checkpoints of 32 blocks");
    assert!(restarted.shared.hold().engaged(), "the hold is there before any request");
    let begin = recv_command_matching(&restarted.commands, BUDGET, |command| matches!(command, BusCommandPayload::OperationBeginCommand(_)));
    let BusCommandPayload::OperationBeginCommand(operation) = &begin.payload else { unreachable!() };
    assert_eq!(operation.operation_key.as_str(), KEY);
    restarted.gate.open();
    restarted.wait_for(|record| record.phase == Phase::Trying);
    board.clock.skip(TRIAL);
    let workflow = begin.meta.correlation_id;
    assert_eq!(restarted.signal(workflow).0, OperationWorkerSignal::WorkerStarted);
    assert_eq!(restarted.signal(workflow), (OperationWorkerSignal::WorkerSucceeded, None));
}

#[test]
fn a_restart_without_the_package_of_the_update_ends_it_and_lets_the_buttons_go() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(110));
    controller.begin();
    controller.sent_all_but(141);
    let shared = Arc::clone(&controller.shared);
    controller.cut_off();
    shared.package.delete().expect("deleted");
    let restarted = board.start();
    restarted.wait_for(|record| record.phase == Phase::Interrupted);
    assert!(!restarted.shared.hold().engaged());
    board.clock.skip(LEFT_SESSION_RETRY);
    restarted.wait_for(|record| !record.session_open);
    restarted.cut_off();
    assert!(!board.start().record().session_open, "that is remembered too");
}

#[test]
fn a_cancel_is_answered_at_once_and_ends_the_operation_as_cancelled() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(20));
    assert_eq!(controller.cancel(KEY).as_deref(), Some("no_such_update"));
    controller.begin();
    controller.sent_all_but(231);
    assert_eq!(controller.cancel("btn-fw-0-8").as_deref(), Some("no_such_update"));
    assert_eq!(controller.cancel(KEY), None);
    controller.gate.open();
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerCancelled, None));
    assert_eq!((controller.record().phase, controller.shared.hold().engaged()), (Phase::Cancelled, false));
}

#[test]
fn an_accepted_cancel_outlives_a_crash_of_the_controller() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(110));
    controller.begin();
    controller.sent_all_but(141);
    assert_eq!(controller.cancel(KEY), None);
    controller.cut_off();
    let restarted = board.start();
    restarted.wait_for(|record| !record.phase.is_running());
    let record = restarted.record();
    assert_eq!((record.phase, record.session_open), (Phase::Cancelled, false));
    assert!(record.buttons.iter().all(|button| button.state == ButtonState::Cancelled));
}

#[test]
fn an_update_past_its_transfer_is_not_cancelled() {
    let board = Board::holding(NEW);
    let controller = board.start();
    controller.begin();
    controller.wait_for(|record| record.phase == Phase::Trying);
    assert_eq!(controller.cancel(KEY).as_deref(), Some("too_late_to_cancel"));
    board.clock.skip(TRIAL);
    assert_eq!(controller.signal(UPDATE).0, OperationWorkerSignal::WorkerSucceeded);
}

#[test]
fn the_package_and_a_second_update_wait_for_the_running_one() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(20));
    controller.begin();
    let refused = (OperationWorkerSignal::WorkerFailed, Some("update_in_progress".to_owned()));
    for (workflow, action) in [(PACKAGE, ButtonPackageAction::Delete), (PACKAGE + 1, ButtonPackageAction::Store)] {
        controller.publish(workflow, ButtonFirmwarePackageCommand { action });
        assert_eq!(controller.signal(workflow), refused);
    }
    let package = controller.shared.package.info().expect("a package").session;
    controller.order(UPDATE + 1, UpdateOrder { operation_key: "btn-fw-0-9".into(), package, buttons: vec![(BUTTON, SERIAL)] });
    assert_eq!(controller.signal(UPDATE + 1), refused);
    assert_eq!(controller.shared.package.info().map(|info| info.version), Some(NEW));
    controller.gate.open();
}

#[test]
fn a_checked_upload_is_stored_and_deleted_on_command() {
    let board = Board::new();
    let controller = board.start();
    controller.publish(PACKAGE, ButtonFirmwarePackageCommand { action: ButtonPackageAction::Store });
    assert_eq!(controller.signal(PACKAGE).0, OperationWorkerSignal::WorkerFailed, "nothing was uploaded");
    controller.begin_without_a_package();
    upload(&controller.shared, &board.flash, NEW);
    controller.publish(PACKAGE + 1, ButtonFirmwarePackageCommand { action: ButtonPackageAction::Store });
    assert_eq!(controller.signal(PACKAGE + 1), (OperationWorkerSignal::WorkerSucceeded, None));
    assert_eq!(controller.shared.package.info().map(|info| info.version), Some(NEW));
    controller.publish(PACKAGE + 2, ButtonFirmwarePackageCommand { action: ButtonPackageAction::Delete });
    assert_eq!(controller.signal(PACKAGE + 2), (OperationWorkerSignal::WorkerSucceeded, None));
    assert_eq!(controller.shared.package.info(), None);
}

impl Controller {
    fn begin_without_a_package(&self) {
        self.ask_for_an_update();
        assert_eq!(self.signal(UPDATE), (OperationWorkerSignal::WorkerFailed, Some("no_package".to_owned())));
    }
}

const UPLOAD_PATIENCE: Duration = Duration::from_secs(10 * 60);

impl Board {
    fn stopped_with_a_session_open(&self) -> Arc<ButtonUpdates> {
        let controller = self.start_parked_at(Some(110));
        controller.begin();
        controller.sent_all_but(141);
        let shared = Arc::clone(&controller.shared);
        controller.cut_off();
        shared.package.delete().expect("deleted");
        shared
    }
}

#[test]
fn an_accepted_update_is_known_before_the_wire_says_anything() {
    let board = Board::holding(NEW);
    let controller = board.start();
    let wire = board.wire.lock().expect("the wire");
    controller.begin();
    controller.wait_for(|record| record.operation_key == KEY && record.buttons[0].state == ButtonState::Waiting);
    let refused = (OperationWorkerSignal::WorkerFailed, Some("update_in_progress".to_owned()));
    assert_eq!(controller.package(PACKAGE, ButtonPackageAction::Delete), refused);
    assert_eq!(controller.cancel(KEY), None);
    let restarted = ButtonUpdates::open(Some(Arc::clone(&board.flash) as _));
    assert_eq!(restarted.unfinished().map(|record| record.operation_key).as_deref(), Some(KEY), "a restart goes on with it");
    drop(wire);
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerCancelled, None));
}

#[test]
fn a_new_package_does_not_join_the_session_the_old_one_left() {
    let board = Board::holding(NEW);
    let stopped = board.stopped_with_a_session_open();
    upload_image(&stopped, &board.flash, &Image::new([1, 2], PAGES, true).in_session(*b"ANOTHER1"));
    stopped.package.keep_the_upload().expect("kept");
    let controller = board.start();
    controller.wait_for(|record| record.phase == Phase::Interrupted && record.session_open);
    let wire = board.wire.lock().expect("the wire");
    controller.begin();
    controller.wait_for(|record| record.version == [1, 2]);
    assert!(controller.record().session_open, "whoever stops now still owes the buttons an end");
    drop(wire);
    controller.wait_for(|record| record.version == [1, 2] && record.phase == Phase::Trying);
    assert!(!controller.record().session_open);
}

#[test]
fn an_update_accepted_while_the_old_session_is_closed_can_be_cancelled_and_stays_in_the_record() {
    let board = Board::holding(NEW);
    let stopped = board.stopped_with_a_session_open();
    upload(&stopped, &board.flash, [1, 2]);
    stopped.package.keep_the_upload().expect("kept");
    let controller = board.start();
    controller.wait_for(|record| record.phase == Phase::Interrupted);
    let wire = board.wire.lock().expect("the wire");
    let closing = || {
        board.clock.skip(LEFT_SESSION_RETRY);
        controller.commands.try_iter().any(|frame| {
            matches!(frame, BusFrame::Command(command) if matches!(command.payload, BusCommandPayload::Dali105FirmwareStepCommand(_)))
        })
    };
    assert!(try_wait_until(closing, BUDGET), "the old session is not being closed");
    controller.ask_for_an_update();
    assert_eq!(controller.cancel(KEY), None);
    drop(wire);
    assert_eq!(controller.signal(UPDATE).0, OperationWorkerSignal::WorkerStarted);
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerCancelled, None));
    let restarted = ButtonUpdates::open(Some(Arc::clone(&board.flash) as _)).progress().expect("a record").record;
    assert_eq!((restarted.version, restarted.phase), ([1, 2], Phase::Cancelled));
}

#[test]
fn a_standby_leaves_the_open_session_alone_until_it_has_the_role() {
    let board = Board::holding(NEW);
    let _stopped = board.stopped_with_a_session_open();
    board.role.0.store(false, Ordering::SeqCst);
    let standby = board.start();
    standby.wait_for(|record| record.phase == Phase::Interrupted);
    let asked = |controller: &Controller| {
        let steps = controller.commands.try_iter();
        steps.filter(|frame| matches!(frame, BusFrame::Command(command) if matches!(command.payload, BusCommandPayload::Dali105FirmwareStepCommand(_)))).count()
    };
    for turn in 0..3 {
        board.clock.skip(LEFT_SESSION_RETRY);
        assert_eq!(standby.package(PACKAGE + turn, ButtonPackageAction::Delete).0, OperationWorkerSignal::WorkerSucceeded);
    }
    assert_eq!(asked(&standby), 0, "a standby speaks to the wire");
    board.role.0.store(true, Ordering::SeqCst);
    standby.wake();
    let closed = || {
        board.clock.skip(LEFT_SESSION_RETRY);
        !standby.record().session_open
    };
    assert!(try_wait_until(closed, BUDGET), "{:?}", standby.record());
    assert!(asked(&standby) > 0);
}

#[test]
fn an_upload_nobody_ends_gives_its_memory_back() {
    let board = Board::new();
    let controller = board.start();
    let part = [0; PACKAGE_PART_BYTES];
    controller.shared.package.put_part(0, &part).expect("a part");
    controller.publish(PACKAGE, ButtonFirmwarePackageCommand { action: ButtonPackageAction::AwaitUpload });
    board.clock.skip(UPLOAD_PATIENCE / 2);
    assert_eq!(controller.package(PACKAGE + 1, ButtonPackageAction::Delete).0, OperationWorkerSignal::WorkerSucceeded);
    assert!(controller.shared.package.has_an_upload(), "a slow upload goes on");
    board.clock.skip(UPLOAD_PATIENCE);
    controller.wake();
    assert!(try_wait_until(|| !controller.shared.package.has_an_upload(), BUDGET));
}

#[test]
fn an_update_takes_the_place_of_an_upload() {
    let board = Board::holding(NEW);
    let controller = board.start_parked_at(Some(20));
    controller.shared.package.put_part(0, &[0]).expect("a part");
    controller.begin();
    assert!(!controller.shared.package.has_an_upload());
    controller.shared.package.put_part(0, &[0]).expect("a part");
    assert_eq!(controller.package(PACKAGE, ButtonPackageAction::Store).0, OperationWorkerSignal::WorkerFailed);
    assert!(!controller.shared.package.has_an_upload(), "a refused store keeps the memory");
    controller.gate.open();
}

impl Controller {
    fn session(&self) -> [u8; 8] {
        self.shared.package.info().expect("a package").session
    }

    fn started_a_transfer(&self) -> bool {
        let start = |step: &DeviceFirmwareStep| matches!(step, DeviceFirmwareStep::Device { action: DeviceFirmwareAction::StartTransfer, .. });
        self.commands.try_iter().any(|frame| {
            matches!(frame, BusFrame::Command(command) if matches!(&command.payload, BusCommandPayload::Dali105FirmwareStepCommand(step) if start(&step.step)))
        })
    }
}

#[test]
fn an_order_for_a_package_that_is_no_longer_stored_is_refused() {
    let board = Board::holding(NEW);
    let controller = board.start();
    controller.order(UPDATE, UpdateOrder { operation_key: KEY.into(), package: *b"ANOTHER1", buttons: vec![(BUTTON, SERIAL)] });
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerFailed, Some("package_changed".to_owned())));
    assert!(controller.shared.progress().is_none() && !controller.started_a_transfer());
}

#[test]
fn a_command_whose_order_gave_way_to_a_later_one_is_refused() {
    let board = Board::holding(NEW);
    let controller = board.start();
    let later = UpdateOrder { operation_key: "btn-fw-0-9".into(), package: controller.session(), buttons: vec![(BUTTON, SERIAL)] };
    controller.shared.place_order(later);
    controller.publish(UPDATE, ButtonFirmwareUpdateCommand { registry_adapter_id: 0, operation_key: key(KEY) });
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerFailed, Some("update_in_progress".to_owned())));
    controller.publish(UPDATE + 1, ButtonFirmwareUpdateCommand { registry_adapter_id: 0, operation_key: key("btn-fw-0-9") });
    assert_eq!(controller.signal(UPDATE + 1), (OperationWorkerSignal::WorkerStarted, None));
}

#[test]
fn a_button_with_another_serial_gets_no_transfer_and_the_operation_says_so() {
    let board = Board::holding(NEW);
    let controller = board.start();
    let package = controller.session();
    controller.order(UPDATE, UpdateOrder { operation_key: KEY.into(), package, buttons: vec![(BUTTON, NEWCOMER)] });
    assert_eq!(controller.signal(UPDATE).0, OperationWorkerSignal::WorkerStarted);
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerFailed, Some("not_every_button_updated".to_owned())));
    assert_eq!((controller.record().phase, controller.record().buttons[0].state), (Phase::Completed, ButtonState::Replaced));
    assert!(!controller.started_a_transfer());
}

#[test]
fn a_button_that_runs_the_package_already_is_a_success_without_a_transfer() {
    let board = Board::holding([1, 0]);
    let controller = board.start();
    controller.begin();
    assert_eq!(controller.signal(UPDATE), (OperationWorkerSignal::WorkerSucceeded, None));
    assert_eq!(controller.record().buttons[0].state, ButtonState::UpToDate);
    assert!(!controller.started_a_transfer());
}
