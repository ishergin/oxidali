use dali2rust_platform::civil_time::{ring_forward, week_minute, DAYS_PER_WEEK, WEEK_MINUTES};
use dali2rust_rules_model::{Rule, Trigger, Weekday};

use crate::runtime::engine::eval::solar_minute;
use crate::runtime::engine::world::WorldSnapshot;

const MINUTES_PER_HOUR: u16 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Minutes {
    pub after: u32,
    pub count: u32,
}

impl Minutes {
    fn hold(self, minute: u32) -> bool {
        (1..=self.count).contains(&ring_forward(self.after, minute, WEEK_MINUTES))
    }
}

pub(super) fn passed(trigger: &Trigger, minutes: Minutes, world: &WorldSnapshot) -> bool {
    match trigger {
        Trigger::AtTime { time, days } => {
            let minute = u16::from(time.hour) * MINUTES_PER_HOUR + u16::from(time.minute);
            let mut wanted = Weekday::ALL.into_iter().filter(|day| days.contains(*day));
            wanted.any(|day| minutes.hold(week_minute(day.index(), minute)))
        }
        Trigger::AtSolar { event, offset_ms } => world.sun.as_ref().is_some_and(|sun| {
            let minute = solar_minute(sun, *event, *offset_ms);
            (0..DAYS_PER_WEEK).any(|day| minutes.hold(week_minute(day, minute)))
        }),
        _ => false,
    }
}

pub(crate) fn sun_is_missed(rules: &[Rule], world: &WorldSnapshot) -> bool {
    let by_the_sun = |trigger: &Trigger| matches!(trigger, Trigger::AtSolar { .. });
    world.sun.is_none() && rules.iter().any(|rule| rule.enabled && rule.triggers.iter().any(by_the_sun))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_hold_their_last_and_not_the_one_they_come_after() {
        let five = Minutes { after: 100, count: 5 };
        assert!(!five.hold(100));
        assert!(five.hold(101));
        assert!(five.hold(105));
        assert!(!five.hold(106));
        assert!(Minutes { after: WEEK_MINUTES - 2, count: 4 }.hold(1));
        assert!(!Minutes { after: 7, count: 0 }.hold(7));
    }
}
