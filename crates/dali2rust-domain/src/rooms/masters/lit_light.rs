use crate::rooms::night::RoomSet;
use crate::rooms::{Brightness, Column, LampSet, RoomLamp, RoomLamps, RoomLight, RoomTarget, Rooms};

pub type LitLight = (RoomTarget, Option<Brightness>);

impl Rooms {
    #[must_use]
    pub fn lit_by_the_table(&self, target: RoomTarget, (lamps, at_night): (&RoomLamps, RoomSet)) -> Vec<LitLight> {
        let column = |room: u8| if at_night.contains(room) { Column::Night } else { Column::Usual };
        let reached = lamps.lit_by(target);
        if reached.is_empty() {
            let level = self.row_of(target).map(|(room, row)| row.brightness(column(room)));
            return level.map_or_else(|| vec![(target, None)], |level| level.map(|level| (target, Some(level))).into_iter().collect());
        }
        let every = RoomLight::of_every_room(self, lamps);
        let of_a_room = |lamp| every.iter().find_map(|(room, light)| light.level_of(lamp, column(*room)));
        as_one_or_each(target, &reached, |lamp| of_a_room(lamp).map_or(Some(None), |level| level.map(Some)))
    }
}

pub(super) fn as_one_or_each(target: RoomTarget, lamps: &LampSet, lit: impl Fn(RoomLamp) -> Option<Option<Brightness>>) -> Vec<LitLight> {
    let each: Vec<(RoomLamp, Option<Option<Brightness>>)> = lamps.iter().map(|lamp| (lamp, lit(lamp))).collect();
    match each.first() {
        Some((_, Some(level))) if each.iter().all(|(_, other)| *other == Some(*level)) => vec![(target, *level)],
        _ => each.into_iter().filter_map(|(lamp, level)| level.map(|level| (RoomTarget::from(lamp), level))).collect(),
    }
}
