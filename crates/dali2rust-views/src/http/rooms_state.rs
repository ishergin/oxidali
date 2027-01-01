use std::io::{self, Write};
use std::sync::Arc;

use dali2rust_contracts::msg::{KeyAddress, KeyRoom, RoomVerb};
use dali2rust_domain::key_actions::save::ButtonCopy;
use dali2rust_domain::key_actions::{KeyGesture, KeyRoomsReadPort, KeyTarget};
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_domain::rooms::presence::ToldLast;
use dali2rust_domain::rooms::together::{link_field, ComesOnWith, Links, MAX_LINKS};
use dali2rust_domain::rooms::sensors::{check_sensors, BySensor, DaliSensor, RoomSensor, MAX_MQTT_SENSORS};
use dali2rust_domain::rooms::{
    said_of, HeldRoom, LampSet, OffOrder, Placement, Room, RoomLamps, RoomLampsReadPort, RoomLight, RoomRefusal, RoomRow, RoomTarget, Rooms,
    RoomsReadPort, RoomsTable, ScheduleSays, SchedulesSayReadPort, MAX_ROOMS, MAX_ROOM_ROWS,
};
use dali2rust_platform::wall_clock::WallClock;
use serde::Serialize;
use serde_json::{Map, Value};

use super::json_node::Node;
use super::key_actions::{key_target, verb_by_its_name, KeyTargetDto};
use super::night_state::{night_begins, NightBeginsDto};
use super::room_company::{comes_on_with, ComesOnWithDto};
use super::room_sensors::{by_sensor, sensor, BySensorDto, RoomSensorDto};

const OFF_ORDERS: [(&str, OffOrder); 2] = [("reversed", OffOrder::Reversed), ("same", OffOrder::Same)];
const BUTTON_COPIES: [(&str, ButtonCopy); 3] =
    [("current", ButtonCopy::Current), ("older", ButtonCopy::Older), ("missing", ButtonCopy::Missing)];
const SECONDS: &str = "seconds";
const KEY_CHOICE_SECONDS: core::ops::RangeInclusive<u8> = 1..=120;
const COMES_ON_WITH: &str = "comes_on_with";
const USUAL_BY_HCL: &str = "usual_by_hcl";
const ROW_FIELDS: &[&str] =
    &["target", "usual", USUAL_BY_HCL, "night", "pause_ms", "nightlight", COMES_ON_WITH, "missing", "elsewhere", "hcl_says", "hcl_leads_all"];

#[derive(Clone)]
pub struct RoomsHttpState {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
    pub keys: Arc<dyn KeyRoomsReadPort>,
    pub copies: Arc<dyn ButtonCopiesHttpState>,
    pub sensors: Arc<dyn RoomSensorsHttpState>,
    pub night: Arc<dyn NightReadPort>,
    pub wall: Arc<dyn WallClock>,
    pub says: Arc<dyn SchedulesSayReadPort>,
}

pub trait ButtonCopiesHttpState: Send + Sync {
    fn copy_in_the_button(&self, key: &KeyAddress) -> Option<ButtonCopy>;
    fn is_left_in_the_button(&self, key: &KeyAddress) -> bool;
}

pub trait RoomSensorsHttpState: Send + Sync {
    fn told_last(&self, room: u8) -> Vec<ToldLast>;
    fn is_a_topic_of_the_bridge(&self, topic: &str) -> bool;
    fn tells_occupancy(&self, sensor: &DaliSensor) -> bool;
    fn knows_where_home_is(&self) -> bool;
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
    pub sensors: Vec<RoomSensorDto>,
    pub by_sensor: BySensorDto,
    pub keys: Vec<RoomKeyDto>,
    pub only_colour_from: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomRowDto {
    pub target: KeyTargetDto,
    pub usual: Option<u8>,
    pub usual_by_hcl: bool,
    pub night: Option<u8>,
    pub pause_ms: Option<u16>,
    pub nightlight: bool,
    pub comes_on_with: ComesOnWithDto,
    pub missing: bool,
    pub elsewhere: Vec<LampElsewhereDto>,
    pub hcl_says: Vec<HclSaysDto>,
    pub hcl_leads_all: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HclSaysDto {
    pub schedule_id: String,
    pub level: Option<u8>,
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
    mqtt_sensors: usize,
    links: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomSave {
    pub room: Room,
    pub revision: u32,
    pub told: Vec<ToldOfARow>,
    pub sensors: Option<Vec<RoomSensor>>,
    pub by_sensor: Option<BySensor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToldOfARow {
    pub company: bool,
    pub by_hcl: bool,
}

impl RoomSave {
    #[must_use]
    pub fn over(mut self, held: &Room) -> Room {
        for (row, told) in self.room.rows.iter_mut().zip(&self.told) {
            let old = held.rows.iter().find(|old| old.target == row.target);
            if !told.company {
                row.with = old.map(|old| old.with.clone()).unwrap_or_default();
            }
            if !told.by_hcl {
                row.is_by_hcl = row.usual.is_some() && old.is_some_and(|old| old.is_by_hcl);
            }
        }
        let kept = |held: &Room| held.sensing.as_ref().map(|sensing| sensing.does);
        let sensors = self.sensors.unwrap_or_else(|| held.sensors().to_vec());
        self.room.sensed_by(sensors, self.by_sensor.or_else(|| kept(held)))
    }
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
        let known = Known::of(&table.rooms, &lamps, self.says.schedules_say(0));
        Some(self.shown(held, &known, &self.keys.key_rooms()))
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

    pub fn check_what_it_listens_to(&self, held: &Room, room: &Room) -> Result<(), RoomRefusal> {
        let new_ones = room.sensors().iter().enumerate().filter(|(_, sensor)| !held.sensors().contains(sensor));
        for (at, sensor) in new_ones {
            match sensor {
                RoomSensor::Dali(dali) if !self.sensors.tells_occupancy(dali) => return Err(RoomRefusal::SensorUnknown { sensor: at }),
                RoomSensor::Mqtt(mqtt) if self.sensors.is_a_topic_of_the_bridge(&mqtt.topic) => return Err(RoomRefusal::TopicOfTheBridge { sensor: at }),
                RoomSensor::Dali(_) | RoomSensor::Mqtt(_) => {}
            }
        }
        match what_waits_for_the_sunset(held, room) {
            Some(field) if !self.sensors.knows_where_home_is() => Err(RoomRefusal::HomeUnknown { field }),
            _ => Ok(()),
        }
    }

    #[must_use]
    pub fn is_led_to(&self, id: u8) -> bool {
        self.keys.key_rooms().iter().any(|(_, room)| room.room_id == id)
    }

    pub fn write_all(&self, out: &mut dyn Write) -> io::Result<()> {
        let (table, lamps) = (self.table(), self.lamps());
        let (known, keys) = (Known::of(&table.rooms, &lamps, self.says.schedules_say(0)), self.keys.key_rooms());
        let limits = RoomLimitsDto { rooms: MAX_ROOMS, rows: MAX_ROOM_ROWS, mqtt_sensors: MAX_MQTT_SENSORS, links: MAX_LINKS };
        out.write_all(br#"{"limits":"#)?;
        serde_json::to_writer(&mut *out, &limits)?;
        out.write_all(br#","diagnostic":"#)?;
        serde_json::to_writer(&mut *out, &table.trouble.map(|trouble| trouble.name()))?;
        out.write_all(br#","rooms":["#)?;
        for (at, held) in table.rooms.iter().enumerate() {
            if at > 0 {
                out.write_all(b",")?;
            }
            serde_json::to_writer(&mut *out, &self.shown(held, &known, &keys))?;
        }
        out.write_all(b"]}")
    }

    #[inline(never)]
    fn shown(&self, held: &HeldRoom, known: &Known<'_>, keys: &[(KeyAddress, KeyRoom)]) -> RoomDto {
        let room = &held.room;
        let lamps = RoomLight::lamps_by_row(held, &known.placement, known.lamps);
        RoomDto {
            id: held.id,
            revision: room.revision(),
            name: room.name.clone(),
            off_order: off_order_name(room.off_order),
            pause_ms: room.pause_ms,
            rows: room.rows.iter().zip(&lamps).map(|row| RoomRowDto::of(held.id, row, known)).collect(),
            night: NightBeginsDto::of(held.id, &room.night, keys),
            sensors: self.shown_sensors(held),
            by_sensor: room.by_sensor().into(),
            keys: self.copies_among(keys, held.id),
            only_colour_from: known.schedules_of(held.id),
        }
    }

    fn shown_sensors(&self, held: &HeldRoom) -> Vec<RoomSensorDto> {
        let told = self.sensors.told_last(held.id).into_iter().chain(std::iter::repeat_with(ToldLast::default));
        held.room.sensors().iter().zip(told).map(|(sensor, told)| RoomSensorDto::of(sensor, told)).collect()
    }

    pub(super) fn copies_among(&self, keys: &[(KeyAddress, KeyRoom)], room_id: u8) -> Vec<RoomKeyDto> {
        keys_among(keys, room_id, |key| self.copies.copy_in_the_button(key))
    }
}

fn what_waits_for_the_sunset(held: &Room, room: &Room) -> Option<String> {
    if room.waits_for_the_sunset() && !held.waits_for_the_sunset() {
        return Some("by_sensor.usual".to_owned());
    }
    let waited = held.links_after_sunset().next().is_some();
    room.links_after_sunset().next().filter(|_| !waited).map(|(row, link)| link_field(row, link, "when"))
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

struct Known<'a> {
    placement: Placement<'a>,
    links: Links<'a>,
    lamps: &'a RoomLamps,
    says: Vec<ScheduleSays>,
}

impl<'a> Known<'a> {
    fn of(rooms: &'a Rooms, lamps: &'a RoomLamps, says: Vec<ScheduleSays>) -> Self {
        Self { placement: Placement::of(rooms, lamps), links: Links::of(rooms, lamps), lamps, says }
    }

    fn schedules_of(&self, room: u8) -> Vec<String> {
        let lamps = self.placement.lamps_of(room);
        let reaches = |one: &&ScheduleSays| !one.lamps.and(&lamps).is_empty();
        self.says.iter().filter(reaches).map(|one| one.schedule_id.clone()).collect()
    }

    fn says_to(&self, lamps: &LampSet) -> Vec<HclSaysDto> {
        let mut said: Vec<HclSaysDto> = Vec::new();
        for one in lamps.iter().filter_map(|lamp| said_of(&self.says, lamp)) {
            if !said.iter().any(|shown| shown.schedule_id == one.schedule_id) {
                said.push(HclSaysDto { schedule_id: one.schedule_id.clone(), level: one.level });
            }
        }
        said
    }

    fn leads_all(&self, lamps: &LampSet) -> bool {
        !lamps.is_empty() && lamps.iter().all(|lamp| said_of(&self.says, lamp).is_some())
    }
}

impl RoomRowDto {
    fn of(room_id: u8, (row, lamps): (&RoomRow, &LampSet), known: &Known<'_>) -> Self {
        let marks = known.placement.marks(room_id, row);
        let elsewhere = |(lamp, room_id): (dali2rust_domain::rooms::RoomLamp, u8)| LampElsewhereDto {
            adapter_id: lamp.adapter_id,
            id: lamp.id,
            room_id,
        };
        Self {
            target: KeyTarget::from(row.target).into(),
            usual: row.usual,
            usual_by_hcl: row.is_by_hcl,
            night: row.night,
            pause_ms: row.pause_ms,
            nightlight: row.is_nightlight,
            comes_on_with: ComesOnWithDto::of(room_id, &row.with, &known.links),
            missing: marks.missing,
            elsewhere: marks.elsewhere.into_iter().map(elsewhere).collect(),
            hcl_says: known.says_to(lamps),
            hcl_leads_all: known.leads_all(lamps),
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
        sensing: None,
    };
    let (sensors, by_sensor) = told_sensing(&node)?;
    let told = node.each("rows", |row| Ok(ToldOfARow { company: row.has(COMES_ON_WITH), by_hcl: row.has(USUAL_BY_HCL) }))?;
    Ok(RoomSave { room: checked(room)?, revision: node.number("revision")?, told, sensors, by_sensor })
}

fn told_sensing(node: &Node<'_>) -> Result<(Option<Vec<RoomSensor>>, Option<BySensor>), String> {
    let sensors = node.has("sensors").then(|| node.each("sensors", |one| sensor(&one))).transpose()?;
    let does = node.has("by_sensor").then(|| by_sensor(&node.child("by_sensor")?)).transpose()?;
    check_sensors(sensors.as_deref().unwrap_or_default())?;
    does.map_or(Ok(()), |does| does.check()).map(|()| (sensors, does))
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

pub(super) fn text(value: &Value) -> Option<String> {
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
        is_by_hcl: node.has(USUAL_BY_HCL) && node.flag(USUAL_BY_HCL)?,
        with: if node.has(COMES_ON_WITH) { comes_on_with(&node.child(COMES_ON_WITH)?)? } else { ComesOnWith::default() },
    })
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::dali::dev103::ButtonEvent;
    use dali2rust_domain::rooms::night::{Night, NightPlan, NightReport, Now};
    use dali2rust_contracts::msg::SensorHeard;
    use dali2rust_domain::rooms::presence::Attendance;
    use dali2rust_domain::rooms::sensors::UsualBySensor;
    use dali2rust_domain::rooms::{AdapterLamps, NoSchedules, RoomsTrouble, FIRST_ROOM_ID};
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

        fn all_off_keys(&self) -> Vec<KeyAddress> {
            Vec::new()
        }
    }

    impl RoomSensorsHttpState for Held {
        fn told_last(&self, _room: u8) -> Vec<ToldLast> {
            vec![ToldLast { attendance: Attendance::Nobody, said: Some((SensorHeard::Nobody, "OFF".to_owned())) }]
        }

        fn is_a_topic_of_the_bridge(&self, topic: &str) -> bool {
            topic.starts_with("dali/")
        }

        fn tells_occupancy(&self, sensor: &DaliSensor) -> bool {
            sensor.instance == 0
        }

        fn knows_where_home_is(&self) -> bool {
            false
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
        RoomsHttpState { rooms: Arc::clone(&held) as _, lamps: Arc::clone(&held) as _, keys: Arc::clone(&held) as _, copies: Arc::clone(&held) as _, sensors: Arc::clone(&held) as _, night: held, says: Arc::new(NoSchedules), wall: Arc::new(WallFollowing::of(Arc::new(SettableClock::at(0)))) }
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

    struct Said(Vec<ScheduleSays>);

    impl SchedulesSayReadPort for Said {
        fn schedules_say(&self, minutes_ago: u16) -> Vec<ScheduleSays> {
            if minutes_ago == 0 { self.0.clone() } else { Vec::new() }
        }
    }

    fn says(schedule_id: &str, lamps: LampSet, level: Option<u8>) -> ScheduleSays {
        ScheduleSays { schedule_id: schedule_id.to_owned(), is_enabled: true, lamps, held: LampSet::default(), level }
    }

    #[test]
    fn a_row_says_that_it_goes_by_hcl_and_which_number_that_is_now() {
        let mut sent = body();
        sent["rows"][0]["usual_by_hcl"] = json!(true);
        let room = parse_room_save(&object(sent)).expect("a room").room;
        assert_eq!(room.rows.iter().map(|row| row.is_by_hcl).collect::<Vec<_>>(), [true, false, false]);
        let known = lamps(0b110, 0b110);
        let kitchen = Room { rows: Vec::new(), ..Room::named("Kitchen") };
        let rooms = Rooms::default().with(HALL, room, &known).and_then(|rooms| rooms.with(KITCHEN, kitchen, &known)).expect("saved");
        let said = Said(vec![
            says("evening", LampSet::of_adapter(0, u64::MAX), Some(60)),
            says("shelf", LampSet::of_adapter(1, 0b010), None),
            says("yard", LampSet::of_adapter(1, 0b1000), Some(9)),
            ScheduleSays { is_enabled: false, ..says("timer", LampSet::of_adapter(0, u64::MAX), None) },
        ]);
        let state = RoomsHttpState { says: Arc::new(said), ..state(rooms, known, None) };
        let told = |id| serde_json::to_value(state.room(id).expect("the room")).expect("json");
        let hall = told(HALL);
        let of = |field: &str| hall["rows"].as_array().expect("rows").iter().map(|row| row[field].clone()).collect::<Vec<_>>();
        assert_eq!(of("usual_by_hcl"), [json!(true), json!(false), json!(false)]);
        let evening = json!([{ "schedule_id": "evening", "level": 60 }]);
        let shelf = json!([{ "schedule_id": "shelf", "level": null }]);
        assert_eq!(of("hcl_says"), [evening, shelf, json!([])]);
        assert_eq!(of("hcl_leads_all"), [json!(true), json!(false), json!(false)], "one lamp of the group hears nobody");
        assert_eq!(hall["only_colour_from"], json!(["evening", "shelf", "timer"]), "one that is switched off may be switched on");
        assert_eq!(told(KITCHEN)["only_colour_from"], json!([]));
        let mut out = Vec::new();
        state.write_all(&mut out).expect("written");
        assert_eq!(serde_json::from_slice::<Value>(&out).expect("json")["rooms"][0], hall);
        let mut again = hall;
        again.as_object_mut().expect("an object").remove("id");
        assert!(parse_room_save(&object(again)).expect("what was told").room.rows[0].is_by_hcl);
    }

    #[test]
    fn a_row_of_a_group_hears_only_for_the_lamps_it_lights() {
        let known = lamps(0b1110, 0b1110);
        let of = |target| RoomRow { target, usual: Some(120), night: None, pause_ms: None, is_nightlight: false, is_by_hcl: true, with: ComesOnWith::default() };
        let rows = vec![of(RoomTarget::Group { adapter_id: 1, id: 4 }), of(RoomTarget::Lamp { adapter_id: 1, id: 1 })];
        let rooms = Rooms::default().with(HALL, Room { rows, ..Room::named("Hall") }, &known).expect("saved");
        let said = Said(vec![says("shelf", LampSet::of_adapter(1, 0b010), Some(9)), says("wide", LampSet::of_adapter(1, 0b1100), Some(60))]);
        let state = RoomsHttpState { says: Arc::new(said), ..state(rooms, known, None) };
        let rows = state.room(HALL).expect("the room").rows;
        let heard: Vec<_> = rows.iter().map(|row| (row.hcl_says.iter().map(|one| one.schedule_id.as_str()).collect::<Vec<_>>(), row.hcl_leads_all)).collect();
        assert_eq!(heard, [(vec!["wide"], true), (vec!["shelf"], true)], "a lamp of its own row goes by that row");
    }

    #[test]
    fn a_save_that_does_not_speak_of_hcl_keeps_it_while_the_row_has_a_number() {
        let mut led = hall();
        led.rows[0].is_by_hcl = true;
        let saved = |change: &dyn Fn(&mut Value)| {
            let mut sent = body();
            change(&mut sent["rows"][0]);
            parse_room_save(&object(sent)).expect("a room").over(&led).rows[0].is_by_hcl
        };
        assert!(saved(&|_| {}));
        assert!(saved(&|row| row["usual"] = json!(90)));
        assert!(!saved(&|row| row["usual"] = json!(null)), "a light that does not come on goes by nothing");
        assert!(!saved(&|row| row["usual_by_hcl"] = json!(false)));
        assert!(!saved(&|row| row["target"]["id"] = json!(3)), "another light is another row");
        assert_eq!(parse_room_save(&object(body())).expect("a room").over(&hall()), hall());
    }

    #[test]
    fn by_hcl_is_refused_where_there_is_no_number_or_no_schedule_to_ask() {
        let refused = |at: usize, value: Value, usual: Value| {
            let mut sent = body();
            sent["rows"][at]["usual_by_hcl"] = value;
            sent["rows"][at]["usual"] = usual;
            parse_room_save(&object(sent)).map(drop)
        };
        let field = |at: usize| Err(format!("rows[{at}].usual_by_hcl"));
        assert_eq!(refused(1, json!(true), json!(180)), Ok(()));
        assert_eq!(refused(1, json!(true), json!(null)), field(1));
        assert_eq!(refused(2, json!(true), json!(180)), field(2), "a channel");
        assert_eq!(refused(0, json!("yes"), json!(200)), field(0));
        assert_eq!(refused(0, json!(null), json!(200)), field(0));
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
        let own = RoomRow { target: RoomTarget::Lamp { adapter_id: 1, id: 1 }, usual: Some(9), night: None, pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() };
        let kitchen = Room { rows: vec![own], ..Room::named("Kitchen") };
        let rooms = Rooms::default().with(HALL, hall(), &known).and_then(|rooms| rooms.with(KITCHEN, kitchen, &known)).expect("saved");
        let regrouped = lamps(0b010, 0b010);
        let mut out = Vec::new();
        state(rooms, regrouped, Some(RoomsTrouble::Unreadable)).write_all(&mut out).expect("written");
        let told: Value = serde_json::from_slice(&out).expect("json");
        assert_eq!(told["limits"], json!({ "rooms": 32, "rows": 128, "mqtt_sensors": 16, "links": 64 }));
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
        assert_eq!(out, br#"{"limits":{"rooms":32,"rows":128,"mqtt_sensors":16,"links":64},"diagnostic":null,"rooms":[]}"#);
    }

    fn sensed(sensors: &[RoomSensor], usual: UsualBySensor) -> Room {
        hall().sensed_by(sensors.to_vec(), Some(BySensor { usual, ..BySensor::default() }))
    }

    #[test]
    fn what_a_room_listens_to_is_checked_only_where_it_is_new() {
        let state = state(Rooms::default(), lamps(0b100, 0), None);
        let unknown = RoomSensor::Dali(DaliSensor { adapter_id: 0, short_address: 9, instance: 1 });
        let known = RoomSensor::Dali(DaliSensor { adapter_id: 0, short_address: 9, instance: 0 });
        let held = sensed(std::slice::from_ref(&unknown), UsualBySensor::Always);
        let both = sensed(&[known, unknown.clone()], UsualBySensor::Always);
        assert_eq!(state.check_what_it_listens_to(&held, &both), Ok(()));
        assert_eq!(state.check_what_it_listens_to(&hall(), &both), Err(RoomRefusal::SensorUnknown { sensor: 1 }));
        let waits = sensed(std::slice::from_ref(&unknown), UsualBySensor::AfterSunset);
        assert_eq!(state.check_what_it_listens_to(&held, &waits), Err(RoomRefusal::HomeUnknown { field: "by_sensor.usual".to_owned() }));
        assert_eq!(state.check_what_it_listens_to(&waits, &waits), Ok(()));
    }
}
