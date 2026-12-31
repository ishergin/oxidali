use std::io::{self, Write};

use dali2rust_contracts::msg::{KeyAddress, KeyRoom, RoomVerb};
use dali2rust_domain::key_actions::room::turns_a_master;
use dali2rust_domain::key_actions::KeyTarget;
use dali2rust_domain::rooms::masters::{
    master_id_of, number_of_a_master, HeldMaster, Master, MasterNight, MasterOff, MasterOn, MasterRow, MasterTarget, MAX_MASTERS,
    MAX_MASTER_ROWS, MAX_ROWS_OF_ALL_MASTERS,
};
use dali2rust_domain::rooms::{RoomLamps, RoomTarget, Rooms};
use serde::Serialize;
use serde_json::{Map, Value};

use super::json_node::Node;
use super::key_actions::{key_target, room_verb, KeyTargetDto};
use super::rooms_state::{text, RoomKeyDto, RoomsHttpState};

const NIGHTS: [(&str, MasterNight); 3] =
    [("nowhere", MasterNight::Nowhere), ("its_rooms", MasterNight::ItsRooms), ("whole_house", MasterNight::WholeHouse)];
const ROW_FIELDS: &[&str] = &["target", "off", "on", "pause_ms", "missing"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MasterSwitchDto {
    pub id: u8,
    pub revision: u32,
    pub name: String,
    pub pause_ms: u16,
    pub night: &'static str,
    pub rows: Vec<MasterRowDto>,
    pub part_of: Vec<u8>,
    pub keys: Vec<RoomKeyDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MasterRowDto {
    pub target: MasterTargetDto,
    pub off: MasterOffDto,
    pub on: MasterOnDto,
    pub pause_ms: Option<u16>,
    pub missing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum MasterTargetDto {
    Place(MasterPlaceDto),
    Light(KeyTargetDto),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum MasterPlaceDto {
    Room { id: u8 },
    MasterSwitch { id: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MasterOffDto {
    Off,
    NightLightFirst { seconds: u16 },
    LeaveAlone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MasterOnDto {
    ByTheTable,
    AsItWas,
    AtLevel { level: u8 },
    LeaveAlone,
}

#[derive(Serialize)]
struct MasterLimitsDto {
    master_switches: usize,
    rows: usize,
    rows_of_all: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterSave {
    pub master: Master,
    pub revision: u32,
}

impl RoomsHttpState {
    #[must_use]
    pub fn master_switch(&self, id: u8) -> Option<MasterSwitchDto> {
        let table = self.table();
        let held = table.rooms.masters().iter().find(|one| one.id == id)?;
        Some(self.shown_master(held, (&table.rooms, &self.lamps()), &self.keys.key_rooms()))
    }

    pub fn write_all_master_switches(&self, out: &mut dyn Write) -> io::Result<()> {
        let (table, lamps, keys) = (self.table(), self.lamps(), self.keys.key_rooms());
        let limits = MasterLimitsDto { master_switches: MAX_MASTERS, rows: MAX_MASTER_ROWS, rows_of_all: MAX_ROWS_OF_ALL_MASTERS };
        out.write_all(br#"{"limits":"#)?;
        serde_json::to_writer(&mut *out, &limits)?;
        out.write_all(br#","diagnostic":"#)?;
        serde_json::to_writer(&mut *out, &table.trouble.map(|trouble| trouble.name()))?;
        out.write_all(br#","master_switches":["#)?;
        for (at, held) in table.rooms.masters().iter().enumerate() {
            if at > 0 {
                out.write_all(b",")?;
            }
            serde_json::to_writer(&mut *out, &self.shown_master(held, (&table.rooms, &lamps), &keys))?;
        }
        out.write_all(b"]}")
    }

    #[inline(never)]
    fn shown_master(&self, held: &HeldMaster, known: (&Rooms, &RoomLamps), keys: &[(KeyAddress, KeyRoom)]) -> MasterSwitchDto {
        let HeldMaster { id, master } = held;
        MasterSwitchDto {
            id: number_of_a_master(*id),
            revision: master.revision(),
            name: master.name.clone(),
            pause_ms: master.pause_ms,
            night: NIGHTS.iter().find(|(_, night)| *night == master.night).map_or("", |(name, _)| name),
            rows: master.rows.iter().map(|row| MasterRowDto::of(row, known)).collect(),
            part_of: known.0.masters_holding(*id).map(number_of_a_master).collect(),
            keys: self.copies_among(keys, *id),
        }
    }
}

impl MasterRowDto {
    fn of(row: &MasterRow, (rooms, lamps): (&Rooms, &RoomLamps)) -> Self {
        let missing = !rooms.knows_the_place(row.target, lamps);
        Self { target: row.target.into(), off: row.off.into(), on: row.on.into(), pause_ms: row.pause_ms, missing }
    }
}

impl From<MasterTarget> for MasterTargetDto {
    fn from(target: MasterTarget) -> Self {
        match target {
            MasterTarget::Room(id) => Self::Place(MasterPlaceDto::Room { id }),
            MasterTarget::Master(id) => Self::Place(MasterPlaceDto::MasterSwitch { id: number_of_a_master(id) }),
            MasterTarget::Light(target) => Self::Light(KeyTarget::from(target).into()),
        }
    }
}

impl From<MasterOff> for MasterOffDto {
    fn from(off: MasterOff) -> Self {
        match off {
            MasterOff::Off => Self::Off,
            MasterOff::NightLightFirst { seconds } => Self::NightLightFirst { seconds },
            MasterOff::LeaveAlone => Self::LeaveAlone,
        }
    }
}

impl From<MasterOn> for MasterOnDto {
    fn from(on: MasterOn) -> Self {
        match on {
            MasterOn::ByTheTable => Self::ByTheTable,
            MasterOn::AsItWas => Self::AsItWas,
            MasterOn::AtLevel(level) => Self::AtLevel { level },
            MasterOn::LeaveAlone => Self::LeaveAlone,
        }
    }
}

pub fn parse_master(body: &Map<String, Value>) -> Result<Master, String> {
    let node = Node::body(body);
    let master = Master {
        name: node.read("name", text)?,
        pause_ms: node.number("pause_ms")?,
        night: node.read("night", night)?,
        rows: node.each("rows", |row| self::row(&row))?,
    };
    master.check().map(|()| master)
}

pub fn parse_master_save(body: &Map<String, Value>) -> Result<MasterSave, String> {
    Ok(MasterSave { master: parse_master(body)?, revision: Node::body(body).number("revision")? })
}

pub fn parse_master_turn(body: &Map<String, Value>) -> Result<RoomVerb, String> {
    Node::body(body).read("verb", |value| room_verb(value).filter(|verb| turns_a_master(*verb)))
}

fn night(value: &Value) -> Option<MasterNight> {
    let given = value.as_str()?;
    NIGHTS.iter().find(|(name, _)| *name == given).map(|(_, night)| *night)
}

fn row(node: &Node<'_>) -> Result<MasterRow, String> {
    node.only(ROW_FIELDS)?;
    Ok(MasterRow {
        target: target(&node.child("target")?)?,
        off: off(&node.child("off")?)?,
        on: on(&node.child("on")?)?,
        pause_ms: node.number_or_told_null("pause_ms")?,
    })
}

fn target(node: &Node<'_>) -> Result<MasterTarget, String> {
    let scope = node.read("scope", Value::as_str)?;
    if !["room", "master_switch"].contains(&scope) {
        return RoomTarget::of(key_target(node)?).map(MasterTarget::Light).ok_or_else(|| node.path.clone());
    }
    node.only(&["scope", "id"])?;
    let id = node.number("id")?;
    if scope == "room" {
        return Ok(MasterTarget::Room(id));
    }
    master_id_of(id).map(MasterTarget::Master).ok_or_else(|| node.at("id"))
}

fn off(node: &Node<'_>) -> Result<MasterOff, String> {
    let (field, off) = match node.read("kind", Value::as_str)? {
        "off" => ("kind", MasterOff::Off),
        "leave_alone" => ("kind", MasterOff::LeaveAlone),
        "night_light_first" => ("seconds", MasterOff::NightLightFirst { seconds: node.number("seconds")? }),
        _ => return Err(node.at("kind")),
    };
    node.only(&["kind", field]).map(|()| off)
}

fn on(node: &Node<'_>) -> Result<MasterOn, String> {
    let (field, on) = match node.read("kind", Value::as_str)? {
        "by_the_table" => ("kind", MasterOn::ByTheTable),
        "as_it_was" => ("kind", MasterOn::AsItWas),
        "leave_alone" => ("kind", MasterOn::LeaveAlone),
        "at_level" => ("level", MasterOn::AtLevel(node.number("level")?)),
        _ => return Err(node.at("kind")),
    };
    node.only(&["kind", field]).map(|()| on)
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::rooms::{AdapterLamps, Room};
    use serde_json::json;

    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().expect("an object").clone()
    }

    fn body() -> Value {
        json!({
            "revision": 7, "name": "First floor", "pause_ms": 400, "night": "its_rooms",
            "rows": [
                { "target": { "scope": "room", "id": 1 }, "off": { "kind": "night_light_first", "seconds": 20 }, "on": { "kind": "as_it_was" }, "pause_ms": 0 },
                { "target": { "scope": "master_switch", "id": 8 }, "off": { "kind": "leave_alone" }, "on": { "kind": "by_the_table" }, "pause_ms": null },
                { "target": { "scope": "group", "adapter_id": 0, "id": 4 }, "off": { "kind": "off" }, "on": { "kind": "at_level", "level": 90 }, "pause_ms": 1500 },
                { "target": { "scope": "cluster_channel", "id": 5 }, "off": { "kind": "off" }, "on": { "kind": "leave_alone" }, "pause_ms": null },
            ],
        })
    }

    #[test]
    fn a_master_switch_is_told_in_the_words_it_was_read_in() {
        let save = parse_master_save(&object(body())).expect("a master switch");
        assert_eq!(save.revision, 7);
        let known = (&Rooms::default(), &RoomLamps::default());
        let rows: Vec<Value> = save.master.rows.iter().map(|row| serde_json::to_value(MasterRowDto::of(row, known)).expect("json")).collect();
        for (at, row) in body()["rows"].as_array().expect("rows").iter().enumerate() {
            for field in ["target", "off", "on", "pause_ms"] {
                assert_eq!(rows[at][field], row[field], "row {at}, {field}");
            }
        }
        for (name, night) in NIGHTS {
            let mut body = object(body());
            body.insert("night".to_owned(), json!(name));
            assert_eq!(parse_master_save(&body).map(|save| save.master.night), Ok(night));
        }
    }

    #[test]
    fn a_wrong_field_is_named_by_its_path() {
        let wrong = [
            ("/name", json!(""), "name"),
            ("/pause_ms", json!(60_100), "pause_ms"),
            ("/pause_ms", json!(150), "pause_ms"),
            ("/night", json!("tomorrow"), "night"),
            ("/revision", json!(null), "revision"),
            ("/rows/0/target/id", json!(33), "rows[0].target"),
            ("/rows/0/target", json!({ "scope": "room" }), "rows[0].target.id"),
            ("/rows/0/target", json!({ "scope": "room", "id": 1, "adapter_id": 0 }), "rows[0].target.adapter_id"),
            ("/rows/1/target/id", json!(9), "rows[1].target.id"),
            ("/rows/2/target", json!({ "scope": "broadcast", "adapter_id": 0 }), "rows[2].target"),
            ("/rows/2/target/id", json!(16), "rows[2].target"),
            ("/rows/2/target", body()["rows"][0]["target"].clone(), "rows[2].target"),
            ("/rows/0/off/kind", json!("fade"), "rows[0].off.kind"),
            ("/rows/0/off/seconds", json!(601), "rows[0].off"),
            ("/rows/1/off", json!({ "kind": "off", "seconds": 5 }), "rows[1].off.seconds"),
            ("/rows/1/off", json!({ "kind": "night_light_first", "seconds": 5 }), "rows[1].off"),
            ("/rows/2/on/kind", json!("half"), "rows[2].on.kind"),
            ("/rows/2/on/level", json!(255), "rows[2].on"),
            ("/rows/0/on", json!({ "kind": "at_level", "level": 9 }), "rows[0].on"),
            ("/rows/0/on", json!({ "kind": "as_it_was", "level": 9 }), "rows[0].on.level"),
            ("/rows/3/pause_ms", json!(70_000), "rows[3].pause_ms"),
            ("/rows/3", json!({ "fade": 1 }), "rows[3].fade"),
        ];
        for (at, value, field) in wrong {
            let mut body = body();
            *body.pointer_mut(at).expect("a field") = value;
            assert_eq!(parse_master_save(&object(body)), Err(field.to_owned()), "{at}");
        }
    }

    #[test]
    fn a_field_left_out_is_named() {
        for field in ["name", "pause_ms", "night", "rows", "revision"] {
            let mut body = object(body());
            body.remove(field);
            assert_eq!(parse_master_save(&body), Err(field.to_owned()));
        }
        for field in ["target", "off", "on", "pause_ms"] {
            let mut body = body();
            body["rows"][0].as_object_mut().expect("a row").remove(field);
            assert_eq!(parse_master_save(&object(body)), Err(format!("rows[0].{field}")));
        }
    }

    #[test]
    fn a_turn_is_one_of_three_words() {
        let read = |verb: Value| parse_master_turn(&object(json!({ "verb": verb })));
        assert_eq!([json!("toggle"), json!("on"), json!("off")].map(read), [Ok(RoomVerb::Toggle), Ok(RoomVerb::On), Ok(RoomVerb::Off)]);
        for wrong in [json!("dim"), json!("usual_on"), json!("good_night"), json!(null), json!(1)] {
            assert_eq!(read(wrong.clone()), Err("verb".to_owned()), "{wrong}");
        }
    }

    #[test]
    fn a_place_nobody_knows_any_more_is_said_on_its_row() {
        let known = RoomLamps { adapters: vec![AdapterLamps { known: 0b10, ..AdapterLamps::default() }] };
        let rooms = Rooms::default().with(1, Room::named("Hall"), &known).expect("a room");
        let missing = |target| MasterRowDto::of(&MasterRow::of(target), (&rooms, &known)).missing;
        let lamp = |id| MasterTarget::Light(RoomTarget::Lamp { adapter_id: 0, id });
        let told = [MasterTarget::Room(1), MasterTarget::Room(2), MasterTarget::Master(101), lamp(1), lamp(2)].map(missing);
        assert_eq!(told, [false, true, true, false, true]);
    }
}
