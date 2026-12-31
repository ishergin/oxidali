use core::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_platform::clock::Clock;
use dali2rust_platform::wall_clock::{LocalCivilTime, TimeError, TimeSource, WallClock};

const MS_A_MINUTE: u64 = 60_000;
const MINUTES_A_DAY: u64 = 1_440;
const DAYS_A_WEEK: u64 = 7;
const WEEKDAY_OF_DAY_ZERO: u64 = 3;

pub struct StoppedClock {
    now_ms: u64,
}

impl StoppedClock {
    pub const fn at(now_ms: u64) -> Self {
        Self { now_ms }
    }
}

impl Clock for StoppedClock {
    fn monotonic_ms(&self) -> u64 {
        self.now_ms
    }
}

pub struct AdvancingClock {
    now_ms: AtomicU64,
    step_ms: u64,
}

impl AdvancingClock {
    pub const fn new(step_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(0),
            step_ms,
        }
    }
}

impl Clock for AdvancingClock {
    fn monotonic_ms(&self) -> u64 {
        self.now_ms.fetch_add(self.step_ms, Ordering::SeqCst)
    }
}

#[derive(Debug)]
pub struct SkippingClock {
    started: std::time::Instant,
    skipped_ms: AtomicU64,
}

impl Default for SkippingClock {
    fn default() -> Self {
        Self { started: std::time::Instant::now(), skipped_ms: AtomicU64::new(0) }
    }
}

impl SkippingClock {
    pub fn skip(&self, by: core::time::Duration) {
        self.skipped_ms.fetch_add(u64::try_from(by.as_millis()).unwrap_or(u64::MAX), Ordering::SeqCst);
    }
}

impl Clock for SkippingClock {
    fn monotonic_ms(&self) -> u64 {
        let real = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        real.saturating_add(self.skipped_ms.load(Ordering::SeqCst))
    }
}

pub struct SettableClock {
    now_ms: AtomicU64,
    ms_a_reading: AtomicU64,
}

impl SettableClock {
    pub const fn at(now_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(now_ms),
            ms_a_reading: AtomicU64::new(0),
        }
    }

    pub fn runs_on(&self, ms_a_reading: u64) {
        self.ms_a_reading.store(ms_a_reading, Ordering::SeqCst);
    }

    pub fn set(&self, now_ms: u64) {
        self.now_ms.store(now_ms, Ordering::SeqCst);
    }
}

impl Clock for SettableClock {
    fn monotonic_ms(&self) -> u64 {
        self.now_ms.fetch_add(self.ms_a_reading.load(Ordering::SeqCst), Ordering::SeqCst)
    }
}

pub struct WallFollowing<C: ?Sized> {
    clock: Arc<C>,
    zero_ms: Mutex<Option<u64>>,
}

impl<C: Clock + ?Sized> WallFollowing<C> {
    pub const fn of(clock: Arc<C>) -> Self {
        Self { clock, zero_ms: Mutex::new(None) }
    }

    pub fn says(&self, unix_minute: u32) {
        let now_ms = u64::from(unix_minute) * MS_A_MINUTE;
        *self.zero_ms.lock().expect("wall clock") = Some(now_ms - self.clock.monotonic_ms());
    }
}

impl<C: Clock + ?Sized> WallClock for WallFollowing<C> {
    fn now_ms(&self) -> Option<u64> {
        self.zero_ms.lock().expect("wall clock").map(|zero| zero + self.clock.monotonic_ms())
    }

    fn source(&self) -> TimeSource {
        if self.now_ms().is_some() { TimeSource::Manual } else { TimeSource::Unset }
    }

    fn set_manual_ms(&self, unix_ms: u64) -> Result<(), TimeError> {
        *self.zero_ms.lock().expect("wall clock") = Some(unix_ms - self.clock.monotonic_ms());
        Ok(())
    }

    fn timezone(&self) -> String {
        "UTC0".to_owned()
    }

    fn set_timezone(&self, _posix_tz: &str) -> Result<(), TimeError> {
        Err(TimeError::InvalidTimezone)
    }

    fn local(&self) -> Option<LocalCivilTime> {
        let minute = self.now_ms()? / MS_A_MINUTE;
        let (day, minutes_since_midnight) = (minute / MINUTES_A_DAY, (minute % MINUTES_A_DAY) as u16);
        let weekday = ((day + WEEKDAY_OF_DAY_ZERO) % DAYS_A_WEEK) as u8;
        Some(LocalCivilTime { minutes_since_midnight, weekday, year_day: 0, utc_offset_minutes: 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_clock_goes_with_the_clock_it_follows() {
        let clock = Arc::new(SettableClock::at(40));
        let wall = WallFollowing::of(Arc::clone(&clock));
        assert_eq!((wall.now_ms(), wall.source()), (None, TimeSource::Unset));
        wall.says(1);
        clock.set(40 + 2 * MS_A_MINUTE);
        assert_eq!(wall.now_ms(), Some(3 * MS_A_MINUTE));
        assert_eq!(wall.local().map(|local| (local.weekday, local.minutes_since_midnight)), Some((3, 3)));
    }

    #[test]
    fn a_settable_clock_reads_what_it_was_last_set_to() {
        let clock = SettableClock::at(40);
        assert_eq!(clock.monotonic_ms(), 40);
        clock.set(75);
        assert_eq!(clock.monotonic_ms(), 75);
    }
}
