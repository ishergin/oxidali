use std::sync::Arc;

use dali2rust_contracts::msg::{HclLevelMode, HclTargetScope};
use dali2rust_domain::registry::{GroupReadPort, HclScheduleView, HclSchedulerReadPort};
use dali2rust_domain::rooms::{LampSet, ScheduleSays, SchedulesSayReadPort};
use dali2rust_platform::civil_time::{DAYS_PER_WEEK, MINUTES_PER_DAY};
use dali2rust_platform::small_sort::insertion_sort_by;
use dali2rust_platform::wall_clock::{LocalCivilTime, WallClock};

use super::overrides::{driven_dimensions, member_lamps};
use super::plan::{expand_target, TargetKey};
use super::scheduler_worker::{desired_state, lock_ledger, runs_today, SharedOverrideLedger};

const LAST_DAY_OF_A_YEAR: u16 = 365;
const EVERY_LAMP: u64 = u64::MAX;

pub struct SchedulesSay {
    schedules: Arc<dyn HclSchedulerReadPort>,
    overrides: SharedOverrideLedger,
    clock: Arc<dyn WallClock>,
}

impl SchedulesSay {
    #[must_use]
    pub fn new(schedules: Arc<dyn HclSchedulerReadPort>, overrides: SharedOverrideLedger, clock: Arc<dyn WallClock>) -> Self {
        Self { schedules, overrides, clock }
    }

    fn says(&self, schedule: HclScheduleView, at: Option<LocalCivilTime>) -> ScheduleSays {
        let port = self.schedules.as_ref();
        let held = lock_ledger(&self.overrides).held_by_word(&schedule.schedule_id);
        ScheduleSays {
            lamps: all_of(schedule.targets.iter().flat_map(expand_target).map(|target| led_lamps(port, target))),
            held: all_of(held.into_iter().map(|(adapter, causes)| LampSet::of_adapter(adapter, causes.lamps_covered(port, adapter)))),
            level: at.filter(|_| schedule.enabled).and_then(|at| level_said_at(&schedule, at)),
            is_enabled: schedule.enabled,
            schedule_id: schedule.schedule_id,
        }
    }
}

impl SchedulesSayReadPort for SchedulesSay {
    fn schedules_say(&self, minutes_ago: u16) -> Vec<ScheduleSays> {
        let mut schedules = self.schedules.list_hcl_schedule_views();
        schedules.retain(|schedule| driven_dimensions(&schedule.points).level);
        insertion_sort_by(&mut schedules, |a, b| a.schedule_id > b.schedule_id);
        let at = self.clock.local().map(|now| earlier(now, minutes_ago));
        schedules.into_iter().map(|schedule| self.says(schedule, at)).collect()
    }
}

fn all_of(lamps: impl Iterator<Item = LampSet>) -> LampSet {
    lamps.fold(LampSet::default(), |all, some| all.or(&some))
}

fn earlier(now: LocalCivilTime, minutes: u16) -> LocalCivilTime {
    match now.minutes_since_midnight.checked_sub(minutes) {
        Some(minutes_since_midnight) => LocalCivilTime { minutes_since_midnight, ..now },
        None => LocalCivilTime {
            minutes_since_midnight: now.minutes_since_midnight + MINUTES_PER_DAY - minutes,
            weekday: now.weekday.checked_sub(1).unwrap_or(DAYS_PER_WEEK - 1),
            year_day: if now.year_day > 1 { now.year_day - 1 } else { LAST_DAY_OF_A_YEAR },
            ..now
        },
    }
}

fn level_said_at(schedule: &HclScheduleView, at: LocalCivilTime) -> Option<u8> {
    let said = desired_state(schedule, at).filter(|_| runs_today(schedule, at))?;
    said.level.filter(|level| said.level_mode == HclLevelMode::Absolute && *level > 0)
}

fn led_lamps(port: &dyn GroupReadPort, target: TargetKey) -> LampSet {
    let lamps = match target.scope {
        HclTargetScope::Broadcast => EVERY_LAMP,
        HclTargetScope::Group => member_lamps(port, target.adapter_id, target.group_id),
    };
    LampSet::of_adapter(target.adapter_id, lamps)
}
