use crate::frame::Reply;
use crate::time::{Micros, MILLISECOND};
use crate::variables::FeedbackVariables;

pub const FEATURE_FEEDBACK: u8 = 32;
const VISIBLE_WITH_BRIGHTNESS: u8 = 0x03;
const HALF_SECOND: Micros = 500 * MILLISECOND;
const DUTY_STEPS: Micros = 8;
const ENDLESS: u8 = 3;
const STEADY_DUTY: u8 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feedback {
    active: bool,
    since: Micros,
}

impl Feedback {
    pub const OFF: Self = Self { active: false, since: 0 };

    pub fn set(&mut self, active: bool, now: Micros) {
        self.active = active;
        self.since = now;
    }

    // IEC 62386-332 Table 2
    pub fn brightness(&mut self, now: Micros, config: &FeedbackVariables) -> u8 {
        if !self.active {
            return config.inactive_brightness;
        }
        let duty = config.timing & 0b111;
        let cycles = config.timing >> 6;
        if duty == STEADY_DUTY && cycles == ENDLESS {
            return config.active_brightness;
        }
        let period = (Micros::from(config.timing >> 3 & 0b111) + 1) * HALF_SECOND;
        if cycles == ENDLESS {
            while now.wrapping_sub(self.since) >= period {
                self.since = self.since.wrapping_add(period);
            }
        }
        let elapsed = now.wrapping_sub(self.since);
        if elapsed >= period * (Micros::from(cycles) + 1) {
            self.active = false;
            return config.inactive_brightness;
        }
        let lit = elapsed % period < period / DUTY_STEPS * (Micros::from(duty) + 1);
        if lit { config.active_brightness } else { config.inactive_brightness }
    }

    // IEC 62386-332 §11
    pub fn command(&mut self, opcode: u8, primary_group: u8, now: Micros) {
        match opcode {
            0x10 => self.set(true, now),
            0x11 => self.set(false, now),
            0x20..=0x3F => self.set(opcode - 0x20 == primary_group, now),
            _ => {}
        }
    }

    #[must_use]
    pub fn query(&self, opcode: u8, config: &FeedbackVariables) -> Reply {
        match opcode {
            0x4F => Reply::Byte(VISIBLE_WITH_BRIGHTNESS),
            0x4E => Reply::yes_if(self.active),
            0x4D => Reply::Byte(config.timing),
            0x4C => Reply::Byte(config.active_brightness),
            0x4A => Reply::Byte(config.inactive_brightness),
            _ => Reply::None,
        }
    }
}

pub fn configure(config: &mut FeedbackVariables, opcode: u8, value: u8) {
    match opcode {
        0x12 => config.timing = value,
        0x13 => config.active_brightness = value,
        0x15 => config.inactive_brightness = value,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_CYCLES_OF_A_SECOND_HALF_ON: u8 = 1 << 6 | 1 << 3 | 3;

    #[test]
    fn a_timed_feedback_follows_the_example_of_the_standard_and_stops() {
        let config = FeedbackVariables { timing: TWO_CYCLES_OF_A_SECOND_HALF_ON, ..FeedbackVariables::FACTORY };
        let mut feedback = Feedback::OFF;
        feedback.command(0x10, 0, 0);
        let lit: Vec<bool> =
            (0..10).map(|step| feedback.brightness(step * 250 * MILLISECOND, &config) > 0).collect();
        assert_eq!(lit, [true, true, false, false, true, true, false, false, false, false]);
        assert_eq!(feedback.query(0x4E, &config), Reply::None);
    }

    #[test]
    fn the_factory_timing_is_steady() {
        let mut feedback = Feedback::OFF;
        feedback.command(0x10, 0, 0);
        assert_eq!(feedback.brightness(1 << 30, &FeedbackVariables::FACTORY), 255);
    }

    #[test]
    fn select_lights_only_its_own_group() {
        let mut feedback = Feedback::OFF;
        feedback.command(0x23, 3, 0);
        assert_eq!(feedback.query(0x4E, &FeedbackVariables::FACTORY), Reply::Byte(0xFF));
        feedback.command(0x24, 3, 0);
        assert_eq!(feedback.query(0x4E, &FeedbackVariables::FACTORY), Reply::None);
    }
}
