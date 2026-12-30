use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::esp_thread::{spawn_named_stack_in, StackHome};
use dali2rust_bsp::slice_write::write_slice;
use dali2rust_bsp::std_thread_stack::COMMAND_WORKER_STACK;
use dali2rust_bus::{publish_or_drop, BusChannel, BusFrame, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::build_confirmation_envelope_with_product_error;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, DeliveryStatus, ErrorCode, RoomCommitCommand, RoomDeleteCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::rooms::{RoomLampsReadPort, RoomRefusal, Rooms, RoomsReadPort, RoomsTable, RoomsTrouble};
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};

use super::persistence::{encode, load};
use super::staging::Staging;
use super::store::RoomsStore;

pub const ROOMS_WORKER_HANDLED_EVENTS: &[&str] = &["RegistrySliceReloadedEvent"];

const READ_AGAIN: Duration = Duration::from_secs(1);
const PIECE_LOST: Refused = (ErrorCode::OperationFailed, "room_write_incomplete");
const NOT_STORED: Refused = (ErrorCode::StoreFailed, "rooms_store_failed");

type Refused = (ErrorCode, &'static str);

pub struct RoomsWorkerSeams {
    pub store: Arc<RoomsStore>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
    pub slices: Option<Arc<dyn SliceStore>>,
}

struct RoomsWorker {
    publisher: BusPublisher,
    seams: RoomsWorkerSeams,
    staging: Staging,
}

dali2rust_contracts::dispatch_bus_commands! {
    pub const ROOMS_WORKER_HANDLED_COMMANDS;
    fn dispatch_rooms_command(payload: &BusCommandPayload, worker: &mut RoomsWorker, correlation_id: u64);
    payload = payload;
    ignored = {};
    RoomStageCommand(chunk) => worker.staging.add(correlation_id, chunk),
    RoomCommitCommand(commit) => worker.on_commit(correlation_id, commit),
    RoomDeleteCommand(delete) => worker.on_delete(correlation_id, delete),
}

pub fn spawn_rooms_worker(rx: BusSubscriberRx, publisher: BusPublisher, seams: RoomsWorkerSeams) -> std::thread::JoinHandle<()> {
    let (read, first_read) = sync_channel(1);
    let handle = spawn_named_stack_in(c"rooms-worker", COMMAND_WORKER_STACK, StackHome::ExternalOnXip, move || {
        let mut worker = RoomsWorker { publisher, seams, staging: Staging::default() };
        worker.read_the_slice();
        let _ = read.send(());
        worker.serve(&rx);
    });
    let _ = first_read.recv();
    handle
}

impl RoomsWorker {
    fn serve(&mut self, rx: &BusSubscriberRx) {
        loop {
            let unreadable = self.seams.store.rooms_table().trouble == Some(RoomsTrouble::Unreadable);
            let next = if unreadable { rx.recv_timeout(READ_AGAIN) } else { rx.recv().map_err(Into::into) };
            match next {
                Ok(BusFrame::Command(command)) => {
                    dispatch_rooms_command(&command.payload, self, command.meta.correlation_id);
                }
                Ok(BusFrame::Event(event)) => self.on_event(&event.payload),
                Ok(BusFrame::Confirmation(_)) => {}
                Err(RecvTimeoutError::Timeout) => self.read_the_slice(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn on_event(&self, event: &BusEventPayload) {
        if matches!(event, BusEventPayload::RegistrySliceReloadedEvent(_)) {
            self.read_the_slice();
        }
    }

    fn read_the_slice(&self) {
        let Some(slices) = &self.seams.slices else { return };
        let held = self.seams.store.rooms_table();
        let table = load(slices.as_ref()).unwrap_or_else(|error| {
            if held.trouble != Some(RoomsTrouble::Unreadable) {
                log::error!("rooms: the stored table cannot be read: {error}");
            }
            RoomsTable { rooms: held.rooms.clone(), trouble: Some(RoomsTrouble::Unreadable) }
        });
        if table != *held {
            self.seams.store.replace(table);
        }
    }

    fn on_commit(&mut self, correlation_id: u64, commit: &RoomCommitCommand) {
        let staged = self.staging.take(correlation_id, commit.total_len, commit.revision);
        let outcome = staged.ok_or(PIECE_LOST).and_then(|room| {
            self.rewrite(|rooms| {
                rooms.check_seen(commit.room_id, commit.seen_revision)?;
                rooms.with(commit.room_id, room, &self.seams.lamps.room_lamps())
            })
        });
        self.confirm(correlation_id, outcome);
    }

    fn on_delete(&self, correlation_id: u64, delete: &RoomDeleteCommand) {
        let outcome = self.rewrite(|rooms| {
            rooms.check_seen(delete.room_id, Some(delete.seen_revision))?;
            Ok(rooms.without(delete.room_id, &self.seams.lamps.room_lamps()))
        });
        self.confirm(correlation_id, outcome);
    }

    fn rewrite(&self, change: impl FnOnce(&Rooms) -> Result<Rooms, RoomRefusal>) -> Result<(), Refused> {
        self.read_the_slice();
        let held = self.seams.store.rooms_table();
        if held.trouble == Some(RoomsTrouble::Unreadable) {
            return Err(NOT_STORED);
        }
        let rooms = change(&held.rooms).map_err(|refusal| (refusal.code(), refusal.name()))?;
        if rooms != held.rooms {
            self.write_the_slice(&rooms)?;
            self.seams.store.replace(RoomsTable { rooms, trouble: None });
        }
        Ok(())
    }

    fn write_the_slice(&self, rooms: &Rooms) -> Result<(), Refused> {
        let Some(slices) = &self.seams.slices else { return Ok(()) };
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
