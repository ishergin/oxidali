use dali2rust_contracts::msg::{
    DeviceFirmwareAction, DeviceFirmwareAnswer, DeviceFirmwareStep, FirmwareBlockOutcome, FirmwareSessionAction,
};

use super::trial::{RESTART_MS, RESTART_POLL_MS};
use super::{device, elapsed, Attendance, Found, Occupant, Passive, Stop, Transfer, UpdateLink, SOMEONE_RECEIVES};
use crate::record::ButtonState;

pub(super) const BLOCKS_BETWEEN_LOOKS: u32 = 32;
// IEC 62386-105 §11.3.1.1
const PREPARATION_MS: u32 = 500;
const OPENING_ROUNDS: u32 = 3;
const OPENINGS_MAX: u8 = 8;
const ALIVE_TRIES: u32 = 2;
const RETURN_PATIENCE_MS: u32 = 30 * 60 * 1_000;
const RETURN_POLL_MS: u32 = 5_000;
const FINISH_TRIES: u32 = 3;
const PASSES_MAX: u8 = 3;
const PARTIAL_PASSES_MAX: u8 = 3;

enum Standing {
    InASession,
    Outside,
    Absent,
}

impl Attendance {
    fn count_the_pass(&mut self) {
        let partial = core::mem::take(&mut self.came_midway);
        if !core::mem::take(&mut self.took_part) {
            return;
        }
        if partial && self.partial_passes < PARTIAL_PASSES_MAX {
            self.partial_passes += 1;
        } else {
            self.passes += 1;
        }
    }
}

impl<L: UpdateLink> Transfer<'_, L> {
    pub(super) fn read_versions(&mut self) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            if self.record.buttons[at].state.wants_the_image() {
                self.sort_by_identity(at)?;
            }
        }
        self.keep();
        Ok(())
    }

    fn sort_by_identity(&mut self, at: usize) -> Result<(), Stop> {
        let occupant = self.occupant(self.record.buttons[at].short_address)?;
        let new = self.record.version;
        let button = &mut self.record.buttons[at];
        button.state = match occupant {
            Occupant::Another(_) => ButtonState::Replaced,
            Occupant::Same(Found { version, .. }) if version == new && button.joined => ButtonState::Trying,
            Occupant::Same(Found { version, .. }) if version == new => ButtonState::UpToDate,
            Occupant::Same(_) | Occupant::Unread => ButtonState::Left,
        };
        if let (Occupant::Same(Found { version, .. }), false) = (occupant, button.joined) {
            button.from_version = Some(version);
        }
        Ok(())
    }

    // IEC 62386-105 §9.6.2.1
    pub(super) fn renew_the_information(&mut self) -> Result<(), Stop> {
        if self.says_yes(SOMEONE_RECEIVES)? {
            self.send_the_information()?;
        }
        Ok(())
    }

    pub(super) fn gather(&mut self) -> Result<(), Stop> {
        if self.until_the_next_look > 0 {
            return Ok(());
        }
        self.look_at_each()?;
        if self.has(ButtonState::Ready) {
            return Ok(());
        }
        if self.has(ButtonState::Left) {
            self.open()?;
        }
        self.keep();
        if self.has(ButtonState::Receiving) {
            self.until_the_next_look = BLOCKS_BETWEEN_LOOKS;
        } else if self.record.any(ButtonState::wants_the_image) {
            self.pause(RETURN_POLL_MS)?;
        }
        Ok(())
    }

    fn look_at_each(&mut self) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            if self.record.buttons[at].state.wants_the_image() {
                let state = self.look(at)?;
                self.note_attendance(at, state);
            }
        }
        Ok(())
    }

    fn look(&mut self, at: usize) -> Result<ButtonState, Passive> {
        let button = self.record.buttons[at];
        Ok(match self.standing(button.short_address)? {
            Standing::Absent => ButtonState::Absent,
            Standing::InASession if button.joined => ButtonState::Receiving,
            Standing::Outside if button.joined && self.holds_the_image(button.short_address)? => ButtonState::Ready,
            Standing::InASession | Standing::Outside => ButtonState::Left,
        })
    }

    // IEC 62386-105 §9.5.2
    fn standing(&mut self, short_address: u8) -> Result<Standing, Passive> {
        if self.says_yes(device(short_address, DeviceFirmwareAction::QueryFeatures))? {
            return Ok(Standing::Outside);
        }
        for _ in 0..ALIVE_TRIES {
            if self.read(|link| link.presence(short_address))?.is_some() {
                return Ok(Standing::InASession);
            }
        }
        Ok(Standing::Absent)
    }

    pub(super) fn holds_the_image(&mut self, short_address: u8) -> Result<bool, Passive> {
        self.says_yes(device(short_address, DeviceFirmwareAction::QueryRestartEnabled))
    }

    fn note_attendance(&mut self, at: usize, state: ButtonState) {
        let now = self.link.now_ms();
        let cursor = self.unsent.cursor();
        let seen = &mut self.attendance[at];
        let mut state = state;
        if state == ButtonState::Absent {
            let since = *seen.absent_since.get_or_insert(now);
            if elapsed(now, since) >= RETURN_PATIENCE_MS {
                state = ButtonState::NoAnswer;
            }
        } else {
            if seen.absent_since.take().is_some() && state == ButtonState::Receiving {
                seen.came_midway = true;
                self.unsent.want_since(seen.last_block);
            }
            seen.last_block = cursor;
        }
        if state == ButtonState::Receiving {
            seen.took_part = true;
            if seen.passes >= PASSES_MAX {
                state = ButtonState::Incomplete;
            }
        }
        self.record.buttons[at].state = state;
    }

    fn open(&mut self) -> Result<(), Stop> {
        self.count_the_openings();
        let left = self.in_state(ButtonState::Left);
        if self.open_these(&left)? == FirmwareBlockOutcome::Faulty && left.len() > 1 {
            for short_address in self.in_state(ButtonState::Left) {
                self.start_afresh_if_nobody_joined()?;
                self.open_these(&[short_address])?;
            }
        }
        Ok(())
    }

    fn count_the_openings(&mut self) {
        for (button, seen) in self.record.buttons.iter_mut().zip(&mut self.attendance) {
            if button.state == ButtonState::Left {
                button.joined = false;
                seen.openings += 1;
                if seen.openings > OPENINGS_MAX {
                    button.state = ButtonState::Incomplete;
                }
            }
        }
    }

    fn pass_by_all_but_the_chosen(&mut self, chosen: &[u8]) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            let button = self.record.buttons[at];
            if button.state != ButtonState::Left || !chosen.contains(&button.short_address) {
                continue;
            }
            match self.occupant(button.short_address)? {
                Occupant::Same(_) => {}
                Occupant::Another(_) => self.mark(button.short_address, ButtonState::Replaced),
                Occupant::Unread => self.note_attendance(at, ButtonState::Absent),
            }
        }
        Ok(())
    }

    fn open_these(&mut self, chosen: &[u8]) -> Result<FirmwareBlockOutcome, Stop> {
        self.pass_by_all_but_the_chosen(chosen)?;
        let mut informed = FirmwareBlockOutcome::Faulty;
        for _ in 0..OPENING_ROUNDS {
            let left = self.still_left(chosen);
            if left.is_empty() {
                return Ok(informed);
            }
            self.start_each(&left)?;
            self.pause(PREPARATION_MS)?;
            informed = self.send_the_information()?;
            self.admit(&left, informed)?;
        }
        if matches!(informed, FirmwareBlockOutcome::Accepted | FirmwareBlockOutcome::NobodyReceives) {
            self.still_left(chosen).into_iter().for_each(|short_address| self.mark(short_address, ButtonState::Refused));
        }
        Ok(informed)
    }

    fn still_left(&self, chosen: &[u8]) -> Vec<u8> {
        self.in_state(ButtonState::Left).into_iter().filter(|short_address| chosen.contains(short_address)).collect()
    }

    fn start_each(&mut self, chosen: &[u8]) -> Result<(), Stop> {
        self.record.session_open = true;
        self.keep();
        for &short_address in chosen {
            self.step(device(short_address, DeviceFirmwareAction::StartTransfer))?;
        }
        Ok(())
    }

    fn send_the_information(&mut self) -> Result<FirmwareBlockOutcome, Stop> {
        let mut outcome = FirmwareBlockOutcome::Faulty;
        for _ in 0..OPENING_ROUNDS {
            outcome = self.carry(0)?;
            if outcome != FirmwareBlockOutcome::Faulty {
                break;
            }
        }
        Ok(outcome)
    }

    fn admit(&mut self, chosen: &[u8], informed: FirmwareBlockOutcome) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            let short_address = self.record.buttons[at].short_address;
            if !chosen.contains(&short_address) {
                continue;
            }
            match self.standing(short_address)? {
                Standing::InASession if informed == FirmwareBlockOutcome::Accepted => self.join(at),
                Standing::InASession | Standing::Outside => {}
                Standing::Absent => self.note_attendance(at, ButtonState::Absent),
            }
        }
        Ok(())
    }

    fn join(&mut self, at: usize) {
        self.record.buttons[at].joined = true;
        self.attendance[at].came_midway = self.unsent.is_under_way();
        self.unsent.want_all();
        self.note_attendance(at, ButtonState::Receiving);
    }

    pub(super) fn start_afresh_if_nobody_joined(&mut self) -> Result<(), Stop> {
        if !self.someone_joined() && self.says_yes(SOMEONE_RECEIVES)? {
            self.record.session_open &= !self.cancel_the_session()?;
            self.await_the_chosen()?;
        }
        Ok(())
    }

    fn someone_joined(&self) -> bool {
        self.record.buttons.iter().any(|button| button.joined)
    }

    // IEC 62386-105 §11.3.1.2
    fn await_the_chosen(&mut self) -> Result<(), Stop> {
        let begun = self.link.now_ms();
        self.pause(PREPARATION_MS)?;
        let chosen = self.record.buttons.iter().filter(|button| button.state.wants_the_image());
        for short_address in chosen.map(|button| button.short_address).collect::<Vec<_>>() {
            while self.read(|link| link.presence(short_address))?.is_none() && elapsed(self.link.now_ms(), begun) < RESTART_MS {
                self.pause(RESTART_POLL_MS)?;
            }
        }
        Ok(())
    }

    // IEC 62386-105 §11.3.2.2
    pub(super) fn finish(&mut self) -> Result<(), Stop> {
        for _ in 0..FINISH_TRIES {
            let answer = self.step(DeviceFirmwareStep::Session(FirmwareSessionAction::Finish))?;
            for short_address in self.in_state(ButtonState::Receiving) {
                if self.holds_the_image(short_address)? {
                    self.mark(short_address, ButtonState::Ready);
                }
            }
            if answer.is_some_and(DeviceFirmwareAnswer::is_yes) || !self.has(ButtonState::Receiving) {
                break;
            }
        }
        if self.has(ButtonState::Receiving) {
            self.look_at_each()?;
        }
        self.go_round_again();
        self.keep();
        Ok(())
    }

    fn go_round_again(&mut self) {
        self.until_the_next_look = 0;
        self.lost_in_a_row = 0;
        let nothing_taken = core::mem::take(&mut self.pass).was_for_nothing(self.record.pages);
        let answering = self.record.buttons.iter().filter(|button| button.state.may_be_in_the_session()).count();
        let deaf = nothing_taken && answering == 1;
        for (button, seen) in self.record.buttons.iter_mut().zip(&mut self.attendance) {
            seen.count_the_pass();
            if button.state == ButtonState::Receiving && (deaf || seen.passes >= PASSES_MAX) {
                button.state = ButtonState::Incomplete;
            }
        }
        if self.unsent.count() == 0 && self.has(ButtonState::Receiving) {
            self.unsent.want_all();
        }
        self.unsent.rewind();
    }
}
