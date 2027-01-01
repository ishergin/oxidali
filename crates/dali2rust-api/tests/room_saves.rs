use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dali2rust_api::confirmation_bridge::{spawn_confirmation_bridge, PendingConfirmationSlots};
use dali2rust_api::http::dispatcher::ApiBusContext;
use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::master_switches::{MasterSwitchesHandler, MasterSwitchesRoute};
use dali2rust_api::http::handlers::rooms::{RoomsHandler, RoomsRoute};
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator};
use dali2rust_contracts::bus::build_confirmation_envelope_with_product_error;
use dali2rust_contracts::msg::{BusCommandPayload, DeliveryStatus, ErrorCode, KeyAddress, KeyRoom};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::key_actions::save::ButtonCopy;
use dali2rust_domain::key_actions::KeyRoomsReadPort;
use dali2rust_domain::rooms::masters::{Master, MasterRow, MasterTarget, FIRST_MASTER_ID};
use dali2rust_domain::rooms::together::ComesOnWith;
use dali2rust_domain::rooms::night::{Night, NightPlan, NightReadPort, NightReport, Now};
use dali2rust_domain::rooms::presence::ToldLast;
use dali2rust_domain::rooms::sensors::DaliSensor;
use dali2rust_domain::rooms::{
    AdapterLamps, NoSchedules, Room, RoomLamps, RoomLampsReadPort, RoomRow, RoomTarget, Rooms, RoomsReadPort, RoomsTable,
};
use dali2rust_test_support::{publish_queued, SettableClock, WallFollowing};
use dali2rust_views::http::rooms_state::{ButtonCopiesHttpState, RoomSensorsHttpState, RoomsHttpState};
use dali2rust_views::http::types::HttpResponse;
use serde_json::{json, Value};

const SLOTS: usize = 2;
const INBOX: usize = 32;
const ANSWERED_WITHIN_MS: u64 = 5_000;
const NOBODY_CONFIRMS_MS: u64 = 20;
const HALL: u8 = 1;
const KITCHEN: u8 = 2;

type Refusal = (ErrorCode, &'static str);

struct World {
    table: Mutex<Arc<RoomsTable>>,
    lamps: Mutex<RoomLamps>,
}

impl RoomsReadPort for World {
    fn rooms_table(&self) -> Arc<RoomsTable> {
        Arc::clone(&self.table.lock().expect("table lock"))
    }

    fn is_choosing_a_key(&self) -> bool {
        false
    }
}

impl NightReadPort for World {
    fn night(&self) -> Arc<NightReport> {
        let now = Now { mono_ms: 0, local_minute: None };
        Arc::new(Night::new(NightPlan::of(&self.rooms_table().rooms), 0).report(now))
    }

    fn waits_for_the_peer(&self) -> bool {
        false
    }

    fn peer_was_asked(&self) {}
}

impl KeyRoomsReadPort for World {
    fn key_rooms(&self) -> Vec<(KeyAddress, KeyRoom)> {
        Vec::new()
    }

    fn all_off_keys(&self) -> Vec<KeyAddress> {
        Vec::new()
    }
}

impl RoomSensorsHttpState for World {
    fn told_last(&self, _room: u8) -> Vec<ToldLast> {
        Vec::new()
    }

    fn is_a_topic_of_the_bridge(&self, _topic: &str) -> bool {
        false
    }

    fn tells_occupancy(&self, _sensor: &DaliSensor) -> bool {
        true
    }

    fn knows_where_home_is(&self) -> bool {
        false
    }
}

impl ButtonCopiesHttpState for World {
    fn copy_in_the_button(&self, _key: &KeyAddress) -> Option<ButtonCopy> {
        None
    }

    fn is_left_in_the_button(&self, _key: &KeyAddress) -> bool {
        false
    }
}

impl RoomLampsReadPort for World {
    fn room_lamps(&self) -> RoomLamps {
        self.lamps.lock().expect("lamps lock").clone()
    }
}

fn knowing(known: u64) -> RoomLamps {
    RoomLamps { adapters: vec![AdapterLamps { known, ..AdapterLamps::default() }] }
}

fn with_lamp(name: &str, id: u8) -> Room {
    let target = RoomTarget::Lamp { adapter_id: 0, id };
    Room { rows: vec![RoomRow { target, usual: Some(200), night: None, pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }], ..Room::named(name) }
}

impl World {
    fn with_an_empty_hall() -> Self {
        let rooms = Rooms::default().with(HALL, Room::named("Hall"), &knowing(1)).expect("the hall");
        Self { table: Mutex::new(Arc::new(RoomsTable { rooms, trouble: None })), lamps: Mutex::new(knowing(1)) }
    }

    fn put(&self, id: u8, room: Room) {
        self.now_is(self.rooms_table().rooms.with(id, room, &self.room_lamps()).expect("a room"));
    }

    fn put_a_master(&self, id: u8, master: Master) {
        self.now_is(self.rooms_table().rooms.with_master(id, master, &self.room_lamps()).expect("a master switch"));
    }

    fn now_is(&self, rooms: Rooms) {
        *self.table.lock().expect("table lock") = Arc::new(RoomsTable { rooms, trouble: None });
    }
}

fn a_worker_that(commands: &BusSubscriberRx, publisher: &BusPublisher, finds: impl FnOnce(), answers: Option<Refusal>) {
    let correlation_id = loop {
        match commands.recv() {
            Ok(BusFrame::Command(command)) if matches!(command.payload, BusCommandPayload::RoomCommitCommand(_)) => {
                break command.meta.correlation_id;
            }
            Ok(_) => {}
            Err(_) => return,
        }
    };
    finds();
    if answers.is_some() {
        let status = DeliveryStatus::ExecutionFailed;
        let refused = build_confirmation_envelope_with_product_error(correlation_id, status, 0, SOURCE_ID_UNSPECIFIED, answers);
        publish_queued(publisher, BusChannel::Confirmations, BusFrame::confirmation(refused));
    }
}

fn a_lamp_saved_into_the_hall(finds: impl FnOnce(&World) + Send, answers: Option<Refusal>) -> (u16, Value) {
    let world = Arc::new(World::with_an_empty_hall());
    let revision = world.rooms_table().rooms.room(HALL).expect("the hall").revision();
    let row = json!({ "target": { "scope": "virtual_lamp", "adapter_id": 0, "id": 0 }, "usual": 200, "night": null, "pause_ms": null, "nightlight": false });
    let (night, rows) = (json!({ "begins": "with_the_house" }), [row]);
    let body = json!({ "revision": revision, "name": "Hall", "off_order": "reversed", "pause_ms": 0, "rows": rows, "night": night }).to_string();
    let path = HashMap::from([("room_id".to_owned(), HALL.to_string())]);
    let save = |bus, state| RoomsHandler::new(bus, state, RoomsRoute::Put).handle_request("PUT", "", body.as_bytes(), &path);
    answered(&world, save, finds, answers)
}

fn a_master_of_the_hall_saved(finds: impl FnOnce(&World) + Send, answers: Option<Refusal>) -> (u16, Value) {
    let world = Arc::new(World::with_an_empty_hall());
    let row = json!({ "target": { "scope": "room", "id": HALL }, "off": { "kind": "off" }, "on": { "kind": "by_the_table" }, "pause_ms": null });
    let body = json!({ "name": "Floor", "pause_ms": 0, "night": "nowhere", "rows": [row] }).to_string();
    let save = |bus, state| MasterSwitchesHandler::new(bus, state, MasterSwitchesRoute::Create).handle_request("POST", "", body.as_bytes(), &HashMap::new());
    answered(&world, save, finds, answers)
}

fn answered(
    world: &Arc<World>,
    save: impl FnOnce(ApiBusContext, RoomsHttpState) -> HttpResponse,
    finds: impl FnOnce(&World) + Send,
    answers: Option<Refusal>,
) -> (u16, Value) {
    let (_host, publisher, (commands, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
        (reg.subscribe_commands(INBOX, &["RoomCommitCommand", "RoomStageCommand"]), reg.subscribe_confirmations(4))
    });
    let slots = Arc::new(PendingConfirmationSlots::with_capacity(SLOTS));
    let _bridge = spawn_confirmation_bridge(confirmations, Arc::clone(&slots));
    let bus = ApiBusContext {
        publisher: publisher.clone(),
        bus_id: BusId::default(),
        correlation: Arc::new(CorrelationIdAllocator::new()),
        slots,
        timeout_ms: if answers.is_some() { ANSWERED_WITHIN_MS } else { NOBODY_CONFIRMS_MS },
    };
    let state = RoomsHttpState { rooms: Arc::clone(world) as _, lamps: Arc::clone(world) as _, keys: Arc::clone(world) as _, copies: Arc::clone(world) as _, sensors: Arc::clone(world) as _, night: Arc::clone(world) as _, says: Arc::new(NoSchedules), wall: Arc::new(WallFollowing::of(Arc::new(SettableClock::at(0)))) };
    std::thread::scope(|scope| {
        let publisher = &publisher;
        scope.spawn(move || a_worker_that(&commands, publisher, || finds(world), answers));
        let answer = save(bus, state);
        (answer.status, serde_json::from_slice(&answer.body.into_bytes()).expect("json"))
    })
}

#[test]
fn a_refusal_of_the_worker_names_what_is_in_the_way_like_the_first_check_does() {
    let taken = a_lamp_saved_into_the_hall(
        |world| world.put(KITCHEN, with_lamp("Kitchen", 0)),
        Some((ErrorCode::Conflict, "room_lamp_taken")),
    );
    let lamp = json!({ "adapter_id": 0, "id": 0 });
    let named = json!({ "error": "conflict", "message": "room_lamp_taken", "field": "rows[0].target", "lamp": lamp, "room_id": KITCHEN });
    assert_eq!(taken, (409, named));
    let renamed = a_lamp_saved_into_the_hall(
        |world| {
            world.put(HALL, Room::named("Corridor"));
            world.put(KITCHEN, with_lamp("Kitchen", 0));
        },
        Some((ErrorCode::Conflict, "room_stale_revision")),
    );
    assert_eq!(renamed, (409, json!({ "error": "conflict", "message": "room_stale_revision" })));
    let forgotten = a_lamp_saved_into_the_hall(
        |world| *world.lamps.lock().expect("lamps lock") = knowing(0),
        Some((ErrorCode::InvalidValue, "room_light_unknown")),
    );
    let named = json!({ "error": "invalid_value", "message": "room_light_unknown", "field": "rows[0].target" });
    assert_eq!(forgotten, (422, named));
}

#[test]
fn a_master_switch_somebody_was_quicker_with_is_named_by_its_number() {
    let of_the_hall = |name: &str| Master { rows: vec![MasterRow::of(MasterTarget::Room(HALL))], ..Master::named(name) };
    let same_name = a_master_of_the_hall_saved(
        |world| world.put_a_master(FIRST_MASTER_ID + 1, of_the_hall("Floor")),
        Some((ErrorCode::Conflict, "master_name_taken")),
    );
    let named = json!({ "error": "conflict", "message": "master_name_taken", "field": "name", "master_id": 2 });
    assert_eq!(same_name, (409, named));
    let same_number = a_master_of_the_hall_saved(
        |world| world.put_a_master(FIRST_MASTER_ID, of_the_hall("Attic")),
        Some((ErrorCode::Conflict, "master_stale_revision")),
    );
    assert_eq!(same_number, (409, json!({ "error": "conflict", "message": "master_stale_revision" })));
}

#[test]
fn a_refusal_whose_cause_is_gone_is_passed_on_as_it_came() {
    let passed_on = a_lamp_saved_into_the_hall(|_| {}, Some((ErrorCode::Conflict, "room_lamp_taken")));
    assert_eq!(passed_on, (409, json!({ "error": "conflict", "message": "room_lamp_taken" })));
}

#[test]
fn a_save_that_lost_a_piece_on_the_bus_is_told_as_not_done() {
    let lost = a_lamp_saved_into_the_hall(|_| {}, Some((ErrorCode::OperationFailed, "room_write_incomplete")));
    assert_eq!((lost.0, &lost.1["error"]), (503, &json!("execution_failed")));
}

#[test]
fn a_save_that_outlived_its_answer_is_a_timeout_and_not_a_foreign_change() {
    let late = a_lamp_saved_into_the_hall(|world| world.put(HALL, with_lamp("Hall", 0)), None);
    assert_eq!((late.0, &late.1["error"]), (504, &json!("confirmation_timeout")));
}
