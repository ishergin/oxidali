mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_redundancy_runtime::{run_pass, take_what_the_peer_changed, PassOutcome, Telling, BASES_PER_EDIT};
use dali2rust_redundancy_runtime::{QUICK_TELLS, REPLICATION_INTERVAL_MS, TELL_INTERVAL_MS};
use dali2rust_test_support::write_slice;
use support::{join, part, Board};

const NAME: SliceKey = SliceKey::PollerSettings;
const OTHER: SliceKey = SliceKey::Policies;
const TEXT: SliceKey = SliceKey::Rules { bank: 0 };
const REST: SliceKey = SliceKey::Rules { bank: 1 };

struct Pair {
    primary: Arc<Board>,
    standby: Arc<Board>,
}

impl Pair {
    fn in_step() -> Self {
        let primary = Board::boot(false, true, Arc::new(InMemorySliceStore::new()));
        let standby = Board::boot(true, false, Arc::new(InMemorySliceStore::new()));
        for key in [NAME, OTHER, TEXT, REST] {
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
    assert!(reader.base_of(&NAME.label()).unwrap().len() <= BASES_PER_EDIT);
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
