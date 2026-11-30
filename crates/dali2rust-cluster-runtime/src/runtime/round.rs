use core::mem::MaybeUninit;

use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind, ClusterRecordTakeBackCommand, ClusterTakenRecord};
use dali2rust_domain::registry::{cluster_block, ClusterRecordReadPort, CLUSTER_RECORD_KINDS};

use crate::frame::NODE_COUNT;
use crate::info::{ClusterInfo, HeldNode, HeldRecord, InfoSet, BLOCK_SLOTS};
use crate::presence::{elapsed_ms, PresenceTiming};

use super::shared::{BlockState, ClusterPresence, ClusterPresenceReadPort, NodeView};

#[cfg(test)]
mod tests;

const MAX_TAKE_BACK_ATTEMPTS: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Listening { since_ms: u32 },
    Applying { sent_ms: u32, attempts: u8 },
    Settled,
}

pub(crate) struct BlockRound {
    steps: RoundSteps,
    offers: PsramBox<SlotOffers>,
}

pub(crate) struct RoundSteps {
    phase: Phase,
}

pub(crate) type SlotOffers = [Offer; BLOCK_SLOTS];

#[derive(Clone, Copy)]
pub(crate) struct RoundReads<'a> {
    pub(crate) presence: &'a ClusterPresence,
    pub(crate) info: &'a ClusterInfo,
    pub(crate) records: &'a dyn ClusterRecordReadPort,
    pub(crate) timing: PresenceTiming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RoundTurn {
    pub(crate) running: bool,
    pub(crate) own: u8,
    pub(crate) now_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refresh {
    Allowed,
    Withheld,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) best: Option<HeldRecord>,
    pub(crate) floor: u32,
}

impl Offer {
    fn clear(&mut self) {
        self.best = None;
        self.floor = 0;
    }

    fn take(&mut self, copy: Option<&HeldRecord>, floor: u32, live: Option<ClusterBirthMark>) {
        self.floor = self.floor.max(floor);
        let Some(copy) = copy.filter(|copy| live.is_none_or(|mark| mark == copy.mark)) else {
            return;
        };
        let rank = |held: &HeldRecord| (held.mark.generation, held.revision);
        if self.best.as_ref().is_none_or(|best| rank(best) < rank(copy)) {
            self.best = Some(copy.clone());
        }
    }
}

impl BlockRound {
    pub(crate) fn new() -> Self {
        Self { steps: RoundSteps::new(), offers: placed_offers() }
    }

    pub(crate) const fn settled(&self) -> bool {
        self.steps.settled()
    }

    pub(crate) fn advance(&mut self, turn: RoundTurn, reads: RoundReads<'_>) -> Vec<ClusterRecordTakeBackCommand> {
        let since_ms = match self.steps.phase {
            Phase::Listening { since_ms } => since_ms,
            _ => turn.now_ms,
        };
        let heard = turn.running && every_member_heard(turn, since_ms, reads);
        let offers = &mut self.offers;
        self.steps.step(turn, (heard, reads.timing), || take_back_intents(turn, reads, Refresh::Allowed, offers))
    }

    pub(crate) fn late(&mut self, turn: RoundTurn, reads: RoundReads<'_>) -> Vec<ClusterRecordTakeBackCommand> {
        if !turn.running || !self.settled() {
            return Vec::new();
        }
        take_back_intents(turn, reads, Refresh::Withheld, &mut self.offers)
    }

    pub(crate) fn deadline(&self, timing: PresenceTiming) -> Option<u32> {
        self.steps.deadline(timing)
    }
}

impl RoundSteps {
    pub(crate) const fn new() -> Self {
        Self { phase: Phase::Idle }
    }

    pub(crate) const fn settled(&self) -> bool {
        matches!(self.phase, Phase::Settled)
    }

    pub(crate) fn step(
        &mut self,
        turn: RoundTurn,
        (heard, timing): (bool, PresenceTiming),
        intents: impl FnOnce() -> Vec<ClusterRecordTakeBackCommand>,
    ) -> Vec<ClusterRecordTakeBackCommand> {
        let (due, attempts) = match (turn.running, self.phase) {
            (false, _) => (false, self.reset()),
            (true, Phase::Idle) => (heard, self.listen_from(turn.now_ms)),
            (true, Phase::Listening { since_ms }) => (heard || elapsed_ms(turn.now_ms, since_ms) >= timing.block_round_ms(), 1),
            (true, Phase::Applying { sent_ms, attempts }) => (self.retry_due(turn.now_ms, (sent_ms, attempts), timing), attempts + 1),
            (true, Phase::Settled) => (false, 0),
        };
        if !due {
            return Vec::new();
        }
        let intents = intents();
        self.phase = if intents.is_empty() { Phase::Settled } else { Phase::Applying { sent_ms: turn.now_ms, attempts } };
        intents
    }

    fn deadline(&self, timing: PresenceTiming) -> Option<u32> {
        match self.phase {
            Phase::Listening { since_ms } => Some(since_ms.wrapping_add(timing.block_round_ms())),
            Phase::Applying { sent_ms, .. } => Some(sent_ms.wrapping_add(timing.info_coalesce_ms())),
            Phase::Idle | Phase::Settled => None,
        }
    }

    fn reset(&mut self) -> u8 {
        self.phase = Phase::Idle;
        0
    }

    fn listen_from(&mut self, now_ms: u32) -> u8 {
        self.phase = Phase::Listening { since_ms: now_ms };
        1
    }

    fn retry_due(&mut self, now_ms: u32, (sent_ms, attempts): (u32, u8), timing: PresenceTiming) -> bool {
        if elapsed_ms(now_ms, sent_ms) < timing.info_coalesce_ms() {
            return false;
        }
        if attempts >= MAX_TAKE_BACK_ATTEMPTS {
            self.phase = Phase::Settled;
            return false;
        }
        true
    }
}

pub(crate) fn takes_block(running: bool, block: BlockState) -> bool {
    running && block != BlockState::Contested
}

pub(crate) fn speaks_for_itself(view: &NodeView, held: &HeldNode) -> bool {
    view.live && view.mac == held.mac
}

fn every_member_heard(turn: RoundTurn, since_ms: u32, reads: RoundReads<'_>) -> bool {
    let waited_ms = elapsed_ms(turn.now_ms, since_ms);
    (0..NODE_COUNT).filter(|node| *node != turn.own).all(|node| {
        let Some(view) = reads.presence.heard_node(node).filter(|view| view.live) else {
            return true;
        };
        let heard = reads.info.with_shown(node, turn.now_ms, |_, held| speaks_for_itself(&view, &held) && held.age_ms < waited_ms);
        heard.unwrap_or(false)
    })
}

fn gather_offers(turn: RoundTurn, reads: RoundReads<'_>, kind: ClusterRecordKind, offers: &mut SlotOffers) {
    let first = *cluster_block(turn.own).start();
    let live: [Option<ClusterBirthMark>; BLOCK_SLOTS] =
        core::array::from_fn(|index| reads.records.cluster_record(kind, first.saturating_add(index as u8)).map(|view| view.mark));
    offers.iter_mut().for_each(Offer::clear);
    for node in (0..NODE_COUNT).filter(|node| *node != turn.own) {
        let Some(view) = reads.presence.heard_node(node) else {
            continue;
        };
        reads.info.with_shown(node, turn.now_ms, |set, held| {
            if speaks_for_itself(&view, &held) {
                offer_of(set, (turn.own, kind), &live, offers);
            }
        });
    }
}

pub(crate) fn offer_of(
    set: &InfoSet,
    (own, kind): (u8, ClusterRecordKind),
    live: &[Option<ClusterBirthMark>; BLOCK_SLOTS],
    offers: &mut SlotOffers,
) {
    if set.own() != own {
        return;
    }
    let numbers = *cluster_block(own).start()..;
    for (((number, offer), copy), live) in numbers.zip(offers.iter_mut()).zip(set.takeback(kind)).zip(live) {
        let named = set.parts(kind).iter().flatten().map(|part| part.record).filter(|record| record.number == number);
        let named = named.filter(|record| record.mark.generation < u32::MAX);
        let (floor, vouched) = named.fold((0, false), |(floor, vouched), record| {
            let names_copy = copy.as_ref().is_some_and(|copy| copy.mark == record.mark);
            (floor.max(record.mark.generation), vouched || names_copy)
        });
        offer.take(copy.as_ref().filter(|_| vouched), floor, *live);
    }
}

fn take_back_intents(
    turn: RoundTurn,
    reads: RoundReads<'_>,
    refresh: Refresh,
    offers: &mut SlotOffers,
) -> Vec<ClusterRecordTakeBackCommand> {
    let first = *cluster_block(turn.own).start();
    let mut intents = Vec::new();
    for kind in CLUSTER_RECORD_KINDS {
        gather_offers(turn, reads, kind, offers);
        for (number, offer) in (first..).zip(offers.iter()) {
            intents.extend(intent(reads.records, (kind, number), offer, refresh));
        }
    }
    intents
}

pub(crate) fn intent(
    records: &dyn ClusterRecordReadPort,
    (kind, number): (ClusterRecordKind, u8),
    offer: &Offer,
    refresh: Refresh,
) -> Option<ClusterRecordTakeBackCommand> {
    let memory = records.cluster_generation(kind, number);
    let takes = match (records.cluster_record(kind, number), &offer.best) {
        (Some(live), Some(best)) => refresh == Refresh::Allowed && best.mark == live.mark && best.revision > live.revision,
        (None, Some(best)) => best.mark.generation > memory && best.mark.generation >= offer.floor,
        (_, None) => false,
    };
    let raises = offer.floor > memory;
    let record = offer.best.as_ref().filter(|_| takes).map(|best| ClusterTakenRecord { mark: best.mark, revision: best.revision, name: best.name.clone() });
    (takes || raises).then_some(ClusterRecordTakeBackCommand { kind, number, generation_floor: offer.floor, record })
}

fn placed_offers() -> PsramBox<SlotOffers> {
    // SAFETY: the loop writes each of the `BLOCK_SLOTS` offers of the place once and reads none.
    unsafe {
        PsramBox::new_with(|place: &mut MaybeUninit<SlotOffers>| {
            let first = place.as_mut_ptr().cast::<Offer>();
            for index in 0..BLOCK_SLOTS {
                first.add(index).write(Offer::default());
            }
        })
    }
}
