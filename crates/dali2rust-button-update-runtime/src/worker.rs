use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{
    publish_or_drop, publish_required, BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx,
    CorrelationIdAllocator, REQUIRED_PUBLISH_BACKOFF_MS, REQUIRED_PUBLISH_UNCAPPED,
};
use dali2rust_contracts::bus::{
    build_confirmation_envelope, build_confirmation_envelope_with_product_error, command_envelope, event_envelope,
};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ButtonFirmwareChangedEvent, ButtonFirmwarePackageCommand,
    ButtonFirmwareUpdateCommand, ButtonPackageAction, CommandEnvelope, ConfirmationEnvelope, DeliveryStatus, ErrorCode,
    OperationBeginCommand, OperationCancelCommand, OperationKey, OperationType, OperationWorkerSignalEvent, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_platform::clock::Clock;

use crate::package::PackageInfo;
use crate::record::{ButtonProgress, ButtonState, Phase, UpdateRecord};
use crate::shared::ButtonUpdates;
use crate::transfer::{close_the_left_session, Pace, Passive, Transfer, UpdateLink};

mod link;

pub const BUTTON_UPDATE_REQUIRED_EVENTS: &[&str] = &["OperationWorkerSignalEvent", "ButtonFirmwareChangedEvent"];

pub const BUTTON_UPDATE_HANDLED_EVENTS: &[&str] = &[
    "Dali105FirmwareStepEvent",
    "Dali105FirmwareBlockEvent",
    "Dali103ButtonReadEvent",
    "Dali103ButtonStatusReadEvent",
];

const TICK: Duration = Duration::from_secs(1);
const LEFT_SESSION_RETRY_MS: u32 = 10_000;

const UPDATE_IN_PROGRESS: &str = "update_in_progress";
const NO_SUCH_UPDATE: &str = "no_such_update";
const TOO_LATE: &str = "too_late_to_cancel";
const NO_PACKAGE: &str = "no_package";
const NO_BUTTONS: &str = "no_buttons";
const INTERRUPTED: &str = "interrupted";
const NOT_EVERY_BUTTON: &str = "not_every_button_updated";

type Refusal = (ErrorCode, &'static str);

pub struct ButtonUpdateWorker {
    inbox: BusSubscriberRx,
    publisher: BusPublisher,
    bus_id: BusId,
    correlation: Arc<CorrelationIdAllocator>,
    clock: Arc<dyn Clock>,
    shared: Arc<ButtonUpdates>,
    next: Option<(u64, UpdateRecord)>,
    running: bool,
    cancelled: bool,
    stopped: bool,
}

pub struct ButtonUpdateSeams {
    pub bus_id: BusId,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub clock: Arc<dyn Clock>,
    pub shared: Arc<ButtonUpdates>,
}

dali2rust_contracts::dispatch_bus_commands! {
    pub const BUTTON_UPDATE_HANDLED_COMMANDS;
    fn dispatch_update_command(
        payload: &BusCommandPayload,
        worker: &mut ButtonUpdateWorker,
        correlation_id: u64,
    );
    payload = payload;
    ignored = {};
    ButtonFirmwarePackageCommand(command) => worker.on_package(correlation_id, command),
    ButtonFirmwareUpdateCommand(command) => worker.on_update(correlation_id, command),
    OperationCancelCommand(command) => worker.on_cancel(correlation_id, command),
}

impl ButtonUpdateWorker {
    fn new(inbox: BusSubscriberRx, publisher: BusPublisher, seams: ButtonUpdateSeams) -> Self {
        let ButtonUpdateSeams { bus_id, correlation, clock, shared } = seams;
        Self {
            inbox,
            publisher,
            bus_id,
            correlation,
            clock,
            shared,
            next: None,
            running: false,
            cancelled: false,
            stopped: false,
        }
    }

    fn run(mut self) {
        if let Some(record) = self.shared.unfinished() {
            self.resume(record);
        }
        while !self.stopped {
            match self.next.take() {
                Some((workflow, record)) => self.update(workflow, record),
                None => self.idle(),
            }
        }
    }

    fn now_ms(&self) -> u32 {
        self.clock.monotonic_ms() as u32
    }

    fn resume(&mut self, mut record: UpdateRecord) {
        let workflow = self.correlation.next_id();
        let key = OperationKey::whole(&record.operation_key);
        self.publish_command(workflow, OperationBeginCommand::with_defaults(&key, OperationType::ButtonFirmwareUpdate));
        if record.phase == Phase::Sending && !self.holds_the_package_of(&record) {
            record.interrupt();
            self.keep(&record);
            self.show(&record, Pace::default());
        }
        self.update(workflow, record);
    }

    fn holds_the_package_of(&self, record: &UpdateRecord) -> bool {
        let package = self.shared.package.info();
        package.is_some_and(|package| (package.session, package.version) == (record.session, record.version))
    }

    fn update(&mut self, workflow: u64, record: UpdateRecord) {
        self.signal(workflow, OperationWorkerSignalEvent::started(workflow));
        (self.running, self.cancelled) = (true, false);
        let ended = Transfer::new(self, record).run();
        self.running = false;
        if !self.stopped {
            self.signal(workflow, outcome(workflow, &ended));
        }
    }

    fn idle(&mut self) {
        let owed = self.shared.progress().map(|progress| progress.record).filter(|record| record.session_left_open);
        let Some(mut record) = owed else {
            return self.serve(None);
        };
        if self.sit(LEFT_SESSION_RETRY_MS).is_err() || self.next.is_some() {
            return;
        }
        if close_the_left_session(self, &record) {
            record.session_left_open = false;
            self.shared.keep(&record);
            self.shared.close_the_session();
        }
    }

    fn sit(&mut self, ms: u32) -> Result<(), Passive> {
        let (begun, cancelled) = (self.now_ms(), self.cancelled);
        while self.now_ms().wrapping_sub(begun) < ms && self.cancelled == cancelled && self.next.is_none() {
            let left = ms - self.now_ms().wrapping_sub(begun).min(ms);
            self.serve(Some(TICK.min(Duration::from_millis(u64::from(left)))));
            if self.stopped {
                return Err(Passive);
            }
        }
        Ok(())
    }

    fn serve(&mut self, patience: Option<Duration>) {
        if let Some(BusFrame::Command(command)) = self.hear(patience) {
            self.obey(&command);
        }
    }

    fn hear(&mut self, patience: Option<Duration>) -> Option<BusFrame> {
        let heard = match patience {
            Some(patience) => self.inbox.recv_timeout(patience),
            None => self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        self.stopped |= matches!(heard, Err(RecvTimeoutError::Disconnected));
        heard.ok()
    }

    fn obey(&mut self, command: &CommandEnvelope) {
        dispatch_update_command(&command.payload, self, command.meta.correlation_id);
    }

    fn on_package(&mut self, workflow: u64, command: &ButtonFirmwarePackageCommand) {
        if self.is_busy() {
            return self.fail(workflow, (ErrorCode::Conflict, UPDATE_IN_PROGRESS));
        }
        let kept = match command.action {
            ButtonPackageAction::Store => self.shared.package.keep_the_upload().map(|_| ()),
            ButtonPackageAction::Delete => self.shared.package.delete(),
        };
        self.signal(workflow, match &kept {
            Ok(()) => OperationWorkerSignalEvent::succeeded(workflow),
            Err(error) => OperationWorkerSignalEvent::failed(workflow, ErrorCode::ExecutionFailed, &error.to_string()),
        });
        self.publish_changed(0);
    }

    fn is_busy(&self) -> bool {
        self.running || self.next.is_some()
    }

    fn on_update(&mut self, workflow: u64, command: &ButtonFirmwareUpdateCommand) {
        let begun = if self.is_busy() {
            Err((ErrorCode::Conflict, UPDATE_IN_PROGRESS))
        } else {
            self.shared.package.info().ok_or((ErrorCode::Conflict, NO_PACKAGE)).and_then(|package| begin(command, &package))
        };
        match begun {
            Ok(record) => self.next = Some((workflow, record)),
            Err(refusal) => self.fail(workflow, refusal),
        }
    }

    fn on_cancel(&mut self, correlation_id: u64, command: &OperationCancelCommand) {
        let verdict = match self.shared.progress().map(|progress| progress.record) {
            Some(record) if self.running && record.operation_key == command.operation_key.as_str() => {
                if record.phase == Phase::Sending { Ok(()) } else { Err((ErrorCode::Conflict, TOO_LATE)) }
            }
            _ => Err((ErrorCode::Conflict, NO_SUCH_UPDATE)),
        };
        self.cancelled |= verdict.is_ok();
        self.confirm(correlation_id, verdict);
    }

    fn confirm(&self, correlation_id: u64, verdict: Result<(), Refusal>) {
        let envelope: ConfirmationEnvelope = match verdict {
            Ok(()) => build_confirmation_envelope(correlation_id, DeliveryStatus::Ok, 0, SOURCE_ID_UNSPECIFIED),
            Err(refusal) => build_confirmation_envelope_with_product_error(
                correlation_id, DeliveryStatus::ExecutionFailed, 0, SOURCE_ID_UNSPECIFIED, Some(refusal),
            ),
        };
        publish_or_drop(&self.publisher, BusChannel::Confirmations, BusFrame::confirmation(envelope), "button-update-confirm");
    }

    fn fail(&self, workflow: u64, (code, message): Refusal) {
        self.signal(workflow, OperationWorkerSignalEvent::failed(workflow, code, message));
    }

    fn signal(&self, workflow: u64, signal: OperationWorkerSignalEvent) {
        self.publish_event(workflow, signal);
    }

    fn publish_changed(&self, registry_adapter_id: u8) {
        self.publish_event(self.correlation.next_id(), ButtonFirmwareChangedEvent { registry_adapter_id });
    }

    fn publish_event(&self, correlation_id: u64, payload: impl Into<BusEventPayload>) {
        let event = event_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(Origin::Internal), payload);
        self.publish(BusChannel::Events, BusFrame::event(event));
    }

    fn publish_command(&self, correlation_id: u64, payload: impl Into<BusCommandPayload>) {
        let command = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(Origin::Internal), payload);
        self.publish(BusChannel::Commands, BusFrame::command(command));
    }

    fn publish(&self, channel: BusChannel, frame: BusFrame) {
        let _outcome = publish_required(
            &self.publisher, channel, frame, &REQUIRED_PUBLISH_BACKOFF_MS, REQUIRED_PUBLISH_UNCAPPED, "button-update",
        );
    }
}

fn begin(command: &ButtonFirmwareUpdateCommand, package: &PackageInfo) -> Result<UpdateRecord, Refusal> {
    let chosen = (0..u64::BITS as u8).filter(|short| command.short_addresses >> short & 1 != 0);
    let waiting = |short_address| ButtonProgress { short_address, from_version: None, state: ButtonState::Waiting };
    let buttons: Vec<ButtonProgress> = chosen.map(waiting).collect();
    if buttons.is_empty() {
        return Err((ErrorCode::Conflict, NO_BUTTONS));
    }
    Ok(UpdateRecord {
        operation_key: command.operation_key.as_str().to_owned(),
        adapter_id: command.registry_adapter_id,
        version: package.version,
        session: package.session,
        pages: package.pages,
        next_block: 1,
        phase: Phase::Sending,
        session_left_open: false,
        buttons,
    })
}

fn outcome(workflow: u64, ended: &UpdateRecord) -> OperationWorkerSignalEvent {
    let updated = ended.buttons.iter().all(|button| button.state == ButtonState::Updated);
    match ended.phase {
        Phase::Cancelled => OperationWorkerSignalEvent::cancelled(workflow),
        Phase::Interrupted => OperationWorkerSignalEvent::failed(workflow, ErrorCode::ExecutionFailed, INTERRUPTED),
        _ if updated => OperationWorkerSignalEvent::succeeded(workflow),
        _ => OperationWorkerSignalEvent::failed(workflow, ErrorCode::ExecutionFailed, NOT_EVERY_BUTTON),
    }
}

pub fn spawn_button_update_worker(
    inbox: BusSubscriberRx,
    publisher: BusPublisher,
    seams: ButtonUpdateSeams,
) -> std::thread::JoinHandle<()> {
    dali2rust_bsp::esp_thread::spawn_named_stack_in(
        c"button-update",
        dali2rust_bsp::std_thread_stack::EVENT_WORKER_STACK,
        dali2rust_bsp::esp_thread::StackHome::ExternalOnXip,
        move || ButtonUpdateWorker::new(inbox, publisher, seams).run(),
    )
}
