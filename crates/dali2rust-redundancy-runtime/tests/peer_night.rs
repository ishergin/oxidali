mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusConfig, BusHost};
use dali2rust_contracts::msg::{NightMarks, NightScope};
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_redundancy_runtime::{run_pass, PeerNight, LAND_WITHIN_MS, PEER_WITHIN_MS};

use support::{join, part, Board};

const EVERY_ROOM: u32 = 0b111;
const THE_SECOND: NightScope = NightScope::Rooms(0b10);
const NOWHERE: NightMarks = NightMarks { house: false, rooms: 0 };

fn pair() -> (Arc<Board>, Arc<Board>) {
    let board = |standby, active| Board::boot(standby, active, Arc::new(InMemorySliceStore::new()));
    let (primary, standby) = (board(false, true), board(true, false));
    join(&primary, &standby);
    (primary, standby)
}

fn pass(night: &mut PeerNight, board: &Board, commands: usize) {
    night.follow(&board.deps, &run_pass(&board.deps));
    assert_eq!(night.step(&board.deps, 0), None);
    board.the_night_hears(commands);
}

#[test]
fn a_standby_has_the_night_of_the_leader_and_hears_only_what_changed() {
    let (primary, standby) = pair();
    let mut night = PeerNight::default();
    pass(&mut night, &standby, 0);
    primary.night.begins(NightScope::House);
    pass(&mut night, &standby, 1);
    assert_eq!(standby.night.is_in(), NightMarks { house: true, rooms: EVERY_ROOM });
    pass(&mut night, &standby, 0);
    primary.night.ends(THE_SECOND);
    pass(&mut night, &standby, 1);
    assert_eq!(standby.night.told_here(), primary.night.told_here());
    assert_eq!(standby.night.is_in(), NightMarks { house: true, rooms: 0b101 });
    primary.night.ends(NightScope::House);
    pass(&mut night, &standby, 1);
    assert_eq!(standby.night.is_in(), NOWHERE);
}

#[test]
fn a_standby_that_has_just_started_says_nothing_until_it_was_told_even_of_no_night() {
    let (primary, standby) = pair();
    standby.night.restarts();
    primary.night.waits();
    let mut returning = PeerNight::default();
    assert!(returning.step(&primary.deps, 0).is_some_and(|wait| wait > Duration::ZERO), "asked again");
    primary.the_night_hears(0);
    primary.night.peer_was_asked();
    let mut night = PeerNight::default();
    pass(&mut night, &standby, 1);
    assert!(standby.night.night().is_known);
    pass(&mut night, &standby, 0);
}

#[test]
fn a_silent_or_an_older_peer_and_one_that_has_not_asked_yet_change_nothing() {
    let (primary, standby) = pair();
    standby.night.begins(NightScope::House);
    let mut night = PeerNight::default();
    primary.night.waits();
    pass(&mut night, &standby, 0);
    primary.night.peer_was_asked();
    standby.link.speaks_the_old_firmware.store(true, Ordering::Relaxed);
    pass(&mut night, &standby, 0);
    standby.link.speaks_the_old_firmware.store(false, Ordering::Relaxed);
    part(&primary, &standby);
    pass(&mut night, &standby, 0);
    assert_eq!(standby.night.is_in().rooms, EVERY_ROOM);
}

#[test]
fn the_leader_asks_nobody_once_it_leads() {
    let (primary, standby) = pair();
    standby.night.begins(NightScope::House);
    pass(&mut PeerNight::default(), &primary, 0);
    assert_eq!(*standby.night.asked.lock().expect("asked"), 0);
    assert_eq!(primary.night.is_in(), NOWHERE);
}

#[test]
fn a_primary_that_returns_takes_the_night_before_it_keeps_its_own() {
    let (primary, standby) = pair();
    standby.leads(true);
    standby.night.begins(NightScope::House);
    primary.night.waits();
    let mut night = PeerNight::default();
    assert_eq!(night.step(&primary.deps, 0), Some(Duration::ZERO));
    assert!(night.step(&primary.deps, 1).is_some());
    assert!(primary.night.waits_for_the_peer(), "the night is on its way");
    primary.the_night_hears(1);
    assert_eq!(night.step(&primary.deps, 2), None);
    assert!(!primary.night.waits_for_the_peer());
    assert_eq!(primary.night.is_in().rooms, EVERY_ROOM);
}

#[test]
fn a_night_the_bus_did_not_take_is_asked_for_again() {
    let mut primary = Board::boot(false, true, Arc::new(InMemorySliceStore::new()));
    let standby = Board::boot(true, false, Arc::new(InMemorySliceStore::new()));
    let deaf = BusConfig { commands_ingress: 0, ..BusConfig::default() };
    let (_host, publisher, ()) = BusHost::spawn(deaf, |_| ());
    Arc::get_mut(&mut primary).expect("nobody else has it yet").deps.publisher = publisher;
    join(&primary, &standby);
    primary.night.waits();
    let mut night = PeerNight::default();
    for asked in 1..=2 {
        assert!(night.step(&primary.deps, 0).is_some_and(|wait| wait > Duration::ZERO));
        assert_eq!(*standby.night.asked.lock().expect("asked"), asked);
    }
    assert!(primary.night.waits_for_the_peer());
}

#[test]
fn every_turn_of_the_night_wakes_the_peer_and_so_does_a_night_found_at_the_start() {
    let (primary, _standby) = pair();
    let wakes = |night: &mut PeerNight| {
        primary.mark.lower();
        night.has_turned(&primary.deps, 0);
        primary.mark.is_raised()
    };
    let mut night = PeerNight::default();
    assert!(!wakes(&mut night));
    primary.night.begins(NightScope::House);
    assert!(wakes(&mut night));
    assert!(!wakes(&mut night));
    primary.night.ends(THE_SECOND);
    assert!(wakes(&mut night));
    assert!(wakes(&mut PeerNight::default()));
}

#[test]
fn a_primary_that_returns_hears_that_there_is_no_night_too() {
    let (primary, _standby) = pair();
    primary.night.waits();
    assert_eq!(PeerNight::default().step(&primary.deps, 0), Some(Duration::ZERO));
    primary.the_night_hears(1);
    assert!(!primary.night.waits_for_the_peer());
}

#[test]
fn a_primary_without_an_answer_keeps_the_night_itself_after_ten_seconds() {
    let (primary, standby) = pair();
    part(&primary, &standby);
    primary.night.waits();
    let mut night = PeerNight::default();
    assert!(night.step(&primary.deps, 0).is_some());
    assert!(night.step(&primary.deps, PEER_WITHIN_MS - 1).is_some());
    assert!(primary.night.waits_for_the_peer());
    assert_eq!(night.step(&primary.deps, PEER_WITHIN_MS), None);
    assert!(!primary.night.waits_for_the_peer());
}

#[test]
fn an_older_peer_and_a_night_that_never_lands_do_not_keep_the_primary_waiting() {
    let (primary, _standby) = pair();
    let mut night = PeerNight::default();
    primary.link.speaks_the_old_firmware.store(true, Ordering::Relaxed);
    primary.night.waits();
    assert_eq!(night.step(&primary.deps, 0), None);
    assert!(!primary.night.waits_for_the_peer());
    primary.link.speaks_the_old_firmware.store(false, Ordering::Relaxed);
    primary.night.waits();
    assert!(night.step(&primary.deps, 1).is_some());
    assert!(night.step(&primary.deps, LAND_WITHIN_MS).is_some());
    assert_eq!(night.step(&primary.deps, 1 + LAND_WITHIN_MS), None);
    assert!(!primary.night.waits_for_the_peer());
}

#[test]
fn a_peer_that_itself_waits_is_asked_again() {
    let (primary, standby) = pair();
    primary.night.waits();
    standby.night.waits();
    standby.night.begins(NightScope::House);
    let mut night = PeerNight::default();
    assert!(night.step(&primary.deps, 0).is_some_and(|wait| wait > Duration::ZERO));
    primary.the_night_hears(0);
    standby.night.peer_was_asked();
    assert_eq!(night.step(&primary.deps, 1_000), Some(Duration::ZERO));
    primary.the_night_hears(1);
    assert_eq!(primary.night.is_in().rooms, EVERY_ROOM);
}
