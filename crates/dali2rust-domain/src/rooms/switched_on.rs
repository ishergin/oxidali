use dali2rust_contracts::msg::DaliSetTargetStateCommand;

use super::{LampSet, Placement, RoomLamp, RoomLamps, RoomLight, Rooms};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableLight {
    AsTold,
    Whole(u8),
    Each(Vec<(RoomLamp, u8)>),
}

pub trait TableLightReadPort: Send + Sync {
    fn light_of(&self, command: &DaliSetTargetStateCommand) -> TableLight;
}

pub struct NoTable;

impl TableLightReadPort for NoTable {
    fn light_of(&self, _command: &DaliSetTargetStateCommand) -> TableLight {
        TableLight::AsTold
    }
}

impl Rooms {
    #[must_use]
    pub fn light_of(&self, lamps: &RoomLamps, reached: &LampSet, lit: &LampSet) -> TableLight {
        let placement = Placement::of(self, lamps);
        let of_a_room = self.iter().flat_map(|one| RoomLight::usual_levels(&one.room, placement.lamps_of(one.id), lamps));
        let dark = reached.without(lit);
        let levels: Vec<(RoomLamp, u8)> = of_a_room.filter(|(lamp, _)| dark.contains(*lamp)).collect();
        let Some((_, first)) = levels.first().copied() else { return TableLight::AsTold };
        let is_whole = levels.len() == reached.iter().count() && levels.iter().all(|(_, level)| *level == first);
        if is_whole { TableLight::Whole(first) } else { TableLight::Each(levels) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms::{AdapterLamps, HeldRoom, Room, RoomRow, RoomTarget, FIRST_ROOM_ID};

    const HALL_GROUP: u8 = 3;

    fn row(target: RoomTarget, usual: Option<u8>) -> RoomRow {
        RoomRow { target, usual, night: Some(1), pause_ms: None }
    }

    const fn lamp(id: u8) -> RoomTarget {
        RoomTarget::Lamp { adapter_id: 0, id }
    }

    fn set(ids: &[u8]) -> LampSet {
        ids.iter().map(|id| RoomLamp { adapter_id: 0, id: *id }).collect()
    }

    fn light(rows: Vec<RoomRow>, reached: &[u8], lit: &[u8]) -> TableLight {
        let mut lamps = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        lamps.groups[usize::from(HALL_GROUP)] = 0b1110;
        let hall = HeldRoom { id: FIRST_ROOM_ID, room: Room { rows, ..Room::named("Hall") }, lamps: LampSet::default() };
        let rooms = Rooms::from_held(vec![hall]).expect("a room");
        rooms.light_of(&RoomLamps { adapters: vec![lamps] }, &set(reached), &set(lit))
    }

    fn each(levels: &[(u8, u8)]) -> TableLight {
        TableLight::Each(levels.iter().map(|(id, level)| (RoomLamp { adapter_id: 0, id: *id }, *level)).collect())
    }

    #[test]
    fn a_dark_lamp_takes_its_usual_cell_and_a_lit_one_keeps_its_level() {
        let hall = || vec![row(lamp(1), Some(100)), row(lamp(2), None)];
        assert_eq!(light(hall(), &[1], &[]), TableLight::Whole(100));
        assert_eq!(light(hall(), &[1], &[1]), TableLight::AsTold);
        assert_eq!(light(hall(), &[2], &[]), TableLight::AsTold, "the room does not light it");
        assert_eq!(light(hall(), &[9], &[]), TableLight::AsTold, "no room has it");
    }

    #[test]
    fn a_group_goes_whole_only_when_every_lamp_of_it_takes_one_level() {
        let group = || row(RoomTarget::Group { adapter_id: 0, id: HALL_GROUP }, Some(80));
        assert_eq!(light(vec![group()], &[1, 2, 3], &[]), TableLight::Whole(80));
        assert_eq!(light(vec![group()], &[1, 2, 3], &[2]), each(&[(1, 80), (3, 80)]));
        assert_eq!(light(vec![group()], &[1, 2, 3, 9], &[]), each(&[(1, 80), (2, 80), (3, 80)]));
        let own = row(lamp(2), Some(40));
        assert_eq!(light(vec![group(), own], &[1, 2, 3], &[]), each(&[(1, 80), (3, 80), (2, 40)]));
    }
}
