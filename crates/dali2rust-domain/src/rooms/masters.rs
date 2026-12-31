use dali2rust_contracts::msg::ErrorCode;
use serde::{Deserialize, Serialize};

use super::{is_a_name, is_a_pause, is_a_room_id, row_field, RoomLamps, RoomTarget, Rooms, LAST_ROOM_ID};
use crate::key_actions::{named, KeyTarget, MAX_LEVEL};

mod lit;
mod lit_light;
mod memory;
mod order;
mod pass;
mod stages;

pub use lit::{LightOfMasters, LitMaster, MasterLightReadPort};
pub use lit_light::LitLight;
pub use memory::{AsItWas, Unsure, Was};
pub use order::{Act, StageNow, Turn};
pub use pass::{Due, MasterPass};
use stages::Twice;
pub use stages::{Place, Stage, Stages};

pub const MAX_MASTERS: usize = 8;
pub const MAX_MASTER_ROWS: usize = 16;
pub const MAX_ROWS_OF_ALL_MASTERS: usize = 64;
pub const LONGEST_NIGHT_LIGHT_S: u16 = 600;
pub const FIRST_MASTER_ID: u8 = 101;
pub const LAST_MASTER_ID: u8 = 108;
const BEFORE_THE_FIRST: u8 = FIRST_MASTER_ID - 1;

const _: () = assert!((LAST_MASTER_ID - FIRST_MASTER_ID) as usize + 1 == MAX_MASTERS);
const _: () = assert!(FIRST_MASTER_ID > LAST_ROOM_ID);

#[must_use]
pub const fn is_a_master_id(id: u8) -> bool {
    id >= FIRST_MASTER_ID && id <= LAST_MASTER_ID
}

#[must_use]
pub const fn number_of_a_master(id: u8) -> u8 {
    id - BEFORE_THE_FIRST
}

#[must_use]
pub const fn master_id_of(number: u8) -> Option<u8> {
    if number >= 1 && number <= MAX_MASTERS as u8 { Some(BEFORE_THE_FIRST + number) } else { None }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MasterTarget {
    Room(u8),
    Light(RoomTarget),
    Master(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MasterOff {
    #[default]
    Off,
    NightLightFirst { seconds: u16 },
    LeaveAlone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MasterOn {
    #[default]
    ByTheTable,
    AsItWas,
    AtLevel(u8),
    LeaveAlone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MasterNight {
    #[default]
    Nowhere,
    ItsRooms,
    WholeHouse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterRow {
    pub target: MasterTarget,
    pub off: MasterOff,
    pub on: MasterOn,
    pub pause_ms: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Master {
    pub name: String,
    pub pause_ms: u16,
    pub night: MasterNight,
    pub rows: Vec<MasterRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldMaster {
    pub id: u8,
    pub master: Master,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MasterRefusal {
    Field(String),
    Unknown,
    Stale,
    NameTaken { master: u8 },
    TooManyMasters,
    TooManyRows,
    RowUnknown { row: usize },
    HoldsMasters { row: usize },
    IsAPart { row: usize, by: u8 },
    LightTwice { row: usize, holder: Option<u8>, light: Option<RoomTarget> },
    IsHeld { by: u8 },
}

impl MasterRefusal {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Field(_) => "master_field_invalid",
            Self::Unknown => "master_not_found",
            Self::Stale => "master_stale_revision",
            Self::NameTaken { .. } => "master_name_taken",
            Self::TooManyMasters => "masters_limit_reached",
            Self::TooManyRows => "master_rows_limit_reached",
            Self::RowUnknown { .. } => "master_row_unknown",
            Self::HoldsMasters { .. } => "master_holds_masters",
            Self::IsAPart { .. } => "master_is_a_part",
            Self::LightTwice { .. } => "master_light_twice",
            Self::IsHeld { .. } => "master_is_held",
        }
    }

    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::Unknown => ErrorCode::NotFound,
            Self::Field(_) | Self::RowUnknown { .. } => ErrorCode::InvalidValue,
            Self::Stale | Self::NameTaken { .. } | Self::TooManyMasters | Self::TooManyRows => ErrorCode::Conflict,
            Self::HoldsMasters { .. } | Self::IsAPart { .. } | Self::LightTwice { .. } | Self::IsHeld { .. } => ErrorCode::Conflict,
        }
    }

    #[must_use]
    pub fn field(&self) -> Option<String> {
        match self {
            Self::Field(field) => Some(field.clone()),
            Self::NameTaken { .. } => Some("name".to_owned()),
            Self::RowUnknown { row } | Self::HoldsMasters { row } => Some(row_field(*row, "target")),
            Self::IsAPart { row, .. } | Self::LightTwice { row, .. } => Some(row_field(*row, "target")),
            Self::Unknown | Self::Stale | Self::TooManyMasters | Self::TooManyRows | Self::IsHeld { .. } => None,
        }
    }
}

impl MasterTarget {
    fn is_valid(self) -> bool {
        match self {
            Self::Room(id) => is_a_room_id(id),
            Self::Light(target) => KeyTarget::from(target).is_valid(),
            Self::Master(id) => is_a_master_id(id),
        }
    }
}

impl MasterRow {
    #[must_use]
    pub const fn of(target: MasterTarget) -> Self {
        Self { target, off: MasterOff::Off, on: MasterOn::ByTheTable, pause_ms: None }
    }

    fn check(&self) -> Result<(), &'static str> {
        let (of_a_room, of_a_light) = (matches!(self.target, MasterTarget::Room(_)), matches!(self.target, MasterTarget::Light(_)));
        let goes_out = match self.off {
            MasterOff::NightLightFirst { seconds } => of_a_room && (1..=LONGEST_NIGHT_LIGHT_S).contains(&seconds),
            MasterOff::Off | MasterOff::LeaveAlone => true,
        };
        let comes_on = match self.on {
            MasterOn::AtLevel(level) => of_a_light && (1..=MAX_LEVEL).contains(&level),
            MasterOn::AsItWas => of_a_room || of_a_light,
            MasterOn::ByTheTable | MasterOn::LeaveAlone => true,
        };
        if !goes_out {
            return Err("off");
        }
        if !comes_on {
            return Err("on");
        }
        self.pause_ms.is_none_or(is_a_pause).then_some(()).ok_or("pause_ms")
    }

    const fn master(&self) -> Option<u8> {
        match self.target {
            MasterTarget::Master(id) => Some(id),
            MasterTarget::Room(_) | MasterTarget::Light(_) => None,
        }
    }
}

impl Master {
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self { name: name.to_owned(), ..Self::default() }
    }

    pub fn check(&self) -> Result<(), String> {
        named(is_a_name(&self.name), "name")?;
        named(is_a_pause(self.pause_ms), "pause_ms")?;
        named(self.rows.len() <= MAX_MASTER_ROWS, "rows")?;
        for (index, row) in self.rows.iter().enumerate() {
            let once = self.rows[..index].iter().all(|before| before.target != row.target);
            named(row.target.is_valid() && once, &row_field(index, "target"))?;
            row.check().map_err(|field| row_field(index, field))?;
        }
        Ok(())
    }

    #[must_use]
    pub fn revision(&self) -> u32 {
        dali2rust_contracts::msg::fnv1a32(&master_bytes(self))
    }

    fn first_that_is_a_master(&self) -> Option<usize> {
        self.rows.iter().position(|row| row.master().is_some())
    }
}

#[must_use]
pub fn master_bytes(master: &Master) -> Vec<u8> {
    postcard::to_allocvec(master).unwrap_or_default()
}

#[must_use]
pub fn master_from(bytes: &[u8]) -> Option<Master> {
    postcard::from_bytes(bytes).ok()
}

impl Rooms {
    pub fn with_masters(mut self, masters: Vec<HeldMaster>) -> Result<Self, String> {
        let in_order = masters.windows(2).all(|pair| matches!(pair, [one, next] if one.id < next.id));
        if !in_order || !masters.iter().all(|one| is_a_master_id(one.id)) {
            return Err("masters.id".to_owned());
        }
        self.masters = masters;
        for HeldMaster { id, master } in &self.masters {
            master.check()?;
            self.check_beside_the_others(*id, master).map_err(|refusal| refusal.name().to_owned())?;
            if let Some(row) = master.rows.iter().position(|row| !self.has_the_place(row.target)) {
                return Err(row_field(row, "target"));
            }
        }
        Ok(self)
    }

    #[must_use]
    pub fn masters(&self) -> &[HeldMaster] {
        &self.masters
    }

    #[must_use]
    pub fn master(&self, id: u8) -> Option<&Master> {
        self.masters.iter().find(|one| one.id == id).map(|one| &one.master)
    }

    pub fn free_master_id(&self, is_led_to: impl Fn(u8) -> bool) -> Result<u8, MasterRefusal> {
        let free = |id: &u8| self.master(*id).is_none() && !is_led_to(*id);
        (FIRST_MASTER_ID..=LAST_MASTER_ID).find(free).ok_or(MasterRefusal::TooManyMasters)
    }

    pub fn check_seen_master(&self, id: u8, seen: Option<u32>) -> Result<(), MasterRefusal> {
        match (self.master(id), seen) {
            (None, Some(_)) => Err(MasterRefusal::Unknown),
            (held, seen) if held.map(Master::revision) == seen => Ok(()),
            _ => Err(MasterRefusal::Stale),
        }
    }

    pub fn with_master(&self, id: u8, master: Master, lamps: &RoomLamps) -> Result<Self, MasterRefusal> {
        if !is_a_master_id(id) {
            return Err(MasterRefusal::TooManyMasters);
        }
        master.check().map_err(MasterRefusal::Field)?;
        let was_emptied = self.master(id).is_some_and(|held| held.rows.is_empty());
        if master.rows.is_empty() && !was_emptied {
            return Err(MasterRefusal::Field("rows".to_owned()));
        }
        self.check_new_places(id, &master, lamps)?;
        self.check_beside_the_others(id, &master)?;
        let mut after = self.clone();
        match after.masters.binary_search_by_key(&id, |one| one.id) {
            Ok(at) => after.masters[at].master = master,
            Err(at) => after.masters.insert(at, HeldMaster { id, master }),
        }
        self.check_no_light_twice(id, &after, lamps)?;
        Ok(after)
    }

    pub fn without_master(&self, id: u8) -> Result<Self, MasterRefusal> {
        if let Some(by) = self.masters_holding(id).next() {
            return Err(MasterRefusal::IsHeld { by });
        }
        let mut after = self.clone();
        after.masters.retain(|one| one.id != id);
        Ok(after)
    }

    pub(super) fn leave_the_place(&mut self, room: u8) {
        for one in &mut self.masters {
            one.master.rows.retain(|row| row.target != MasterTarget::Room(room));
        }
    }

    pub fn masters_holding(&self, id: u8) -> impl Iterator<Item = u8> + '_ {
        let holds = move |one: &&HeldMaster| one.master.rows.iter().any(|row| row.master() == Some(id));
        self.masters.iter().filter(holds).map(|one| one.id)
    }

    fn has_the_place(&self, target: MasterTarget) -> bool {
        match target {
            MasterTarget::Room(id) => self.room(id).is_some(),
            MasterTarget::Light(_) => true,
            MasterTarget::Master(id) => self.master(id).is_some(),
        }
    }

    #[must_use]
    pub fn knows_the_place(&self, target: MasterTarget, lamps: &RoomLamps) -> bool {
        match target {
            MasterTarget::Light(light) => lamps.knows(light),
            MasterTarget::Room(_) | MasterTarget::Master(_) => self.has_the_place(target),
        }
    }

    fn check_new_places(&self, id: u8, master: &Master, lamps: &RoomLamps) -> Result<(), MasterRefusal> {
        let before = self.master(id).map_or(&[][..], |held| &held.rows);
        let is_unknown = |row: &MasterRow| before.iter().all(|old| old.target != row.target) && !self.knows_the_place(row.target, lamps);
        master.rows.iter().position(is_unknown).map_or(Ok(()), |row| Err(MasterRefusal::RowUnknown { row }))
    }

    fn check_beside_the_others(&self, id: u8, master: &Master) -> Result<(), MasterRefusal> {
        let others = || self.masters.iter().filter(|one| one.id != id);
        if let Some(other) = others().find(|one| one.master.name == master.name) {
            return Err(MasterRefusal::NameTaken { master: other.id });
        }
        let rows = others().map(|one| one.master.rows.len()).sum::<usize>() + master.rows.len();
        if rows > MAX_ROWS_OF_ALL_MASTERS {
            return Err(MasterRefusal::TooManyRows);
        }
        if let Some((row, by)) = master.first_that_is_a_master().zip(self.masters_holding(id).next()) {
            return Err(MasterRefusal::IsAPart { row, by });
        }
        let holds_others = |held: u8| held == id || self.master(held).is_some_and(|held| held.first_that_is_a_master().is_some());
        let row = master.rows.iter().position(|row| row.master().is_some_and(holds_others));
        row.map_or(Ok(()), |row| Err(MasterRefusal::HoldsMasters { row }))
    }

    fn check_no_light_twice(&self, id: u8, after: &Self, lamps: &RoomLamps) -> Result<(), MasterRefusal> {
        for holder in std::iter::once(None).chain(after.masters_holding(id).map(Some)) {
            let at = holder.unwrap_or(id);
            let before = self.twice_in(at, lamps);
            let is_new = |twice: &Twice| before.iter().all(|old| !old.is_of_the_places(twice.places));
            let Some(Twice { places: [one, other], light }) = after.twice_in(at, lamps).into_iter().find(is_new) else { continue };
            let rows = after.master(id).map_or(&[][..], |master| &master.rows);
            let brings = |row: &MasterRow| [one, other].into_iter().any(|target| after.brings_the_place(row, target));
            let row = rows.iter().rposition(brings).unwrap_or_default();
            return Err(MasterRefusal::LightTwice { row, holder, light });
        }
        Ok(())
    }

    fn brings_the_place(&self, row: &MasterRow, target: MasterTarget) -> bool {
        let part = row.master().and_then(|id| self.master(id));
        row.target == target || part.is_some_and(|part| part.rows.iter().any(|row| row.target == target))
    }

    fn twice_in(&self, id: u8, lamps: &RoomLamps) -> Vec<Twice> {
        self.stages_of(id, lamps).map(|stages| stages.twice()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
