use super::*;

const HOME: u8 = 0;
const AWAY: u8 = 1;
const MARK: BirthMark = BirthMark { generation: 1, nonce: 7 };
const SWITCH: RecordRef = RecordRef { number: 4, mark: MARK };
const HOUR_MS: u64 = 3_600_000;

fn board(node: u8) -> SwitchBoard {
    let board = SwitchBoard::new();
    board.keep_own(node, |number| (number == SWITCH.number).then_some(MARK));
    board
}

fn tell(from: &SwitchBoard, from_ms: u64, to: &SwitchBoard, to_ms: u64) {
    let (clock_ms, entries) = from.entries(from_ms);
    let packed = SwitchPage::pack(&entries);
    to.hear(&SwitchPage::of(clock_ms, &packed), to_ms, |_| false);
}

fn lit(board: &SwitchBoard) -> Option<bool> {
    board.cluster_switch(SWITCH.number).and_then(|view| view.on)
}

#[test]
fn a_switch_nobody_turned_is_unknown_until_its_node_has_listened_and_off_from_then_on() {
    let home = board(HOME);
    assert_eq!(home.cluster_switch(SWITCH.number), Some(ClusterSwitchView { record: SWITCH, on: None }));
    home.settle();
    assert_eq!(lit(&home), Some(false));
    assert_eq!(home.cluster_switch(SWITCH.number + 1), None, "a channel that is no switch");
}

#[test]
fn a_node_that_cannot_listen_knows_its_switch_is_off_and_unknows_it_once_it_listens_again() {
    let home = board(HOME);
    home.note_deaf(true);
    assert_eq!(lit(&home), Some(false));
    home.note_deaf(false);
    assert_eq!(lit(&home), None, "a neighbour may still tell of a turn");
    home.note_deaf(true);
    home.turn(SWITCH, true, 10);
    home.note_deaf(false);
    assert_eq!(lit(&home), Some(true));
}

#[test]
fn a_turn_on_either_node_reaches_the_other_and_the_latest_turn_wins() {
    let (home, away) = (board(HOME), board(AWAY));
    tell(&home, 10, &away, 10);
    assert!(away.holds(SWITCH), "the neighbour learns of the switch before anybody turned it");
    assert!(away.turn(SWITCH, true, 20));
    tell(&away, 30, &home, 30);
    assert_eq!(lit(&home), Some(true));
    assert!(home.turn(SWITCH, false, 40));
    tell(&away, 50, &home, 50);
    assert_eq!(lit(&home), Some(false), "a repeat of the earlier turn changes nothing");
    tell(&home, 60, &away, 60);
    assert_eq!(lit(&away), Some(false));
}

#[test]
fn two_turns_of_one_millisecond_settle_on_one_value_everywhere() {
    let (home, away) = (board(HOME), board(AWAY));
    tell(&home, 10, &away, 10);
    home.turn(SWITCH, false, 20);
    away.turn(SWITCH, true, 20);
    tell(&home, 21, &away, 21);
    tell(&away, 21, &home, 21);
    assert_eq!((lit(&home), lit(&away)), (Some(true), Some(true)));
}

#[test]
fn a_restarted_node_takes_the_state_the_others_kept() {
    let (home, away) = (board(HOME), board(AWAY));
    tell(&home, HOUR_MS, &away, HOUR_MS);
    home.turn(SWITCH, true, HOUR_MS);
    tell(&home, HOUR_MS, &away, HOUR_MS);
    let restarted = board(HOME);
    tell(&restarted, 100, &away, HOUR_MS + 100);
    tell(&away, HOUR_MS + 200, &restarted, 200);
    assert_eq!((lit(&restarted), lit(&away)), (Some(true), Some(true)));
}

#[test]
fn after_a_split_the_latest_turn_wins_also_when_its_node_restarted_and_its_clock_is_behind() {
    let (home, away) = (board(HOME), board(AWAY));
    tell(&home, HOUR_MS, &away, HOUR_MS);
    away.turn(SWITCH, true, HOUR_MS + 1_000);
    let restarted = board(HOME);
    restarted.turn(SWITCH, true, 8_000);
    restarted.turn(SWITCH, false, 9_000);
    tell(&restarted, 10_000, &away, HOUR_MS + 60_000);
    assert_eq!(lit(&away), Some(true), "a clock behind is not yet comparable");
    tell(&away, HOUR_MS + 60_000, &restarted, 10_000);
    assert_eq!(lit(&restarted), Some(false), "the turn was one second ago and the other a minute ago");
    tell(&restarted, 10_100, &away, HOUR_MS + 60_100);
    assert_eq!(lit(&away), Some(false));
}

#[test]
fn a_number_made_again_starts_over_and_a_deleted_one_never_comes_back_from_a_neighbour() {
    let (home, away) = (board(HOME), board(AWAY));
    home.turn(SWITCH, true, 10);
    tell(&home, 20, &away, 20);
    let reborn = BirthMark { generation: 2, nonce: 9 };
    home.keep_own(HOME, |number| (number == SWITCH.number).then_some(reborn));
    tell(&away, 30, &home, 30);
    assert_eq!(home.cluster_switch(SWITCH.number).map(|view| (view.record.mark, view.on)), Some((reborn, None)));
    tell(&home, 40, &away, 40);
    assert_eq!(away.cluster_switch(SWITCH.number).map(|view| view.record.mark), Some(reborn));
    home.keep_own(HOME, |_| None);
    tell(&away, 50, &home, 50);
    assert_eq!(home.cluster_switch(SWITCH.number), None);
}

#[test]
fn a_neighbour_drops_a_switch_its_home_no_longer_has_and_hears_no_more_of_it() {
    let (home, away) = (board(HOME), board(AWAY));
    tell(&home, 10, &away, 10);
    away.drop_gone(|record| record == SWITCH);
    assert!(!away.holds(SWITCH));
    let (clock_ms, entries) = home.entries(20);
    away.hear(&SwitchPage::of(clock_ms, &SwitchPage::pack(&entries)), 20, |record| record == SWITCH);
    assert!(!away.holds(SWITCH));
}

#[test]
fn a_node_that_joins_another_cluster_keeps_only_its_own_switches() {
    let (home, away) = (board(HOME), board(AWAY));
    tell(&home, 10, &away, 10);
    for (cluster, away_holds) in [("House", true), ("House", true), ("Barn", false)] {
        home.belong_to(cluster);
        away.belong_to(cluster);
        assert_eq!((home.holds(SWITCH), away.holds(SWITCH)), (true, away_holds), "{cluster}");
    }
}
