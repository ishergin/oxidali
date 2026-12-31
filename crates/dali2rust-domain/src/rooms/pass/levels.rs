use super::{Column, Light, LampSet, RoomLight, Row, Series, Sight, TimedCommand};
use crate::rooms::masters::{AsItWas, Unsure, Was};
use crate::rooms::RoomLamp;

// IEC 62386-102 §9.3
const STEPS_TO_THE_HALF: u8 = 25;
const DARKEST: u8 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Levels {
    pub lamps: Vec<(RoomLamp, u8)>,
    pub channels: Vec<(u8, u8)>,
}

impl Levels {
    #[must_use]
    pub fn halved(&self) -> Self {
        let half = |level: u8| level.saturating_sub(STEPS_TO_THE_HALF).max(DARKEST);
        let dimmed = self.lamps.iter().filter(|(_, level)| half(*level) < *level);
        Self { lamps: dimmed.map(|(lamp, level)| (*lamp, half(*level))).collect(), channels: Vec::new() }
    }

    #[must_use]
    pub fn of(&self, lamps: &LampSet) -> Self {
        Self { lamps: self.lamps.iter().filter(|(lamp, _)| lamps.contains(*lamp)).copied().collect(), channels: self.channels.clone() }
    }

    #[must_use]
    pub fn of_the_dark(mut self, sight: &Sight) -> Self {
        self.lamps.retain(|(lamp, _)| !sight.lit.contains(*lamp));
        self.channels.retain(|(number, _)| !sight.lit_channels.contains(number));
        self
    }

    #[must_use]
    pub fn or(mut self, others: Self) -> Self {
        let mine = self.lamp_set();
        self.lamps.extend(others.lamps.into_iter().filter(|(lamp, _)| !mine.contains(*lamp)));
        self.channels.extend(others.channels);
        self
    }

    #[must_use]
    pub fn lamp_set(&self) -> LampSet {
        self.lamps.iter().map(|(lamp, _)| *lamp).collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lamps.is_empty() && self.channels.is_empty()
    }
}

impl RoomLight {
    #[must_use]
    pub fn known_levels(&self, sight: &Sight, known: &[(RoomLamp, u8)], with_nightlights: bool) -> Levels {
        let lit = lit_lamps(self.rows_a_sensor_moves(with_nightlights), sight);
        Levels { lamps: known.iter().filter(|(lamp, _)| lit.contains(*lamp)).copied().collect(), channels: Vec::new() }
    }

    #[must_use]
    pub fn levels_by_the_table(&self, sight: &Sight, column: Column, with_nightlights: bool) -> Levels {
        self.levels_of_the_lit(sight, |row| row.level(column).or(row.usual), with_nightlights)
    }

    pub(in crate::rooms) fn levels_of_the_column(&self, sight: &Sight, column: Column) -> Levels {
        self.levels_of_the_lit(sight, |row| row.level(column), false)
    }

    fn levels_of_the_lit(&self, sight: &Sight, level_of: impl Fn(&Row) -> Option<u8>, with_nightlights: bool) -> Levels {
        let mut levels = Levels::default();
        for row in self.rows_a_sensor_moves(with_nightlights).filter(|row| row.light.is_lit(sight)) {
            let Some(level) = level_of(row) else { continue };
            match row.light {
                Light::Lamps { lamps, .. } => levels.lamps.extend(lamps.and(&sight.lit).iter().map(|lamp| (lamp, level))),
                Light::Channel(number) => levels.channels.push((number, level)),
            }
        }
        levels
    }

    pub(in crate::rooms) fn level_of(&self, lamp: RoomLamp, column: Column) -> Option<Option<u8>> {
        let its = self.rows.iter().find(|row| matches!(row.light, Light::Lamps { lamps, .. } if lamps.contains(lamp)));
        its.map(|row| row.level(column))
    }

    #[must_use]
    pub fn lit_at(&self, levels: &Levels) -> Vec<TimedCommand> {
        Self::rows_lit_at(self.rows.iter(), levels)
    }

    fn rows_lit_at<'a>(rows: impl Iterator<Item = &'a Row>, levels: &Levels) -> Vec<TimedCommand> {
        let mut series = Series::default();
        for row in rows {
            match row.light {
                Light::Lamps { lamps, .. } => tell(&mut series, (row, &lamps), &levels.of(&lamps).lamps),
                Light::Channel(number) => {
                    let told = levels.channels.iter().filter(|(channel, _)| *channel == number);
                    told.for_each(|(_, level)| series.now(row.light, Some(*level)));
                }
            }
        }
        series.commands
    }

    #[must_use]
    pub fn put_back(&self, was: &AsItWas, sight: &Sight, unsure: Unsure) -> Vec<TimedCommand> {
        let burns_from_the_dark = Sight { lit: was.dark_lamps().and(&sight.lit.or(&sight.unknown)), ..Sight::default() };
        let mut series = Series::default();
        let its_own = || self.rows.iter().filter(|row| !row.held_by.has_neighbours());
        for row in its_own() {
            match row.light {
                Light::Channel(number) if was.channel(number) == Some(Was::Dark) && row.light.may_be_lit(sight) => series.now(row.light, None),
                light if light.is_whole_lit(&burns_from_the_dark) => series.now(light, None),
                light => series.now(light.lit_part(&burns_from_the_dark), None),
            }
        }
        series.commands.extend(Self::rows_lit_at(its_own(), &was.of_a_room(self, unsure)));
        series.commands
    }
}

fn lit_lamps<'a>(rows: impl Iterator<Item = &'a Row>, sight: &Sight) -> LampSet {
    super::lamps_of(rows).and(&sight.lit)
}

fn tell(series: &mut Series, (row, lamps): (&Row, &LampSet), levels: &[(RoomLamp, u8)]) {
    let Some((_, first)) = levels.first() else { return };
    let is_one_level = levels.iter().all(|(_, level)| level == first);
    if is_one_level && lamps.iter().count() == levels.len() {
        return series.now(row.light, Some(*first));
    }
    for (lamp, level) in levels {
        series.now(Light::Lamps { lamps: LampSet::one(*lamp), whole: None }, Some(*level));
    }
}

#[cfg(test)]
mod tests;
