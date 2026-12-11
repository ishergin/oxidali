pub const MINUTES_PER_DAY: u16 = 1_440;

pub const DAYS_PER_WEEK: u8 = 7;

pub const WEEK_MINUTES: u32 = DAYS_PER_WEEK as u32 * MINUTES_PER_DAY as u32;

#[must_use]
pub fn week_minute(weekday: u8, minute_of_day: u16) -> u32 {
    u32::from(weekday) * u32::from(MINUTES_PER_DAY) + u32::from(minute_of_day)
}

#[must_use]
pub fn minute_of_day_wrapping(minutes: i32) -> u16 {
    u16::try_from(minutes.rem_euclid(i32::from(MINUTES_PER_DAY))).unwrap_or(0)
}

#[must_use]
pub fn ring_forward(from: u32, to: u32, ring: u32) -> u32 {
    (to % ring + ring - from % ring) % ring
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingStep {
    Still,
    Forward(u32),
    Backward(u32),
}

#[must_use]
pub fn ring_step(previous: u32, now: u32, ring: u32) -> RingStep {
    let forward = ring_forward(previous, now, ring);
    let backward = ring_forward(now, previous, ring);
    if forward == 0 {
        RingStep::Still
    } else if forward <= backward {
        RingStep::Forward(forward)
    } else {
        RingStep::Backward(backward)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_wraps_from_sunday_night_to_monday() {
        let last = week_minute(DAYS_PER_WEEK - 1, MINUTES_PER_DAY - 1);
        assert_eq!(last, WEEK_MINUTES - 1);
        assert_eq!(ring_forward(last, 0, WEEK_MINUTES), 1);
        assert_eq!(ring_step(last, 0, WEEK_MINUTES), RingStep::Forward(1));
    }

    #[test]
    fn a_step_is_read_the_shorter_way_round() {
        assert_eq!(ring_step(604, 603, WEEK_MINUTES), RingStep::Backward(1));
        assert_eq!(ring_step(560, 580, WEEK_MINUTES), RingStep::Forward(20));
        assert_eq!(ring_step(7, 7, WEEK_MINUTES), RingStep::Still);
        assert_eq!(ring_step(365, 0, 366), RingStep::Forward(1), "a year day ring");
        assert_eq!(ring_step(0, WEEK_MINUTES / 2, WEEK_MINUTES), RingStep::Forward(WEEK_MINUTES / 2), "a tie reads forward");
    }

    #[test]
    fn a_minute_before_midnight_wraps_into_the_day() {
        assert_eq!(minute_of_day_wrapping(-10), MINUTES_PER_DAY - 10);
        assert_eq!(minute_of_day_wrapping(1_445), 5);
    }
}
