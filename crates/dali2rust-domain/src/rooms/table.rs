use dali2rust_contracts::msg::{ErrorCode, KeyRoom};

use super::masters::{is_a_master_id, HeldMaster};
use super::night::NightSettings;
use super::sensors::MAX_MQTT_SENSORS;
use super::together::link_field;
use super::{row_field, LampSet, Placement, Room, RoomLamp, RoomLamps, RoomRow, RoomTarget, MAX_ROOMS, MAX_ROOM_ROWS};

pub const FIRST_ROOM_ID: u8 = 1;
pub const LAST_ROOM_ID: u8 = 32;
pub const WHOLE_HOUSE: u8 = 0;

const _: () = assert!((LAST_ROOM_ID - FIRST_ROOM_ID) as usize + 1 == MAX_ROOMS);

#[must_use]
pub const fn is_a_room_id(id: u8) -> bool {
    id >= FIRST_ROOM_ID && id <= LAST_ROOM_ID
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldRoom {
    pub id: u8,
    pub room: Room,
    pub lamps: LampSet,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rooms {
    held: Vec<HeldRoom>,
    night: NightSettings,
    pub(super) masters: Vec<HeldMaster>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomRefusal {
    Field(String),
    Unknown,
    Stale,
    NameTaken { room: u8 },
    TooManyRooms,
    TooManyRows,
    TooManySensors,
    SensorUnknown { sensor: usize },
    TopicOfTheBridge { sensor: usize },
    HomeUnknown { field: String },
    TooManyLinks,
    SourceUnknown { row: usize, link: usize },
    SourceCannotLead { row: usize, link: usize },
    LeadsAnother { row: usize, room: u8 },
    LightUnknown { row: usize },
    LampTaken { row: usize, lamp: RoomLamp, room: u8 },
    LightTaken { row: usize, room: u8 },
    CannotTakeAlong { room: u8 },
    IsTakenAlong { by: u8 },
}

impl RoomRefusal {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Field(_) => "room_field_invalid",
            Self::Unknown => "room_not_found",
            Self::Stale => "room_stale_revision",
            Self::NameTaken { .. } => "room_name_taken",
            Self::TooManyRooms => "rooms_limit_reached",
            Self::TooManyRows => "room_rows_limit_reached",
            Self::TooManySensors => "room_sensors_limit_reached",
            Self::SensorUnknown { .. } => "room_sensor_unknown",
            Self::TopicOfTheBridge { .. } => "room_sensor_topic_is_ours",
            Self::HomeUnknown { .. } => "home_place_unknown",
            Self::TooManyLinks => "room_links_limit_reached",
            Self::SourceUnknown { .. } => "room_source_unknown",
            Self::SourceCannotLead { .. } => "room_source_cannot_lead",
            Self::LeadsAnother { .. } => "room_light_leads_another",
            Self::LightUnknown { .. } => "room_light_unknown",
            Self::LampTaken { .. } => "room_lamp_taken",
            Self::LightTaken { .. } => "room_light_taken",
            Self::CannotTakeAlong { .. } => "room_cannot_take_along",
            Self::IsTakenAlong { .. } => "room_is_taken_along",
        }
    }

    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::Unknown => ErrorCode::NotFound,
            Self::Field(_) | Self::LightUnknown { .. } | Self::HomeUnknown { .. } => ErrorCode::InvalidValue,
            Self::SourceUnknown { .. } | Self::SourceCannotLead { .. } => ErrorCode::InvalidValue,
            Self::SensorUnknown { .. } | Self::TopicOfTheBridge { .. } => ErrorCode::InvalidValue,
            Self::Stale | Self::NameTaken { .. } | Self::TooManyRooms => ErrorCode::Conflict,
            Self::TooManyRows | Self::TooManySensors | Self::TooManyLinks | Self::LeadsAnother { .. } => ErrorCode::Conflict,
            Self::LampTaken { .. } | Self::LightTaken { .. } => ErrorCode::Conflict,
            Self::CannotTakeAlong { .. } | Self::IsTakenAlong { .. } => ErrorCode::Conflict,
        }
    }

    #[must_use]
    pub fn field(&self) -> Option<String> {
        match self {
            Self::Field(field) => Some(field.clone()),
            Self::NameTaken { .. } => Some("name".to_owned()),
            Self::CannotTakeAlong { .. } => Some("night.takes_along".to_owned()),
            Self::IsTakenAlong { .. } => Some("night.begins".to_owned()),
            Self::SensorUnknown { sensor } => Some(format!("sensors[{sensor}]")),
            Self::TopicOfTheBridge { sensor } => Some(format!("sensors[{sensor}].topic")),
            Self::HomeUnknown { field } => Some(field.clone()),
            Self::SourceUnknown { row, link } | Self::SourceCannotLead { row, link } => Some(link_field(*row, *link, "source")),
            Self::LeadsAnother { row, .. } => Some(row_field(*row, "comes_on_with.others")),
            Self::LightUnknown { row } | Self::LampTaken { row, .. } | Self::LightTaken { row, .. } => Some(row_field(*row, "target")),
            Self::Unknown | Self::Stale | Self::TooManyRooms | Self::TooManyRows | Self::TooManySensors | Self::TooManyLinks => None,
        }
    }
}

impl Rooms {
    pub fn from_held(held: Vec<HeldRoom>, night: NightSettings) -> Result<Self, String> {
        night.check().map_err(|field| format!("night.{field}"))?;
        let rooms = held.into_iter().try_fold(Self { night, ..Self::default() }, Self::and_then)?;
        for one in &rooms.held {
            rooms.check_what_it_takes_along(one.id, &one.room).map_err(|refusal| refusal.name().to_owned())?;
        }
        rooms.check_how_many_links().map_err(|refusal| refusal.name().to_owned())?;
        Ok(rooms)
    }

    #[must_use]
    pub const fn night(&self) -> &NightSettings {
        &self.night
    }

    #[must_use]
    pub fn leads_the_key(&self, led: &KeyRoom) -> bool {
        match led.room_id {
            WHOLE_HOUSE => !self.held.is_empty(),
            id if is_a_master_id(id) => self.master(id).is_some(),
            id => self.room(id).is_some(),
        }
    }

    #[must_use]
    pub fn with_night(&self, night: NightSettings) -> Self {
        Self { night, ..self.clone() }
    }

    fn and_then(mut self, next: HeldRoom) -> Result<Self, String> {
        let at = |field: String| format!("rooms[{}].{field}", self.held.len());
        let in_order = self.held.last().is_none_or(|last| last.id < next.id);
        if !in_order || !is_a_room_id(next.id) {
            return Err(at("id".to_owned()));
        }
        next.room.check().map_err(at)?;
        self.check_alone(next.id, &next.room).map_err(|refusal| refusal.name().to_owned())?;
        self.held.push(next);
        Ok(self)
    }

    pub fn iter(&self) -> impl Iterator<Item = &HeldRoom> {
        self.held.iter()
    }

    #[must_use]
    pub fn held(&self) -> &[HeldRoom] {
        &self.held
    }

    #[must_use]
    pub fn room(&self, id: u8) -> Option<&Room> {
        self.held.iter().find(|one| one.id == id).map(|one| &one.room)
    }

    pub fn free_id(&self, is_led_to: impl Fn(u8) -> bool) -> Result<u8, RoomRefusal> {
        let free = |id: &u8| self.room(*id).is_none() && !is_led_to(*id);
        (FIRST_ROOM_ID..=LAST_ROOM_ID).find(free).ok_or(RoomRefusal::TooManyRooms)
    }

    pub fn check_seen(&self, id: u8, seen: Option<u32>) -> Result<(), RoomRefusal> {
        match (self.room(id), seen) {
            (None, Some(_)) => Err(RoomRefusal::Unknown),
            (held, seen) if held.map(Room::revision) == seen => Ok(()),
            _ => Err(RoomRefusal::Stale),
        }
    }

    pub fn with(&self, id: u8, room: Room, lamps: &RoomLamps) -> Result<Self, RoomRefusal> {
        if !is_a_room_id(id) {
            return Err(RoomRefusal::TooManyRooms);
        }
        room.check().map_err(RoomRefusal::Field)?;
        self.check_new_rows(id, &room, lamps)?;
        self.check_alone(id, &room)?;
        self.check_what_it_takes_along(id, &room)?;
        let mut held = self.held.clone();
        match held.binary_search_by_key(&id, |one| one.id) {
            Ok(at) => held[at].room = room,
            Err(at) => held.insert(at, HeldRoom { id, room, lamps: LampSet::default() }),
        }
        let after = Self { held, ..self.clone() }.remembering(lamps);
        self.check_links(id, &after, lamps)?;
        Ok(after)
    }

    #[must_use]
    pub fn row_of(&self, target: RoomTarget) -> Option<(u8, &RoomRow)> {
        self.held.iter().find_map(|one| one.room.rows.iter().find(|row| row.target == target).map(|row| (one.id, row)))
    }

    #[must_use]
    pub fn without(&self, id: u8, lamps: &RoomLamps) -> Self {
        let mut held: Vec<HeldRoom> = self.held.iter().filter(|one| one.id != id).cloned().collect();
        for one in &mut held {
            one.room.night.leave_behind(id);
            one.room.leave_the_source(id);
        }
        let mut after = Self { held, ..self.clone() };
        after.leave_the_place(id);
        after.remembering(lamps)
    }

    fn check_what_it_takes_along(&self, id: u8, room: &Room) -> Result<(), RoomRefusal> {
        let may_go = |other: &u8| *other != id && self.room(*other).is_some_and(|other| other.night.own().is_none());
        if let Some(room) = room.night.takes_along().iter().find(|other| !may_go(other)) {
            return Err(RoomRefusal::CannotTakeAlong { room });
        }
        let takes_it = |one: &&HeldRoom| one.id != id && one.room.night.takes_along().contains(id);
        match self.held.iter().find(takes_it).filter(|_| room.night.own().is_some()) {
            Some(leader) => Err(RoomRefusal::IsTakenAlong { by: leader.id }),
            None => Ok(()),
        }
    }

    fn remembering(mut self, lamps: &RoomLamps) -> Self {
        let placement = Placement::of(&self, lamps);
        for one in &mut self.held {
            one.lamps = placement.lamps_of(one.id);
        }
        self
    }

    fn check_alone(&self, id: u8, room: &Room) -> Result<(), RoomRefusal> {
        let others = || self.held.iter().filter(|one| one.id != id);
        if let Some(other) = others().find(|one| one.room.name == room.name) {
            return Err(RoomRefusal::NameTaken { room: other.id });
        }
        for (row, light) in room.rows.iter().enumerate() {
            if let Some(room) = self.room_lighting(light.target).filter(|at| *at != id) {
                return Err(RoomRefusal::LightTaken { row, room });
            }
        }
        let rows = others().map(|one| one.room.rows.len()).sum::<usize>() + room.rows.len();
        if rows > MAX_ROOM_ROWS {
            return Err(RoomRefusal::TooManyRows);
        }
        let sensors = others().map(|one| one.room.mqtt_sensors()).sum::<usize>() + room.mqtt_sensors();
        if sensors > MAX_MQTT_SENSORS { Err(RoomRefusal::TooManySensors) } else { Ok(()) }
    }

    fn room_lighting(&self, target: RoomTarget) -> Option<u8> {
        self.held.iter().find(|one| one.room.rows.iter().any(|row| row.target == target)).map(|one| one.id)
    }

    fn check_new_rows(&self, id: u8, room: &Room, lamps: &RoomLamps) -> Result<(), RoomRefusal> {
        let placement = Placement::of(self, lamps);
        let before = self.room(id).map_or(&[][..], |held| &held.rows);
        let is_new = |light: &RoomRow| before.iter().all(|old| old.target != light.target);
        for (row, light) in room.rows.iter().enumerate().filter(|(_, light)| is_new(light)) {
            if !lamps.knows(light.target) {
                return Err(RoomRefusal::LightUnknown { row });
            }
            if let Some((lamp, room)) = placement.first_elsewhere(id, light) {
                return Err(RoomRefusal::LampTaken { row, lamp, room });
            }
        }
        Ok(())
    }
}
