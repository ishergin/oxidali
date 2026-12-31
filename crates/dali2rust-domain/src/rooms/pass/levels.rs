use super::{Column, Light, LampSet, RoomLight, Row, Series, Sight, TimedCommand};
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
        let lit = lit_lamps(self.rows_a_sensor_minds(with_nightlights), sight);
        Levels { lamps: known.iter().filter(|(lamp, _)| lit.contains(*lamp)).copied().collect(), channels: Vec::new() }
    }

    #[must_use]
    pub fn levels_by_the_table(&self, sight: &Sight, column: Column, with_nightlights: bool) -> Levels {
        let mut levels = Levels::default();
        for row in self.rows_a_sensor_minds(with_nightlights).filter(|row| row.light.is_lit(sight)) {
            let Some(level) = row.level(column).or(row.usual) else { continue };
            match row.light {
                Light::Lamps { lamps, .. } => levels.lamps.extend(lamps.and(&sight.lit).iter().map(|lamp| (lamp, level))),
                Light::Channel(number) => levels.channels.push((number, level)),
            }
        }
        levels
    }

    #[must_use]
    pub fn lit_at(&self, levels: &Levels) -> Vec<TimedCommand> {
        let mut series = Series::default();
        for row in &self.rows {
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
