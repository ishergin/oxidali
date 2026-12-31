use dali2rust_domain::rooms::masters::HeldMaster;
use dali2rust_domain::rooms::night::{NightBegins, NightSettings, OwnNight};
use dali2rust_domain::rooms::sensors::RoomSensors;
use dali2rust_domain::rooms::together::ComesOnWith;
use dali2rust_domain::rooms::{HeldRoom, LampSet, OffOrder, Room, RoomRow, RoomTarget, Rooms};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct StoredRow {
    target: RoomTarget,
    usual: Option<u8>,
    night: Option<u8>,
    pause_ms: Option<u16>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct StoredRoom {
    id: u8,
    name: String,
    off_order: OffOrder,
    pause_ms: u16,
    rows: Vec<StoredRow>,
    lamps: LampSet,
}

#[derive(Serialize, Deserialize)]
pub(super) struct StoredRoomNight {
    pub(super) id: u8,
    pub(super) nightlights: Vec<u8>,
    pub(super) own: Option<OwnNight>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct StoredNight {
    pub(super) settings: NightSettings,
    pub(super) rooms: Vec<StoredRoomNight>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct StoredSensors(Vec<StoredRoomSensors>);

#[derive(Serialize, Deserialize)]
struct StoredRoomSensors {
    id: u8,
    sensing: RoomSensors,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct StoredCompany(Vec<StoredRowCompany>);

#[derive(Default, Serialize, Deserialize)]
pub(super) struct StoredMasters(Vec<HeldMaster>);

#[derive(Default, Serialize, Deserialize)]
pub(super) struct StoredByHcl(Vec<(u8, u8)>);

#[derive(Default)]
pub(super) struct StoredTail {
    pub(super) sensors: StoredSensors,
    pub(super) company: StoredCompany,
    pub(super) masters: StoredMasters,
    pub(super) by_hcl: StoredByHcl,
}

#[derive(Serialize, Deserialize)]
struct StoredRowCompany {
    room: u8,
    row: u8,
    with: ComesOnWith,
}

impl From<&RoomRow> for StoredRow {
    fn from(row: &RoomRow) -> Self {
        Self { target: row.target, usual: row.usual, night: row.night, pause_ms: row.pause_ms }
    }
}

impl From<StoredRow> for RoomRow {
    fn from(row: StoredRow) -> Self {
        let StoredRow { target, usual, night, pause_ms } = row;
        Self { target, usual, night, pause_ms, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
    }
}

impl From<&HeldRoom> for StoredRoom {
    fn from(held: &HeldRoom) -> Self {
        let Room { name, off_order, pause_ms, rows, night: _, sensing: _ } = &held.room;
        Self {
            id: held.id,
            name: name.clone(),
            off_order: *off_order,
            pause_ms: *pause_ms,
            rows: rows.iter().map(StoredRow::from).collect(),
            lamps: held.lamps,
        }
    }
}

impl From<StoredRoom> for HeldRoom {
    fn from(stored: StoredRoom) -> Self {
        let StoredRoom { id, name, off_order, pause_ms, rows, lamps } = stored;
        let rows = rows.into_iter().map(RoomRow::from).collect();
        Self { id, room: Room { name, off_order, pause_ms, rows, night: NightBegins::default(), sensing: None }, lamps }
    }
}

impl StoredRoomNight {
    fn of(held: &HeldRoom) -> Option<Self> {
        let nightlights: Vec<u8> = (0..).zip(&held.room.rows).filter(|(_, row)| row.is_nightlight).map(|(at, _)| at).collect();
        let own = held.room.night.own().copied();
        let has_something = !nightlights.is_empty() || own.is_some();
        has_something.then_some(Self { id: held.id, nightlights, own })
    }

    fn put_into(self, held: &mut [HeldRoom]) -> Result<(), String> {
        let Some(room) = held.iter_mut().find(|one| one.id == self.id).map(|one| &mut one.room) else {
            return Err(format!("the night of room {} without the room", self.id));
        };
        for at in self.nightlights {
            room.rows.get_mut(usize::from(at)).ok_or_else(|| format!("nightlight {at} of room {}", self.id))?.is_nightlight = true;
        }
        room.night = self.own.map_or_else(NightBegins::default, NightBegins::ByItself);
        Ok(())
    }
}

impl StoredNight {
    pub(super) fn of(rooms: &Rooms) -> Self {
        Self { settings: *rooms.night(), rooms: rooms.iter().filter_map(StoredRoomNight::of).collect() }
    }

    pub(super) fn with(self, rooms: Vec<StoredRoom>, tail: StoredTail) -> Result<Rooms, String> {
        let StoredTail { sensors, company, masters, by_hcl } = tail;
        let mut held: Vec<HeldRoom> = rooms.into_iter().map(HeldRoom::from).collect();
        self.rooms.into_iter().try_for_each(|room| room.put_into(&mut held))?;
        sensors.put_into(&mut held)?;
        company.put_into(&mut held)?;
        by_hcl.put_into(&mut held)?;
        Rooms::from_held(held, self.settings)?.with_masters(masters.0)
    }
}

impl StoredSensors {
    pub(super) fn of(rooms: &Rooms) -> Self {
        let kept = |held: &HeldRoom| held.room.sensing.clone().map(|sensing| StoredRoomSensors { id: held.id, sensing });
        Self(rooms.iter().filter_map(kept).collect())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn put_into(self, held: &mut [HeldRoom]) -> Result<(), String> {
        self.0.into_iter().try_for_each(|StoredRoomSensors { id, sensing }| {
            let room = held.iter_mut().find(|one| one.id == id).ok_or_else(|| format!("the sensors of room {id} without the room"))?;
            room.room.sensing = Some(sensing);
            Ok(())
        })
    }
}

impl StoredMasters {
    pub(super) fn of(rooms: &Rooms) -> Self {
        Self(rooms.masters().to_vec())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl StoredByHcl {
    pub(super) fn of(rooms: &Rooms) -> Self {
        let told = |held: &HeldRoom| {
            let rows = (0..).zip(&held.room.rows).filter(|(_, row)| row.is_by_hcl);
            rows.map(|(row, _)| (held.id, row)).collect::<Vec<_>>()
        };
        Self(rooms.iter().flat_map(told).collect())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn put_into(self, held: &mut [HeldRoom]) -> Result<(), String> {
        self.0.into_iter().try_for_each(|(room, row)| {
            let light = held.iter_mut().find(|one| one.id == room).and_then(|one| one.room.rows.get_mut(usize::from(row)));
            light.ok_or_else(|| format!("row {row} of room {room} goes by HCL without the row"))?.is_by_hcl = true;
            Ok(())
        })
    }
}

impl StoredCompany {
    pub(super) fn of(rooms: &Rooms) -> Self {
        let told = |held: &HeldRoom| {
            let rows = (0..).zip(&held.room.rows).filter(|(_, row)| row.with != ComesOnWith::default());
            rows.map(|(row, light)| StoredRowCompany { room: held.id, row, with: light.with.clone() }).collect::<Vec<_>>()
        };
        Self(rooms.iter().flat_map(told).collect())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn put_into(self, held: &mut [HeldRoom]) -> Result<(), String> {
        self.0.into_iter().try_for_each(|StoredRowCompany { room, row, with }| {
            let light = held.iter_mut().find(|one| one.id == room).and_then(|one| one.room.rows.get_mut(usize::from(row)));
            light.ok_or_else(|| format!("the sources of row {row} of room {room} without the row"))?.with = with;
            Ok(())
        })
    }
}
