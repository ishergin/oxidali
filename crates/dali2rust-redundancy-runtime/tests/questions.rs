mod support;

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_contracts::msg::HclOverrideTarget;
use dali2rust_domain::registry::HclHoldsPort;
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_redundancy_runtime::{PeerQuestions, HCL_HOLDS_PATH, LAND_WITHIN_MS, NIGHT_PATH, PEER_WITHIN_MS};

use support::{join, Board};

const TODAY: u16 = 40;
const HALL: HclOverrideTarget = HclOverrideTarget::Group { group_id: 3 };
const DATE_COMES_AT_MS: u32 = 3_000;
const MANY_TURNS: usize = 100;
const TURN_THAT_FOLLOWS_THE_HOLD: usize = 3;

struct Returned {
    primary: Arc<Board>,
    standby: Arc<Board>,
    clock_ms: Arc<AtomicU32>,
    started: Cell<StartedAt>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct StartedAt {
    schedules_ms: Option<u32>,
    night_ms: Option<u32>,
}

fn returned() -> Returned {
    let board = |standby| Board::boot(standby, true, Arc::new(InMemorySliceStore::new()));
    let (primary, standby) = (board(false), board(true));
    join(&primary, &standby);
    standby.scheduler.runs(TODAY, &["day"]);
    primary.scheduler.waits();
    primary.night.waits();
    Returned { primary, standby, clock_ms: Arc::default(), started: Cell::default() }
}

impl Returned {
    fn now_ms(&self) -> u32 {
        let now_ms = self.clock_ms.load(Ordering::Relaxed);
        let mut started = self.started.get();
        if !self.primary.scheduler.waits_for_the_peer() {
            started.schedules_ms.get_or_insert(now_ms);
        }
        if !self.primary.night.waits_for_the_peer() {
            started.night_ms.get_or_insert(now_ms);
        }
        self.started.set(started);
        now_ms
    }

    fn starts(&self, mut each_turn: impl FnMut(u32)) -> StartedAt {
        let mut questions = PeerQuestions::timed_by(|| self.now_ms());
        for _ in 0..MANY_TURNS {
            each_turn(self.now_ms());
            let Some(wait) = questions.step(&self.primary.deps) else {
                self.now_ms();
                return self.started.get();
            };
            self.now_ms();
            self.clock_ms.fetch_add(u32::try_from(wait.as_millis()).expect("a short wait").max(1), Ordering::Relaxed);
        }
        panic!("still asking: {:?}", self.started.get());
    }
}

#[test]
fn a_peer_that_takes_the_call_and_never_answers_holds_the_schedules_and_the_night_ten_seconds_and_no_more() {
    let unit = returned();
    unit.primary.scheduler.runs(TODAY, &["day"]);
    unit.primary.link.hangs_on(&[HCL_HOLDS_PATH, NIGHT_PATH], &unit.clock_ms);
    let started = unit.starts(|_| ());
    assert_eq!(started, StartedAt { schedules_ms: Some(PEER_WITHIN_MS), night_ms: Some(PEER_WITHIN_MS) });
}

#[test]
fn a_date_that_comes_late_gives_the_schedules_their_own_ten_seconds_and_the_night_none_of_them() {
    let unit = returned();
    unit.primary.link.hangs_on(&[HCL_HOLDS_PATH], &unit.clock_ms);
    unit.standby.night.waits();
    let started = unit.starts(|now_ms| {
        if now_ms >= DATE_COMES_AT_MS {
            unit.primary.scheduler.runs(TODAY, &["day"]);
        }
    });
    assert_eq!(started, StartedAt { schedules_ms: Some(DATE_COMES_AT_MS + PEER_WITHIN_MS), night_ms: Some(PEER_WITHIN_MS) });
}

#[test]
fn the_schedules_start_as_soon_as_the_holds_landed_whoever_is_silent_about_the_night() {
    let unit = returned();
    unit.primary.scheduler.runs(TODAY, &["day"]);
    unit.standby.scheduler.holds("day", HALL);
    unit.primary.link.hangs_on(&[NIGHT_PATH], &unit.clock_ms);
    let mut turns = 0;
    let started = unit.starts(|_| {
        turns += 1;
        if turns == TURN_THAT_FOLLOWS_THE_HOLD {
            unit.primary.scheduler_hears(1);
        }
    });
    assert!(started.schedules_ms.is_some_and(|at_ms| at_ms < LAND_WITHIN_MS), "{started:?}");
    assert_eq!(started.night_ms, Some(PEER_WITHIN_MS));
}
