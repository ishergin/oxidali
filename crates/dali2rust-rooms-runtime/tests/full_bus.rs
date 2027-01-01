use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusPublisher, BusSubscriberRx, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, NightScope, NightTurnCommand, OperationRegistryResetCommand, Origin, PowerState, RoomCommitCommand, RoomDeleteCommand, RoomLightCommand,
    RoomStageCommand, RoomVerb,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::rooms::together::ComesOnWith;
use dali2rust_domain::rooms::{
    room_bytes, room_chunks, AdapterLamps, Room, RoomLamps, RoomLampsReadPort, RoomRow, RoomTarget, RoomsReadPort,
};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_rooms_runtime::{
    spawn_rooms_worker, RoomsStore, RoomsWorkerSeams, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS,
};
use dali2rust_test_support::{
    hold_the_events_ingress_full, hold_the_router, publish_queued, recv_command_matching, recv_event_matching, remains_false_for, wait_until, HeldSliceWrite, SettableClock,
};

mod support;

const DEADLINE: Duration = Duration::from_secs(5);
const LONGER_THAN_THE_BUDGET: Duration = Duration::from_millis(300);
const INBOX: usize = 16;
const HALL: u8 = 1;
const LONGER_THAN_A_LOOK_MS: u64 = 60_000;
const MORE_THAN_AN_INGRESS: usize = 4_096;
const TRIES_WITHIN_THE_BUDGET: u32 = 3;

struct Lamps;

impl RoomLampsReadPort for Lamps {
    fn room_lamps(&self) -> RoomLamps {
        RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] }
    }
}

fn frame(command: impl Into<BusCommandPayload>) -> BusFrame {
    BusFrame::command(command_envelope(SOURCE_ID_UNSPECIFIED, 1, 0, None, command))
}

fn save(publisher: &BusPublisher, room: &Room) {
    let bytes = room_bytes(room);
    for (chunk_index, bytes) in room_chunks(&bytes) {
        publish_queued(publisher, BusChannel::Commands, frame(RoomStageCommand { chunk_index, bytes }));
    }
    let total_len = u16::try_from(bytes.len()).expect("a small room");
    let commit = RoomCommitCommand { room_id: HALL, total_len, revision: room.revision(), seen_revision: None };
    publish_queued(publisher, BusChannel::Commands, frame(commit));
}

fn fill_the_commands(publisher: &BusPublisher) {
    let filler = || publisher.try_publish(BusChannel::Commands, frame(OperationRegistryResetCommand {}));
    let refused = (0..MORE_THAN_AN_INGRESS).find(|_| filler() == PublishResult::DroppedIngressFull);
    assert!(refused.is_some(), "a parked router still takes commands");
}

fn told_a_lamp(commands: &BusSubscriberRx) -> (u8, PowerState) {
    match recv_command_matching(commands, DEADLINE, |_| true).payload {
        BusCommandPayload::DaliSetTargetStateCommand(set) => (set.virtual_lamp_id, set.setpoint.power),
        other => panic!("not a light command: {other:?}"),
    }
}

#[test]
fn a_lamp_whose_command_the_bus_did_not_take_is_not_believed_to_be_lit() {
    let (_host, publisher, (rx, told)) = BusHost::spawn(BusConfig::default(), |reg| {
        let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
        (worker, reg.subscribe_commands(INBOX, &["DaliSetTargetStateCommand"]))
    });
    let slices = Arc::new(HeldSliceWrite::over(Arc::new(InMemorySliceStore::new()), DEADLINE));
    let store = Arc::new(RoomsStore::new());
    let light = support::light_of(Arc::default(), Default::default(), Arc::new(SettableClock::at(0)));
    let seams = RoomsWorkerSeams { store: Arc::clone(&store), lamps: Arc::new(Lamps), slices: Some(Arc::clone(&slices) as _), light };
    let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);
    let lamp = |id| RoomRow { target: RoomTarget::Lamp { adapter_id: 0, id }, usual: Some(100), night: None, pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() };
    let asks = |verb| publisher.try_publish(BusChannel::Commands, frame(RoomLightCommand { room_id: HALL, verb })) == PublishResult::Queued;

    slices.hold_next_write_of(SliceKey::Rooms);
    save(&publisher, &Room { rows: vec![lamp(1), lamp(2)], ..Room::named("Hall") });
    assert!(asks(RoomVerb::On));
    wait_until(|| slices.is_holding(), DEADLINE);
    let held = hold_the_router(&publisher);
    fill_the_commands(&publisher);
    let refused = || publisher.counters_snapshot().commands.ingress_overflow;
    let before = refused();
    assert!(slices.load(SliceKey::Rooms).is_err(), "nothing was written before, and the write goes on");
    wait_until(|| refused() >= before + 2 * TRIES_WITHIN_THE_BUDGET, DEADLINE);
    held.release();
    wait_until(|| asks(RoomVerb::Toggle), DEADLINE);
    assert_eq!([told_a_lamp(&told), told_a_lamp(&told)], [(1, PowerState::On), (2, PowerState::On)]);
}

#[test]
fn the_news_of_a_night_the_bus_did_not_take_still_names_who_turned_it() {
    let (_host, publisher, (rx, told)) = BusHost::spawn(BusConfig::default(), |reg| {
        let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
        (worker, reg.subscribe_events(INBOX, &["NightChangedEvent"]))
    });
    let slices = Arc::new(HeldSliceWrite::over(Arc::new(InMemorySliceStore::new()), DEADLINE));
    let clock = Arc::new(SettableClock::at(0));
    let light = support::light_of(Arc::default(), Default::default(), Arc::clone(&clock) as _);
    let seams = RoomsWorkerSeams { store: Arc::new(RoomsStore::new()), lamps: Arc::new(Lamps), slices: Some(Arc::clone(&slices) as _), light };
    let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);

    slices.hold_next_write_of(SliceKey::Rooms);
    save(&publisher, &Room::named("Hall"));
    let turn = NightTurnCommand { begins: true, scope: NightScope::House };
    let by_the_broker = command_envelope(SOURCE_ID_UNSPECIFIED, 1, 0, Some(Origin::Mqtt), turn);
    publish_queued(&publisher, BusChannel::Commands, BusFrame::command(by_the_broker));
    wait_until(|| slices.is_holding(), DEADLINE);
    let held = hold_the_events_ingress_full(&publisher);
    let refused = || publisher.counters_snapshot().events.ingress_overflow;
    let before = refused();
    assert!(slices.load(SliceKey::Rooms).is_err(), "nothing was written before, and the write goes on");
    wait_until(|| refused() > before, DEADLINE);
    let gave_up = || Some(refused()).is_some_and(|tries| remains_false_for(|| refused() != tries, LONGER_THAN_THE_BUDGET));
    wait_until(gave_up, DEADLINE);
    held.release();
    clock.set(LONGER_THAN_A_LOOK_MS);
    let news = recv_event_matching(&told, DEADLINE, |event| matches!(event, BusEventPayload::NightChangedEvent(night) if night.everywhere));
    assert_eq!(news.meta.origin, Origin::Mqtt);
}

#[test]
fn the_keys_of_a_deleted_room_are_freed_once_the_bus_takes_the_command() {
    let (_host, publisher, (rx, freed)) = BusHost::spawn(BusConfig::default(), |reg| {
        let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
        (worker, reg.subscribe_commands(INBOX, &["RoomKeysForgetCommand"]))
    });
    let slices = Arc::new(HeldSliceWrite::over(Arc::new(InMemorySliceStore::new()), DEADLINE));
    let store = Arc::new(RoomsStore::new());
    let light = support::light_of(Arc::default(), Default::default(), Arc::new(SettableClock::at(0)));
    let seams = RoomsWorkerSeams { store: Arc::clone(&store), lamps: Arc::new(Lamps), slices: Some(Arc::clone(&slices) as _), light };
    let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);
    let hall = Room::named("Hall");
    save(&publisher, &hall);
    wait_until(|| store.rooms_table().rooms.room(HALL).is_some(), DEADLINE);

    slices.hold_next_write_of(SliceKey::Rooms);
    let delete = RoomDeleteCommand { room_id: HALL, seen_revision: hall.revision() };
    publish_queued(&publisher, BusChannel::Commands, frame(delete));
    wait_until(|| slices.is_holding(), DEADLINE);
    let held = hold_the_router(&publisher);
    fill_the_commands(&publisher);
    slices.load(SliceKey::Rooms).expect("the write goes on");
    wait_until(|| store.rooms_table().rooms.room(HALL).is_none(), DEADLINE);
    assert!(remains_false_for(|| freed.try_recv().is_ok(), LONGER_THAN_THE_BUDGET), "the parked bus carried the command");

    held.release();
    let command = recv_command_matching(&freed, DEADLINE, |_| true);
    assert!(matches!(&command.payload, BusCommandPayload::RoomKeysForgetCommand(forget) if forget.room_id == HALL));
}
