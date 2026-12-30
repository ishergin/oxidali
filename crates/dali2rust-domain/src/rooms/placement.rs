use super::lamps::{grouped_lamps, own_lamps};
use super::{HeldRoom, LampSet, RoomLamp, RoomLamps, RoomRow, Rooms};

pub struct Placement<'a> {
    lamps: &'a RoomLamps,
    held: Vec<(u8, LampSet)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowMarks {
    pub missing: bool,
    pub elsewhere: Vec<(RoomLamp, u8)>,
}

impl<'a> Placement<'a> {
    #[must_use]
    pub fn of(rooms: &Rooms, lamps: &'a RoomLamps) -> Self {
        let held: Vec<_> = rooms.iter().map(|one| (one.id, own_lamps(&one.room.rows))).collect();
        let grouped: Vec<_> = rooms.iter().map(|one| grouped_lamps(&one.room.rows, lamps)).collect();
        let remembered = |one: &HeldRoom, group: LampSet| group.and(&one.lamps);
        Self { lamps, held }
            .taking(rooms.iter().zip(&grouped).map(|(one, group)| remembered(one, *group)))
            .taking(grouped.iter().copied())
    }

    fn taking(mut self, asked: impl Iterator<Item = LampSet>) -> Self {
        let mut claimed = self.held.iter().fold(LampSet::default(), |all, (_, held)| all.or(held));
        for ((_, held), asked) in self.held.iter_mut().zip(asked) {
            let free = asked.without(&claimed);
            claimed = claimed.or(&free);
            *held = held.or(&free);
        }
        self
    }

    #[must_use]
    pub fn room_of(&self, lamp: RoomLamp) -> Option<u8> {
        self.held.iter().find(|(_, held)| held.contains(lamp)).map(|(id, _)| *id)
    }

    #[must_use]
    pub fn lamps_of(&self, room: u8) -> LampSet {
        self.held.iter().find(|(id, _)| *id == room).map_or_else(LampSet::default, |(_, held)| *held)
    }

    pub(super) fn first_elsewhere(&self, room: u8, row: &RoomRow) -> Option<(RoomLamp, u8)> {
        self.elsewhere(room, row).first().copied()
    }

    fn elsewhere(&self, room: u8, row: &RoomRow) -> Vec<(RoomLamp, u8)> {
        let lit = self.lamps.lit_by(row.target).without(&self.lamps_of(room));
        lit.iter().filter_map(|lamp| self.room_of(lamp).map(|at| (lamp, at))).collect()
    }

    #[must_use]
    pub fn marks(&self, room: u8, row: &RoomRow) -> RowMarks {
        RowMarks { missing: !self.lamps.knows(row.target), elsewhere: self.elsewhere(room, row) }
    }
}
