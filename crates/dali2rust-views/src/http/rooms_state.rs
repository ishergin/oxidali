use std::io::{self, Write};
use std::sync::Arc;

use dali2rust_contracts::msg::{KeyAddress, KeyRoom, RoomVerb};
use dali2rust_domain::key_actions::save::ButtonCopy;
use dali2rust_domain::key_actions::{KeyGesture, KeyRoomsReadPort, KeyTarget};
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_domain::rooms::{
    HeldRoom, OffOrder, Placement, Room, RoomLamps, RoomLampsReadPort, RoomRow, RoomTarget, RoomsReadPort, RoomsTable,
    MAX_ROOMS, MAX_ROOM_ROWS,
};
use dali2rust_platform::wall_clock::WallClock;
use serde::Serialize;
use serde_json::{Map, Value};

use super::json_node::Node;
use super::key_actions::{key_target, verb_by_its_name, KeyTargetDto};
use super::night_state::{night_begins, NightBeginsDto};

const OFF_ORDERS: [(&str, OffOrder); 2] = [("reversed", OffOrder::Reversed), ("same", OffOrder::Same)];
const BUTTON_COPIES: [(&str, ButtonCopy); 3] =
    [("current", ButtonCopy::Current), ("older", ButtonCopy::Older), ("missing", ButtonCopy::Missing)];
const SECONDS: &str = "seconds";
const KEY_CHOICE_SECONDS: core::ops::RangeInclusive<u8> = 1..=120;
const ROW_FIELDS: &[&str] = &["target", "usual", "night", "pause_ms", "nightlight", "missing", "elsewhere"];

#[derive(Clone)]
pub struct RoomsHttpState {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
    pub keys: Arc<dyn KeyRoomsReadPort>,
    pub copies: Arc<dyn ButtonCopiesHttpState>,
    pub night: Arc<dyn NightReadPort>,
    pub wall: Arc<dyn WallClock>,
}

pub trait ButtonCopiesHttpState: Send + Sync {
    fn copy_in_the_button(&self, key: &KeyAddress) -> Option<ButtonCopy>;
    fn is_left_in_the_button(&self, key: &KeyAddress) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomKeyDto {
    pub adapter_id: u8,
    pub short_address: u8,
    pub instance: u8,
    pub gesture: &'static str,
    #[serde(serialize_with = "verb_by_its_name")]
    pub verb: RoomVerb,
    pub button_copy: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomDeletedDto {
    pub keys: Vec<RoomKeyDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomDto {
    pub id: u8,
    pub revision: u32,
    pub name: String,
    pub off_order: &'static str,
    pub pause_ms: u16,
    pub rows: Vec<RoomRowDto>,
    pub night: NightBeginsDto,
    pub keys: Vec<RoomKeyDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomRowDto {
    pub target: KeyTargetDto,
    pub usual: Option<u8>,
    pub night: Option<u8>,
    pub pause_ms: Option<u16>,
    pub nightlight: bool,
    pub missing: bool,
    pub elsewhere: Vec<LampElsewhereDto>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LampElsewhereDto {
    pub adapter_id: u8,
    pub id: u8,
    pub room_id: u8,
}

#[derive(Serialize)]
struct RoomLimitsDto {
    rooms: usize,
    rows: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomSave {
    pub room: Room,
    pub revision: u32,
}

impl RoomsHttpState {
    #[must_use]
    pub fn table(&self) -> Arc<RoomsTable> {
        self.rooms.rooms_table()
    }

    #[must_use]
    pub fn lamps(&self) -> RoomLamps {
        self.lamps.room_lamps()
    }

    #[must_use]
    pub fn room(&self, id: u8) -> Option<RoomDto> {
        let (table, lamps) = (self.table(), self.lamps());
        let held = table.rooms.iter().find(|one| one.id == id)?;
        Some(self.shown(held, &Placement::of(&table.rooms, &lamps), &self.keys.key_rooms()))
    }

    #[must_use]
    pub fn keys_of(&self, id: u8) -> Vec<RoomKeyDto> {
        self.copies_among(&self.keys.key_rooms(), id)
    }

    #[must_use]
    pub fn keys_without_their_room(&self, id: u8) -> Vec<RoomKeyDto> {
        let left = |key: &KeyAddress| self.copies.is_left_in_the_button(key).then_some(ButtonCopy::Older);
        keys_among(&self.keys.key_rooms(), id, left)
    }

    #[must_use]
    pub fn is_led_to(&self, id: u8) -> bool {
        self.keys.key_rooms().iter().any(|(_, room)| room.room_id == id)
    }

    pub fn write_all(&self, out: &mut dyn Write) -> io::Result<()> {
        let (table, lamps) = (self.table(), self.lamps());
        let (placement, keys) = (Placement::of(&table.rooms, &lamps), self.keys.key_rooms());
        let limits = RoomLimitsDto { rooms: MAX_ROOMS, rows: MAX_ROOM_ROWS };
        out.write_all(br#"{"limits":"#)?;
        serde_json::to_writer(&mut *out, &limits)?;
        out.write_all(br#","diagnostic":"#)?;
        serde_json::to_writer(&mut *out, &table.trouble.map(|trouble| trouble.name()))?;
        out.write_all(br#","rooms":["#)?;
        for (at, held) in table.rooms.iter().enumerate() {
            if at > 0 {
                out.write_all(b",")?;
            }
            serde_json::to_writer(&mut *out, &self.shown(held, &placement, &keys))?;
        }
        out.write_all(b"]}")
    }

    #[inline(never)]
    fn shown(&self, held: &HeldRoom, placement: &Placement<'_>, keys: &[(KeyAddress, KeyRoom)]) -> RoomDto {
        let room = &held.room;
        RoomDto {
            id: held.id,
            revision: room.revision(),
            name: room.name.clone(),
            off_order: off_order_name(room.off_order),
            pause_ms: room.pause_ms,
            rows: room.rows.iter().map(|row| RoomRowDto::of(held.id, row, placement)).collect(),
            night: NightBeginsDto::of(held.id, &room.night, keys),
            keys: self.copies_among(keys, held.id),
        }
    }

    fn copies_among(&self, keys: &[(KeyAddress, KeyRoom)], room_id: u8) -> Vec<RoomKeyDto> {
        keys_among(keys, room_id, |key| self.copies.copy_in_the_button(key))
    }
}

fn keys_among(keys: &[(KeyAddress, KeyRoom)], room_id: u8, copy: impl Fn(&KeyAddress) -> Option<ButtonCopy>) -> Vec<RoomKeyDto> {
    let leads = |(key, room): &(KeyAddress, KeyRoom)| {
        (room.room_id == room_id).then(|| RoomKeyDto {
            adapter_id: key.registry_adapter_id,
            short_address: key.short_address,
            instance: key.instance_number,
            gesture: KeyGesture::from_code(key.gesture).map_or("", KeyGesture::name),
            verb: room.verb,
            button_copy: copy(key).map(copy_name),
        })
    };
    keys.iter().filter_map(leads).collect()
}

fn copy_name(copy: ButtonCopy) -> &'static str {
    BUTTON_COPIES.iter().find(|(_, named)| *named == copy).map_or("", |(name, _)| name)
}

impl RoomRowDto {
    fn of(room_id: u8, row: &RoomRow, placement: &Placement<'_>) -> Self {
        let marks = placement.marks(room_id, row);
        let elsewhere = |(lamp, room_id): (dali2rust_domain::rooms::RoomLamp, u8)| LampElsewhereDto {
            adapter_id: lamp.adapter_id,
            id: lamp.id,
            room_id,
        };
        Self {
            target: KeyTarget::from(row.target).into(),
            usual: row.usual,
            night: row.night,
            pause_ms: row.pause_ms,
            nightlight: row.is_nightlight,
            missing: marks.missing,
            elsewhere: marks.elsewhere.into_iter().map(elsewhere).collect(),
        }
    }
}

fn off_order_name(order: OffOrder) -> &'static str {
    OFF_ORDERS.iter().find(|(_, named)| *named == order).map_or("", |(name, _)| name)
}

pub fn parse_new_room(body: &Map<String, Value>) -> Result<Room, String> {
    checked(Room::named(&Node::body(body).read("name", text)?))
}

pub fn parse_room_save(body: &Map<String, Value>) -> Result<RoomSave, String> {
    let node = Node::body(body);
    let room = Room {
        name: node.read("name", text)?,
        off_order: node.read("off_order", off_order)?,
        pause_ms: node.number("pause_ms")?,
        rows: node.each("rows", |row| self::row(&row))?,
        night: night_begins(&node.child("night")?)?,
    };
    Ok(RoomSave { room: checked(room)?, revision: node.number("revision")? })
}

pub fn parse_seen_revision(body: &Map<String, Value>) -> Result<u32, String> {
    Node::body(body).number("revision")
}

pub fn parse_key_choice(body: &Map<String, Value>) -> Result<u8, String> {
    let seconds = Node::body(body).number(SECONDS)?;
    if KEY_CHOICE_SECONDS.contains(&seconds) { Ok(seconds) } else { Err(SECONDS.to_owned()) }
}

fn checked(room: Room) -> Result<Room, String> {
    room.check().map(|()| room)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn off_order(value: &Value) -> Option<OffOrder> {
    let given = value.as_str()?;
    OFF_ORDERS.iter().find(|(name, _)| *name == given).map(|(_, order)| *order)
}

fn row(node: &Node<'_>) -> Result<RoomRow, String> {
    node.only(ROW_FIELDS)?;
    let target = key_target(&node.child("target")?)?;
    Ok(RoomRow {
        target: RoomTarget::of(target).ok_or_else(|| node.at("target"))?,
        usual: node.number_or_told_null("usual")?,
        night: node.number_or_told_null("night")?,
        pause_ms: node.number_or_told_null("pause_ms")?,
        is_nightlight: node.flag("nightlight")?,
    })
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::dali::dev103::ButtonEvent;
    use dali2rust_domain::rooms::night::{Night, NightPlan, NightReport, Now};
    use dali2rust_domain::rooms::{AdapterLamps, Rooms, RoomsTrouble, FIRST_ROOM_ID};
    use dali2rust_test_support::{SettableClock, WallFollowing};
    use serde_json::json;

    use super::*;

    struct Held(Arc<RoomsTable>, RoomLamps);

    impl RoomsReadPort for Held {
        fn rooms_table(&self) -> Arc<RoomsTable> {
            Arc::clone(&self.0)
        }

        fn is_choosing_a_key(&self) -> bool {
            false
        }
    }

    impl NightReadPort for Held {
        fn night(&self) -> Arc<NightReport> {
            Arc::new(Night::new(NightPlan::of(&self.0.rooms), 0).report(Now { mono_ms: 0, local_minute: None }))
        }

        fn waits_for_the_peer(&self) -> bool {
            false
        }

        fn peer_was_asked(&self) {}
    }

    impl KeyRoomsReadPort for Held {
        fn key_rooms(&self) -> Vec<(KeyAddress, KeyRoom)> {
            let gesture = KeyGesture::Button(ButtonEvent::DoublePress).code();
            let key = KeyAddress { registry_adapter_id: 0, short_address: 5, instance_number: 2, gesture };
            vec![(key, KeyRoom { room_id: HALL, verb: RoomVerb::UsualOn })]
        }
    }

    impl ButtonCopiesHttpState for Held {
        fn copy_in_the_button(&self, _key: &KeyAddress) -> Option<ButtonCopy> {
            Some(ButtonCopy::Missing)
        }

        fn is_left_in_the_button(&self, _key: &KeyAddress) -> bool {
            true
        }
    }

    impl RoomLampsReadPort for Held {
        fn room_lamps(&self) -> RoomLamps {
            self.1.clone()
        }
    }

    const HALL: u8 = FIRST_ROOM_ID;
    const KITCHEN: u8 = FIRST_ROOM_ID + 1;

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().expect("an object").clone()
    }

    fn body() -> Value {
        json!({
            "revision": 7, "name": "Hall", "off_order": "same", "pause_ms": 300, "night": { "begins": "with_the_house" },
            "rows": [
                { "target": { "scope": "virtual_lamp", "adapter_id": 0, "id": 2 }, "usual": 200, "night": 3, "pause_ms": null, "nightlight": false },
                { "target": { "scope": "group", "adapter_id": 1, "id": 4 }, "usual": 180, "night": null, "pause_ms": 1500, "nightlight": false },
                { "target": { "scope": "cluster_channel", "id": 5 }, "usual": null, "night": 1, "pause_ms": 0, "nightlight": true },
            ],
        })
    }

    fn hall() -> Room {
        parse_room_save(&object(body())).expect("a room").room
    }

    fn state(rooms: Rooms, lamps: RoomLamps, trouble: Option<RoomsTrouble>) -> RoomsHttpState {
        let held = Arc::new(Held(Arc::new(RoomsTable { rooms, trouble }), lamps));
        RoomsHttpState { rooms: Arc::clone(&held) as _, lamps: Arc::clone(&held) as _, keys: Arc::clone(&held) as _, copies: Arc::clone(&held) as _, night: held, wall: Arc::new(WallFollowing::of(Arc::new(SettableClock::at(0)))) }
    }

    fn lamps(known: u64, group_4: u64) -> RoomLamps {
        let mut second = AdapterLamps { known, ..AdapterLamps::default() };
        second.groups[4] = group_4;
        RoomLamps { adapters: vec![AdapterLamps { known, ..AdapterLamps::default() }, second] }
    }

    #[test]
    fn a_room_is_read_from_the_body_it_is_told_in() {
        let save = parse_room_save(&object(body())).expect("a room");
        assert_eq!(save.revision, 7);
        let rooms = Rooms::default().with(HALL, save.room.clone(), &lamps(0b100, 0)).expect("saved");
        let told = serde_json::to_value(state(rooms, lamps(0b100, 0), None).room(HALL).expect("the room")).expect("json");
        for field in ["name", "off_order", "pause_ms", "night"] {
            assert_eq!(told[field], body()[field], "{field}");
        }
        for (at, row) in body()["rows"].as_array().expect("rows").iter().enumerate() {
            for field in ["target", "usual", "night", "pause_ms", "nightlight"] {
                assert_eq!(told["rows"][at][field], row[field], "row {at}, {field}");
            }
        }
        let key = json!({ "adapter_id": 0, "short_address": 5, "instance": 2, "gesture": "double_press", "verb": "usual_on", "button_copy": "missing" });
        assert_eq!(told["keys"], json!([key]));
        let mut again = told;
        again.as_object_mut().expect("an object").remove("id");
        assert_eq!(parse_room_save(&object(again)).expect("what was told").room, save.room);
    }

    #[test]
    fn a_wrong_field_is_named_by_its_path() {
        let wrong = [
            ("/name", json!(""), "name"),
            ("/off_order", json!("backwards"), "off_order"),
            ("/pause_ms", json!(60_100), "pause_ms"),
            ("/pause_ms", json!(150), "pause_ms"),
            ("/revision", json!(null), "revision"),
            ("/rows/0/usual", json!(0), "rows[0].usual"),
            ("/rows/1/night", json!(255), "rows[1].night"),
            ("/rows/2/pause_ms", json!(70_000), "rows[2].pause_ms"),
            ("/rows/1/target/scope", json!("broadcast"), "rows[1].target.id"),
            ("/rows/1/target/id", json!(16), "rows[1].target"),
            ("/rows/1/target", body()["rows"][0]["target"].clone(), "rows[1].target"),
            ("/rows/1", json!({}), "rows[1].target"),
        ];
        for (at, value, field) in wrong {
            let mut body = body();
            *body.pointer_mut(at).expect("a field") = value;
            assert_eq!(parse_room_save(&object(body)), Err(field.to_owned()), "{at}");
        }
    }

    #[test]
    fn a_field_left_out_is_named_and_one_nobody_knows_is_too() {
        for field in ["name", "off_order", "pause_ms", "rows", "night", "revision"] {
            let mut body = object(body());
            body.remove(field);
            assert_eq!(parse_room_save(&body), Err(field.to_owned()));
        }
        for field in ["target", "usual", "night", "pause_ms", "nightlight"] {
            let mut body = body();
            body["rows"][0].as_object_mut().expect("a row").remove(field);
            assert_eq!(parse_room_save(&object(body)), Err(format!("rows[0].{field}")));
        }
        let mut body = body();
        body["rows"][0]["fade"] = json!(1);
        assert_eq!(parse_room_save(&object(body)), Err("rows[0].fade".to_owned()));
    }

    #[test]
    fn a_choice_of_a_key_lasts_from_a_second_to_two_minutes() {
        let read = |seconds: Value| parse_key_choice(&object(json!({ "seconds": seconds })));
        assert_eq!((read(json!(1)), read(json!(120))), (Ok(1), Ok(120)));
        for wrong in [json!(0), json!(121), json!(null), json!("30")] {
            assert_eq!(read(wrong.clone()), Err("seconds".to_owned()), "{wrong}");
        }
    }

    #[test]
    fn a_row_for_all_lamps_of_an_adapter_is_not_a_light_of_a_room() {
        let mut body = body();
        body["rows"][0]["target"] = json!({ "scope": "broadcast", "adapter_id": 0 });
        assert_eq!(parse_room_save(&object(body)), Err("rows[0].target".to_owned()));
    }

    #[test]
    fn the_list_tells_the_limits_the_trouble_and_the_lights_that_are_elsewhere() {
        let known = lamps(0b110, 0b100);
        let own = RoomRow { target: RoomTarget::Lamp { adapter_id: 1, id: 1 }, usual: Some(9), night: None, pause_ms: None, is_nightlight: false };
        let kitchen = Room { rows: vec![own], ..Room::named("Kitchen") };
        let rooms = Rooms::default().with(HALL, hall(), &known).and_then(|rooms| rooms.with(KITCHEN, kitchen, &known)).expect("saved");
        let regrouped = lamps(0b010, 0b010);
        let mut out = Vec::new();
        state(rooms, regrouped, Some(RoomsTrouble::Unreadable)).write_all(&mut out).expect("written");
        let told: Value = serde_json::from_slice(&out).expect("json");
        assert_eq!(told["limits"], json!({ "rooms": 32, "rows": 128 }));
        assert_eq!(told["diagnostic"], json!("unreadable"));
        assert_eq!(told["rooms"][0]["rows"][0]["missing"], json!(true));
        assert_eq!(told["rooms"][0]["rows"][1]["missing"], json!(false));
        assert_eq!(told["rooms"][0]["rows"][1]["elsewhere"], json!([{ "adapter_id": 1, "id": 1, "room_id": KITCHEN }]));
        assert_eq!(told["rooms"][1]["id"], json!(KITCHEN));
        assert_eq!(told["rooms"][1]["rows"][0]["elsewhere"], json!([]));
    }

    #[test]
    fn a_key_says_what_its_button_holds_and_a_room_taken_away_leaves_it_there() {
        let rooms = Rooms::default().with(HALL, hall(), &lamps(0b110, 0b100)).expect("saved");
        let held = state(rooms, lamps(0b110, 0b100), None);
        assert_eq!(held.room(HALL).expect("the hall").keys[0].button_copy, Some("missing"));
        assert!(BUTTON_COPIES.iter().all(|(name, copy)| copy_name(*copy) == *name));
        assert_eq!(held.keys_without_their_room(HALL)[0].button_copy, Some("older"));
        assert!(held.keys_without_their_room(KITCHEN).is_empty());
    }

    #[test]
    fn a_table_without_rooms_is_a_whole_answer() {
        let mut out = Vec::new();
        state(Rooms::default(), RoomLamps::default(), None).write_all(&mut out).expect("written");
        assert_eq!(out, br#"{"limits":{"rooms":32,"rows":128},"diagnostic":null,"rooms":[]}"#);
    }
}
