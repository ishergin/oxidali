use dali2rust_contracts::msg::{
    DeviceFirmwareAction, DeviceFirmwareStep, FirmwareBlockOutcome, FirmwareSessionAction,
};

use super::{device, elapsed, Stop, Transfer, UpdateLink};
use crate::record::ButtonState;

pub(super) const BLOCKS_BETWEEN_LOOKS: u32 = 32;
// IEC 62386-105 §11.3.1.1
const PREPARATION_MS: u32 = 500;
const OPENING_ROUNDS: u32 = 3;
const OPENINGS_MAX: u8 = 8;
const ALIVE_TRIES: u32 = 2;
const RETURN_PATIENCE_MS: u32 = 30 * 60 * 1_000;
const RETURN_POLL_MS: u32 = 5_000;
const ROUNDS_MAX: u32 = 3;

impl<L: UpdateLink> Transfer<'_, L> {
    pub(super) fn read_versions(&mut self) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            if self.record.buttons[at].state.wants_the_image() {
                self.record.buttons[at].state = self.state_by_version(at)?;
            }
        }
        self.keep();
        Ok(())
    }

    fn state_by_version(&mut self, at: usize) -> Result<ButtonState, Stop> {
        let button = self.record.buttons[at];
        let first = button.state == ButtonState::Waiting;
        let version = self.link.version(button.short_address)?;
        if version == Some(self.record.version) {
            return Ok(if first { ButtonState::Updated } else { ButtonState::Trying });
        }
        if first {
            self.record.buttons[at].from_version = version.unwrap_or(button.from_version);
        }
        let holds = self.holds_the_image(button.short_address, first)?;
        Ok(if holds { ButtonState::Ready } else { ButtonState::Left })
    }

    fn holds_the_image(&mut self, short_address: u8, first: bool) -> Result<bool, Stop> {
        Ok(!first && self.says_yes(device(short_address, DeviceFirmwareAction::QueryRestartEnabled))?)
    }

    pub(super) fn gather(&mut self) -> Result<(), Stop> {
        if self.until_the_next_look > 0 {
            return Ok(());
        }
        self.until_the_next_look = BLOCKS_BETWEEN_LOOKS;
        self.look_at_each()?;
        if self.any(|state| state == ButtonState::Left) {
            self.open()?;
        }
        self.keep();
        if !self.any(|state| state == ButtonState::Receiving) && self.any(ButtonState::wants_the_image) {
            self.until_the_next_look = 0;
            self.pause(RETURN_POLL_MS)?;
        }
        Ok(())
    }

    fn look_at_each(&mut self) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            let before = self.record.buttons[at];
            if !before.state.wants_the_image() {
                continue;
            }
            let state = self.look(before.short_address)?;
            self.note_attendance(at, state);
        }
        Ok(())
    }

    // IEC 62386-105 §9.5.2
    fn look(&mut self, short_address: u8) -> Result<ButtonState, Stop> {
        if self.says_yes(device(short_address, DeviceFirmwareAction::QueryFeatures))? {
            return Ok(ButtonState::Left);
        }
        for _ in 0..ALIVE_TRIES {
            if self.link.answers(short_address)? {
                return Ok(ButtonState::Receiving);
            }
        }
        Ok(ButtonState::Absent)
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
                self.unsent.want_since(seen.last_block);
            }
            seen.last_block = cursor;
        }
        self.record.buttons[at].state = state;
    }

    fn open(&mut self) -> Result<(), Stop> {
        for _ in 0..OPENING_ROUNDS {
            self.start_each()?;
            self.pause(PREPARATION_MS)?;
            self.send_the_information()?;
            self.look_at_each()?;
            if !self.any(|state| state == ButtonState::Left) {
                return Ok(());
            }
        }
        self.settle(|state| state == ButtonState::Left, ButtonState::Refused);
        Ok(())
    }

    fn start_each(&mut self) -> Result<(), Stop> {
        for at in 0..self.record.buttons.len() {
            let button = self.record.buttons[at];
            if button.state != ButtonState::Left {
                continue;
            }
            if self.says_yes(device(button.short_address, DeviceFirmwareAction::StartTransfer))? {
                self.unsent.want_all();
                self.count_opening(at);
            }
        }
        Ok(())
    }

    fn count_opening(&mut self, at: usize) {
        self.attendance[at].openings += 1;
        if self.attendance[at].openings > OPENINGS_MAX {
            self.record.buttons[at].state = ButtonState::Incomplete;
        }
    }

    fn send_the_information(&mut self) -> Result<(), Stop> {
        for _ in 0..OPENING_ROUNDS {
            if self.carry(0)? != FirmwareBlockOutcome::Faulty {
                break;
            }
        }
        Ok(())
    }

    // IEC 62386-105 §11.3.2.2
    pub(super) fn finish(&mut self) -> Result<(), Stop> {
        self.step(DeviceFirmwareStep::Session(FirmwareSessionAction::Finish))?;
        for at in 0..self.record.buttons.len() {
            let button = self.record.buttons[at];
            let asked = button.state == ButtonState::Receiving;
            if asked && self.says_yes(device(button.short_address, DeviceFirmwareAction::QueryRestartEnabled))? {
                self.record.buttons[at].state = ButtonState::Ready;
            }
        }
        self.keep();
        self.restart_the_ready()?;
        self.go_round_again();
        Ok(())
    }

    fn go_round_again(&mut self) {
        self.until_the_next_look = 0;
        self.rounds += 1;
        if self.button_is_deaf() || self.rounds >= ROUNDS_MAX {
            self.settle(|state| state == ButtonState::Receiving, ButtonState::Incomplete);
        }
        if self.unsent.count() == 0 {
            self.unsent.want_all();
        }
        self.unsent.rewind();
    }
}
