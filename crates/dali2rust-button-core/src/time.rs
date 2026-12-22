pub type Micros = u32;

pub const MILLISECOND: Micros = 1_000;
pub const SECOND: Micros = 1_000_000;

const HALF_RANGE: Micros = 1 << 31;

#[must_use]
pub const fn reached(now: Micros, deadline: Micros) -> bool {
    now.wrapping_sub(deadline) < HALF_RANGE
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timer {
    at: Micros,
    running: bool,
}

impl Timer {
    pub const STOPPED: Self = Self { at: 0, running: false };

    #[must_use]
    pub const fn until(at: Micros) -> Self {
        Self { at, running: true }
    }

    #[must_use]
    pub const fn is_running(self) -> bool {
        self.running
    }

    #[must_use]
    pub const fn deadline(self) -> Micros {
        self.at
    }

    #[must_use]
    pub const fn expired(self, now: Micros) -> bool {
        self.running && reached(now, self.at)
    }

    pub fn take_expired(&mut self, now: Micros) -> bool {
        let expired = self.expired(now);
        if expired {
            self.running = false;
        }
        expired
    }

    pub fn stop(&mut self) {
        self.running = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deadline_is_reached_across_the_counter_wrap() {
        assert!(!reached(u32::MAX - 5, 10));
        assert!(reached(10, 10));
        assert!(reached(11, u32::MAX - 5));
    }

    #[test]
    fn an_expired_timer_reports_once() {
        let mut timer = Timer::until(100);
        assert!(!timer.take_expired(99));
        assert!(timer.take_expired(100));
        assert!(!timer.take_expired(101));
    }
}
