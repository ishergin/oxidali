use std::sync::Arc;

use dali2rust_contracts::msg::{fnv1a32, RoomChunk, ROOM_CHUNK_BYTES};
use serde::{Deserialize, Serialize};

use crate::key_actions::{named, KeyTarget, MAX_LEVEL};

mod by_hcl;
mod fade;
mod lamps;
pub mod masters;
pub mod night;
mod ordinary;
mod pass;
mod placement;
pub mod presence;
pub mod sensors;
mod switched_on;
mod table;
pub mod together;

use night::NightBegins;
use sensors::RoomSensors;
use together::ComesOnWith;

pub use by_hcl::{level_said_of, said_of, Brightness, LampsInRoomsReadPort, NoRooms, NoSchedules, ScheduleSays, SchedulesSayReadPort};
pub use fade::{FadeOfRooms, LampFade, LampFadesReadPort, RoomFade, RoomFadeReadPort};
pub use lamps::{AdapterLamps, LampSet, RoomLamp, RoomLamps, RoomLampsReadPort};
pub use ordinary::{does_nothing, NoOrdinaryAction};
pub use pass::{Column, HeldBy, Levels, RoomLight, RoomSightReadPort, Sight, TimedCommand};
pub use placement::{Placement, RowMarks};
pub use switched_on::{NoTable, OwnLight, ReachedGear, SwitchOn, TableLight, TableLightReadPort, ToldAs, ToldLight};
pub use table::{is_a_room_id, HeldRoom, RoomRefusal, Rooms, FIRST_ROOM_ID, LAST_ROOM_ID, WHOLE_HOUSE};

pub const MAX_ROOMS: usize = 32;
pub const MAX_ROOM_ROWS: usize = 128;
pub const MAX_ROOM_NAME_BYTES: usize = 64;
pub const MAX_ROOM_PAUSE_MS: u16 = 60_000;
pub const ROOM_PAUSE_STEP_MS: u16 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoomTarget {
    Lamp { adapter_id: u8, id: u8 },
    Group { adapter_id: u8, id: u8 },
    Channel(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OffOrder {
    #[default]
    Reversed,
    Same,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomRow {
    pub target: RoomTarget,
    pub usual: Option<u8>,
    pub night: Option<u8>,
    pub pause_ms: Option<u16>,
    pub is_nightlight: bool,
    pub is_by_hcl: bool,
    pub with: ComesOnWith,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub name: String,
    pub off_order: OffOrder,
    pub pause_ms: u16,
    pub rows: Vec<RoomRow>,
    pub night: NightBegins,
    pub sensing: Option<RoomSensors>,
}

impl RoomTarget {
    #[must_use]
    pub const fn of(target: KeyTarget) -> Option<Self> {
        match target {
            KeyTarget::Lamp { adapter_id, id } => Some(Self::Lamp { adapter_id, id }),
            KeyTarget::Group { adapter_id, id } => Some(Self::Group { adapter_id, id }),
            KeyTarget::Channel(number) => Some(Self::Channel(number)),
            KeyTarget::All { .. } => None,
        }
    }

    #[must_use]
    pub const fn channel(self) -> Option<u8> {
        match self {
            Self::Channel(number) => Some(number),
            Self::Lamp { .. } | Self::Group { .. } => None,
        }
    }
}

impl From<RoomTarget> for KeyTarget {
    fn from(target: RoomTarget) -> Self {
        match target {
            RoomTarget::Lamp { adapter_id, id } => Self::Lamp { adapter_id, id },
            RoomTarget::Group { adapter_id, id } => Self::Group { adapter_id, id },
            RoomTarget::Channel(number) => Self::Channel(number),
        }
    }
}

impl Room {
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self { name: name.to_owned(), ..Self::default() }
    }

    pub fn check(&self) -> Result<(), String> {
        named(is_a_name(&self.name), "name")?;
        named(is_a_pause(self.pause_ms), "pause_ms")?;
        for (index, row) in self.rows.iter().enumerate() {
            let once = self.rows[..index].iter().all(|before| before.target != row.target);
            named(KeyTarget::from(row.target).is_valid() && once, &row_field(index, "target"))?;
            row.check().map_err(|field| row_field(index, field))?;
            row.with.check().map_err(|field| row_field(index, &field))?;
        }
        self.night.check()?;
        self.check_sensing()
    }

    #[must_use]
    pub fn revision(&self) -> u32 {
        fnv1a32(&room_bytes(self))
    }
}

impl RoomRow {
    fn brightness(&self, column: Column) -> Option<Brightness> {
        match column {
            Column::Usual if self.is_by_hcl => self.usual.map(|in_silence| Brightness::ByHcl { in_silence }),
            Column::Usual => self.usual.map(Brightness::Level),
            Column::Night => self.night.map(Brightness::Level),
        }
    }

    fn check(&self) -> Result<(), &'static str> {
        let lights = |level: Option<u8>| level.is_none_or(|level| (1..=MAX_LEVEL).contains(&level));
        if !lights(self.usual) {
            return Err("usual");
        }
        if !lights(self.night) {
            return Err("night");
        }
        if self.is_by_hcl && (self.usual.is_none() || self.target.channel().is_some()) {
            return Err("usual_by_hcl");
        }
        self.pause_ms.is_none_or(is_a_pause).then_some(()).ok_or("pause_ms")
    }
}

fn is_a_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_ROOM_NAME_BYTES && name.trim() == name
}

const fn is_a_pause(pause_ms: u16) -> bool {
    pause_ms <= MAX_ROOM_PAUSE_MS && pause_ms % ROOM_PAUSE_STEP_MS == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomsTrouble {
    Unreadable,
    Damaged,
    NewerVersion,
}

impl RoomsTrouble {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::Damaged => "damaged",
            Self::NewerVersion => "newer_version",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomsTable {
    pub rooms: Rooms,
    pub trouble: Option<RoomsTrouble>,
}

pub trait RoomsReadPort: Send + Sync {
    fn rooms_table(&self) -> Arc<RoomsTable>;
    fn is_choosing_a_key(&self) -> bool;
}

#[must_use]
pub fn row_field(index: usize, field: &str) -> String {
    format!("rows[{index}].{field}")
}

#[must_use]
pub fn room_bytes(room: &Room) -> Vec<u8> {
    postcard::to_allocvec(room).unwrap_or_default()
}

#[must_use]
pub fn room_from(bytes: &[u8]) -> Option<Room> {
    postcard::from_bytes(bytes).ok()
}

pub fn room_chunks(bytes: &[u8]) -> impl Iterator<Item = (u8, RoomChunk)> + '_ {
    (0..).zip(bytes.chunks(ROOM_CHUNK_BYTES).map(|chunk| chunk.iter().copied().collect()))
}

#[cfg(test)]
mod tests;
