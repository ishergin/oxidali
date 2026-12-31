use core::ops::RangeInclusive;

use dali2rust_contracts::msg::{fnv1a32, ErrorCode, NightSettingsSetCommand};
use serde::{Deserialize, Serialize};

use crate::key_actions::MINUTES_PER_DAY;

pub const DARK_MINUTES: RangeInclusive<u8> = 1..=30;
pub const QUIET_MINUTES: RangeInclusive<u8> = 10..=240;

const DAY: u32 = MINUTES_PER_DAY as u32;
const DAYS_A_WEEK: u32 = 7;
const SATURDAY: u32 = 5;
const WEEKDAY_OF_DAY_ZERO: u32 = 3;
const MINUTES_AN_HOUR: u16 = 60;
const COMES_BACK_BEFORE: u16 = 4 * MINUTES_AN_HOUR;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NightClock {
    pub not_before: u16,
    pub at_latest: u16,
    pub until_weekday: u16,
    pub until_weekend: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NightSettings {
    pub clock: NightClock,
    pub dark_minutes: u8,
    pub quiet_minutes: u8,
    pub asks_lamps: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Evening {
    pub(super) starts: u32,
    pub(super) latest: u32,
    pub(super) comes_back_before: u32,
    pub(super) ends: u32,
}

impl Default for NightClock {
    fn default() -> Self {
        Self {
            not_before: 22 * MINUTES_AN_HOUR + 30,
            at_latest: MINUTES_AN_HOUR,
            until_weekday: 7 * MINUTES_AN_HOUR,
            until_weekend: 9 * MINUTES_AN_HOUR,
        }
    }
}

impl Default for NightSettings {
    fn default() -> Self {
        Self { clock: NightClock::default(), dark_minutes: 3, quiet_minutes: 60, asks_lamps: false }
    }
}

impl NightClock {
    pub fn check(&self) -> Result<(), &'static str> {
        let Self { not_before, at_latest, until_weekday, until_weekend } = *self;
        let named = [(not_before, "not_before"), (at_latest, "at_latest"), (until_weekday, "until_weekday"), (until_weekend, "until_weekend")];
        if let Some((_, name)) = named.into_iter().find(|(minute, _)| *minute >= MINUTES_PER_DAY) {
            return Err(name);
        }
        if until_weekday == not_before {
            return Err("until_weekday");
        }
        let is_the_next_day = |until: u16| until < not_before;
        if until_weekend == not_before || is_the_next_day(until_weekend) != is_the_next_day(until_weekday) {
            return Err("until_weekend");
        }
        let shortest = self.after_the_evening_starts(until_weekday).min(self.after_the_evening_starts(until_weekend));
        if self.after_the_evening_starts(at_latest) < shortest { Ok(()) } else { Err("at_latest") }
    }

    fn after_the_evening_starts(&self, minute: u16) -> u32 {
        (u32::from(minute) + DAY - u32::from(self.not_before)) % DAY
    }

    fn until_on(&self, day: u32) -> u32 {
        let is_weekend = (day + WEEKDAY_OF_DAY_ZERO) % DAYS_A_WEEK >= SATURDAY;
        day * DAY + u32::from(if is_weekend { self.until_weekend } else { self.until_weekday })
    }

    pub(super) fn next_until(&self, now: u32) -> u32 {
        let today = now / DAY;
        let until = self.until_on(today);
        if until > now { until } else { self.until_on(today + 1) }
    }

    fn evening_of(&self, day: u32) -> Evening {
        let starts = day * DAY + u32::from(self.not_before);
        Evening {
            starts,
            latest: starts + self.after_the_evening_starts(self.at_latest),
            comes_back_before: starts + self.after_the_evening_starts(COMES_BACK_BEFORE),
            ends: self.until_on(day + u32::from(self.until_weekday < self.not_before)),
        }
    }

    pub(super) fn evening_at(&self, now: u32) -> Option<Evening> {
        let today = now / DAY;
        let evenings = [Some(today), today.checked_sub(1)].into_iter().flatten().map(|day| self.evening_of(day));
        evenings.into_iter().find(|evening| evening.starts <= now && now < evening.ends)
    }

    pub(super) fn evening_ahead(&self, now: u32) -> Evening {
        let of_today = self.evening_of(now / DAY);
        let ahead = if of_today.starts > now { of_today } else { self.evening_of(now / DAY + 1) };
        self.evening_at(now).unwrap_or(ahead)
    }
}

impl From<&NightSettingsSetCommand> for NightSettings {
    fn from(told: &NightSettingsSetCommand) -> Self {
        let NightSettingsSetCommand { not_before, at_latest, until_weekday, until_weekend, .. } = *told;
        let clock = NightClock { not_before, at_latest, until_weekday, until_weekend };
        Self { clock, dark_minutes: told.dark_minutes, quiet_minutes: told.quiet_minutes, asks_lamps: told.asks_lamps }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NightRefusal {
    Field(&'static str),
    Stale,
}

impl NightRefusal {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Field(_) => "night_field_invalid",
            Self::Stale => "night_stale_revision",
        }
    }

    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::Field(_) => ErrorCode::InvalidValue,
            Self::Stale => ErrorCode::Conflict,
        }
    }
}

impl NightSettings {
    pub fn take_the_place_of(&self, held: &Self, seen: u32) -> Result<(), NightRefusal> {
        self.check().map_err(NightRefusal::Field)?;
        if seen == held.revision() { Ok(()) } else { Err(NightRefusal::Stale) }
    }

    #[must_use]
    pub fn revision(&self) -> u32 {
        fnv1a32(&postcard::to_allocvec(self).unwrap_or_default())
    }

    pub fn check(&self) -> Result<(), &'static str> {
        self.clock.check()?;
        if !DARK_MINUTES.contains(&self.dark_minutes) {
            return Err("dark_minutes");
        }
        if QUIET_MINUTES.contains(&self.quiet_minutes) { Ok(()) } else { Err("quiet_minutes") }
    }
}
