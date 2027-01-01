use crate::dali::types::DaliAddress;

use super::night::RoomSet;
use super::{level_said_of, Brightness, Column, Placement, RoomLamp, RoomLamps, RoomLight, Rooms, ScheduleSays};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchOn {
    pub adapter_id: u8,
    pub address: DaliAddress,
    pub states_color: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToldLight {
    pub adapter_id: u8,
    pub address: DaliAddress,
    pub told: ToldAs,
    pub at_mono_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToldAs {
    Lit,
    Dark,
    Moved,
    Scene(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReachedGear {
    pub short_address: u8,
    pub virtual_lamp: Option<u8>,
    pub is_lit: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnLight {
    pub short_address: u8,
    pub virtual_lamp: Option<u8>,
    pub level: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableLight {
    AsTold,
    Whole(u8),
    Each(Vec<OwnLight>),
}

pub trait TableLightReadPort: Send + Sync {
    fn light_of(&self, switch_on: SwitchOn, just_told: &[ToldLight]) -> TableLight;
    fn outside_the_rooms(&self, adapter_id: u8, address: DaliAddress) -> Option<Vec<ReachedGear>>;
    fn is_left_at(&self, level: u8, gear: (u8, DaliAddress), just_told: &[ToldLight]) -> bool;
}

pub struct NoTable;

impl TableLightReadPort for NoTable {
    fn light_of(&self, _switch_on: SwitchOn, _just_told: &[ToldLight]) -> TableLight {
        TableLight::AsTold
    }

    fn outside_the_rooms(&self, _adapter_id: u8, _address: DaliAddress) -> Option<Vec<ReachedGear>> {
        None
    }

    fn is_left_at(&self, _level: u8, _gear: (u8, DaliAddress), _just_told: &[ToldLight]) -> bool {
        true
    }
}

impl Rooms {
    #[must_use]
    pub fn left_outside(&self, lamps: &RoomLamps, adapter_id: u8, reached: &[ReachedGear]) -> Option<Vec<ReachedGear>> {
        let in_rooms = self.lamps_in_rooms(lamps);
        let is_outside = |gear: &&ReachedGear| !gear.virtual_lamp.is_some_and(|id| in_rooms.contains(RoomLamp { adapter_id, id }));
        let outside: Vec<ReachedGear> = reached.iter().filter(is_outside).copied().collect();
        (outside.len() < reached.len()).then_some(outside)
    }

    #[must_use]
    pub fn light_of(
        &self,
        (lamps, at_night, says): (&RoomLamps, RoomSet, &[ScheduleSays]),
        switch_on: SwitchOn,
        reached: &[ReachedGear],
    ) -> TableLight {
        let SwitchOn { adapter_id, states_color, .. } = switch_on;
        let placement = Placement::of(self, lamps);
        let column = |room| if at_night.contains(room) { Column::Night } else { Column::Usual };
        let of_a_room = self.iter().flat_map(|one| RoomLight::levels_in(column(one.id), &one.room, placement.lamps_of(one.id), lamps));
        let levels: Vec<(RoomLamp, Brightness)> = of_a_room.collect();
        let of_the_table = |id| {
            let (lamp, level) = levels.iter().find(|(lamp, _)| *lamp == RoomLamp { adapter_id, id })?;
            Some(level.when_said(level_said_of(says, *lamp)))
        };
        let own = |gear: &ReachedGear| OwnLight {
            short_address: gear.short_address,
            virtual_lamp: gear.virtual_lamp,
            level: gear.virtual_lamp.filter(|_| !gear.is_lit.unwrap_or(states_color)).and_then(of_the_table),
        };
        let each: Vec<OwnLight> = reached.iter().map(own).collect();
        let first = each.first().and_then(|one| one.level);
        if each.iter().any(|one| one.level != first) {
            return TableLight::Each(each);
        }
        first.map_or(TableLight::AsTold, TableLight::Whole)
    }
}

#[cfg(test)]
mod tests {
    use crate::rooms::together::ComesOnWith;
    use super::*;
    use crate::rooms::night::NightSettings;
    use crate::rooms::{AdapterLamps, HeldRoom, LampSet, Room, RoomRow, RoomTarget, FIRST_ROOM_ID};

    const HALL_GROUP: u8 = 3;
    const FIRST_SHORT: u8 = 20;
    const NO_LAMP_HERE: u8 = 60;

    fn row(target: RoomTarget, usual: Option<u8>) -> RoomRow {
        RoomRow { target, usual, night: Some(1), pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
    }

    const fn lamp(id: u8) -> RoomTarget {
        RoomTarget::Lamp { adapter_id: 0, id }
    }

    fn group(usual: u8) -> RoomRow {
        row(RoomTarget::Group { adapter_id: 0, id: HALL_GROUP }, Some(usual))
    }

    const fn dark(id: u8) -> ReachedGear {
        ReachedGear { short_address: FIRST_SHORT + id, virtual_lamp: Some(id), is_lit: Some(false) }
    }

    const fn lit(id: u8) -> ReachedGear {
        ReachedGear { is_lit: Some(true), ..dark(id) }
    }

    const fn unknown(id: u8) -> ReachedGear {
        ReachedGear { is_lit: None, ..dark(id) }
    }

    const fn switch_on(adapter_id: u8) -> SwitchOn {
        SwitchOn { adapter_id, address: DaliAddress::Group(HALL_GROUP), states_color: false }
    }

    fn light_on(told: SwitchOn, rows: Vec<RoomRow>, reached: &[ReachedGear]) -> TableLight {
        light_in((told, RoomSet::default()), rows, reached)
    }

    fn light_in((told, at_night): (SwitchOn, RoomSet), rows: Vec<RoomRow>, reached: &[ReachedGear]) -> TableLight {
        hall(rows).light_of((&two_adapters(), at_night, &[]), told, reached)
    }

    fn two_adapters() -> RoomLamps {
        let mut lamps = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        lamps.groups[usize::from(HALL_GROUP)] = 0b1110;
        RoomLamps { adapters: vec![lamps, lamps] }
    }

    fn hall(rows: Vec<RoomRow>) -> Rooms {
        let hall = HeldRoom { id: FIRST_ROOM_ID, room: Room { rows, ..Room::named("Hall") }, lamps: LampSet::default() };
        Rooms::from_held(vec![hall], NightSettings::default()).expect("a room")
    }

    fn by_hcl(target: RoomTarget, in_silence: u8) -> RoomRow {
        RoomRow { is_by_hcl: true, ..row(target, Some(in_silence)) }
    }

    fn says(id: u8, level: Option<u8>) -> ScheduleSays {
        let lamps = LampSet::one(RoomLamp { adapter_id: 0, id });
        ScheduleSays { schedule_id: format!("of lamp {id}"), is_enabled: true, lamps, held: LampSet::default(), level }
    }

    fn light(rows: Vec<RoomRow>, reached: &[ReachedGear]) -> TableLight {
        light_on(switch_on(0), rows, reached)
    }

    fn each(levels: &[(u8, Option<u8>)]) -> TableLight {
        let own = |(id, level): &(u8, Option<u8>)| OwnLight { short_address: FIRST_SHORT + id, virtual_lamp: Some(*id), level: *level };
        TableLight::Each(levels.iter().map(own).collect())
    }

    #[test]
    fn a_dark_lamp_takes_its_usual_cell_and_a_lit_one_keeps_its_level() {
        let hall = || vec![row(lamp(1), Some(100)), row(lamp(2), None)];
        assert_eq!(light(hall(), &[dark(1)]), TableLight::Whole(100));
        assert_eq!(light(hall(), &[lit(1)]), TableLight::AsTold);
        assert_eq!(light(hall(), &[dark(2)]), TableLight::AsTold, "the room does not light it");
        assert_eq!(light(hall(), &[dark(9)]), TableLight::AsTold, "no room has it");
        assert_eq!(light(hall(), &[]), TableLight::AsTold, "nothing known is reached");
        assert_eq!(light_on(switch_on(1), hall(), &[dark(1)]), TableLight::AsTold, "the lamp of another adapter is another lamp");
    }

    #[test]
    fn a_lamp_of_unknown_state_is_dark_unless_the_command_states_a_colour() {
        let hall = || vec![row(lamp(1), Some(100)), row(lamp(2), Some(100))];
        let with_a_colour = |reached: &[ReachedGear]| light_on(SwitchOn { states_color: true, ..switch_on(0) }, hall(), reached);
        assert_eq!(light(hall(), &[unknown(1)]), TableLight::Whole(100));
        assert_eq!(with_a_colour(&[dark(1)]), TableLight::Whole(100));
        assert_eq!(with_a_colour(&[unknown(1)]), TableLight::AsTold, "at that level already it would keep its old colour");
        assert_eq!(with_a_colour(&[unknown(1), dark(2)]), each(&[(1, None), (2, Some(100))]));
    }

    #[test]
    fn at_night_a_lamp_takes_its_night_cell_and_without_one_its_usual() {
        let night_cell = |night| RoomRow { night, ..row(lamp(1), Some(100)) };
        let at_night = |night, rooms: &[u8]| light_in((switch_on(0), rooms.iter().copied().collect()), vec![night_cell(night)], &[dark(1)]);
        assert_eq!(at_night(Some(3), &[FIRST_ROOM_ID]), TableLight::Whole(3));
        assert_eq!(at_night(None, &[FIRST_ROOM_ID]), TableLight::Whole(100));
        assert_eq!(at_night(Some(3), &[FIRST_ROOM_ID + 1]), TableLight::Whole(100), "the night of another room");
    }

    #[test]
    fn a_group_goes_whole_only_when_everything_it_reaches_takes_one_level() {
        assert_eq!(light(vec![group(80)], &[dark(1), dark(2), dark(3)]), TableLight::Whole(80));
        assert_eq!(light(vec![group(80)], &[dark(1), lit(2), dark(3)]), each(&[(1, Some(80)), (2, None), (3, Some(80))]));
        assert_eq!(light(vec![group(80)], &[dark(1), dark(9)]), each(&[(1, Some(80)), (9, None)]));
        let own = row(lamp(2), Some(40));
        assert_eq!(light(vec![group(80), own], &[dark(1), dark(2)]), each(&[(1, Some(80)), (2, Some(40))]));
    }

    #[test]
    fn a_dark_lamp_by_the_schedule_takes_its_number_and_in_silence_or_at_night_its_own() {
        let group = || hall(vec![by_hcl(RoomTarget::Group { adapter_id: 0, id: HALL_GROUP }, 80)]);
        let light = |at_night: RoomSet, says: &[ScheduleSays]| group().light_of((&two_adapters(), at_night, says), switch_on(0), &[dark(1), dark(2)]);
        let (by_day, at_night) = (RoomSet::default(), RoomSet::one(FIRST_ROOM_ID));
        assert_eq!(light(by_day, &[says(1, Some(60)), says(2, Some(60))]), TableLight::Whole(60));
        assert_eq!(light(by_day, &[says(1, Some(60)), says(2, None)]), each(&[(1, Some(60)), (2, Some(80))]));
        assert_eq!(light(at_night, &[says(1, Some(60)), says(2, Some(60))]), TableLight::Whole(1));
    }

    #[test]
    fn a_schedule_keeps_only_the_gear_no_room_has() {
        let nobody = ReachedGear { short_address: NO_LAMP_HERE, virtual_lamp: None, is_lit: None };
        let rooms = hall(vec![group(80), row(lamp(5), None)]);
        let left = |adapter_id, reached: &[ReachedGear]| rooms.left_outside(&two_adapters(), adapter_id, reached);
        assert_eq!(left(0, &[lit(1), dark(9), nobody]), Some(vec![dark(9), nobody]));
        assert_eq!(left(0, &[lit(1), dark(5)]), Some(Vec::new()), "a light the room only puts out is of the room too");
        assert_eq!(left(0, &[dark(9), nobody]), None, "no room is reached");
        assert_eq!(left(1, &[lit(1), dark(9)]), None, "the lamps of another adapter are other lamps");
        assert_eq!(left(0, &[]), None);
    }

    #[test]
    fn gear_that_is_no_lamp_is_reached_and_takes_no_level() {
        let nobody = ReachedGear { short_address: NO_LAMP_HERE, virtual_lamp: None, is_lit: Some(false) };
        let unnamed = OwnLight { short_address: NO_LAMP_HERE, virtual_lamp: None, level: None };
        let TableLight::Each(told) = light(vec![group(80)], &[dark(1), nobody]) else { panic!("one level does not fit both") };
        assert_eq!(told[1], unnamed);
        assert_eq!(light(vec![group(80)], &[nobody]), TableLight::AsTold);
    }
}
