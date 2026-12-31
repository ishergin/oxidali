use super::{Column, LampSet, RoomLight, RoomTarget, Row, Series, Sight, TimedCommand};
use crate::rooms::lamps::own_lamp;
use crate::rooms::presence::Glow;
use crate::rooms::Brightness;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeldBy {
    #[default]
    ItsRoom,
    Neighbours,
    Both,
}

impl HeldBy {
    pub(super) const fn has_its_room(self) -> bool {
        matches!(self, Self::ItsRoom | Self::Both)
    }

    pub(super) const fn has_neighbours(self) -> bool {
        matches!(self, Self::Neighbours | Self::Both)
    }
}

impl RoomLight {
    #[must_use]
    pub fn held(mut self, by: impl Fn(RoomTarget) -> HeldBy) -> Self {
        self.rows.iter_mut().for_each(|row| row.held_by = by(row.target));
        self
    }

    #[must_use]
    pub fn that_its_room_leads(mut self) -> Self {
        self.rows.retain(|row| row.is_led_by_its_room);
        self
    }

    #[must_use]
    pub fn is_on(&self, column: Column, sight: &Sight) -> bool {
        let is_its_own = |row: &Row| row.held_by.has_its_room() && row.light.is_lit(sight);
        self.rows.iter().any(is_its_own) || self.has(column) && self.is_all_lit_in(column, sight)
    }

    #[must_use]
    pub fn lamps_of_neighbours(&self) -> LampSet {
        super::lamps_of(self.rows.iter().filter(|row| !row.held_by.has_its_room()))
    }

    #[must_use]
    pub fn lamps_of_the_row(&self, target: RoomTarget) -> LampSet {
        super::lamps_of(self.rows.iter().filter(|row| row.target == target))
    }

    #[must_use]
    pub fn glow_of(&self, target: RoomTarget, sight: &Sight) -> Glow {
        self.rows.iter().find(|row| row.target == target).map_or(Glow::Dark, |row| row.light.glow(sight))
    }

    #[must_use]
    pub fn glow_as_a_source(&self, sight: &Sight, is_nobody_sure: impl Fn(RoomTarget) -> bool) -> Glow {
        let mut all = self.clone();
        all.rows.retain(|row| row.is_led_by_its_room || !is_nobody_sure(row.target));
        let mut sure = all.clone();
        sure.rows.retain(|row| !is_nobody_sure(row.target));
        let (all, sure) = (all.glow(sight, true), sure.glow(sight, true));
        if all == sure { sure } else { Glow::Unknown }
    }

    #[must_use]
    pub fn is_the_row_among(&self, target: RoomTarget, targets: &[RoomTarget]) -> bool {
        let lamps = self.lamps_of_the_row(target);
        targets.iter().any(|one| *one == target || !lamps.and(&own_lamp(*one)).is_empty())
    }

    #[must_use]
    pub fn turned_on_by_a_sensor(&self, column: Column, sight: &Sight) -> Vec<TimedCommand> {
        self.lit_in(column, sight, |row| !row.held_by.has_neighbours())
    }

    fn rows_that_show_the_way(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| row.night.is_some() && !row.held_by.has_neighbours())
    }

    #[must_use]
    pub fn lit_to_show_the_way(&self, sight: &Sight) -> Vec<TimedCommand> {
        Self { rows: self.rows_that_show_the_way().cloned().collect(), off_order: self.off_order }.turned_on(Column::Night, sight)
    }

    #[must_use]
    pub fn nightlights_dark_yet(&self, sight: &Sight) -> Vec<RoomTarget> {
        self.rows_that_show_the_way().filter(|row| row.is_nightlight && !row.light.is_lit(sight)).map(|row| row.target).collect()
    }

    #[must_use]
    pub fn lit_alone(&self, target: RoomTarget, column: Column) -> Vec<TimedCommand> {
        self.told_alone(target, |row| row.level(column).map(Some))
    }

    #[must_use]
    pub fn out_alone(&self, target: RoomTarget) -> Vec<TimedCommand> {
        self.told_alone(target, |_| Some(None))
    }

    fn told_alone(&self, target: RoomTarget, level: impl Fn(&Row) -> Option<Option<Brightness>>) -> Vec<TimedCommand> {
        let mut series = Series::default();
        for row in self.rows.iter().filter(|row| row.target == target) {
            if let Some(level) = level(row) {
                series.now(row.light, level);
            }
        }
        series.commands
    }
}
