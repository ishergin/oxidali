use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_bsp::esp_thread::{spawn_named_stack_in, StackHome};
use dali2rust_bsp::slice_write::write_slice;
use dali2rust_bsp::std_thread_stack::COMMAND_WORKER_STACK;
use dali2rust_bus::{publish_or_drop, BusChannel, BusFrame, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::build_confirmation_envelope_with_product_error;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, DeliveryStatus, ErrorCode, KeyRoom, NightSettingsSetCommand, NightTurnCommand, Origin, RoomCommitCommand,
    RoomDeleteCommand, RoomKeyChoiceCommand, RoomKeysForgetCommand, RoomLightCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::rooms::masters::{is_a_master_id, MasterRefusal};
use dali2rust_domain::rooms::night::{NightCause, NightRefusal, NightSettings};
use dali2rust_domain::rooms::{RoomLampsReadPort, RoomRefusal, Rooms, RoomsReadPort, RoomsTable, RoomsTrouble};
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};

use super::executor::{ByHand, Executor, RoomLightSeams};
use super::persistence::{encode, load};
use super::staging::{Staged, Staging};
use super::store::RoomsStore;

pub const ROOMS_WORKER_HANDLED_EVENTS: &[&str] = &[
    "RegistrySliceReloadedEvent",
    "DaliInputEventObservedEvent",
    "RuntimeStateChangedEvent",
    "DaliTargetStateFailedEvent",
    "DaliLampPowerReadEvent",
    "RoomSensorHeardEvent",
    "RoomSensorsLostEvent",
];
pub const ROOMS_WORKER_REQUIRED_EVENTS: &[&str] = &["NightChangedEvent"];

const TRY_AGAIN: Duration = Duration::from_secs(1);
const PIECE_LOST: Refused = (ErrorCode::OperationFailed, "room_write_incomplete");
const NOT_IN_CHARGE: Refused = (ErrorCode::Conflict, "controller_passive");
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
    keys_to_forget: Vec<u8>,
    try_again_at: Option<Instant>,
}

dali2rust_contracts::dispatch_bus_commands! {
    pub const ROOMS_WORKER_HANDLED_COMMANDS;
    fn dispatch_rooms_command(payload: &BusCommandPayload, worker: &mut RoomsWorker, (correlation_id, origin): (u64, Origin));
    payload = payload;
    ignored = {};
    RoomStageCommand(chunk) => worker.staging.add(correlation_id, chunk),
    RoomCommitCommand(commit) => worker.on_commit(correlation_id, commit),
    RoomDeleteCommand(delete) => worker.on_delete(correlation_id, delete),
    RoomKeyChoiceCommand(choice) => worker.on_key_choice(correlation_id, choice),
    RoomLightCommand(asked) => worker.on_light((correlation_id, origin), asked),
    NightSettingsSetCommand(told) => worker.on_night_settings(correlation_id, told),
    NightTurnCommand(turn) => worker.on_night_turn((correlation_id, origin), turn),
    NightAdoptCommand(told) => worker.executor.hear_the_night(told),
}

fn refused(refusal: RoomRefusal) -> Refused {
    (refusal.code(), refusal.name())
}

fn refused_master(refusal: MasterRefusal) -> Refused {
    (refusal.code(), refusal.name())
}

pub fn spawn_rooms_worker(rx: BusSubscriberRx, publisher: BusPublisher, seams: RoomsWorkerSeams) -> std::thread::JoinHandle<()> {
    let (read, first_read) = sync_channel(1);
    let handle = spawn_named_stack_in(c"rooms-worker", COMMAND_WORKER_STACK, StackHome::ExternalOnXip, move || {
        let mut worker = RoomsWorker::new(publisher, seams);
        worker.read_the_slice();
        worker.executor.starts();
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
        let (staging, keys_to_forget, try_again_at) = (Staging::default(), Vec::new(), None);
        Self { publisher, store, lamps, slices, staging, executor, keys_to_forget, try_again_at }
    }

    fn serve(&mut self, rx: &BusSubscriberRx) {
        loop {
            self.try_again_when_due();
            self.executor.on_time();
            let next = match self.wait() {
                Some(time) => rx.recv_timeout(time),
                None => rx.recv().map_err(Into::into),
            };
            match next {
                Ok(frame) => self.on_frame(&frame),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn wait(&self) -> Option<Duration> {
        let try_again = self.try_again_at.map(|at| at.saturating_duration_since(Instant::now()));
        self.executor.wait().into_iter().chain(try_again).min()
    }

    fn try_again_when_due(&mut self) {
        let now = Instant::now();
        if self.try_again_at.is_some_and(|at| at <= now) {
            self.try_again_at = None;
            self.forget_keys();
            if self.is_unreadable() {
                self.read_the_slice();
            }
        }
        if self.is_unreadable() || !self.keys_to_forget.is_empty() {
            self.try_again_at.get_or_insert(now + TRY_AGAIN);
        }
    }

    fn forget_keys(&mut self) {
        let executor = &self.executor;
        self.keys_to_forget.retain(|room_id| !executor.require(RoomKeysForgetCommand { room_id: *room_id }));
    }

    fn is_unreadable(&self) -> bool {
        self.store.rooms_table().trouble == Some(RoomsTrouble::Unreadable)
    }

    fn on_frame(&mut self, frame: &BusFrame) {
        match frame {
            BusFrame::Command(command) => dispatch_rooms_command(&command.payload, self, (command.meta.correlation_id, command.meta.origin)),
            BusFrame::Event(event) => self.on_event(&event.payload),
            BusFrame::Confirmation(_) => {}
        }
    }

    fn on_event(&mut self, event: &BusEventPayload) {
        match event {
            BusEventPayload::RegistrySliceReloadedEvent(_) => self.read_the_slice(),
            BusEventPayload::DaliInputEventObservedEvent(pressed) => self.executor.on_input(pressed),
            BusEventPayload::RuntimeStateChangedEvent(moved) => self.executor.on_state(moved),
            BusEventPayload::DaliTargetStateFailedEvent(failed) => self.executor.on_failure(failed),
            BusEventPayload::DaliLampPowerReadEvent(answer) => self.executor.a_lamp_answered(answer),
            BusEventPayload::RoomSensorHeardEvent(told) => self.executor.a_topic_tells(told),
            BusEventPayload::RoomSensorsLostEvent(_) => self.executor.the_topics_are_silent(),
            _ => {}
        }
    }

    fn replace(&mut self, table: RoomsTable) {
        let before = self.store.rooms_table();
        self.store.replace(table);
        self.executor.follow_the_table(&before.rooms);
    }

    fn read_the_slice(&mut self) {
        let Some(slices) = &self.slices else { return };
        let held = self.store.rooms_table();
        let table = load(slices.as_ref()).unwrap_or_else(|error| {
            if held.trouble != Some(RoomsTrouble::Unreadable) {
                log::error!("rooms: the stored table cannot be read: {error}");
            }
            RoomsTable { rooms: held.rooms.clone(), trouble: Some(RoomsTrouble::Unreadable) }
        });
        if table != *held {
            self.replace(table);
        }
    }

    fn on_commit(&mut self, correlation_id: u64, commit: &RoomCommitCommand) {
        let (id, seen) = (commit.room_id, commit.seen_revision);
        let staged = self.staging.take(correlation_id, commit);
        let lamps = self.lamps.room_lamps();
        let outcome = staged.ok_or(PIECE_LOST).and_then(|staged| {
            self.rewrite(|rooms| match staged {
                Staged::Room(room) => rooms.check_seen(id, seen).and_then(|()| rooms.with(id, room, &lamps)).map_err(refused),
                Staged::Master(master) => {
                    rooms.check_seen_master(id, seen).and_then(|()| rooms.with_master(id, master, &lamps)).map_err(refused_master)
                }
            })
        });
        self.confirm(correlation_id, outcome);
    }

    fn on_delete(&mut self, correlation_id: u64, delete: &RoomDeleteCommand) {
        let (id, seen) = (delete.room_id, Some(delete.seen_revision));
        let lamps = self.lamps.room_lamps();
        let outcome = self.rewrite(|rooms| {
            if is_a_master_id(id) {
                return rooms.check_seen_master(id, seen).and_then(|()| rooms.without_master(id)).map_err(refused_master);
            }
            rooms.check_seen(id, seen).map_err(refused)?;
            Ok(rooms.without(id, &lamps))
        });
        if outcome.is_ok() {
            self.keys_to_forget.push(delete.room_id);
            self.forget_keys();
        }
        self.confirm(correlation_id, outcome);
    }

    fn on_key_choice(&mut self, correlation_id: u64, choice: &RoomKeyChoiceCommand) {
        self.executor.choose_a_key(choice.seconds);
        self.confirm(correlation_id, Ok(()));
    }

    fn on_light(&mut self, (correlation_id, origin): (u64, Origin), asked: &RoomLightCommand) {
        if !is_a_master_id(asked.room_id) {
            return self.executor.ask(correlation_id, asked);
        }
        let outcome = match self.store.rooms_table().rooms.master(asked.room_id) {
            None => Err(refused_master(MasterRefusal::Unknown)),
            Some(_) if !self.executor.takes_the_night() => Err(NOT_IN_CHARGE),
            Some(_) => Ok(()),
        };
        if outcome.is_ok() {
            let led = KeyRoom { room_id: asked.room_id, verb: asked.verb };
            self.executor.turn_a_master(led, (NightCause::from(origin), correlation_id));
        }
        self.confirm(correlation_id, outcome);
    }

    fn on_night_settings(&mut self, correlation_id: u64, told: &NightSettingsSetCommand) {
        let outcome = self.rewrite(|rooms| {
            let settings = NightSettings::from(told);
            let refused = |refusal: NightRefusal| (refusal.code(), refusal.name());
            settings.take_the_place_of(rooms.night(), told.seen_revision).map_err(refused)?;
            Ok(rooms.with_night(settings))
        });
        self.confirm(correlation_id, outcome);
    }

    fn on_night_turn(&mut self, (correlation_id, origin): (u64, Origin), turn: &NightTurnCommand) {
        let outcome = if self.executor.takes_the_night() { Ok(()) } else { Err(NOT_IN_CHARGE) };
        if outcome.is_ok() {
            let turned = ByHand { begins: turn.begins, scope: turn.scope, cause: NightCause::from(origin) };
            self.executor.turn_the_night(turned, correlation_id);
        }
        self.confirm(correlation_id, outcome);
    }

    fn rewrite(&mut self, change: impl FnOnce(&Rooms) -> Result<Rooms, Refused>) -> Result<(), Refused> {
        self.read_the_slice();
        let held = self.store.rooms_table();
        if held.trouble == Some(RoomsTrouble::Unreadable) {
            return Err(NOT_STORED);
        }
        let rooms = change(&held.rooms)?;
        if rooms != held.rooms {
            self.write_the_slice(&rooms)?;
            self.replace(RoomsTable { rooms, trouble: None });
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
