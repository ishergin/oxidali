use std::collections::BTreeMap;

use dali2rust_contracts::msg::{KeyAddress, KeyRoom, NightScope};
use serde::{Deserialize, Serialize};

use super::hours::{NightClock, NightSettings, DARK_MINUTES};
use super::set::RoomSet;
use crate::key_actions::KeyGesture;
use crate::rooms::Rooms;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NightBegins {
    #[default]
    WithTheHouse,
    ByItself(OwnNight),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnNight {
    pub key: Option<KeyAddress>,
    pub clock: Option<NightClock>,
    pub dark_minutes: Option<u8>,
    pub takes_along: RoomSet,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Scope {
    #[default]
    House,
    Room(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Hours {
    pub(super) clock: NightClock,
    pub(super) dark_minutes: u8,
    pub(super) rooms: RoomSet,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NightPlan {
    pub(super) rooms: RoomSet,
    pub(super) by_themselves: RoomSet,
    pub(super) quiet_minutes: u8,
    pub(super) hours: BTreeMap<Scope, Hours>,
}

impl NightBegins {
    #[must_use]
    pub const fn own(&self) -> Option<&OwnNight> {
        match self {
            Self::WithTheHouse => None,
            Self::ByItself(own) => Some(own),
        }
    }

    #[must_use]
    pub fn takes_along(&self) -> RoomSet {
        self.own().map_or_else(RoomSet::default, |own| own.takes_along)
    }

    pub(in crate::rooms) fn leave_behind(&mut self, room: u8) {
        if let Self::ByItself(own) = self {
            own.takes_along = own.takes_along.without(RoomSet::one(room));
        }
    }

    pub(in crate::rooms) fn check(&self) -> Result<(), String> {
        let Some(own) = self.own() else { return Ok(()) };
        let at = |field: &str| format!("night.{field}");
        if own.key.is_some_and(|key| KeyGesture::from_code(key.gesture).and_then(KeyGesture::button).is_none()) {
            return Err(at("key"));
        }
        if let Some(clock) = &own.clock {
            clock.check().map_err(|field| at(&format!("hours.{field}")))?;
        }
        let is_dark_long_enough = own.dark_minutes.is_none_or(|minutes| DARK_MINUTES.contains(&minutes));
        if is_dark_long_enough { Ok(()) } else { Err(at("dark_minutes")) }
    }
}

impl OwnNight {
    #[must_use]
    pub fn key_in_force(&self, room: u8, keys: &[(KeyAddress, KeyRoom)]) -> Option<KeyAddress> {
        self.key.filter(|chosen| keys.iter().any(|(key, led)| key == chosen && led.room_id == room))
    }
}

impl NightPlan {
    #[must_use]
    pub fn of(rooms: &Rooms) -> Self {
        let NightSettings { clock, dark_minutes, quiet_minutes, .. } = *rooms.night();
        let all: RoomSet = rooms.iter().map(|held| held.id).collect();
        let own = rooms.iter().filter_map(|held| Some((held.id, held.room.night.own()?)));
        let mut hours: BTreeMap<Scope, Hours> = own
            .map(|(id, own)| {
                let hours = Hours {
                    clock: own.clock.unwrap_or(clock),
                    dark_minutes: own.dark_minutes.unwrap_or(dark_minutes),
                    rooms: own.takes_along.or(RoomSet::one(id)),
                };
                (Scope::Room(id), hours)
            })
            .collect();
        let by_themselves = hours.keys().filter_map(|scope| scope.room()).collect();
        hours.insert(Scope::House, Hours { clock, dark_minutes, rooms: all });
        Self { rooms: all, by_themselves, quiet_minutes, hours }
    }

    pub(super) fn with_the_house(&self) -> RoomSet {
        self.rooms.without(self.by_themselves)
    }

    pub(super) fn taken_by(&self, room: u8) -> RoomSet {
        self.hours.get(&Scope::Room(room)).map_or_else(RoomSet::default, |hours| hours.rooms)
    }

    pub(super) fn taken_by_any(&self, rooms: RoomSet) -> RoomSet {
        rooms.iter().map(|room| self.taken_by(room)).fold(RoomSet::default(), RoomSet::or)
    }

    pub(super) fn leaders_of(&self, room: u8) -> RoomSet {
        self.by_themselves.iter().filter(|leader| *leader != room && self.taken_by(*leader).contains(room)).collect()
    }
}

impl From<Scope> for NightScope {
    fn from(scope: Scope) -> Self {
        scope.room().map_or(Self::House, Self::RoomAndItsOwn)
    }
}

impl Scope {
    pub(super) const fn room(self) -> Option<u8> {
        match self {
            Self::House => None,
            Self::Room(room) => Some(room),
        }
    }
}
