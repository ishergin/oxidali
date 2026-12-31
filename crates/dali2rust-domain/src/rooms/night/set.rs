use serde::{Deserialize, Serialize};

use crate::rooms::{is_a_room_id, FIRST_ROOM_ID, LAST_ROOM_ID};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSet(u32);

impl RoomSet {
    #[must_use]
    pub const fn from_mask(mask: u32) -> Self {
        Self(mask)
    }

    #[must_use]
    pub const fn mask(self) -> u32 {
        self.0
    }

    #[must_use]
    pub const fn one(room: u8) -> Self {
        if is_a_room_id(room) { Self(1 << (room - FIRST_ROOM_ID)) } else { Self(0) }
    }

    #[must_use]
    pub const fn contains(self, room: u8) -> bool {
        self.0 & Self::one(room).0 != 0
    }

    #[must_use]
    pub const fn contains_all(self, rooms: Self) -> bool {
        rooms.without(self).is_empty()
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = u8> {
        (FIRST_ROOM_ID..=LAST_ROOM_ID).filter(move |room| self.contains(*room))
    }
}

impl FromIterator<u8> for RoomSet {
    fn from_iter<I: IntoIterator<Item = u8>>(rooms: I) -> Self {
        rooms.into_iter().fold(Self::default(), |all, room| all.or(Self::one(room)))
    }
}
