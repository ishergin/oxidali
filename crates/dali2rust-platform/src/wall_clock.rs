#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSource {
    Unset,
    Manual,
    Sntp,
}

impl TimeSource {
    pub const fn as_str(&self) -> &'static str {
        match self {
            TimeSource::Unset => "unset",
            TimeSource::Manual => "manual",
            TimeSource::Sntp => "sntp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalCivilTime {
    pub minutes_since_midnight: u16,
    pub weekday: u8,
    pub year_day: u16,
    pub utc_offset_minutes: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeError {
    NotPlausible,
    InvalidTimezone,
}

pub const MAX_TIMEZONE_BYTES: usize = 64;

#[must_use]
pub fn is_a_timezone(posix_tz: &str) -> bool {
    !posix_tz.is_empty() && posix_tz.len() <= MAX_TIMEZONE_BYTES && !posix_tz.contains('\0')
}

pub trait WallClock: Send + Sync {
    fn now_ms(&self) -> Option<u64>;

    fn source(&self) -> TimeSource;

    fn set_manual_ms(&self, unix_ms: u64) -> Result<(), TimeError>;

    fn timezone(&self) -> String;

    fn set_timezone(&self, posix_tz: &str) -> Result<(), TimeError>;

    fn local(&self) -> Option<LocalCivilTime>;
}

const MS_A_MINUTE: u64 = 60_000;

pub fn local_minute(clock: &dyn WallClock) -> Option<u32> {
    let utc = i64::try_from(clock.now_ms()? / MS_A_MINUTE).ok()?;
    u32::try_from(utc + i64::from(clock.local()?.utc_offset_minutes)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON_MS: u64 = 12 * 60 * MS_A_MINUTE;

    struct Reading {
        now_ms: Option<u64>,
        utc_offset_minutes: i16,
    }

    impl WallClock for Reading {
        fn now_ms(&self) -> Option<u64> {
            self.now_ms
        }

        fn source(&self) -> TimeSource {
            TimeSource::Unset
        }

        fn set_manual_ms(&self, _unix_ms: u64) -> Result<(), TimeError> {
            Err(TimeError::NotPlausible)
        }

        fn timezone(&self) -> String {
            String::new()
        }

        fn set_timezone(&self, _posix_tz: &str) -> Result<(), TimeError> {
            Err(TimeError::InvalidTimezone)
        }

        fn local(&self) -> Option<LocalCivilTime> {
            let utc_offset_minutes = self.utc_offset_minutes;
            self.now_ms.map(|_| LocalCivilTime { minutes_since_midnight: 0, weekday: 0, year_day: 1, utc_offset_minutes })
        }
    }

    #[test]
    fn a_local_minute_counts_the_whole_days_of_the_place() {
        for (utc_offset_minutes, minute) in [(0, 720), (180, 900), (-300, 420), (330, 1050)] {
            assert_eq!(local_minute(&Reading { now_ms: Some(NOON_MS), utc_offset_minutes }), Some(minute));
        }
        assert_eq!(local_minute(&Reading { now_ms: None, utc_offset_minutes: 180 }), None);
        assert_eq!(local_minute(&Reading { now_ms: Some(0), utc_offset_minutes: -300 }), None, "before the first day");
    }
}
