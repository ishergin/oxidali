mod support;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Barrier};
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusConfig, BusHost, BusId};
use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};
use dali2rust_redundancy_runtime::{run_pass, take_what_the_peer_changed, PassOutcome, ReplicationSink, Telling, BASES_PER_EDIT};
use dali2rust_redundancy_runtime::{
    OwnWritesPort, PersistedConfigMark, WakeOnPersistSliceStore, QUICK_TELLS, REFUSAL_STRIKES,
    REPLICATION_INTERVAL_MS, TELL_INTERVAL_MS,
};
use dali2rust_test_support::{write_slice, FailingSliceWrite};
use dali2rust_views::http::redundancy_state::RefusalReason;
use support::{join, part, Board};

const NAME: SliceKey = SliceKey::PollerSettings;
const OTHER: SliceKey = SliceKey::Policies;
const TEXT: SliceKey = SliceKey::Rules { bank: 0 };
const REST: SliceKey = SliceKey::Rules { bank: 1 };
const PANEL: SliceKey = SliceKey::InputDevices { bank: 0 };
const PANELS: SliceKey = SliceKey::InputDevices { bank: 1 };

struct Pair {
    primary: Arc<Board>,
    standby: Arc<Board>,
}

impl Pair {
    fn in_step() -> Self {
        let primary = Board::boot(false, true, Arc::new(InMemorySliceStore::new()));
        let standby = Board::boot(true, false, Arc::new(InMemorySliceStore::new()));
        for key in [NAME, OTHER, TEXT, REST, PANEL, PANELS] {
            primary.writes(key, "old");
        }
        join(&primary, &standby);
        run_pass(&standby.deps);
        let pair = Self { primary, standby };
        assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
        pair
    }

    fn both(&self, key: SliceKey) -> (String, String) {
        (self.primary.held(key).unwrap_or_default(), self.standby.held(key).unwrap_or_default())
    }

    fn primary_dies(&self) {
        part(&self.primary, &self.standby);
        self.standby.leads(true);
    }

    fn primary_returns(&mut self) {
        self.primary = Board::boot(false, true, Arc::clone(&self.primary.flash));
    }

    fn standby_restarts(&mut self, active: bool) {
        self.standby = Board::boot(true, active, Arc::clone(&self.standby.flash));
    }

    fn meet(&self) {
        join(&self.primary, &self.standby);
        self.standby.leads(false);
    }

    fn settle(&self) {
        for _ in 0..3 {
            run_pass(&self.standby.deps);
            take_what_the_peer_changed(&self.primary.deps);
        }
        run_pass(&self.standby.deps);
    }
}

#[test]
fn what_the_standby_changed_in_the_lead_goes_to_the_returned_primary() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
    assert!(pair.standby.mark.edits.is_empty());
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn a_standby_that_lost_power_with_nothing_changed_takes_the_primarys_newer_name() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.primary_returns();
    pair.primary.writes(NAME, "Kitchen");
    pair.standby_restarts(true);
    join(&pair.primary, &pair.standby);
    take_what_the_peer_changed(&pair.primary.deps);
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Kitchen".into(), "Kitchen".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn a_change_the_primary_overtook_stays_the_primarys_and_is_named() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.standby.writes(OTHER, "ours");
    pair.primary_returns();
    pair.primary.writes(NAME, "Kitchen");
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Kitchen".into(), "Kitchen".into()));
    assert_eq!(pair.both(OTHER), ("ours".into(), "ours".into()), "the slice only one changed is not lost with it");
    assert_eq!(pair.standby.conflicts(), (1, vec![NAME.label()]));
    assert!(pair.standby.mark.edits.is_empty());
}

#[test]
fn a_standby_restarted_before_it_reached_the_primary_still_hands_its_change_over() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.standby.leads(false);
    run_pass(&pair.standby.deps);
    pair.standby_restarts(false);
    pair.meet();
    run_pass(&pair.standby.deps);
    assert_eq!(pair.both(NAME), ("old".into(), "Hall".into()), "its own pull leaves the change alone");
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
}

#[test]
fn a_primary_that_died_before_the_comparison_takes_the_next_change_too() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    take_what_the_peer_changed(&pair.primary.deps);
    assert_eq!(pair.primary.held(NAME).as_deref(), Some("Hall"));
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall 2");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall 2".into(), "Hall 2".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn the_same_holds_when_the_standby_restarted_between_the_two_changes() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    take_what_the_peer_changed(&pair.primary.deps);
    pair.primary_dies();
    pair.standby_restarts(true);
    pair.standby.writes(NAME, "Hall 2");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall 2".into(), "Hall 2".into()));
}

#[test]
fn a_copy_fetched_before_the_standby_took_the_bus_does_not_land_on_it() {
    let pair = Pair::in_step();
    pair.primary.writes(NAME, "Kitchen");
    let standby = Arc::downgrade(&pair.standby);
    let takes_the_bus = move || standby.upgrade().expect("the standby").leads(true);
    *pair.standby.link.during_a_body.lock().unwrap() = Some(Box::new(takes_the_bus));
    assert_eq!(run_pass(&pair.standby.deps), PassOutcome::RoleMoved);
    assert_eq!(pair.standby.held(NAME).as_deref(), Some("old"));
}

#[test]
fn a_change_made_while_a_fetch_is_still_running_is_marked_at_once() {
    let mut pair = Pair::in_step();
    pair.primary.writes(OTHER, "newer");
    let standby = Arc::downgrade(&pair.standby);
    let leads_and_writes = move || {
        let standby = standby.upgrade().expect("the standby");
        standby.leads(true);
        standby.writes(NAME, "Hall");
        standby.leads(false);
    };
    *pair.standby.link.during_a_body.lock().unwrap() = Some(Box::new(leads_and_writes));
    run_pass(&pair.standby.deps);
    assert_eq!(pair.standby.mark.edits.pending(), [NAME.label()]);
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
}

#[test]
fn a_change_nobody_takes_is_kept_and_its_reason_is_named() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    assert_eq!(pair.standby.not_taken(), Some("leading"));
    pair.primary_returns();
    pair.meet();
    pair.cut(true);
    pair.settle_standby("peer_unreachable");
    pair.cut(false);
    pair.primary.unit.knows_its_peer.store(false, Ordering::Relaxed);
    pair.settle_standby("peer_without_peer_url");
    pair.primary.unit.enabled.store(false, Ordering::Relaxed);
    pair.settle_standby("peer_redundancy_disabled");
    pair.standby.link.speaks_the_old_firmware.store(true, Ordering::Relaxed);
    pair.settle_standby("peer_too_old");
    pair.standby.unit.enabled.store(false, Ordering::Relaxed);
    pair.settle_standby("not_paired");
    pair.standby.unit.enabled.store(true, Ordering::Relaxed);
    pair.standby.link.speaks_the_old_firmware.store(false, Ordering::Relaxed);
    pair.primary.unit.enabled.store(true, Ordering::Relaxed);
    pair.primary.unit.knows_its_peer.store(true, Ordering::Relaxed);
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.standby.not_taken(), None);
}

impl Pair {
    fn cut(&self, down: bool) {
        self.primary.link.cut(down);
        self.standby.link.cut(down);
    }

    fn settle_standby(&self, reason: &str) {
        for _ in 0..20 {
            run_pass(&self.standby.deps);
            take_what_the_peer_changed(&self.primary.deps);
        }
        assert_eq!(self.standby.held(NAME).as_deref(), Some("Hall"), "{reason}");
        assert_eq!(self.standby.not_taken(), Some(reason));
    }
}

#[test]
fn a_primary_woken_before_the_standby_compared_keeps_what_it_changed_itself() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.standby.writes(OTHER, "ours");
    pair.standby.writes(TEXT, "rule 1");
    pair.primary_returns();
    pair.primary.writes(NAME, "Kitchen");
    pair.primary.writes(REST, "rule 9");
    pair.meet();
    take_what_the_peer_changed(&pair.primary.deps);
    assert_eq!(pair.primary.held(NAME).as_deref(), Some("Kitchen"));
    assert_eq!(pair.primary.held(TEXT).as_deref(), Some("old"), "a part of a family it changed");
    assert_eq!(pair.primary.held(OTHER).as_deref(), Some("ours"));
}

#[test]
fn a_family_goes_whole_and_only_when_no_part_of_it_was_changed_on_the_primary() {
    for (moved_on, expected) in [(false, ("rule 1", "old")), (true, ("old", "rule 9"))] {
        let mut pair = Pair::in_step();
        pair.primary_dies();
        pair.standby.writes(TEXT, "rule 1");
        pair.primary_returns();
        if moved_on {
            pair.primary.writes(REST, "rule 9");
        }
        pair.meet();
        pair.settle();
        let (text, rest) = expected;
        assert_eq!(pair.both(TEXT), (text.into(), text.into()), "moved on: {moved_on}");
        assert_eq!(pair.both(REST), (rest.into(), rest.into()), "moved on: {moved_on}");
        assert_eq!(pair.standby.conflicts().0, u32::from(moved_on));
    }
}

#[test]
fn what_a_passive_standby_only_observed_is_no_change_and_the_primarys_copy_returns() {
    let pair = Pair::in_step();
    pair.standby.observes(NAME, "seen on the wire");
    assert!(pair.standby.mark.edits.is_empty());
    pair.settle();
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn what_a_passive_standby_wrote_after_a_command_is_no_change_either() {
    let pair = Pair::in_step();
    pair.standby.writes(NAME, "a command that ended late");
    assert!(pair.standby.mark.edits.is_empty());
    pair.settle();
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
}

#[test]
fn what_the_standby_only_observed_in_the_lead_never_replaces_a_newer_name() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.observes(NAME, "seen on the wire");
    assert!(pair.standby.mark.edits.is_empty());
    pair.primary_returns();
    pair.primary.writes(NAME, "Kitchen");
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Kitchen".into(), "Kitchen".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn what_the_standby_only_observed_does_not_travel_with_a_change_of_another_slice() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(OTHER, "Hall");
    pair.standby.observes(NAME, "a default over a slice that did not decode");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(OTHER), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn what_the_returned_primary_only_observed_gives_way_to_the_standbys_change() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.primary.observes(NAME, "seen once");
    pair.primary.observes(NAME, "seen twice");
    pair.meet();
    run_pass(&pair.standby.deps);
    assert_eq!(pair.standby.held(NAME).as_deref(), Some("Hall"), "its own pull leaves the change alone");
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn an_observation_over_a_change_of_the_primary_does_not_hide_the_change() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.primary.observes(NAME, "seen before");
    pair.primary.writes(NAME, "Kitchen");
    pair.primary.observes(NAME, "Kitchen, seen after");
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Kitchen, seen after".into(), "Kitchen, seen after".into()));
    assert_eq!(pair.standby.conflicts(), (1, vec![NAME.label()]));
}

#[test]
fn what_the_standby_observed_over_its_own_change_goes_with_the_change() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.standby.observes(NAME, "Hall, seen after");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall, seen after".into(), "Hall, seen after".into()));
}

#[test]
fn a_change_made_over_an_observation_still_descends_from_the_primarys_version() {
    let mut pair = Pair::in_step();
    part(&pair.primary, &pair.standby);
    pair.standby.observes(NAME, "seen on the wire");
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
}

#[test]
fn writing_the_same_bytes_again_is_no_change() {
    let pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "old");
    assert!(pair.standby.mark.edits.is_empty());
}

#[test]
fn a_pair_that_comes_from_a_firmware_without_the_record_hands_nothing_to_the_primary() {
    let pair = Pair::in_step();
    write_slice(pair.standby.flash.as_ref(), NAME, b"changed under the old firmware");
    pair.primary.writes(NAME, "Kitchen");
    pair.settle();
    assert_eq!(pair.both(NAME), ("Kitchen".into(), "Kitchen".into()));
}

#[test]
fn a_change_over_one_made_under_the_old_firmware_does_not_overwrite_the_primary() {
    let mut pair = Pair::in_step();
    write_slice(pair.standby.flash.as_ref(), NAME, b"changed under the old firmware");
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
    assert_eq!(pair.standby.conflicts(), (1, vec![NAME.label()]));
}

#[test]
fn a_record_that_cannot_be_read_is_empty_and_the_primary_wins() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    write_slice(pair.standby.flash.as_ref(), SliceKey::PairEdits, b"\xFF\xFF\xFF\xFF");
    pair.standby_restarts(false);
    assert!(pair.standby.mark.edits.is_empty());
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
}

#[test]
fn a_blank_board_told_to_stay_passive_takes_what_the_leading_standby_holds() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary = Board::boot(false, false, Arc::new(InMemorySliceStore::new()));
    pair.primary.observes(OTHER, "default");
    pair.primary.writes(TEXT, "default");
    write_slice(pair.primary.flash.as_ref(), TEXT, b"default of a blank board");
    join(&pair.primary, &pair.standby);
    run_pass(&pair.primary.deps);
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.both(TEXT), ("old".into(), "old".into()));
    assert_eq!(pair.primary.conflicts(), (1, vec![TEXT.label()]), "a default it wrote itself is no change");
    run_pass(&pair.standby.deps);
    assert!(pair.standby.mark.edits.is_empty(), "the leader sees that its change is held by both");
}

#[test]
fn a_primary_stood_down_names_its_own_change_the_leading_standby_never_saw() {
    let pair = Pair::in_step();
    part(&pair.primary, &pair.standby);
    pair.primary.writes(NAME, "Kitchen");
    pair.primary.leads(false);
    pair.primary.observes(OTHER, "seen on the wire");
    pair.standby.leads(true);
    join(&pair.primary, &pair.standby);
    run_pass(&pair.primary.deps);
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()));
    assert_eq!(pair.both(OTHER), ("old".into(), "old".into()));
    assert_eq!(pair.primary.conflicts(), (1, vec![NAME.label()]), "an observation is not a change");
}

#[test]
fn the_first_version_a_change_was_made_on_outlives_many_that_were_served() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    let reader = &pair.standby.mark.edits;
    for step in 0..BASES_PER_EDIT * 2 {
        let text = format!("Hall {step}");
        pair.standby.writes(NAME, &text);
        reader.note_served(&NAME.label(), text.as_bytes());
    }
    pair.standby.writes(NAME, "Hall");
    let base = reader.manifest_row(NAME.label(), (None, 0)).base.expect("a change");
    assert!(base.len() <= BASES_PER_EDIT);
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
}

#[test]
fn a_controller_made_the_primary_offers_nothing_and_takes_nothing_from_a_peer_without_changes() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.standby = Board::boot(false, true, Arc::clone(&pair.standby.flash));
    run_pass(&pair.standby.deps);
    assert!(pair.standby.mark.edits.is_empty());
    assert!(pair.standby.flash.load(SliceKey::PairEdits).is_ok());
    pair.primary_returns();
    join(&pair.primary, &pair.standby);
    assert_eq!(take_what_the_peer_changed(&pair.primary.deps), PassOutcome::Idle);
    assert_eq!(pair.primary.held(NAME).as_deref(), Some("old"));
}

#[test]
fn the_peer_is_told_quickly_at_first_and_then_at_each_period_and_never_given_up() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    let mut telling = Telling::default();
    assert!(telling.tell_the_peer(&pair.standby.deps, 0).is_none(), "a leader has nobody to tell");
    pair.primary_returns();
    pair.meet();
    let period = u32::try_from(REPLICATION_INTERVAL_MS).unwrap();
    let mut at = 0;
    for told in 1..=QUICK_TELLS + 3 {
        telling.tell_the_peer(&pair.standby.deps, at);
        telling.tell_the_peer(&pair.standby.deps, at + 1);
        assert_eq!(*pair.standby.link.wakes.lock().unwrap(), told as usize);
        at += if told < QUICK_TELLS { TELL_INTERVAL_MS } else { period };
    }
    assert!(!pair.standby.mark.edits.is_empty());
}

#[test]
fn a_change_made_after_a_restart_over_an_observation_of_the_lead_still_descends_from_the_primarys_version() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.observes(NAME, "seen on the wire");
    pair.standby_restarts(true);
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn a_family_with_one_part_changed_and_one_observed_is_taken_after_a_restart_too() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(PANEL, "Hall");
    pair.standby.observes(PANELS, "seen on the wire");
    pair.standby_restarts(true);
    pair.primary_returns();
    pair.meet();
    take_what_the_peer_changed(&pair.primary.deps);
    assert_eq!(pair.primary.held(PANEL).as_deref(), Some("Hall"), "the primary takes the family");
    pair.settle();
    assert_eq!(pair.both(PANEL), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

#[test]
fn an_observation_of_the_lead_is_written_down_once_however_often_it_is_repeated() {
    let pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.observes(NAME, "seen once");
    let written = pair.standby.flash.load(SliceKey::PairEdits).expect("written down");
    for seen in ["seen twice", "seen again"] {
        pair.standby.observes(NAME, seen);
        assert_eq!(pair.standby.flash.load(SliceKey::PairEdits).expect("held"), written, "{seen}");
    }
}

#[test]
fn what_was_written_down_of_an_observation_goes_when_the_primarys_copy_lands() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.observes(NAME, "seen on the wire");
    pair.primary_returns();
    pair.primary.writes(NAME, "Kitchen");
    pair.meet();
    pair.settle();
    pair.standby_restarts(true);
    pair.standby.writes(NAME, "Hall");
    pair.primary.writes(NAME, "old");
    join(&pair.primary, &pair.standby);
    pair.standby.leads(false);
    pair.settle();
    assert_eq!(pair.both(NAME), ("old".into(), "old".into()), "the change was made on Kitchen, not on old");
    assert_eq!(pair.standby.conflicts(), (1, vec![NAME.label()]));
}

#[test]
fn a_part_the_primary_only_observed_does_not_cost_the_change_whichever_side_looks_first() {
    for standby_first in [true, false] {
        let mut pair = Pair::in_step();
        pair.primary_dies();
        pair.standby.writes(PANEL, "Hall");
        pair.primary_returns();
        pair.primary.observes(PANELS, "seen on the wire");
        pair.meet();
        if standby_first {
            run_pass(&pair.standby.deps);
        }
        assert_eq!(pair.standby.mark.edits.pending(), [PANEL.label()], "standby first: {standby_first}");
        pair.settle();
        assert_eq!(pair.both(PANEL), ("Hall".into(), "Hall".into()), "standby first: {standby_first}");
        assert_eq!(pair.standby.conflicts().0, 0);
    }
}

#[test]
fn many_observations_of_the_primary_do_not_forget_the_version_the_standby_took() {
    let pair = Pair::in_step();
    pair.primary.observes(NAME, "seen 0");
    pair.primary.observes(NAME, "seen 1");
    run_pass(&pair.standby.deps);
    assert_eq!(pair.standby.held(NAME).as_deref(), Some("seen 1"));
    pair.standby.leads(true);
    pair.standby.writes(NAME, "Hall");
    for seen in 0..BASES_PER_EDIT * 2 {
        pair.primary.observes(NAME, &format!("seen later {seen}"));
    }
    pair.standby.leads(false);
    pair.settle();
    assert_eq!(pair.both(NAME), ("Hall".into(), "Hall".into()));
    assert_eq!(pair.standby.conflicts().0, 0);
}

fn a_change_the_primary_refuses(why: RefusalReason) -> Pair {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.primary.sink.refuses.lock().unwrap().push((NAME, why));
    pair.meet();
    take_what_the_peer_changed(&pair.primary.deps);
    run_pass(&pair.standby.deps);
    pair
}

#[test]
fn a_change_the_primary_refuses_is_kept_and_the_reason_is_named() {
    for (why, named) in [
        (RefusalReason::Unreadable, "peer_cannot_read"),
        (RefusalReason::DeviceUnknown, "peer_device_unknown"),
        (RefusalReason::DeviceInUse, "peer_device_in_use"),
    ] {
        let pair = a_change_the_primary_refuses(why);
        assert_eq!(pair.both(NAME), ("old".into(), "Hall".into()));
        assert_eq!(pair.standby.not_taken(), Some(named));
        pair.standby.writes(NAME, "Hall again");
        run_pass(&pair.standby.deps);
        assert_eq!(pair.standby.not_taken(), Some("waiting"), "the primary has not seen this one");
    }
}

#[test]
fn a_change_that_waits_for_a_device_is_offered_every_time_and_taken_once_it_fits() {
    for why in [RefusalReason::DeviceUnknown, RefusalReason::DeviceInUse] {
        let pair = a_change_the_primary_refuses(why);
        for _ in 0..REFUSAL_STRIKES * 2 {
            take_what_the_peer_changed(&pair.primary.deps);
        }
        pair.primary.sink.refuses.lock().unwrap().clear();
        take_what_the_peer_changed(&pair.primary.deps);
        assert_eq!(pair.primary.held(NAME).as_deref(), Some("Hall"));
        pair.settle();
        assert_eq!(pair.standby.not_taken(), None);
    }
}

#[test]
fn a_copy_the_primary_cannot_read_is_not_fetched_at_every_tell() {
    let pair = a_change_the_primary_refuses(RefusalReason::Unreadable);
    for _ in 0..REFUSAL_STRIKES {
        take_what_the_peer_changed(&pair.primary.deps);
    }
    pair.primary.sink.refuses.lock().unwrap().clear();
    take_what_the_peer_changed(&pair.primary.deps);
    assert_eq!(pair.primary.held(NAME).as_deref(), Some("old"), "the same bytes stay unreadable for a while");
}

#[test]
fn a_refusal_is_forgotten_with_the_offer_it_answered() {
    let pair = a_change_the_primary_refuses(RefusalReason::DeviceUnknown);
    run_pass(&pair.primary.deps);
    assert_eq!(pair.primary.sink.refused().len(), 1, "still offered");
    pair.primary.writes(NAME, "Kitchen");
    pair.settle();
    run_pass(&pair.primary.deps);
    assert_eq!(pair.both(NAME), ("Kitchen".into(), "Kitchen".into()));
    assert_eq!(pair.primary.sink.refused(), []);
}

#[test]
fn a_device_missing_for_one_slice_does_not_excuse_another_the_primary_cannot_read() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.standby.writes(OTHER, "ours");
    pair.primary_returns();
    let refuses = [(NAME, RefusalReason::DeviceUnknown), (OTHER, RefusalReason::Unreadable)];
    pair.primary.sink.refuses.lock().unwrap().extend(refuses);
    pair.meet();
    for _ in 0..=REFUSAL_STRIKES {
        take_what_the_peer_changed(&pair.primary.deps);
    }
    pair.primary.sink.refuses.lock().unwrap().clear();
    take_what_the_peer_changed(&pair.primary.deps);
    assert_eq!(pair.primary.held(NAME).as_deref(), Some("Hall"));
    assert_eq!(pair.primary.held(OTHER).as_deref(), Some("old"));
}

#[test]
fn a_primary_nobody_wakes_forgets_a_refusal_once_the_offer_is_gone_or_made_good() {
    let offer_gone = |pair: &Pair| pair.standby.writes(NAME, "old");
    let made_good = |pair: &Pair| pair.primary.writes(NAME, "Hall");
    for settle in [offer_gone, made_good] as [fn(&Pair); 2] {
        let pair = a_change_the_primary_refuses(RefusalReason::DeviceUnknown);
        settle(&pair);
        run_pass(&pair.primary.deps);
        assert_eq!(pair.primary.sink.refused(), []);
    }
}

#[test]
fn a_slice_the_primary_has_never_heard_of_is_one_it_cannot_read() {
    let mut pair = Pair::in_step();
    pair.primary_dies();
    pair.standby.writes(NAME, "Hall");
    pair.primary_returns();
    pair.meet();
    for (unknown, reason) in [(OTHER, "waiting"), (NAME, "peer_cannot_read")] {
        *pair.standby.link.unknown_to_the_peer.lock().unwrap() = Some(unknown);
        run_pass(&pair.standby.deps);
        assert_eq!(pair.standby.not_taken(), Some(reason));
    }
}

#[test]
fn what_was_only_observed_is_no_change_after_a_restart_either_and_the_primary_writes_none_of_it_down() {
    let mut pair = Pair::in_step();
    pair.primary.observes(OTHER, "seen by the primary");
    assert!(pair.primary.flash.load(SliceKey::PairEdits).is_err());
    pair.primary_dies();
    pair.standby.observes(NAME, "seen on the wire");
    pair.standby_restarts(true);
    assert_eq!(pair.standby.mark.edits.pending(), Vec::<String>::new());
}

#[test]
fn what_the_flash_refused_is_written_with_the_next_pass() {
    let flash = Arc::new(InMemorySliceStore::new());
    let failing = Arc::new(FailingSliceWrite::over(Arc::clone(&flash) as Arc<dyn SliceStore>));
    let mark = Arc::new(PersistedConfigMark::over(Arc::clone(&failing) as Arc<dyn SliceStore>));
    mark.edits.follow(Arc::new(LeadingStandby));
    let (_host, publisher, _reloads) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(4, &[]));
    let inner = Arc::clone(&failing) as Arc<dyn SliceStore>;
    let store = WakeOnPersistSliceStore::new(inner, vec![NAME], Arc::clone(&mark), publisher, BusId(1));
    failing.fail_next_write_of(SliceKey::PairEdits);
    write_slice(&store, NAME, b"Hall");
    assert!(flash.load(SliceKey::PairEdits).is_err());
    mark.edits.save_what_was_not();
    assert!(flash.load(SliceKey::PairEdits).is_ok());
}

struct SlowFlash {
    inner: InMemorySliceStore,
    writing: Barrier,
    written: Barrier,
}

impl SliceStore for SlowFlash {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        self.inner.load(key)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        if key == SliceKey::PairEdits {
            self.writing.wait();
            self.written.wait();
        }
        self.inner.begin_write(key)
    }
}

#[test]
fn whoever_asks_about_the_changes_does_not_wait_for_the_flash() {
    let flash =
        Arc::new(SlowFlash { inner: InMemorySliceStore::new(), writing: Barrier::new(2), written: Barrier::new(2) });
    let mark = Arc::new(PersistedConfigMark::over(Arc::clone(&flash) as Arc<dyn SliceStore>));
    mark.edits.follow(Arc::new(LeadingStandby));
    let (_host, publisher, _reloads) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(4, &[]));
    let inner = Arc::clone(&flash) as Arc<dyn SliceStore>;
    let store = WakeOnPersistSliceStore::new(inner, vec![NAME], Arc::clone(&mark), publisher, BusId(1));
    let writer = std::thread::spawn(move || write_slice(&store, NAME, b"Hall"));
    flash.writing.wait();
    let (asked, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || asked.send(mark.edits.pending()));
    let pending = answered.recv_timeout(Duration::from_secs(2));
    flash.written.wait();
    writer.join().expect("written");
    assert_eq!(pending.expect("answered while the flash was busy"), [NAME.label()]);
}

struct LeadingStandby;

impl OwnWritesPort for LeadingStandby {
    fn stands_by(&self) -> bool {
        true
    }

    fn writes_in_the_lead(&self) -> bool {
        true
    }

    fn a_user_changed(&self, _key: SliceKey) -> bool {
        true
    }
}
