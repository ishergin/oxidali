mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_contracts::msg::HclOverrideTarget;
use dali2rust_domain::registry::{HclHoldsPort, HclHoldsRow};
use dali2rust_redundancy_runtime::{run_pass, HandSetLevels, COMMANDS_PER_TURN, LAND_WITHIN_MS, PEER_WITHIN_MS};

use support::{join, part, Board};

const TODAY: u16 = 40;
const HALL: HclOverrideTarget = HclOverrideTarget::Group { group_id: 3 };
const DESK: HclOverrideTarget = HclOverrideTarget::VirtualLamp { virtual_lamp_id: 7 };

struct Pair {
    primary: Arc<Board>,
    standby: Arc<Board>,
}

fn pair(schedules: &[&'static str]) -> Pair {
    let board = |standby, active| Board::boot(standby, active, Arc::new(InMemorySliceStore::new()));
    let (primary, standby) = (board(false, true), board(true, false));
    join(&primary, &standby);
    for board in [&primary, &standby] {
        board.scheduler.runs(TODAY, schedules);
    }
    Pair { primary, standby }
}

fn row(schedule: &str, groups: &[u8], lamps: &[u8]) -> HclHoldsRow {
    HclHoldsRow {
        schedule_id: schedule.to_owned(),
        adapter_id: 0,
        broadcast: false,
        group_ids: groups.to_vec(),
        virtual_lamp_ids: lamps.to_vec(),
    }
}

fn pass(levels: &mut HandSetLevels, board: &Board, commands: usize) {
    levels.follow(&board.deps, &run_pass(&board.deps));
    levels.step(&board.deps, 0);
    board.scheduler_hears(commands);
}

#[test]
fn a_standby_holds_what_the_leader_holds_and_lets_go_what_the_leader_let_go() {
    let Pair { primary, standby } = pair(&["day"]);
    let mut levels = HandSetLevels::default();
    pass(&mut levels, &standby, 0);
    primary.scheduler.holds("day", HALL);
    primary.scheduler.holds("day", DESK);
    pass(&mut levels, &standby, 2);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[3], &[7])]);
    pass(&mut levels, &standby, 0);
    primary.scheduler.lets_go("day");
    primary.scheduler.holds("day", DESK);
    pass(&mut levels, &standby, 2);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[], &[7])]);
    primary.scheduler.lets_go("day");
    pass(&mut levels, &standby, 1);
    assert_eq!(standby.scheduler.held().rows, []);
}

#[test]
fn a_list_of_another_day_or_of_an_older_or_a_silent_peer_changes_nothing() {
    let Pair { primary, standby } = pair(&["day"]);
    standby.scheduler.holds("day", HALL);
    let mut levels = HandSetLevels::default();
    primary.scheduler.runs(TODAY - 1, &["day"]);
    primary.scheduler.holds("day", DESK);
    pass(&mut levels, &standby, 0);
    primary.scheduler.runs(TODAY, &["day"]);
    primary.scheduler.holds("day", DESK);
    standby.link.speaks_the_old_firmware.store(true, Ordering::Relaxed);
    pass(&mut levels, &standby, 0);
    standby.link.speaks_the_old_firmware.store(false, Ordering::Relaxed);
    part(&primary, &standby);
    pass(&mut levels, &standby, 0);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[3], &[])]);
    join(&primary, &standby);
    *standby.scheduler.today.lock().expect("today") = None;
    pass(&mut levels, &standby, 0);
    standby.scheduler.runs(TODAY, &["day"]);
    pass(&mut levels, &standby, 2);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[], &[7])], "the same list on the same day is taken");
}

#[test]
fn a_schedule_the_leader_lets_run_goes_on_on_the_standby_too() {
    let Pair { primary, standby } = pair(&["colour", "day"]);
    primary.scheduler.holds("day", HALL);
    let mut levels = HandSetLevels::default();
    pass(&mut levels, &standby, 2);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[3], &[])]);
    pass(&mut levels, &standby, 0);
}

#[test]
fn a_hold_whose_schedule_comes_later_is_repeated_until_it_is_there() {
    let Pair { primary, standby } = pair(&["day"]);
    primary.scheduler.holds("day", HALL);
    standby.scheduler.runs(TODAY, &[]);
    let mut levels = HandSetLevels::default();
    pass(&mut levels, &standby, 1);
    pass(&mut levels, &standby, 1);
    standby.scheduler.runs(TODAY, &["day"]);
    pass(&mut levels, &standby, 1);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[3], &[])]);
    pass(&mut levels, &standby, 0);
}

#[test]
fn a_hold_that_was_lost_on_its_way_is_sent_again_whatever_kind_is_missing() {
    for (kept, lost) in [(HALL, DESK), (DESK, HALL), (HALL, HclOverrideTarget::Broadcast)] {
        let Pair { primary, standby } = pair(&["day"]);
        primary.scheduler.holds("day", kept);
        primary.scheduler.holds("day", lost);
        standby.scheduler.holds("day", kept);
        let mut levels = HandSetLevels::default();
        levels.follow(&standby.deps, &run_pass(&standby.deps));
        levels.step(&standby.deps, 0);
        standby.scheduler_misses(3);
        pass(&mut levels, &standby, 3);
        assert_eq!(standby.scheduler.held().rows, primary.scheduler.held().rows, "{lost:?}");
        pass(&mut levels, &standby, 0);
    }
}

#[test]
fn schedules_that_share_a_lamp_and_are_held_apart_settle_after_two_passes() {
    let Pair { primary, standby } = pair(&["colour", "day"]);
    primary.scheduler.holds("day", HALL);
    primary.scheduler.holds("colour", DESK);
    let mut levels = HandSetLevels::default();
    pass(&mut levels, &standby, 2);
    pass(&mut levels, &standby, 4);
    pass(&mut levels, &standby, 0);
}

#[test]
fn many_holds_go_out_a_few_at_a_time_and_stop_when_the_standby_takes_the_lead() {
    let Pair { primary, standby } = pair(&["day"]);
    for virtual_lamp_id in 0..20 {
        primary.scheduler.holds("day", HclOverrideTarget::VirtualLamp { virtual_lamp_id });
    }
    let mut levels = HandSetLevels::default();
    levels.follow(&standby.deps, &run_pass(&standby.deps));
    assert!(levels.step(&standby.deps, 0).is_some_and(|next| next < Duration::from_secs(1)));
    standby.scheduler_hears(COMMANDS_PER_TURN);
    standby.leads(true);
    assert_eq!(levels.step(&standby.deps, 1), None);
    standby.scheduler_hears(0);
}

#[test]
fn a_primary_that_returns_takes_the_holds_before_its_schedules_run() {
    let Pair { primary, standby } = pair(&["day"]);
    standby.leads(true);
    standby.scheduler.holds("day", HALL);
    primary.scheduler.waits();
    let mut levels = HandSetLevels::default();
    assert_eq!(levels.step(&primary.deps, 0), Some(Duration::ZERO));
    assert!(levels.step(&primary.deps, 1).is_some());
    assert!(primary.scheduler.waits_for_the_peer(), "the holds are on their way");
    primary.scheduler_hears(1);
    assert_eq!(levels.step(&primary.deps, 2), None);
    assert!(!primary.scheduler.waits_for_the_peer());
    assert_eq!(primary.scheduler.held().rows, [row("day", &[3], &[])]);
}

#[test]
fn a_standby_keeps_its_holds_while_the_primary_has_not_asked_for_them_yet() {
    let Pair { primary, standby } = pair(&["day"]);
    standby.scheduler.holds("day", HALL);
    primary.scheduler.waits();
    let mut levels = HandSetLevels::default();
    pass(&mut levels, &standby, 0);
    assert_eq!(standby.scheduler.held().rows, [row("day", &[3], &[])]);
}

#[test]
fn a_primary_without_an_answer_runs_its_schedules_after_ten_seconds_with_a_clock() {
    let Pair { primary, standby } = pair(&["day"]);
    part(&primary, &standby);
    primary.scheduler.waits();
    *primary.scheduler.today.lock().expect("today") = None;
    let mut levels = HandSetLevels::default();
    assert!(levels.step(&primary.deps, 0).is_some());
    assert!(levels.step(&primary.deps, 60_000).is_some(), "without a clock no schedule runs, so nothing is lost by waiting");
    primary.scheduler.runs(TODAY, &["day"]);
    assert!(levels.step(&primary.deps, 61_000).is_some());
    assert!(levels.step(&primary.deps, 61_000 + PEER_WITHIN_MS - 1).is_some());
    assert_eq!(levels.step(&primary.deps, 61_000 + PEER_WITHIN_MS), None);
    assert!(!primary.scheduler.waits_for_the_peer());
}

#[test]
fn the_question_before_the_schedules_never_outlives_the_ten_seconds_it_is_given() {
    let Pair { primary, standby } = pair(&["day"]);
    part(&primary, &standby);
    primary.scheduler.waits();
    let mut levels = HandSetLevels::default();
    let left_of = |asked_at_ms: u32| Duration::from_millis(u64::from(PEER_WITHIN_MS - asked_at_ms));
    let asked_at = [0, 3_000, PEER_WITHIN_MS - 400];
    let waits = asked_at.map(|now_ms| levels.step(&primary.deps, now_ms).expect("still asking"));
    assert_eq!(levels.step(&primary.deps, PEER_WITHIN_MS), None);
    let asked: Vec<_> = primary.link.asked_for_holds.lock().expect("asked").iter().map(|bounds| bounds.deadline).collect();
    assert_eq!(asked, asked_at.map(left_of), "no question when the time is over");
    assert!(waits[2] <= left_of(asked_at[2]), "{waits:?}");
}

#[test]
fn a_peer_with_nothing_to_tell_and_a_hold_that_never_lands_do_not_keep_the_schedules_waiting() {
    let Pair { primary, standby } = pair(&["day"]);
    let mut levels = HandSetLevels::default();
    standby.scheduler.holds("day", HALL);
    standby.scheduler.lets_go("day");
    primary.scheduler.waits();
    assert_eq!(levels.step(&primary.deps, 0), None, "the standby holds nothing");
    assert!(!primary.scheduler.waits_for_the_peer());
    primary.link.speaks_the_old_firmware.store(true, Ordering::Relaxed);
    primary.scheduler.waits();
    assert_eq!(levels.step(&primary.deps, 1), None, "an older peer does not know the question");
    primary.link.speaks_the_old_firmware.store(false, Ordering::Relaxed);
    standby.scheduler.holds("day", HALL);
    primary.scheduler.waits();
    assert!(levels.step(&primary.deps, 2).is_some());
    assert!(levels.step(&primary.deps, 1 + LAND_WITHIN_MS).is_some());
    assert_eq!(levels.step(&primary.deps, 2 + LAND_WITHIN_MS), None);
    assert!(!primary.scheduler.waits_for_the_peer());
}

#[test]
fn a_peer_on_another_day_is_asked_again_for_ten_seconds() {
    let Pair { primary, standby } = pair(&["day"]);
    standby.scheduler.holds("day", HALL);
    primary.scheduler.waits();
    primary.scheduler.runs(TODAY - 1, &["day"]);
    let mut levels = HandSetLevels::default();
    assert!(levels.step(&primary.deps, 0).is_some());
    assert!(levels.step(&primary.deps, PEER_WITHIN_MS - 1).is_some());
    assert_eq!(levels.step(&primary.deps, PEER_WITHIN_MS), None);
    primary.scheduler.waits();
    assert!(levels.step(&primary.deps, 20_000).is_some());
    primary.scheduler.runs(TODAY, &["day"]);
    assert!(levels.step(&primary.deps, 21_000).is_some(), "the clock was set meanwhile");
    levels.step(&primary.deps, 21_001);
    primary.scheduler_hears(1);
    assert_eq!(primary.scheduler.held().rows, [row("day", &[3], &[])]);
}

#[test]
fn a_unit_that_stopped_leading_stops_waiting() {
    let Pair { primary, .. } = pair(&["day"]);
    primary.scheduler.waits();
    primary.leads(false);
    assert_eq!(HandSetLevels::default().step(&primary.deps, 0), None);
    assert!(!primary.scheduler.waits_for_the_peer());
}
