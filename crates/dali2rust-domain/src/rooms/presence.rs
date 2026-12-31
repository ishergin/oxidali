use dali2rust_contracts::msg::SensorHeard;

use super::sensors::{BySensor, RoomSensor, RoomSensors};
use super::{Column, Levels};
use half_light::Dusk;

mod half_light;

const GUARD_MS: u64 = 3_000;
const QUIET_AT_MOST_MS: u64 = 5 * 60_000;
const ONCE_IN_MS: u64 = 60_000;
const OURS_FOR_MS: u64 = 30_000;
const A_MOMENT_LASTS_MS: u64 = 60_000;
const MS_IN_A_SECOND: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Somebody,
    StillSomebody,
    Nobody,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attendance {
    #[default]
    Unknown,
    Somebody,
    Nobody,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldLast {
    pub attendance: Attendance,
    pub said: Option<(SensorHeard, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Glow {
    Dark,
    #[default]
    Unknown,
    Lit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ours {
    lights: bool,
    until_ms: u64,
    goes_dark_first: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Presence {
    sensors: Vec<(RoomSensor, Attendance)>,
    does: BySensor,
    glow: Glow,
    column: Column,
    minds_nightlights: bool,
    no_one_since_ms: Option<u64>,
    empty_since_ms: Option<u64>,
    empty_in: Column,
    moment_ms: Option<u64>,
    quiet_since_ms: Option<u64>,
    is_by_hand: bool,
    counts_from_ms: u64,
    guarded_until_ms: u64,
    lights_again_at_ms: u64,
    goes_out_again_at_ms: u64,
    is_put_out_unseen: bool,
    ours: Option<Ours>,
    dusk: Option<Dusk>,
}

impl Ours {
    const fn dark(now_ms: u64) -> Self {
        Self { lights: false, until_ms: now_ms + OURS_FOR_MS, goes_dark_first: false }
    }
}

impl Presence {
    #[must_use]
    pub fn new(sensing: &RoomSensors, now_ms: u64) -> Self {
        Self {
            sensors: sensing.sensors.iter().map(|sensor| (sensor.clone(), Attendance::Unknown)).collect(),
            does: sensing.does,
            is_by_hand: true,
            counts_from_ms: now_ms,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn following(mut self, sensing: &RoomSensors, now_ms: u64) -> Self {
        let is_the_same = self.sensors.iter().map(|(sensor, _)| sensor).eq(&sensing.sensors);
        if is_the_same {
            (self.does, self.counts_from_ms) = (sensing.does, now_ms);
            return self;
        }
        let Self { glow, column, minds_nightlights, ours, .. } = self;
        let mut anew = Self { glow, column, minds_nightlights, ours, ..Self::new(sensing, now_ms) };
        anew.knows(&self.sensors, now_ms);
        anew
    }

    pub fn knows(&mut self, told: &[(RoomSensor, Attendance)], now_ms: u64) {
        for (sensor, attendance) in self.sensors.iter_mut().filter(|(_, attendance)| *attendance == Attendance::Unknown) {
            *attendance = told.iter().find(|(one, _)| one == sensor).map_or(Attendance::Unknown, |(_, state)| *state);
        }
        self.count_the_people(now_ms);
    }

    #[must_use]
    pub fn sensors(&self) -> &[(RoomSensor, Attendance)] {
        &self.sensors
    }

    #[must_use]
    pub fn listens_to(&self, sensor: &RoomSensor) -> bool {
        self.sensors.iter().any(|(one, _)| one == sensor)
    }

    fn people(&self) -> impl Iterator<Item = Attendance> + '_ {
        self.sensors.iter().map(|(sensor, attendance)| match attendance {
            Attendance::Somebody if !sensor.tells_nobody() => Attendance::Nobody,
            told => *told,
        })
    }

    #[must_use]
    pub const fn is_lit(&self) -> bool {
        matches!(self.glow, Glow::Lit)
    }

    #[must_use]
    pub const fn minds_nightlights(&self) -> bool {
        self.minds_nightlights
    }

    pub fn takes_over(&mut self, now_ms: u64) {
        (self.ours, self.quiet_since_ms, self.dusk) = (None, None, None);
        self.counts_from_ms = now_ms;
        self.is_by_hand = self.glow != Glow::Dark;
        self.quiet_if_it_is_dark_with_people(now_ms);
    }

    pub fn hears(&mut self, sensor: &RoomSensor, heard: Heard, now_ms: u64) -> bool {
        self.ends_the_quiet_in_time(now_ms);
        if heard != Heard::Nobody && !sensor.tells_nobody() {
            self.moment_ms = Some(now_ms);
        }
        self.learns(sensor, heard, now_ms) && heard == Heard::Somebody
    }

    pub fn was_told_before(&mut self, sensor: &RoomSensor, heard: Heard, now_ms: u64) {
        let had_people = self.is_somebody_there(now_ms);
        self.learns(sensor, heard, now_ms);
        if !had_people {
            self.quiet_if_it_is_dark_with_people(now_ms);
        }
    }

    pub fn loses(&mut self, is_lost: impl Fn(&RoomSensor) -> bool, now_ms: u64) {
        for (_, attendance) in self.sensors.iter_mut().filter(|(sensor, _)| is_lost(sensor)) {
            *attendance = Attendance::Unknown;
        }
        self.count_the_people(now_ms);
    }

    fn learns(&mut self, sensor: &RoomSensor, heard: Heard, now_ms: u64) -> bool {
        let Some((_, attendance)) = self.sensors.iter_mut().find(|(one, _)| one == sensor) else { return false };
        *attendance = if heard == Heard::Nobody { Attendance::Nobody } else { Attendance::Somebody };
        if !sensor.tells_nobody() {
            (self.no_one_since_ms, self.empty_since_ms) = (None, None);
        }
        self.count_the_people(now_ms);
        true
    }

    fn count_the_people(&mut self, now_ms: u64) {
        let has = |wanted| self.people().any(|attendance| attendance == wanted);
        let is_silent = has(Attendance::Nobody) && !has(Attendance::Somebody);
        let is_empty = is_silent && !has(Attendance::Unknown);
        if is_empty && self.empty_since_ms.is_none() {
            self.empty_in = self.column;
        }
        self.no_one_since_ms = is_silent.then(|| self.no_one_since_ms.unwrap_or(now_ms));
        self.empty_since_ms = is_empty.then(|| self.empty_since_ms.unwrap_or(now_ms));
    }

    fn quiet_if_it_is_dark_with_people(&mut self, now_ms: u64) {
        if self.is_somebody_there(now_ms) && self.glow != Glow::Lit {
            self.quiet_since_ms = Some(now_ms);
        }
    }

    fn ends_the_quiet_in_time(&mut self, now_ms: u64) {
        let ends_at_ms = self.quiet_since_ms.zip(self.no_one_since_ms).map(|(put_out, no_one)| {
            put_out.max(no_one) + self.hold_ms(self.empty_in).min(QUIET_AT_MOST_MS)
        });
        if ends_at_ms.is_some_and(|at_ms| at_ms <= now_ms) {
            self.quiet_since_ms = None;
        }
    }

    pub fn sees(&mut self, (glow, column): (Glow, Column), now_ms: u64) {
        let before = std::mem::replace(&mut self.glow, glow);
        if before != glow {
            self.finds_why(before, now_ms);
        }
        if std::mem::replace(&mut self.column, column) != column {
            self.quiet_if_it_is_dark_with_people(now_ms);
        }
    }

    fn is_our_dark_on_the_way(&self, now_ms: u64) -> bool {
        self.ours.is_some_and(|ours| !ours.lights && ours.until_ms > now_ms)
    }

    fn passes_our_dark(&mut self, now_ms: u64) -> bool {
        self.ours.as_mut().is_some_and(|ours| std::mem::take(&mut ours.goes_dark_first) && ours.until_ms > now_ms)
    }

    fn finds_why(&mut self, before: Glow, now_ms: u64) {
        if before == Glow::Lit && self.passes_our_dark(now_ms) {
            return;
        }
        let is_lit = self.glow == Glow::Lit;
        let is_told = |ours: &mut Ours| ours.until_ms <= now_ms || ours.lights == is_lit;
        let is_ours = self.ours.take_if(is_told).is_some_and(|ours| ours.until_ms > now_ms);
        match (before, self.glow) {
            (Glow::Dark, Glow::Lit) if !is_ours => self.is_touched(now_ms),
            (Glow::Lit, Glow::Dark | Glow::Unknown) if !is_ours => self.is_put_out(now_ms),
            (Glow::Unknown, Glow::Dark) if !is_ours && self.ours.is_none() => self.quiet_if_it_is_dark_with_people(now_ms),
            _ => {}
        }
        match self.glow {
            Glow::Dark => (self.is_by_hand, self.minds_nightlights) = (false, false),
            Glow::Lit => self.is_put_out_unseen = false,
            Glow::Unknown => {}
        }
    }

    pub fn is_touched(&mut self, now_ms: u64) {
        (self.quiet_since_ms, self.ours, self.dusk) = (None, None, None);
        self.is_by_hand = true;
        self.counts_from_ms = now_ms;
        (self.guarded_until_ms, self.goes_out_again_at_ms, self.is_put_out_unseen) = (0, 0, false);
    }

    pub fn is_put_out(&mut self, now_ms: u64) {
        (self.quiet_since_ms, self.ours, self.dusk) = (Some(now_ms), None, None);
        (self.guarded_until_ms, self.minds_nightlights) = (0, false);
    }

    pub fn is_put_out_with_the_house(&mut self, now_ms: u64) {
        if self.is_somebody_there(now_ms) {
            self.is_put_out(now_ms);
        }
        (self.lights_again_at_ms, self.dusk) = (0, None);
        self.ours = Some(Ours::dark(now_ms));
    }

    #[must_use]
    pub const fn may_light(&self, now_ms: u64) -> bool {
        self.quiet_since_ms.is_none() && now_ms >= self.lights_again_at_ms
    }

    pub fn lights(&mut self, fade_ms: u32, with_nightlights: bool, now_ms: u64) {
        (self.is_by_hand, self.minds_nightlights) = (false, with_nightlights);
        self.is_lit_again(fade_ms, now_ms);
    }

    pub fn is_lit_again(&mut self, fade_ms: u32, now_ms: u64) {
        self.counts_from_ms = now_ms;
        self.guarded_until_ms = now_ms + u64::from(fade_ms) + GUARD_MS;
        self.lights_again_at_ms = now_ms + ONCE_IN_MS;
        (self.is_put_out_unseen, self.dusk) = (false, None);
        let goes_dark_first = self.is_lit() && self.is_our_dark_on_the_way(now_ms);
        self.ours = Some(Ours { lights: true, until_ms: now_ms + OURS_FOR_MS, goes_dark_first });
    }

    #[must_use]
    pub const fn guards_the_light(&self, now_ms: u64) -> bool {
        now_ms < self.guarded_until_ms
    }

    #[must_use]
    pub fn goes_out_at_ms(&self) -> Option<u64> {
        let may_glow = self.glow == Glow::Lit || self.glow == Glow::Unknown && !self.is_put_out_unseen;
        let column = if self.is_by_hand { Column::Usual } else { self.empty_in };
        let counts_from_ms = self.empty_since_ms.filter(|_| may_glow)?.max(self.counts_from_ms);
        if let Some(of_the_half_light) = self.dusk.as_ref().and_then(Dusk::goes_out_at_ms) {
            return of_the_half_light;
        }
        Some((counts_from_ms + self.hold_ms(column)).max(self.goes_out_again_at_ms))
    }

    pub fn goes_out(&mut self, burnt: Levels, now_ms: u64) {
        self.is_dark_from(now_ms, burnt);
        self.is_put_out_unseen = true;
        self.goes_out_again_at_ms = now_ms + ONCE_IN_MS;
        self.lights_again_at_ms = 0;
        self.ours = Some(Ours::dark(now_ms));
    }

    fn hold_ms(&self, column: Column) -> u64 {
        let hold_s = match column {
            Column::Usual => self.does.usual_hold_s,
            Column::Night => self.does.night_hold_s,
        };
        u64::from(hold_s) * MS_IN_A_SECOND
    }
}

#[cfg(test)]
mod tests;
