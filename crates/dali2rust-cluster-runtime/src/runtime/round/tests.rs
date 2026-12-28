use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::{fixed_text_64, ClusterBirthMark, ClusterChannelKind, FixedText32};
use dali2rust_domain::registry::{ClusterRecordNumbers, ClusterRecordView};

use super::*;
use crate::frame::{ChannelPart, InfoElement, PartFlags, Record, RecordRef};
use crate::info::placed_set;
use crate::runtime::fixed_boot_epoch;

const TIMING: PresenceTiming = PresenceTiming::every_ms(100);
const KIND: ClusterRecordKind = ClusterRecordKind::Channel;
const NUMBER: u8 = 83;

fn turn(now_ms: u32) -> RoundTurn {
    RoundTurn { running: true, own: 5, now_ms }
}

fn one_intent() -> Vec<ClusterRecordTakeBackCommand> {
    vec![ClusterRecordTakeBackCommand { kind: KIND, number: NUMBER, generation_floor: 1, record: None }]
}

#[test]
fn the_round_listens_until_every_member_was_heard_or_one_round_passed() {
    let mut round = RoundSteps::new();
    assert!(round.step(turn(0), (false, TIMING), || panic!("nothing is offered while listening")).is_empty());
    assert!(!round.settled());
    assert_eq!(round.deadline(TIMING), Some(TIMING.block_round_ms()));
    assert!(round.step(turn(TIMING.block_round_ms() - 1), (false, TIMING), || panic!("still listening")).is_empty());
    assert!(round.step(turn(TIMING.block_round_ms()), (false, TIMING), Vec::new).is_empty());
    assert!(round.settled(), "a round with nothing to take back settles");
}

#[test]
fn a_round_whose_members_were_all_heard_settles_before_its_bound() {
    let mut round = RoundSteps::new();
    round.step(turn(0), (false, TIMING), Vec::new);
    assert!(round.step(turn(10), (true, TIMING), Vec::new).is_empty());
    assert!(round.settled());
}

#[test]
fn take_backs_are_sent_again_until_none_is_wanted_and_at_most_three_times() {
    let mut round = RoundSteps::new();
    round.step(turn(0), (false, TIMING), Vec::new);
    assert_eq!(round.step(turn(5), (true, TIMING), one_intent).len(), 1);
    assert!(!round.settled(), "nothing is issued before the registry holds what was taken back");
    let coalesce = TIMING.info_coalesce_ms();
    assert!(round.step(turn(5 + coalesce - 1), (true, TIMING), || panic!("not yet")).is_empty());
    assert_eq!(round.step(turn(5 + coalesce), (true, TIMING), one_intent).len(), 1);
    assert_eq!(round.step(turn(5 + 2 * coalesce), (true, TIMING), one_intent).len(), 1);
    assert!(round.step(turn(5 + 3 * coalesce), (true, TIMING), one_intent).is_empty());
    assert!(round.settled(), "a refused take-back stops after its attempts");
}

#[test]
fn leaving_running_starts_the_round_again() {
    let mut round = RoundSteps::new();
    round.step(turn(0), (true, TIMING), Vec::new);
    assert!(round.settled());
    round.step(RoundTurn { running: false, ..turn(1) }, (true, TIMING), || panic!("not running"));
    assert!(!round.settled());
    assert!(round.step(turn(2), (false, TIMING), || panic!("listening again")).is_empty());
    assert!(!round.settled());
}

fn held(generation: u32, nonce: u32, revision: u32) -> HeldRecord {
    HeldRecord { mark: ClusterBirthMark { generation, nonce }, name: fixed_text_64("Hall"), revision }
}

struct Registry {
    live: Option<HeldRecord>,
    memory: u32,
}

impl ClusterRecordReadPort for Registry {
    fn cluster_record(&self, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordView> {
        let live = self.live.as_ref()?;
        let name = live.name.as_str().into();
        Some(ClusterRecordView { kind, number, home_node: 5, mark: live.mark, name, revision: live.revision, holds: ClusterChannelKind::Lamps })
    }

    fn cluster_record_numbers(&self, _kind: ClusterRecordKind) -> ClusterRecordNumbers {
        ClusterRecordNumbers::default()
    }

    fn cluster_generation(&self, _kind: ClusterRecordKind, _number: u8) -> u32 {
        self.memory
    }

    fn cluster_tombstone(&self, _kind: ClusterRecordKind, _number: u8) -> Option<dali2rust_contracts::msg::ClusterBirthMark> {
        None
    }
}

fn wanted_with(registry: &Registry, best: Option<HeldRecord>, floor: u32, refresh: Refresh) -> Option<(u32, Option<u32>)> {
    let command = intent(registry, (KIND, NUMBER), &Offer { best, floor }, refresh)?;
    Some((command.generation_floor, command.record.map(|record| record.mark.generation)))
}

fn wanted(registry: &Registry, best: Option<HeldRecord>, floor: u32) -> Option<(u32, Option<u32>)> {
    wanted_with(registry, best, floor, Refresh::Allowed)
}

#[test]
fn an_empty_position_adopts_a_copy_newer_than_its_memory() {
    let empty = Registry { live: None, memory: 0 };
    assert_eq!(wanted(&empty, Some(held(2, 7, 3)), 2), Some((2, Some(2))));
}

#[test]
fn a_record_deleted_on_purpose_is_not_taken_back() {
    let deleted = Registry { live: None, memory: 2 };
    assert_eq!(wanted(&deleted, Some(held(2, 7, 3)), 2), None);
}

#[test]
fn a_part_naming_a_newer_generation_raises_the_memory_without_a_record() {
    let empty = Registry { live: None, memory: 0 };
    assert_eq!(wanted(&empty, Some(held(2, 7, 3)), 4), Some((4, None)), "a copy below the floor is not taken");
    assert_eq!(wanted(&empty, None, 4), Some((4, None)));
    assert_eq!(wanted(&Registry { live: None, memory: 4 }, None, 4), None);
}

#[test]
fn a_live_record_is_only_refreshed_at_its_own_mark_with_a_higher_revision() {
    let live = Registry { live: Some(held(2, 7, 3)), memory: 2 };
    assert!(wanted(&live, Some(held(2, 7, 4)), 2).is_some());
    assert_eq!(wanted(&live, Some(held(2, 7, 3)), 2), None, "the same revision");
    assert_eq!(wanted(&live, Some(held(3, 1, 9)), 3), Some((3, None)), "another mark never replaces a live record");
    assert_eq!(wanted(&live, None, 5), Some((5, None)), "a live position still raises its memory");
    assert_eq!(wanted(&live, None, 2), None);
}

#[test]
fn after_the_round_a_live_record_is_never_refreshed_but_an_empty_position_is_still_taken() {
    let live = Registry { live: Some(held(2, 7, 3)), memory: 2 };
    assert_eq!(wanted_with(&live, Some(held(2, 7, 4)), 2, Refresh::Withheld), None);
    let empty = Registry { live: None, memory: 0 };
    assert_eq!(wanted_with(&empty, Some(held(2, 7, 3)), 2, Refresh::Withheld), Some((2, Some(2))));
}

#[test]
fn an_offer_keeps_the_newest_generation_then_the_highest_revision_and_the_highest_floor() {
    let mut offer = Offer::default();
    offer.take(Some(&held(2, 7, 9)), 2, None);
    offer.take(Some(&held(3, 1, 1)), 3, None);
    offer.take(Some(&held(3, 1, 4)), 0, None);
    offer.take(None, 5, None);
    assert_eq!(offer.best.map(|best| (best.mark.generation, best.revision)), Some((3, 4)));
    assert_eq!(offer.floor, 5);
}

#[test]
fn a_live_position_ranks_only_the_copies_of_its_own_mark() {
    let live = Some(ClusterBirthMark { generation: 2, nonce: 7 });
    let mut offer = Offer::default();
    offer.take(Some(&held(3, 1, 9)), 3, live);
    offer.take(Some(&held(2, 7, 6)), 2, live);
    offer.take(Some(&held(2, 7, 4)), 2, live);
    assert_eq!(offer.best.map(|best| (best.mark.generation, best.revision)), Some((2, 6)));
    assert_eq!(offer.floor, 3, "another mark still raises the floor");
}

const OWN: u8 = 5;
const SENDER: u8 = 2;
const MAC: [u8; 6] = [2, 0, 0, 0, 0, 2];

fn mark(generation: u32) -> ClusterBirthMark {
    ClusterBirthMark { generation, nonce: 7 }
}

fn copy_element(generation: u32) -> InfoElement<'static> {
    InfoElement::ChannelRecord(Record { id: RecordRef { number: NUMBER, mark: mark(generation) }, name: "Hall", revision: 3 })
}

fn part_element(group: u8, generation: u32) -> InfoElement<'static> {
    InfoElement::ChannelPart(ChannelPart {
        adapter: 0,
        channel: RecordRef { number: NUMBER, mark: mark(generation) },
        group,
        taken: false,
        flags: PartFlags { send: true, accept: true },
        revision: 1,
        desired_lamps: 0,
        written_lamps: 0,
    })
}

fn sent(elements: &[InfoElement<'_>]) -> PsramBox<InfoSet> {
    let mut set = placed_set();
    set.clear_for(SENDER, OWN);
    for element in elements {
        set.take(element);
    }
    set
}

fn offered(set: &InfoSet) -> (Option<u32>, u32) {
    let mut offers: [Offer; BLOCK_SLOTS] = Default::default();
    offer_of(set, (OWN, KIND), &[None; BLOCK_SLOTS], &mut offers);
    let slot = usize::from(NUMBER - *cluster_block(OWN).start());
    (offers[slot].best.as_ref().map(|best| best.mark.generation), offers[slot].floor)
}

#[test]
fn a_copy_is_offered_only_with_a_part_of_its_sender_that_names_its_mark() {
    assert_eq!(offered(&sent(&[copy_element(3), part_element(1, 3)])), (Some(3), 3));
    assert_eq!(offered(&sent(&[copy_element(3)])), (None, 0), "a copy no part of its sender names is not believed");
    assert_eq!(offered(&sent(&[copy_element(3), part_element(1, 2)])), (None, 2), "a part of another mark only raises");
    assert_eq!(offered(&sent(&[part_element(1, 4)])), (None, 4));
}

#[test]
fn the_last_generation_is_never_offered() {
    assert_eq!(offered(&sent(&[copy_element(u32::MAX), part_element(1, u32::MAX)])), (None, 0));
}

fn view(live: bool, mac: [u8; 6]) -> NodeView {
    NodeView {
        node: SENDER,
        mac,
        source: [0; 4],
        installation: FixedText32::new(),
        wire: SENDER,
        wire_protection: false,
        ha_face: None,
        flags: None,
        live,
        age_ms: 0,
        sequence_gaps: 0,
        split: false,
        settled_for_ms: None,
    }
}

#[test]
fn only_a_live_board_s_own_set_speaks_for_its_node() {
    let held = HeldNode { mac: MAC, set: 1, age_ms: 0, opened_age_ms: 0, skipped: 0 };
    assert!(speaks_for_itself(&view(true, MAC), &held));
    assert!(!speaks_for_itself(&view(false, MAC), &held));
    assert!(!speaks_for_itself(&view(true, [2, 0, 0, 0, 0, 9]), &held), "a set of another board under that number");
}

#[test]
fn a_contested_node_takes_nothing_back() {
    assert!(takes_block(true, BlockState::Listening));
    assert!(takes_block(true, BlockState::Settled));
    assert!(!takes_block(true, BlockState::Contested));
    assert!(!takes_block(false, BlockState::Listening));
}

#[test]
fn offers_left_from_an_earlier_kind_or_round_are_cleared_before_a_kind_is_gathered() {
    let (presence, info) = (ClusterPresence::new(TIMING, fixed_boot_epoch(1)), ClusterInfo::new());
    let registry = Registry { live: None, memory: 0 };
    let reads = RoundReads { presence: &presence, info: &info, records: &registry, timing: TIMING };
    let mut offers = placed_offers();
    offers.iter_mut().for_each(|offer| *offer = Offer { best: Some(held(3, 1, 1)), floor: 3 });
    let intents = take_back_intents(turn(0), reads, Refresh::Allowed, &mut offers);
    assert!(intents.is_empty(), "no node is heard, so nothing is offered: {intents:?}");
}
