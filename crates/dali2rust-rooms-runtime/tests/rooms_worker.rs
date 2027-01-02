use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use dali2rust_bsp::slice_layout::LAYOUT_BYTES;
use dali2rust_bsp::slice_store_core::{RawFlash, SliceStoreCore};
use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    fixed_text_32, BusCommandPayload, DeliveryStatus, ErrorCode, RegistrySliceReloadedEvent, RoomCommitCommand,
    RoomDeleteCommand, RoomLightCommand, RoomStageCommand, RoomVerb,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::rooms::together::ComesOnWith;
use dali2rust_domain::rooms::{
    room_bytes, room_chunks, AdapterLamps, Room, RoomLamps, RoomLampsReadPort, RoomRow, RoomTarget, RoomsReadPort, RoomsTrouble,
};
use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};
use dali2rust_rooms_runtime::{
    spawn_rooms_worker, RoomsStore, RoomsWorkerSeams, ROOMS_WORKER_HANDLED_COMMANDS,
    ROOMS_WORKER_HANDLED_EVENTS,
};
use dali2rust_test_support::{
    publish_queued, recv_confirmation_for, wait_until, write_slice, FailingSliceWrite, NorFlash, SettableClock, UnreadableSlices,
};

mod support;

const DEADLINE: Duration = Duration::from_secs(5);
const NOT_YET: Duration = Duration::from_millis(100);
const INBOX: usize = 64;
const HALL: u8 = 1;
const KITCHEN: u8 = 2;

struct KnownLamps(Mutex<RoomLamps>);

impl RoomLampsReadPort for KnownLamps {
    fn room_lamps(&self) -> RoomLamps {
        self.0.lock().expect("lamps lock").clone()
    }
}

struct Bench {
    _host: BusHost,
    publisher: BusPublisher,
    store: Arc<RoomsStore>,
    lamps: Arc<KnownLamps>,
    confirmations: BusSubscriberRx,
    next: u64,
}

type Outcome = Result<(), (ErrorCode, String)>;

fn lamps_of(known: u64) -> RoomLamps {
    RoomLamps { adapters: vec![AdapterLamps { known, ..AdapterLamps::default() }] }
}

fn room_with(name: &str, lamps: &[u8]) -> Room {
    let row = |id: &u8| RoomRow {
        target: RoomTarget::Lamp { adapter_id: 0, id: *id },
        usual: Some(200),
        night: None,
        pause_ms: None,
        is_nightlight: false,
        is_by_hcl: false,
        with: ComesOnWith::default(),
    };
    Room { rows: lamps.iter().map(row).collect(), ..Room::named(name) }
}

impl Bench {
    fn over(slices: Arc<dyn SliceStore>) -> Self {
        Self::with(Some(slices))
    }

    fn with(slices: Option<Arc<dyn SliceStore>>) -> Self {
        let (host, publisher, (rx, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
            let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
            (worker, reg.subscribe_confirmations(INBOX))
        });
        let store = Arc::new(RoomsStore::new());
        let lamps = Arc::new(KnownLamps(Mutex::new(lamps_of(0b1111))));
        let seams = RoomsWorkerSeams {
            store: Arc::clone(&store),
            lamps: Arc::clone(&lamps) as _,
            slices,
            light: support::light_of(Arc::default(), Default::default(), Arc::new(SettableClock::at(0))),
        };
        let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);
        Self { _host: host, publisher, store, lamps, confirmations, next: 1 }
    }

    fn send(&self, correlation_id: u64, command: impl Into<BusCommandPayload>) {
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, None, command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    fn outcome(&self, correlation_id: u64) -> Outcome {
        let answer = recv_confirmation_for(&self.confirmations, correlation_id, DEADLINE);
        match (answer.status, answer.confirmation.error.as_ref()) {
            (DeliveryStatus::Ok, None) => Ok(()),
            (_, Some(error)) => Err((error.code, error.message.as_str().to_owned())),
            other => panic!("neither done nor refused: {other:?}"),
        }
    }

    fn save_over(&mut self, id: u8, room: &Room, seen: Option<u32>) -> Outcome {
        self.next += 1;
        let bytes = room_bytes(room);
        for (chunk_index, bytes) in room_chunks(&bytes) {
            self.send(self.next, RoomStageCommand { chunk_index, bytes });
        }
        let total_len = u16::try_from(bytes.len()).expect("a room within its limit");
        self.send(self.next, RoomCommitCommand { room_id: id, total_len, revision: room.revision(), seen_revision: seen });
        self.outcome(self.next)
    }

    fn save(&mut self, id: u8, room: &Room) -> Outcome {
        let seen = self.held(id).map(|room| room.revision());
        self.save_over(id, room, seen)
    }

    fn delete_seen(&mut self, id: u8, seen_revision: u32) -> Outcome {
        self.next += 1;
        self.send(self.next, RoomDeleteCommand { room_id: id, seen_revision });
        self.outcome(self.next)
    }

    fn held(&self, id: u8) -> Option<Room> {
        self.store.rooms_table().rooms.room(id).cloned()
    }

    fn trouble(&self) -> Option<RoomsTrouble> {
        self.store.rooms_table().trouble
    }

    fn announce_an_import(&self) {
        let event = RegistrySliceReloadedEvent { slice_name: fixed_text_32("rooms") };
        let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, 0, None, event);
        publish_queued(&self.publisher, BusChannel::Events, BusFrame::event(envelope));
    }
}

fn refusal(code: ErrorCode, message: &str) -> Outcome {
    Err((code, message.to_owned()))
}

fn stored_over(slices: &Arc<InMemorySliceStore>, room: &Room) -> Vec<u8> {
    Bench::over(Arc::clone(slices) as _).save(HALL, room).expect("saved");
    slices.load(SliceKey::Rooms).expect("stored")
}

#[test]
fn a_saved_room_is_held_and_read_again_after_a_restart() {
    let slices = Arc::new(InMemorySliceStore::new());
    let (hall, kitchen) = (room_with("Hall", &[0, 1]), room_with("Kitchen", &[2]));
    let mut before = Bench::over(Arc::clone(&slices) as _);
    before.save(HALL, &hall).expect("saved");
    before.save(KITCHEN, &kitchen).expect("saved");
    let after = Bench::over(slices);
    wait_until(|| after.held(KITCHEN).is_some(), DEADLINE);
    assert_eq!((after.held(HALL), after.held(KITCHEN)), (Some(hall), Some(kitchen)));
    assert_eq!(after.trouble(), None);
}

struct SlowToRead {
    inner: Arc<InMemorySliceStore>,
    asked: Barrier,
}

impl SliceStore for SlowToRead {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        self.asked.wait();
        self.inner.load(key)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        self.inner.begin_write(key)
    }
}

#[test]
fn nobody_is_answered_before_the_stored_table_is_read() {
    let stored = Arc::new(InMemorySliceStore::new());
    stored_over(&stored, &room_with("Hall", &[0]));
    let slow = Arc::new(SlowToRead { inner: stored, asked: Barrier::new(2) });
    let (built, answered) = std::sync::mpsc::channel();
    let over = Arc::clone(&slow);
    std::thread::spawn(move || built.send(Bench::over(over)));
    assert!(answered.recv_timeout(NOT_YET).is_err(), "built before the flash was read");
    slow.asked.wait();
    let bench = answered.recv_timeout(DEADLINE).expect("built once it is read");
    assert_eq!(bench.held(HALL), Some(room_with("Hall", &[0])));
}

#[test]
fn a_deleted_room_is_gone_after_a_restart_too() {
    let slices = Arc::new(InMemorySliceStore::new());
    let mut before = Bench::over(Arc::clone(&slices) as _);
    let hall = room_with("Hall", &[0]);
    before.save(HALL, &hall).expect("saved");
    before.save(KITCHEN, &room_with("Kitchen", &[2])).expect("saved");
    assert_eq!(before.delete_seen(HALL, hall.revision() ^ 1), refusal(ErrorCode::Conflict, "room_stale_revision"));
    before.delete_seen(HALL, hall.revision()).expect("deleted");
    assert_eq!(before.delete_seen(HALL, hall.revision()), refusal(ErrorCode::NotFound, "room_not_found"));
    let after = Bench::over(slices);
    wait_until(|| after.held(KITCHEN).is_some(), DEADLINE);
    assert_eq!(after.held(HALL), None);
}

#[test]
fn a_refused_write_leaves_the_table_and_the_flash_as_they_were() {
    let slices = Arc::new(InMemorySliceStore::new());
    let mut bench = Bench::over(Arc::clone(&slices) as _);
    let hall = room_with("Hall", &[0, 1]);
    bench.save(HALL, &hall).expect("saved");
    let stored = slices.load(SliceKey::Rooms).expect("stored");
    let refused = [
        (bench.save(KITCHEN, &room_with("Kitchen", &[1])), refusal(ErrorCode::Conflict, "room_lamp_taken")),
        (bench.save(KITCHEN, &room_with("Hall", &[2])), refusal(ErrorCode::Conflict, "room_name_taken")),
        (bench.save(KITCHEN, &room_with("Kitchen", &[9])), refusal(ErrorCode::InvalidValue, "room_light_unknown")),
        (bench.save(KITCHEN, &room_with("", &[2])), refusal(ErrorCode::InvalidValue, "room_field_invalid")),
        (bench.save_over(HALL, &room_with("Hall", &[2]), None), refusal(ErrorCode::Conflict, "room_stale_revision")),
        (bench.save_over(KITCHEN, &room_with("Kitchen", &[2]), Some(1)), refusal(ErrorCode::NotFound, "room_not_found")),
    ];
    for (got, expected) in refused {
        assert_eq!(got, expected);
    }
    assert_eq!((bench.held(HALL), bench.held(KITCHEN)), (Some(hall), None));
    assert_eq!(slices.load(SliceKey::Rooms).expect("stored"), stored);
}

#[test]
fn a_room_that_lost_a_piece_on_the_way_is_not_written() {
    let mut bench = Bench::over(Arc::new(InMemorySliceStore::new()));
    let hall = room_with("Hall", &[0]);
    bench.send(99, RoomCommitCommand { room_id: HALL, total_len: 9, revision: hall.revision(), seen_revision: None });
    assert_eq!(bench.outcome(99), refusal(ErrorCode::OperationFailed, "room_write_incomplete"));
    bench.save(HALL, &hall).expect("the next save is whole");
}

#[test]
fn a_flash_that_refused_the_write_keeps_the_old_table_in_force() {
    let slices = Arc::new(FailingSliceWrite::over(Arc::new(InMemorySliceStore::new())));
    let mut bench = Bench::over(Arc::clone(&slices) as _);
    let hall = room_with("Hall", &[0]);
    bench.save(HALL, &hall).expect("saved");
    slices.fail_next_write_of(SliceKey::Rooms);
    assert_eq!(bench.save(HALL, &room_with("Hall", &[0, 1])), refusal(ErrorCode::StoreFailed, "rooms_store_failed"));
    assert_eq!(bench.held(HALL), Some(hall.clone()));
    slices.fail_next_write_of(SliceKey::Rooms);
    assert_eq!(bench.delete_seen(HALL, hall.revision()), refusal(ErrorCode::StoreFailed, "rooms_store_failed"));
    assert_eq!(bench.held(HALL), Some(hall.clone()));
    slices.fail_next_write_of(SliceKey::Rooms);
    bench.save(HALL, &hall).expect("the same room again needs no write");
    let not_deleted = bench.delete_seen(HALL, hall.revision());
    assert_eq!(not_deleted, refusal(ErrorCode::StoreFailed, "rooms_store_failed"), "the armed failure was still there");
    bench.delete_seen(HALL, hall.revision()).expect("deleted");
}

#[test]
fn a_table_that_cannot_be_read_refuses_writes_until_it_is_read() {
    let slices = Arc::new(UnreadableSlices::default());
    let hall = room_with("Hall", &[0]);
    Bench::over(Arc::clone(&slices) as _).save(HALL, &hall).expect("saved");
    slices.fail_reads_of(SliceKey::Rooms);
    let mut bench = Bench::over(Arc::clone(&slices) as _);
    wait_until(|| bench.trouble() == Some(RoomsTrouble::Unreadable), DEADLINE);
    assert_eq!(bench.save(KITCHEN, &room_with("Kitchen", &[1])), refusal(ErrorCode::StoreFailed, "rooms_store_failed"));
    slices.read_everything();
    wait_until(|| bench.held(HALL).is_some(), DEADLINE);
    assert_eq!((bench.held(HALL), bench.trouble()), (Some(hall), None));
    bench.save(KITCHEN, &room_with("Kitchen", &[1])).expect("saved");
}

#[test]
fn a_busy_bus_does_not_put_off_the_next_reading_of_the_table() {
    let slices = Arc::new(UnreadableSlices::default());
    Bench::over(Arc::clone(&slices) as _).save(HALL, &room_with("Hall", &[0])).expect("saved");
    slices.fail_reads_of(SliceKey::Rooms);
    let bench = Bench::over(Arc::clone(&slices) as _);
    slices.read_everything();
    let is_read_under_traffic = || {
        bench.send(CORRELATION_NONE, RoomLightCommand { room_id: KITCHEN, verb: RoomVerb::On });
        bench.held(HALL).is_some()
    };
    wait_until(is_read_under_traffic, DEADLINE);
}

#[test]
fn a_table_that_stopped_being_readable_stays_in_force_as_it_was_read() {
    let slices = Arc::new(UnreadableSlices::default());
    let hall = room_with("Hall", &[0]);
    let mut bench = Bench::over(Arc::clone(&slices) as _);
    bench.save(HALL, &hall).expect("saved");
    slices.fail_reads_of(SliceKey::Rooms);
    bench.announce_an_import();
    wait_until(|| bench.trouble() == Some(RoomsTrouble::Unreadable), DEADLINE);
    assert_eq!(bench.held(HALL), Some(hall));
}

#[test]
fn a_build_that_keeps_nothing_in_flash_holds_the_rooms_until_it_restarts() {
    let mut bench = Bench::with(None);
    let hall = room_with("Hall", &[0]);
    bench.save(HALL, &hall).expect("saved");
    assert_eq!((bench.held(HALL), bench.trouble()), (Some(hall.clone()), None));
    bench.delete_seen(HALL, hall.revision()).expect("deleted");
    assert_eq!(bench.held(HALL), None);
}

#[test]
fn a_table_of_a_newer_firmware_is_named_and_a_save_starts_a_new_one() {
    let slices = Arc::new(InMemorySliceStore::new());
    let mut newer = stored_over(&slices, &room_with("Hall", &[0]));
    newer[0] += 1;
    write_slice(slices.as_ref(), SliceKey::Rooms, &newer);
    let mut bench = Bench::over(Arc::clone(&slices) as _);
    wait_until(|| bench.trouble() == Some(RoomsTrouble::NewerVersion), DEADLINE);
    assert_eq!(bench.held(HALL), None);
    bench.save(HALL, &room_with("Kitchen", &[1])).expect("saved");
    assert_eq!(bench.trouble(), None);
}

#[test]
fn an_imported_table_replaces_the_one_held() {
    let (ours, theirs) = (Arc::new(InMemorySliceStore::new()), Arc::new(InMemorySliceStore::new()));
    let kitchen = room_with("Kitchen", &[3]);
    let imported = stored_over(&theirs, &kitchen);
    let mut bench = Bench::over(Arc::clone(&ours) as _);
    bench.save(HALL, &room_with("Hall", &[0])).expect("saved");
    write_slice(ours.as_ref(), SliceKey::Rooms, &imported);
    bench.announce_an_import();
    wait_until(|| bench.held(HALL) == Some(kitchen.clone()), DEADLINE);
}

#[test]
fn a_room_saved_before_an_import_is_announced_does_not_undo_it() {
    let (ours, theirs) = (Arc::new(InMemorySliceStore::new()), Arc::new(InMemorySliceStore::new()));
    let (hall, imported) = (room_with("Hall", &[0]), room_with("Corridor", &[3]));
    let bytes = stored_over(&theirs, &imported);
    let mut bench = Bench::over(Arc::clone(&ours) as _);
    bench.save(HALL, &hall).expect("saved");
    write_slice(ours.as_ref(), SliceKey::Rooms, &bytes);
    let over_the_old_one = bench.save_over(HALL, &room_with("Hall", &[0, 1]), Some(hall.revision()));
    assert_eq!(over_the_old_one, refusal(ErrorCode::Conflict, "room_stale_revision"));
    bench.save(KITCHEN, &room_with("Kitchen", &[0])).expect("saved beside the imported room");
    assert_eq!(bench.held(HALL), Some(imported));
}

type Overtaking = Arc<Mutex<Option<(usize, Box<dyn FnOnce() + Send>)>>>;

struct FlashOvertaken {
    cells: NorFlash,
    overtaking: Overtaking,
}

impl FlashOvertaken {
    fn overtake_when_due(&self) {
        let mut armed = self.overtaking.lock().expect("overtaking lock");
        let due = match armed.as_mut() {
            Some((1, _)) => armed.take(),
            Some((left, _)) => {
                *left -= 1;
                None
            }
            None => None,
        };
        drop(armed);
        if let Some((_, write)) = due {
            write();
        }
    }
}

impl RawFlash for FlashOvertaken {
    fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        self.cells.read(offset, buf)?;
        self.overtake_when_due();
        Ok(())
    }

    fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
        self.cells.write(offset, bytes)
    }

    fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError> {
        self.cells.erase(offset, len)
    }

    fn crc32(&self, seed: u32, bytes: &[u8]) -> u32 {
        self.cells.crc32(seed, bytes)
    }
}

const BOTH_BANK_HEADERS: usize = 2;

fn bench_whose_next_read_an_import_overtakes(import: &Room) -> Bench {
    let bytes = stored_over(&Arc::new(InMemorySliceStore::new()), import);
    let overtaking = Overtaking::default();
    let flash = FlashOvertaken { cells: NorFlash::of_bytes(LAYOUT_BYTES), overtaking: Arc::clone(&overtaking) };
    let slices = Arc::new(SliceStoreCore::new(flash));
    let mut bench = Bench::over(Arc::clone(&slices) as _);
    bench.save(HALL, &room_with("Hall", &[0])).expect("saved");
    let import = move || write_slice(slices.as_ref(), SliceKey::Rooms, &bytes);
    *overtaking.lock().expect("overtaking lock") = Some((BOTH_BANK_HEADERS, Box::new(import)));
    bench
}

#[test]
fn a_table_overtaken_by_an_import_while_it_is_read_is_not_taken_for_an_empty_one() {
    let corridor = room_with("Corridor", &[3]);
    let bench = bench_whose_next_read_an_import_overtakes(&corridor);
    bench.announce_an_import();
    wait_until(|| bench.held(HALL) != Some(room_with("Hall", &[0])), DEADLINE);
    assert_eq!(bench.held(HALL), Some(corridor));
}

#[test]
fn a_room_saved_while_an_import_lands_is_written_beside_the_imported_ones() {
    let corridor = room_with("Corridor", &[3]);
    let mut bench = bench_whose_next_read_an_import_overtakes(&corridor);
    bench.save(KITCHEN, &room_with("Kitchen", &[2])).expect("saved");
    assert_eq!(bench.held(HALL), Some(corridor));
}

#[test]
fn a_lamp_forgotten_later_does_not_hold_up_the_next_save_of_its_room() {
    let mut bench = Bench::over(Arc::new(InMemorySliceStore::new()));
    bench.save(HALL, &room_with("Hall", &[0, 1])).expect("saved");
    *bench.lamps.0.lock().expect("lamps lock") = lamps_of(0b1110);
    let renamed = room_with("Corridor", &[0, 1]);
    bench.save(HALL, &renamed).expect("saved with the forgotten lamp");
    assert_eq!(bench.held(HALL), Some(renamed));
}
