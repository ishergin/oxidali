use dali2rust_contracts::msg::{ClusterChannelKind, ClusterRecordKind};
use dali2rust_domain::registry::{
    cluster_block, ClusterCopyReadPort, ClusterPartKeys, ClusterPartReadPort, ClusterPartView, ClusterRecordNumbers,
    ClusterRecordReadPort, ClusterRecordView,
};
use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;

use super::*;
use crate::frame::{cluster_tag, BirthMark};

const TIMING: PresenceTiming = PresenceTiming::every_ms(160);
const QUICK: PresenceTiming = PresenceTiming::every_ms(16);
const LONG_NAME: &str = "A channel whose name fills most of the sixty-four bytes it may";
const MARK: BirthMark = BirthMark { generation: 1, nonce: 0xbeef };
const ALL_NUMBERS: u16 = u16::MAX;
const WATCH_MS: u32 = 10_000;

struct FullBlock {
    node: u8,
}

impl ClusterRecordReadPort for FullBlock {
    fn cluster_record(&self, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordView> {
        let home_node = self.node;
        Some(ClusterRecordView { kind, number, home_node, mark: MARK, name: LONG_NAME.to_owned(), revision: 1, holds: ClusterChannelKind::Lamps })
    }

    fn cluster_record_numbers(&self, _kind: ClusterRecordKind) -> ClusterRecordNumbers {
        ClusterRecordNumbers { first: *cluster_block(self.node).start(), live: ALL_NUMBERS }
    }

    fn cluster_generation(&self, _kind: ClusterRecordKind, _number: u8) -> u32 {
        MARK.generation
    }

    fn cluster_tombstone(&self, _kind: ClusterRecordKind, _number: u8) -> Option<dali2rust_contracts::msg::ClusterBirthMark> {
        None
    }
}

impl ClusterPartReadPort for FullBlock {
    fn cluster_part(&self, _kind: ClusterRecordKind, _adapter: u8, _local: u8) -> Option<ClusterPartView> {
        None
    }

    fn cluster_part_keys(&self, _kind: ClusterRecordKind) -> ClusterPartKeys {
        ClusterPartKeys::default()
    }
}

impl dali2rust_domain::registry::ClusterGroupMapReadPort for FullBlock {
    fn group_occupancy(&self, _adapter: u8) -> Option<dali2rust_domain::registry::GroupOccupancy> {
        None
    }

    fn group_name(&self, _adapter: u8, _group: u8) -> Option<dali2rust_contracts::msg::FixedText64> {
        None
    }

    fn unapplied_groups(&self, _adapter: u8) -> u16 {
        0
    }

    fn bound_lamps(&self, _adapter: u8) -> u64 {
        0
    }
}

impl ClusterCopyReadPort for FullBlock {
    fn cluster_copy(&self, _kind: ClusterRecordKind, _record: crate::frame::RecordRef) -> Option<ClusterRecordView> {
        None
    }

    fn cluster_copy_at(&self, _kind: ClusterRecordKind, _index: usize) -> Option<ClusterRecordView> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sent {
    at_ms: u32,
    closes_set: bool,
}

struct Rig {
    timing: PresenceTiming,
    announcer: Announcer,
    block: FullBlock,
    buffer: DatagramBuffer,
    sent: Vec<Sent>,
    split: bool,
    slot_held_until_ms: u32,
}

impl Rig {
    fn new(node: u8) -> Self {
        Self::timed(node, TIMING)
    }

    fn timed(node: u8, timing: PresenceTiming) -> Self {
        let buffer = [0; MAX_CLUSTER_DATAGRAM_BYTES];
        Self { timing, announcer: Announcer::new(), block: FullBlock { node }, buffer, sent: Vec::new(), split: false, slot_held_until_ms: 0 }
    }

    fn turn(&mut self, now_ms: u32, running: bool, hello: bool) {
        let node = self.block.node;
        let turn = Turn { running, node, now_ms, hello, split: self.split, timing: self.timing };
        let own = OwnInfo { records: &self.block, parts: &self.block, groups: &self.block, copies: &self.block };
        let slot_free = now_ms >= self.slot_held_until_ms;
        self.announcer.plan(turn, own, slot_free);
        if slot_free && self.announcer.page_due(now_ms) {
            let tag = cluster_tag("hall");
            let header = Header { cluster_tag: tag, sender_mac: [2; 6], boot_epoch: 1, node_no: node, seq: 0 };
            self.announcer.write_page(&mut self.buffer, &header, now_ms).expect("a page is written");
            self.sent.push(Sent { at_ms: now_ms, closes_set: !self.announcer.paging() });
        }
    }

    fn run(&mut self, from_ms: u32, to_ms: u32, hellos: &[u32]) {
        for now_ms in from_ms..to_ms {
            self.turn(now_ms, true, hellos.contains(&now_ms));
        }
    }

    fn set_starts(&self) -> Vec<u32> {
        let mut opens = true;
        let mut starts = Vec::new();
        for sent in &self.sent {
            if opens {
                starts.push(sent.at_ms);
            }
            opens = sent.closes_set;
        }
        starts
    }
}

#[test]
fn a_set_sent_while_two_boards_hold_the_node_number_never_counts_as_sent() {
    let mut rig = Rig::new(0);
    rig.run(0, WATCH_MS, &[]);
    assert!(rig.announcer.sets_sent(WATCH_MS)[1].is_some(), "a set went out before the split");
    rig.split = true;
    for now_ms in WATCH_MS..2 * WATCH_MS {
        rig.turn(now_ms, true, false);
        assert_eq!(rig.announcer.sets_sent(now_ms), [None; 2], "at {now_ms} ms");
    }
    let split_sets = rig.sent.iter().filter(|sent| sent.at_ms >= WATCH_MS && sent.closes_set).count();
    assert!(split_sets > 0, "sets go out during the split");
    rig.split = false;
    rig.turn(2 * WATCH_MS, true, false);
    assert_eq!(rig.announcer.sets_sent(2 * WATCH_MS), [None; 2], "the home may have heard only the other board");
}

#[test]
fn the_first_set_goes_out_once_the_coalescing_window_has_passed() {
    let mut rig = Rig::new(0);
    rig.run(0, TIMING.info_coalesce_ms(), &[]);
    assert!(rig.sent.is_empty());
    rig.run(TIMING.info_coalesce_ms(), TIMING.info_coalesce_ms() + 1, &[]);
    assert_eq!(rig.set_starts(), vec![TIMING.info_coalesce_ms()]);
}

#[test]
fn a_set_due_while_another_page_holds_the_slot_is_taken_from_the_registry_only_when_its_first_page_can_go() {
    let mut rig = Rig::new(0);
    let due_ms = TIMING.info_coalesce_ms();
    rig.slot_held_until_ms = due_ms + PAGE_GAP_MS - 1;
    for now_ms in 0..rig.slot_held_until_ms {
        rig.turn(now_ms, true, false);
        assert!(!rig.announcer.paging(), "nothing is taken while the slot is held, at {now_ms} ms");
    }
    rig.run(rig.slot_held_until_ms, rig.slot_held_until_ms + 1, &[]);
    assert_eq!(rig.set_starts(), vec![rig.slot_held_until_ms], "taken and sent in one turn");
}

#[test]
fn the_pages_of_one_set_go_out_a_page_gap_apart() {
    let mut rig = Rig::new(0);
    rig.run(0, 200, &[]);
    let set: Vec<u32> = rig.sent.iter().map(|sent| sent.at_ms).collect();
    assert!(set.len() > 1, "the full block takes more than one page: {set:?}");
    assert!(set.windows(2).all(|pair| pair[1] - pair[0] == PAGE_GAP_MS), "{set:?}");
    assert_eq!(rig.sent.iter().filter(|sent| sent.closes_set).count(), 1);
}

#[test]
fn while_a_set_goes_out_the_next_deadline_is_its_next_page_not_a_due_set() {
    let mut rig = Rig::timed(0, QUICK);
    let first_ms = QUICK.info_coalesce_ms();
    rig.run(0, first_ms + 1, &[]);
    assert!(rig.announcer.paging());
    rig.turn(first_ms + 1, true, true);
    let past_the_hello_ms = first_ms + 1 + QUICK.info_coalesce_ms() + 1;
    assert!(past_the_hello_ms < first_ms + PAGE_GAP_MS);
    rig.turn(past_the_hello_ms, true, false);
    assert_eq!(rig.announcer.deadline(), Some(first_ms + PAGE_GAP_MS));
}

#[test]
fn any_number_of_hellos_get_one_answer_after_the_node_s_own_delay() {
    let node = 3;
    let mut rig = Rig::new(node);
    rig.run(0, 400, &[]);
    let before = rig.set_starts().len();
    rig.run(400, 1_000, &[400, 401, 405, 450]);
    let answers: Vec<u32> = rig.set_starts().into_iter().skip(before).collect();
    assert_eq!(answers, vec![400 + hello_delay_ms_for(node)]);
}

#[test]
fn the_periodic_refresh_is_shifted_by_the_node_number() {
    let period = TIMING.info_refresh_ms();
    let shift = period / u32::from(NODE_COUNT);
    for node in [0_u8, 3] {
        let mut rig = Rig::new(node);
        rig.run(0, period * 2 + shift, &[]);
        let refreshes: Vec<u32> = rig.set_starts().into_iter().skip(1).collect();
        let first = if node == 0 { period } else { shift * u32::from(node) };
        assert_eq!(refreshes, vec![first, first + period], "node {node}");
    }
}

#[test]
fn a_node_that_is_not_running_announces_nothing() {
    let mut rig = Rig::new(0);
    for now_ms in 0..WATCH_MS {
        rig.turn(now_ms, false, true);
    }
    assert!(rig.sent.is_empty());
    assert_eq!(rig.announcer.deadline(), None);
}

const fn hello_delay_ms_for(node: u8) -> u32 {
    TIMING.info_coalesce_ms() * (1 + node as u32)
}

#[derive(Default)]
struct Proof {
    opened: u32,
    shown: Option<(u32, u8)>,
    behind: bool,
}

impl HandOverProof for Proof {
    fn opened(&self) -> u32 {
        self.opened
    }

    fn homes_opened_after(&self, _node: u8, since: u32) -> Option<u8> {
        let (ordinal, homes) = self.shown?;
        (ordinal > since && !self.behind).then_some(homes)
    }
}

fn stated_with(rig: &mut Rig, (standing, proof): (FaceStanding, &Proof), from_ms: u32) -> u8 {
    rig.announcer.note_standing(standing, proof);
    rig.run(from_ms, from_ms + WATCH_MS, &[]);
    rig.announcer.snapshot.scene_select_homes()
}

fn stated(rig: &mut Rig, standing: FaceStanding, from_ms: u32) -> u8 {
    stated_with(rig, (standing, &Proof::default()), from_ms)
}

const HOMES: u8 = 0b1010;
const NEW_FACE: ClusterFace = ClusterFace::Elsewhere { node: 2 };

fn face_with_homes() -> Rig {
    let mut rig = Rig::new(0);
    rig.announcer.note_scene_select_homes(HOMES);
    assert_eq!(stated(&mut rig, FaceStanding::Face, 0), HOMES);
    rig
}

fn shown(opened: u32, ordinal: u32, homes: u8) -> Proof {
    Proof { opened, shown: Some((ordinal, homes)), behind: false }
}

#[test]
fn a_node_that_was_never_the_face_announces_no_homes_even_while_it_settles() {
    let mut rig = Rig::new(0);
    rig.announcer.note_scene_select_homes(HOMES);
    assert_eq!(stated(&mut rig, FaceStanding::of(ClusterFace::Pending), 0), 0);
    assert_eq!(stated(&mut rig, FaceStanding::of(ClusterFace::Off), WATCH_MS), 0);
}

#[test]
fn a_face_that_settles_again_keeps_announcing_its_homes() {
    let mut rig = face_with_homes();
    assert_eq!(stated(&mut rig, FaceStanding::of(ClusterFace::Pending), WATCH_MS), HOMES);
    assert_eq!(stated(&mut rig, FaceStanding::of(ClusterFace::Publishing), 2 * WATCH_MS), HOMES);
}

#[test]
fn a_former_face_announces_its_homes_until_a_set_of_the_new_face_carries_every_one_of_them() {
    let mut rig = face_with_homes();
    let beside = FaceStanding::of(NEW_FACE);
    assert_eq!(stated_with(&mut rig, (beside, &shown(4, 4, 0)), WATCH_MS), HOMES);
    assert_eq!(stated(&mut rig, FaceStanding::of(ClusterFace::Pending), 2 * WATCH_MS), HOMES);
    assert_eq!(stated_with(&mut rig, (beside, &shown(5, 5, 0b0010)), 3 * WATCH_MS), HOMES);
    assert_eq!(stated_with(&mut rig, (beside, &shown(6, 6, 0b1011)), 4 * WATCH_MS), 0);
    assert_eq!(stated(&mut rig, FaceStanding::of(ClusterFace::Pending), 5 * WATCH_MS), 0, "a released node settling again");
}

#[test]
fn a_former_face_takes_no_hand_over_from_a_set_it_held_before_it_stepped_aside() {
    let mut rig = face_with_homes();
    let beside = FaceStanding::of(NEW_FACE);
    assert_eq!(stated_with(&mut rig, (beside, &shown(4, 4, HOMES)), WATCH_MS), HOMES);
    assert_eq!(stated_with(&mut rig, (beside, &shown(9, 4, HOMES)), 2 * WATCH_MS), HOMES, "no newer set arrived");
    assert_eq!(stated_with(&mut rig, (beside, &shown(9, 5, HOMES)), 3 * WATCH_MS), 0);
}

#[test]
fn a_former_face_takes_no_hand_over_while_a_newer_set_of_the_new_face_lost_a_page() {
    let mut rig = face_with_homes();
    let beside = FaceStanding::of(NEW_FACE);
    assert_eq!(stated_with(&mut rig, (beside, &shown(4, 4, 0)), WATCH_MS), HOMES);
    let behind = Proof { behind: true, ..shown(6, 5, HOMES) };
    assert_eq!(stated_with(&mut rig, (beside, &behind), 2 * WATCH_MS), HOMES);
    assert_eq!(stated_with(&mut rig, (beside, &shown(6, 6, HOMES)), 3 * WATCH_MS), 0);
}

#[test]
fn a_former_face_keeps_announcing_its_homes_while_no_node_is_the_face() {
    let mut rig = face_with_homes();
    assert_eq!(stated_with(&mut rig, (FaceStanding::of(ClusterFace::Off), &shown(1, 1, HOMES)), WATCH_MS), HOMES);
    let silent = FaceStanding::of(ClusterFace::FellSilent { node: 2 });
    assert_eq!(stated_with(&mut rig, (silent, &shown(2, 2, HOMES)), 2 * WATCH_MS), HOMES);
    assert_eq!(stated(&mut rig, FaceStanding::Face, 3 * WATCH_MS), HOMES, "a former face that is the face again");
}

#[test]
fn a_node_moved_to_another_cluster_announces_none_of_its_former_cluster_s_homes() {
    let mut rig = face_with_homes();
    rig.announcer.note_cluster(1);
    assert_eq!(stated(&mut rig, FaceStanding::Face, WATCH_MS), HOMES, "the cluster the homes were stated in");
    rig.announcer.note_cluster(2);
    assert_eq!(stated(&mut rig, FaceStanding::Face, 2 * WATCH_MS), 0);
}
