use dali2rust_platform::civil_time::{ring_step, week_minute, RingStep, WEEK_MINUTES};
use dali2rust_platform::small_sort::insertion_sort_by;
use dali2rust_rules_model::{is_reserved_name, LightTarget, Rule, Trigger};

use super::ask::NEWS_WITHIN_MS;
use super::cause::{Asked, Cause};
use super::hearing::Minutes;
use super::steps::FlatStep;
use super::world::{WallTime, WorldSnapshot};

pub const MAX_PENDING_CONTINUATIONS: usize = 32;
pub const MAX_TIMERS: usize = 16;
pub const DOCUMENT_ABSENCE_MIN: u32 = 5;

const SUMMER_TIME_STEP_MIN: u32 = 60;
const WALL_CATCHUP_CAP_MIN: u32 = SUMMER_TIME_STEP_MIN + 1;
const WALL_POLL_MS: u64 = 1_000;

#[derive(Debug, Clone)]
pub(crate) struct NamedTimer {
    pub name: String,
    pub due_ms: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct Continuation {
    pub rule: String,
    pub cause: Cause,
    pub budget_left: u32,
    pub steps: Vec<FlatStep>,
    pub overtaken: bool,
}

#[derive(Debug)]
struct Pending {
    seq: u64,
    due_ms: u64,
    held: Continuation,
}

impl Pending {
    fn asked(&self) -> Option<&Asked> {
        self.held.cause.ctx.asked.as_ref()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Document {
    #[default]
    Absent,
    Returned,
    Present,
}

#[derive(Debug, Clone)]
pub(crate) struct Period {
    pub rule: String,
    pub trigger_idx: usize,
    pub period_ms: u32,
    due_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Wheel {
    timers: Vec<NamedTimer>,
    pending: Vec<Pending>,
    periods: Vec<Period>,
    minute: Option<u32>,
    document: Document,
    seq: u64,
    serving_ms: Option<u64>,
}

impl Wheel {
    pub fn timers(&self) -> usize {
        self.timers.len()
    }

    pub fn continuations(&self) -> usize {
        self.pending.len()
    }

    pub fn runs_timer(&self, name: &str) -> bool {
        self.timers.iter().any(|timer| timer.name == name)
    }

    pub fn cancel_timer(&mut self, name: &str) {
        self.keep_timers(&|held| held != name);
    }

    pub fn keep_timers(&mut self, stays: &dyn Fn(&str) -> bool) {
        self.timers.retain(|timer| stays(&timer.name));
    }

    pub fn has_room_for_timer(&self, name: &str) -> bool {
        let of_the_document = self.timers.iter().filter(|timer| !is_reserved_name(&timer.name)).count();
        is_reserved_name(name) || self.runs_timer(name) || of_the_document < MAX_TIMERS
    }

    pub fn restart_timer(&mut self, name: &str, due_ms: u64) {
        self.cancel_timer(name);
        self.timers.push(NamedTimer { name: name.to_owned(), due_ms });
    }

    fn running_timers(&self) -> impl Iterator<Item = &NamedTimer> {
        let waits_for_the_document = self.document == Document::Absent;
        self.timers.iter().filter(move |timer| !waits_for_the_document || is_reserved_name(&timer.name))
    }

    pub fn due_timers(&self, now_ms: u64) -> Vec<NamedTimer> {
        let mut due: Vec<NamedTimer> = self.running_timers().filter(|timer| timer.due_ms <= now_ms).cloned().collect();
        insertion_sort_by(&mut due, |a, b| (a.due_ms, &a.name) > (b.due_ms, &b.name));
        due
    }

    pub fn take_due_timer(&mut self, name: &str, now_ms: u64) -> bool {
        let due = self.timers.iter().position(|timer| timer.name == name && timer.due_ms <= now_ms);
        due.map(|at| self.timers.remove(at)).is_some()
    }

    pub fn has_room_for_continuation(&self, rule: &str) -> bool {
        let of_a_kind = |pending: &&Pending| is_reserved_name(&pending.held.rule) == is_reserved_name(rule);
        let stays = |pending: &&Pending| self.serving_ms.is_none_or(|now_ms| pending.due_ms > now_ms);
        self.pending.iter().filter(of_a_kind).filter(stays).count() < MAX_PENDING_CONTINUATIONS
    }

    pub fn suspend(&mut self, held: Continuation, due_ms: u64) {
        self.seq = self.seq.wrapping_add(1);
        self.pending.push(Pending { seq: self.seq, due_ms, held });
    }

    pub fn waits_for_an_answer(&self) -> bool {
        self.pending.iter().any(|pending| pending.asked().is_some())
    }

    pub fn waits_for(&self, target: LightTarget) -> bool {
        self.pending.iter().filter_map(Pending::asked).any(|asked| asked.target == target)
    }

    pub fn answered(&mut self, target: &LightTarget, lit: Option<bool>, now_ms: u64) {
        self.resume_first_asked(&|_, asked| asked.target == *target, now_ms.saturating_add(NEWS_WITHIN_MS), &mut |held| {
            if let Some(asked) = held.cause.ctx.asked.as_mut() {
                asked.lit = lit;
            }
        });
    }

    pub fn done_by_others(&mut self, touched: &dyn Fn(&str, &LightTarget) -> bool, now_ms: u64) {
        let one_of = |rule: &str, asked: &Asked| asked.rows().any(|(target, _)| touched(rule, &target));
        self.resume_first_asked(&one_of, now_ms, &mut |held| {
            held.cause.ctx.asked = None;
            skip_first(&mut held.steps);
        });
    }

    fn resume_first_asked(
        &mut self,
        is_meant: &dyn Fn(&str, &Asked) -> bool,
        at_ms: u64,
        settle: &mut dyn FnMut(&mut Continuation),
    ) {
        let since = |pending: &Pending| pending.asked().filter(|asked| is_meant(&pending.held.rule, asked)).map(|asked| asked.since_ms);
        let Some(earliest) = self.pending.iter().filter_map(since).min() else {
            return;
        };
        for pending in &mut self.pending {
            if since(pending) == Some(earliest) {
                settle(&mut pending.held);
                pending.due_ms = pending.due_ms.min(at_ms);
            }
        }
    }

    pub fn serve_continuations(&mut self, now_ms: u64) {
        self.serving_ms = Some(now_ms);
    }

    pub fn take_due_continuation(&mut self) -> Option<Continuation> {
        let now_ms = self.serving_ms?;
        let due = self.pending.iter().enumerate().filter(|(_, pending)| pending.due_ms <= now_ms);
        let Some((at, _)) = due.min_by_key(|(_, pending)| (pending.due_ms, pending.seq)) else {
            self.serving_ms = None;
            return None;
        };
        Some(self.pending.remove(at).held)
    }

    pub fn keep_continuations(&mut self, stays: &dyn Fn(&str) -> bool) -> usize {
        let before = self.pending.len();
        self.pending.retain(|pending| stays(&pending.held.rule));
        before - self.pending.len()
    }

    pub fn overtake(&mut self, by_its_key: &dyn Fn(&str) -> bool) -> usize {
        let before = self.pending.len();
        self.pending.retain(|pending| pending.asked().is_some() || !by_its_key(&pending.held.rule));
        self.pending.iter_mut().filter(|pending| by_its_key(&pending.held.rule)).for_each(|pending| pending.held.overtaken = true);
        before - self.pending.len()
    }

    pub fn wind_periods(&mut self, rules: &[Rule], now_ms: u64) {
        let mut wound: Vec<Period> = Vec::new();
        for rule in rules {
            for (trigger_idx, trigger) in rule.triggers.iter().enumerate() {
                if let Trigger::Every { period_ms } = trigger {
                    wound.push(self.period_of(&rule.name, trigger_idx, period_ms.0, now_ms));
                }
            }
        }
        insertion_sort_by(&mut wound, |a, b| (&a.rule, a.trigger_idx) > (&b.rule, b.trigger_idx));
        self.periods = wound;
    }

    fn period_of(&self, rule: &str, trigger_idx: usize, period_ms: u32, now_ms: u64) -> Period {
        let kept = self
            .periods
            .iter()
            .find(|held| held.rule == rule && held.trigger_idx == trigger_idx && held.period_ms == period_ms);
        let due_ms = kept.map_or(now_ms.saturating_add(u64::from(period_ms)), |held| held.due_ms);
        Period { rule: rule.to_owned(), trigger_idx, period_ms, due_ms }
    }

    pub fn take_due_periods(&mut self, now_ms: u64) -> Vec<Period> {
        let mut due = Vec::new();
        for period in self.periods.iter_mut().filter(|period| period.due_ms <= now_ms) {
            period.due_ms = now_ms.saturating_add(u64::from(period.period_ms));
            due.push(period.clone());
        }
        due
    }

    pub fn follow_the_document(&mut self, loaded: bool) {
        self.document = match (loaded, self.document) {
            (false, _) => Document::Absent,
            (true, Document::Absent) => Document::Returned,
            (true, held) => held,
        };
    }

    pub fn walk_the_clock(&mut self, wall: Option<&WallTime>) -> Option<Minutes> {
        let farthest = match self.document {
            Document::Absent => return None,
            Document::Returned => DOCUMENT_ABSENCE_MIN,
            Document::Present => WEEK_MINUTES,
        };
        self.document = Document::Present;
        let shown = wall.map(minute_of_the_week);
        let was = std::mem::replace(&mut self.minute, shown)?;
        let now = shown?;
        let RingStep::Forward(forward) = ring_step(was, now, WEEK_MINUTES) else {
            return None;
        };
        let count = forward.min(WALL_CATCHUP_CAP_MIN);
        let minutes = Minutes { after: (now + WEEK_MINUTES - count) % WEEK_MINUTES, count };
        (forward <= farthest).then_some(minutes)
    }

    pub fn has_something_due(&self, rules: &[Rule], world: &WorldSnapshot) -> bool {
        self.deadlines().any(|due_ms| due_ms <= world.now_ms) || (self.clock_moved(world.wall.as_ref()) && reads_the_clock(rules))
    }

    fn clock_moved(&self, wall: Option<&WallTime>) -> bool {
        wall.zip(self.minute).is_some_and(|(wall, was)| was != minute_of_the_week(wall))
    }

    fn deadlines(&self) -> impl Iterator<Item = u64> + '_ {
        let pending = self.pending.iter().map(|pending| pending.due_ms);
        let timers = self.running_timers().map(|timer| timer.due_ms);
        pending.chain(timers).chain(self.periods.iter().map(|period| period.due_ms))
    }

    pub fn next_deadline_ms(&self, rules: &[Rule], now_ms: u64) -> Option<u64> {
        let poll = reads_the_clock(rules).then(|| now_ms.saturating_add(WALL_POLL_MS));
        self.deadlines().chain(poll).min()
    }
}

fn skip_first(steps: &mut Vec<FlatStep>) {
    let with_it = match steps.first() {
        Some(FlatStep::Branch { then_len, else_len, .. }) => 1 + then_len + else_len,
        Some(_) => 1,
        None => 0,
    };
    steps.drain(..with_it.min(steps.len()));
}

fn minute_of_the_week(wall: &WallTime) -> u32 {
    week_minute(wall.weekday, wall.minutes_of_day)
}

pub(crate) fn reads_the_clock(rules: &[Rule]) -> bool {
    let of_the_clock = |trigger: &Trigger| matches!(trigger, Trigger::AtTime { .. } | Trigger::AtSolar { .. });
    rules.iter().any(|rule| rule.enabled && rule.triggers.iter().any(of_the_clock))
}
