use crate::time::{reached, Micros, Timer, MILLISECOND, SECOND};
use crate::variables::Instance;

pub const RESOLUTION: u8 = 10;
pub const POSITION_MAX: u16 = (1 << RESOLUTION) - 1;
pub const POSITION_CENTRE: u16 = 1 << (RESOLUTION - 1);

const DEADTIME_UNIT: Micros = 50 * MILLISECOND;
const REPORT_UNIT: Micros = SECOND;
const AWAITED_AT_MOST: Micros = 100 * MILLISECOND;

pub const T_DEADTIME: usize = 0;
pub const T_REPORT: usize = 1;

const STEPS: [i8; 16] = [0, 1, -1, 0, -1, 0, 0, 1, 1, 0, 0, -1, 0, -1, 1, 0];

#[derive(Debug, Clone, Copy)]
pub struct Encoder {
    contacts: u8,
    sampled: bool,
    phase: i8,
    position: u16,
    changed: bool,
    moved_since_offered: bool,
    awaited: bool,
    awaited_anew: bool,
    deadtime: Timer,
    report: Timer,
}

impl Encoder {
    pub const NEW: Self = Self {
        contacts: 0,
        sampled: false,
        phase: 0,
        position: POSITION_CENTRE,
        changed: false,
        moved_since_offered: false,
        awaited: false,
        awaited_anew: false,
        deadtime: Timer::STOPPED,
        report: Timer::STOPPED,
    };

    #[must_use]
    pub const fn position(&self) -> u16 {
        self.position
    }

    pub fn recentre(&mut self) {
        self.position = POSITION_CENTRE;
        self.forget_the_move();
    }

    fn forget_the_move(&mut self) {
        self.changed = false;
        self.moved_since_offered = false;
        self.awaited = false;
        self.awaited_anew = false;
    }

    #[must_use]
    pub const fn is_awaited(&self) -> bool {
        self.awaited
    }

    pub fn await_the_report(&mut self, now: Micros) -> bool {
        let soon = !self.deadtime.is_running() || reached(now.wrapping_add(AWAITED_AT_MOST), self.deadtime.deadline());
        self.awaited = self.changed && soon;
        self.awaited_anew = self.awaited && self.moved_since_offered;
        self.awaited
    }

    pub fn pause(&mut self) {
        self.deadtime.stop();
        self.report.stop();
    }

    pub fn cancel(&mut self) {
        self.forget_the_move();
        self.phase = 0;
        self.sampled = false;
    }

    pub fn sample(&mut self, contacts: u8, per_detent: u8, reversed: bool) -> i8 {
        let contacts = contacts & 0b11;
        let step = STEPS[usize::from((self.contacts & 0b11) << 2 | contacts)];
        self.contacts = contacts;
        if !core::mem::replace(&mut self.sampled, true) {
            return 0;
        }
        self.phase += if reversed { -step } else { step };
        if self.phase.unsigned_abs() < per_detent {
            return 0;
        }
        let detent = self.phase.signum();
        self.phase = 0;
        self.turn(detent);
        detent
    }

    fn turn(&mut self, detent: i8) {
        let position = self.position.saturating_add_signed(i16::from(detent)).min(POSITION_MAX);
        let moved = position != self.position;
        self.changed |= moved;
        self.moved_since_offered |= moved;
        self.position = position;
    }

    pub fn offered(&mut self) -> u16 {
        self.moved_since_offered = false;
        self.awaited_anew = false;
        self.position
    }

    // IEC 62386-302 §9.5
    pub fn report_due(&mut self, now: Micros, config: &Instance) -> bool {
        self.deadtime.take_expired(now);
        if config.timers[T_REPORT] == 0 {
            self.report.stop();
        } else if !self.report.is_running() {
            self.report = Timer::until(now.wrapping_add(report_period(config)));
        }
        !self.deadtime.is_running() && (self.changed || self.report.expired(now))
    }

    pub fn reported(&mut self, now: Micros, config: &Instance) {
        self.changed = self.moved_since_offered;
        self.report.stop();
        let deadtime = deadtime(config);
        self.awaited = core::mem::take(&mut self.awaited_anew) && deadtime <= AWAITED_AT_MOST;
        if deadtime > 0 {
            self.deadtime = Timer::until(now.wrapping_add(deadtime));
        }
        if config.timers[T_REPORT] > 0 {
            self.report = Timer::until(now.wrapping_add(report_period(config)));
        }
    }
}

fn deadtime(config: &Instance) -> Micros {
    Micros::from(config.timers[T_DEADTIME]) * DEADTIME_UNIT
}

fn report_period(config: &Instance) -> Micros {
    (Micros::from(config.timers[T_REPORT]) * REPORT_UNIT).max(deadtime(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::variables::InstanceKind;

    const CLOCKWISE: [u8; 4] = [0b01, 0b11, 0b10, 0b00];

    fn started() -> Encoder {
        let mut encoder = Encoder::NEW;
        encoder.sample(0, 4, false);
        encoder
    }

    fn turn(encoder: &mut Encoder, detents: usize, clockwise: bool) {
        for _ in 0..detents {
            for index in 0..CLOCKWISE.len() {
                let contacts = if clockwise { CLOCKWISE[index] } else { CLOCKWISE[(6 - index) % 4] };
                encoder.sample(contacts, 4, false);
            }
        }
    }

    #[test]
    fn a_detent_moves_the_position_by_one_in_its_direction() {
        let mut encoder = started();
        turn(&mut encoder, 3, true);
        assert_eq!(encoder.position(), POSITION_CENTRE + 3);
        turn(&mut encoder, 5, false);
        assert_eq!(encoder.position(), POSITION_CENTRE - 2);
    }

    #[test]
    fn contact_bounce_cancels_out() {
        let mut encoder = started();
        for contacts in [0b01, 0b00, 0b01, 0b00, 0b01, 0b11, 0b01, 0b11, 0b10, 0b00] {
            encoder.sample(contacts, 4, false);
        }
        assert_eq!(encoder.position(), POSITION_CENTRE + 1);
    }

    #[test]
    fn the_position_stops_at_both_ends() {
        let mut encoder = started();
        turn(&mut encoder, 600, true);
        assert_eq!(encoder.position(), POSITION_MAX);
        turn(&mut encoder, 1_100, false);
        assert_eq!(encoder.position(), 0);
    }

    #[test]
    fn a_turn_against_the_end_reports_nothing() {
        let config = Instance::factory(InstanceKind::Encoder);
        let mut encoder = started();
        turn(&mut encoder, 600, true);
        encoder.offered();
        encoder.reported(0, &config);
        turn(&mut encoder, 3, true);
        assert!(!encoder.report_due(SECOND, &config));
    }

    #[test]
    fn the_deadtime_holds_back_and_then_releases_the_last_position() {
        let config = Instance::factory(InstanceKind::Encoder);
        let mut encoder = started();
        turn(&mut encoder, 1, true);
        assert!(encoder.report_due(0, &config));
        encoder.offered();
        encoder.reported(0, &config);
        turn(&mut encoder, 2, true);
        assert!(!encoder.report_due(99 * MILLISECOND, &config));
        assert!(encoder.report_due(100 * MILLISECOND, &config));
        assert_eq!(encoder.position(), POSITION_CENTRE + 3);
    }

    #[test]
    fn a_detent_during_the_report_is_reported_after_it() {
        let config = Instance::factory(InstanceKind::Encoder);
        let mut encoder = started();
        turn(&mut encoder, 1, true);
        assert_eq!(encoder.offered(), POSITION_CENTRE + 1);
        turn(&mut encoder, 1, true);
        encoder.reported(0, &config);
        assert!(encoder.report_due(100 * MILLISECOND, &config));
        assert_eq!(encoder.offered(), POSITION_CENTRE + 2);
        encoder.recentre();
        encoder.reported(100 * MILLISECOND, &config);
        assert!(!encoder.report_due(SECOND, &config));
    }

    #[test]
    fn the_report_timer_repeats_an_unchanged_position() {
        let mut config = Instance::factory(InstanceKind::Encoder);
        config.timers[T_REPORT] = 1;
        let mut encoder = started();
        assert!(!encoder.report_due(0, &config));
        assert!(encoder.report_due(SECOND, &config));
        encoder.reported(SECOND, &config);
        assert!(!encoder.report_due(2 * SECOND - 1, &config));
        assert!(encoder.report_due(2 * SECOND, &config));
    }
}
