use dali2rust_contracts::msg::{FirmwareBlockOutcome, FirmwarePauseCause};

use super::{elapsed, Stop, Transfer, UpdateLink};

const BLOCK_TRIES: u32 = 8;
const LOST_BLOCKS_OF_A_DEAF_BUTTON: u32 = 3;
const IDLE_PAUSES_MAX: u32 = 20;
const CONTENDED_PAUSE_MS: u32 = 100;
const QUIESCENT_PAUSE_MS: u32 = 1_000;
const PACE_SHARE: u32 = 8;

pub(super) struct Unsent {
    wanted: Vec<bool>,
    cursor: usize,
}

impl Unsent {
    pub fn from(next_block: u32, pages: u32) -> Self {
        let wanted: Vec<bool> = (0..=pages).map(|block| block > 0 && block >= next_block).collect();
        Self { wanted, cursor: next_block as usize }
    }

    pub fn next(&mut self) -> Option<u32> {
        self.cursor = (self.cursor..self.wanted.len()).find(|&block| self.wanted[block])?;
        u32::try_from(self.cursor).ok()
    }

    pub fn is_under_way(&self) -> bool {
        self.cursor > 1
    }

    pub fn cursor(&self) -> u32 {
        self.cursor as u32
    }

    pub fn leave(&mut self, block: u32, accepted: bool) {
        self.cursor = block as usize + 1;
        if let Some(wanted) = self.wanted.get_mut(block as usize) {
            *wanted &= !accepted;
        }
    }

    pub fn want_since(&mut self, block: u32) {
        let since = if block as usize > self.cursor { 1 } else { block.max(1) as usize };
        let until = if since == 1 { self.wanted.len() } else { self.cursor };
        self.wanted.iter_mut().take(until).skip(since).for_each(|wanted| *wanted = true);
    }

    pub fn want_all(&mut self) {
        self.wanted.iter_mut().skip(1).for_each(|wanted| *wanted = true);
    }

    pub fn rewind(&mut self) {
        self.cursor = 1;
    }

    pub fn count(&self) -> u32 {
        self.wanted.iter().filter(|wanted| **wanted).count() as u32
    }

    pub fn first(&self) -> u32 {
        self.wanted.iter().position(|wanted| *wanted).unwrap_or(self.wanted.len()) as u32
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Pass {
    offered: u32,
    accepted: u32,
}

impl Pass {
    pub const fn was_for_nothing(self, pages: u32) -> bool {
        self.offered >= pages && self.accepted == 0
    }
}

impl<L: UpdateLink> Transfer<'_, L> {
    pub(super) fn send(&mut self, block: u32) -> Result<(), Stop> {
        let begun = self.link.now_ms();
        let deaf = self.lost_in_a_row >= LOST_BLOCKS_OF_A_DEAF_BUTTON;
        let accepted = self.repeat(block, if deaf { 1 } else { BLOCK_TRIES })?;
        self.pass.offered += 1;
        if accepted {
            self.pass.accepted += 1;
            self.lost_in_a_row = 0;
            self.note_the_pace(elapsed(self.link.now_ms(), begun));
        } else {
            self.lost_in_a_row += 1;
        }
        self.unsent.leave(block, accepted);
        self.until_the_next_look = self.until_the_next_look.saturating_sub(1);
        self.show();
        self.stop_if_cancelled()
    }

    fn note_the_pace(&mut self, taken: u32) {
        let known = self.block_ms.unwrap_or(taken);
        self.block_ms = Some((known * (PACE_SHARE - 1) + taken) / PACE_SHARE);
    }

    fn repeat(&mut self, block: u32, tries: u32) -> Result<bool, Stop> {
        for _ in 0..tries {
            match self.carry(block)? {
                FirmwareBlockOutcome::Accepted => return Ok(true),
                FirmwareBlockOutcome::Faulty => {}
                FirmwareBlockOutcome::NobodyReceives | FirmwareBlockOutcome::Paused { .. } => {
                    self.until_the_next_look = 0;
                    return Ok(false);
                }
            }
            self.stop_if_cancelled()?;
        }
        Ok(false)
    }

    // IEC 62386-105 §9.6.2.2
    pub(super) fn carry(&mut self, block: u32) -> Result<FirmwareBlockOutcome, Stop> {
        let (mut from_frame, mut idle) = (0, 0);
        loop {
            let outcome = self.link.block(block, from_frame)?.unwrap_or(FirmwareBlockOutcome::Faulty);
            let FirmwareBlockOutcome::Paused { next_frame, cause } = outcome else { return Ok(outcome) };
            idle = if next_frame > from_frame || cause == FirmwarePauseCause::Preempted { 0 } else { idle + 1 };
            if idle > IDLE_PAUSES_MAX {
                return Ok(outcome);
            }
            from_frame = next_frame;
            self.sit_out(cause)?;
        }
    }

    fn sit_out(&mut self, cause: FirmwarePauseCause) -> Result<(), Stop> {
        match cause {
            FirmwarePauseCause::Preempted => Ok(()),
            FirmwarePauseCause::Passive => Err(Stop::Passive),
            FirmwarePauseCause::Quiescent => self.pause(QUIESCENT_PAUSE_MS),
            FirmwarePauseCause::Contended => self.pause(CONTENDED_PAUSE_MS),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: u32 = 10;

    fn rest(mut unsent: Unsent) -> Vec<u32> {
        std::iter::from_fn(|| unsent.next().inspect(|&block| unsent.leave(block, true))).collect()
    }

    #[test]
    fn a_transfer_goes_on_from_its_checkpoint_and_never_offers_the_information_block() {
        assert_eq!(rest(Unsent::from(0, 3)), [1, 2, 3]);
        assert_eq!(rest(Unsent::from(2, 3)), [2, 3]);
        assert_eq!(rest(Unsent::from(4, 3)), []);
    }

    #[test]
    fn a_lost_block_is_offered_again_after_the_rewind_and_an_accepted_one_is_not() {
        let mut unsent = Unsent::from(1, 3);
        unsent.leave(1, true);
        unsent.leave(2, false);
        unsent.leave(3, true);
        assert_eq!((unsent.next(), unsent.count(), unsent.first()), (None, 1, 2));
        unsent.rewind();
        assert_eq!(rest(unsent), [2]);
    }

    #[test]
    fn what_a_button_missed_is_sent_again_and_nothing_else() {
        let mut unsent = Unsent::from(1, PAGES);
        (1..=6).for_each(|block| unsent.leave(block, true));
        unsent.want_since(5);
        unsent.rewind();
        assert_eq!(rest(unsent), [5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn a_button_away_over_the_turn_of_the_round_misses_everything() {
        let mut unsent = Unsent::from(1, PAGES);
        (1..=PAGES).for_each(|block| unsent.leave(block, true));
        unsent.rewind();
        unsent.want_since(9);
        assert_eq!(unsent.count(), PAGES);
    }
}
