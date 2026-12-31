use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{ErrorCode, RoomCommitCommand, RoomStageCommand};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::rooms::{room_bytes, room_chunks, Room, RoomLamps, RoomLampsReadPort, RoomsReadPort};
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_rooms_runtime::{
    spawn_rooms_worker, RoomsStore, RoomsWorkerSeams, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS,
};
use dali2rust_test_support::{publish_queued, recv_confirmation_for, SettableClock};

mod support;

const DEADLINE: Duration = Duration::from_secs(5);
const INBOX: usize = 16;
const HALL: u8 = 1;

struct NoLamps;

impl RoomLampsReadPort for NoLamps {
    fn room_lamps(&self) -> RoomLamps {
        RoomLamps::default()
    }
}

#[test]
fn a_room_is_not_written_beside_a_firmware_write() {
    let (_host, publisher, (rx, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
        let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
        (worker, reg.subscribe_confirmations(INBOX))
    });
    let (slices, store) = (Arc::new(InMemorySliceStore::new()), Arc::new(RoomsStore::new()));
    let light = support::light_of(Arc::default(), Default::default(), Arc::new(SettableClock::at(0)));
    let seams = RoomsWorkerSeams { store: Arc::clone(&store), lamps: Arc::new(NoLamps), slices: Some(Arc::clone(&slices) as _), light };
    let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);
    let hall = Room::named("Hall");
    let bytes = room_bytes(&hall);
    let save = |correlation_id: u64| {
        for (chunk_index, bytes) in room_chunks(&bytes) {
            let stage = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, None, RoomStageCommand { chunk_index, bytes });
            publish_queued(&publisher, BusChannel::Commands, BusFrame::command(stage));
        }
        let total_len = u16::try_from(bytes.len()).expect("a small room");
        let commit = RoomCommitCommand { room_id: HALL, total_len, revision: hall.revision(), seen_revision: None };
        let commit = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, None, commit);
        publish_queued(&publisher, BusChannel::Commands, BusFrame::command(commit));
        recv_confirmation_for(&confirmations, correlation_id, DEADLINE).confirmation.error.as_ref().map(|error| error.code)
    };

    flash_gate::set_firmware_write_open(true);
    let refused = save(1);
    let written = slices.load(SliceKey::Rooms).is_ok();
    flash_gate::set_firmware_write_open(false);

    assert_eq!((refused, written), (Some(ErrorCode::StoreFailed), false));
    assert_eq!(store.rooms_table().rooms.room(HALL), None);
    assert_eq!(save(2), None);
    assert!(slices.load(SliceKey::Rooms).is_ok());
}
