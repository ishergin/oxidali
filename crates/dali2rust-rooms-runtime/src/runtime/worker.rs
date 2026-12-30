use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::esp_thread::{spawn_named_stack_in, StackHome};
use dali2rust_bsp::slice_write::write_slice;
use dali2rust_bsp::std_thread_stack::COMMAND_WORKER_STACK;
use dali2rust_bus::{publish_or_drop, BusChannel, BusFrame, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::build_confirmation_envelope_with_product_error;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, DeliveryStatus, ErrorCode, RoomCommitCommand, RoomDeleteCommand, RoomKeyChoiceCommand,
    RoomKeysForgetCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::rooms::{RoomLampsReadPort, RoomRefusal, Rooms, RoomsReadPort, RoomsTable, RoomsTrouble};
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};

use super::executor::{Executor, RoomLightSeams};
use super::persistence::{encode, load};
use super::staging::Staging;
use super::store::RoomsStore;

pub const ROOMS_WORKER_HANDLED_EVENTS: &[&str] =
    &["RegistrySliceReloadedEvent", "DaliInputEventObservedEvent", "RuntimeStateChangedEvent"];

const READ_AGAIN: Duration = Duration::from_secs(1);
const PIECE_LOST: Refused = (ErrorCode::OperationFailed, "room_write_incomplete");
const NOT_STORED: Refused = (ErrorCode::StoreFailed, "rooms_store_failed");

type Refused = (ErrorCode, &'static str);

pub struct RoomsWorkerSeams {
    pub store: Arc<RoomsStore>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
    pub slices: Option<Arc<dyn SliceStore>>,
    pub light: RoomLightSeams,
}

struct RoomsWorker {
    publisher: BusPublisher,
    store: Arc<RoomsStore>,
    lamps: Arc<dyn RoomLampsReadPort>,
    slices: Option<Arc<dyn SliceStore>>,
    staging: Staging,
    executor: Executor,
}

dali2rust_contracts::dispatch_bus_commands! {
    pub const ROOMS_WORKER_HANDLED_COMMANDS;
    fn dispatch_rooms_command(payload: &BusCommandPayload, worker: &mut RoomsWorker, correlation_id: u64);
    payload = payload;
    ignored = {};
    RoomStageCommand(chunk) => worker.staging.add(correlation_id, chunk),
    RoomCommitCommand(commit) => worker.on_commit(correlation_id, commit),
    RoomDeleteCommand(delete) => worker.on_delete(correlation_id, delete),
    RoomKeyChoiceCommand(choice) => worker.on_key_choice(correlation_id, choice),
    RoomLightCommand(asked) => worker.executor.ask(correlation_id, asked),
}

pub fn spawn_rooms_worker(rx: BusSubscriberRx, publisher: BusPublisher, seams: RoomsWorkerSeams) -> std::thread::JoinHandle<()> {
    let (read, first_read) = sync_channel(1);
    let handle = spawn_named_stack_in(c"rooms-worker", COMMAND_WORKER_STACK, StackHome::ExternalOnXip, move || {
        let mut worker = RoomsWorker::new(publisher, seams);
        worker.read_the_slice();
        let _ = read.send(());
        worker.serve(&rx);
    });
    let _ = first_read.recv();
    handle
}

impl RoomsWorker {
    fn new(publisher: BusPublisher, seams: RoomsWorkerSeams) -> Self {
        let RoomsWorkerSeams { store, lamps, slices, light } = seams;
        let executor = Executor::new(publisher.clone(), (Arc::clone(&store), Arc::clone(&lamps)), light);
        Self { publisher, store, lamps, slices, staging: Staging::default(), executor }
    }

    fn serve(&mut self, rx: &BusSubscriberRx) {
        loop {
            let next = match self.wait() {
                Some(time) => rx.recv_timeout(time),
                None => rx.recv().map_err(Into::into),
            };
            match next {
                Ok(frame) => self.on_frame(&frame),
                Err(RecvTimeoutError::Timeout) if self.is_unreadable() => self.read_the_slice(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.executor.on_time();
        }
    }

    fn wait(&self) -> Option<Duration> {
        let read_again = self.is_unreadable().then_some(READ_AGAIN);
        self.executor.wait().into_iter().chain(read_again).min()
    }

    fn is_unreadable(&self) -> bool {
        self.store.rooms_table().trouble == Some(RoomsTrouble::Unreadable)
    }

    fn on_frame(&mut self, frame: &BusFrame) {
        match frame {
            BusFrame::Command(command) => dispatch_rooms_command(&command.payload, self, command.meta.correlation_id),
            BusFrame::Event(event) => self.on_event(&event.payload),
            BusFrame::Confirmation(_) => {}
        }
    }

    fn on_event(&mut self, event: &BusEventPayload) {
        match event {
            BusEventPayload::RegistrySliceReloadedEvent(_) => self.read_the_slice(),
            BusEventPayload::DaliInputEventObservedEvent(pressed) => self.executor.on_input(pressed),
            BusEventPayload::RuntimeStateChangedEvent(moved) => self.executor.on_state(moved),
            _ => {}
        }
    }

    fn read_the_slice(&self) {
        let Some(slices) = &self.slices else { return };
        let held = self.store.rooms_table();
        let table = load(slices.as_ref()).unwrap_or_else(|error| {
            if held.trouble != Some(RoomsTrouble::Unreadable) {
                log::error!("rooms: the stored table cannot be read: {error}");
            }
            RoomsTable { rooms: held.rooms.clone(), trouble: Some(RoomsTrouble::Unreadable) }
        });
        if table != *held {
            self.store.replace(table);
        }
    }

    fn on_commit(&mut self, correlation_id: u64, commit: &RoomCommitCommand) {
        let staged = self.staging.take(correlation_id, commit.total_len, commit.revision);
        let outcome = staged.ok_or(PIECE_LOST).and_then(|room| {
            self.rewrite(|rooms| {
                rooms.check_seen(commit.room_id, commit.seen_revision)?;
                rooms.with(commit.room_id, room, &self.lamps.room_lamps())
            })
        });
        self.confirm(correlation_id, outcome);
    }

    fn on_delete(&mut self, correlation_id: u64, delete: &RoomDeleteCommand) {
        let outcome = self.rewrite(|rooms| {
            rooms.check_seen(delete.room_id, Some(delete.seen_revision))?;
            Ok(rooms.without(delete.room_id, &self.lamps.room_lamps()))
        });
        if outcome.is_ok() {
            self.executor.forget(delete.room_id);
            self.executor.require(RoomKeysForgetCommand { room_id: delete.room_id });
        }
        self.confirm(correlation_id, outcome);
    }

    fn on_key_choice(&mut self, correlation_id: u64, choice: &RoomKeyChoiceCommand) {
        self.executor.choose_a_key(choice.seconds);
        self.confirm(correlation_id, Ok(()));
    }

    fn rewrite(&self, change: impl FnOnce(&Rooms) -> Result<Rooms, RoomRefusal>) -> Result<(), Refused> {
        self.read_the_slice();
        let held = self.store.rooms_table();
        if held.trouble == Some(RoomsTrouble::Unreadable) {
            return Err(NOT_STORED);
        }
        let rooms = change(&held.rooms).map_err(|refusal| (refusal.code(), refusal.name()))?;
        if rooms != held.rooms {
            self.write_the_slice(&rooms)?;
            self.store.replace(RoomsTable { rooms, trouble: None });
        }
        Ok(())
    }

    fn write_the_slice(&self, rooms: &Rooms) -> Result<(), Refused> {
        let Some(slices) = &self.slices else { return Ok(()) };
        let written = match encode(rooms) {
            Ok(_) if flash_gate::firmware_write_open() => Err(StoreError::Deferred),
            encoded => encoded.and_then(|bytes| write_slice(slices.as_ref(), SliceKey::Rooms, &bytes)),
        };
        written.map_err(|error| {
            log::error!("rooms: the table was not written: {error}");
            NOT_STORED
        })
    }

    fn confirm(&self, correlation_id: u64, outcome: Result<(), Refused>) {
        let status = if outcome.is_ok() { DeliveryStatus::Ok } else { DeliveryStatus::ExecutionFailed };
        let envelope = build_confirmation_envelope_with_product_error(correlation_id, status, 0, SOURCE_ID_UNSPECIFIED, outcome.err());
        publish_or_drop(&self.publisher, BusChannel::Confirmations, BusFrame::confirmation(envelope), "rooms-confirm");
    }
}
