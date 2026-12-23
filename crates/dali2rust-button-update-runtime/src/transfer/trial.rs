use dali2rust_contracts::msg::DeviceFirmwareAction;

use super::{device, elapsed, Passive, Transfer, UpdateLink};
use crate::record::{ButtonState, Phase};

// IEC 62386-105 §11.3.1.2
pub(super) const RESTART_MS: u32 = 30_000;
pub(super) const RESTART_POLL_MS: u32 = 2_000;
const TRIAL_MS: u32 = 30 * 60 * 1_000;
const VERDICT_TRIES: u32 = 5;
const VERDICT_RETRY_MS: u32 = 5_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum RestartOrder {
    #[default]
    NotGiven,
    Unknown,
    GivenToTheImage,
}

impl<L: UpdateLink> Transfer<'_, L> {
    pub(super) fn restart_the_ready(&mut self) -> Result<(), Passive> {
        let ready = self.in_state(ButtonState::Ready);
        if !ready.is_empty() {
            self.record.settle(|state| state == ButtonState::Ready, ButtonState::Restarting);
            self.keep();
        }
        let met = ready.into_iter().try_for_each(|short_address| self.restart(short_address)).and_then(|()| self.meet_the_restarting());
        if met.is_err() {
            self.spare_those_not_restarted();
        }
        met
    }

    fn restart(&mut self, short_address: u8) -> Result<(), Passive> {
        if !self.holds_the_image(short_address)? {
            return Ok(());
        }
        let restart = device(short_address, DeviceFirmwareAction::Restart);
        let answer = self.link.step(restart)?;
        self.order_of(short_address, RestartOrder::GivenToTheImage);
        if answer.is_none() {
            self.step(restart)?;
        }
        Ok(())
    }

    fn order_of(&mut self, short_address: u8, order: RestartOrder) {
        let buttons = self.record.buttons.iter().zip(&mut self.attendance);
        buttons.filter(|(button, _)| button.short_address == short_address).for_each(|(_, seen)| seen.restart = order);
    }

    fn spare_those_not_restarted(&mut self) {
        for (button, seen) in self.record.buttons.iter_mut().zip(&self.attendance) {
            if button.state == ButtonState::Restarting && seen.restart == RestartOrder::NotGiven {
                button.state = ButtonState::Ready;
            }
        }
    }

    fn meet_the_restarting(&mut self) -> Result<(), Passive> {
        if !self.has(ButtonState::Restarting) {
            return Ok(());
        }
        let begun = self.link.now_ms();
        while self.has(ButtonState::Restarting) && elapsed(self.link.now_ms(), begun) < RESTART_MS {
            self.link.wait(RESTART_POLL_MS)?;
            self.meet_the_restarted()?;
        }
        self.judge_the_silent()?;
        self.keep();
        Ok(())
    }

    fn meet_the_restarted(&mut self) -> Result<(), Passive> {
        for short_address in self.in_state(ButtonState::Restarting) {
            if self.version(short_address)? == Some(self.record.version) {
                self.mark(short_address, ButtonState::Trying);
            } else {
                self.restart(short_address)?;
            }
        }
        Ok(())
    }

    fn judge_the_silent(&mut self) -> Result<(), Passive> {
        for at in 0..self.record.buttons.len() {
            let button = self.record.buttons[at];
            if button.state == ButtonState::Restarting {
                let version = self.version(button.short_address)?;
                let order = core::mem::take(&mut self.attendance[at].restart);
                let untried = if self.record.phase == Phase::Sending { ButtonState::Left } else { ButtonState::Interrupted };
                let state = match (version, order) {
                    (Some(version), _) if version == self.record.version => ButtonState::Trying,
                    (Some(_), RestartOrder::GivenToTheImage) => ButtonState::WentBack,
                    (None, RestartOrder::GivenToTheImage | RestartOrder::Unknown) => ButtonState::Trying,
                    _ => untried,
                };
                self.mark(button.short_address, state);
            }
        }
        Ok(())
    }

    pub(super) fn try_the_image(&mut self) {
        if self.meet_the_restarting().is_err() {
            self.record.settle(|state| state == ButtonState::Restarting, ButtonState::Unjudged);
        }
        self.wait_out_the_trial();
        for short_address in self.in_state(ButtonState::Trying) {
            let state = self.judge(short_address);
            self.mark(short_address, state);
        }
    }

    fn wait_out_the_trial(&mut self) {
        let begun = self.link.now_ms();
        while self.has(ButtonState::Trying) {
            let waited = elapsed(self.link.now_ms(), begun);
            if waited >= TRIAL_MS || self.link.wait(TRIAL_MS - waited).is_err() {
                break;
            }
        }
    }

    fn judge(&mut self, short_address: u8) -> ButtonState {
        for _ in 0..VERDICT_TRIES {
            match self.version(short_address) {
                Ok(Some(version)) if version == self.record.version => return ButtonState::Updated,
                Ok(Some(_)) => return ButtonState::WentBack,
                Ok(None) if self.link.wait(VERDICT_RETRY_MS).is_ok() => {}
                Ok(None) | Err(Passive) => return ButtonState::Unjudged,
            }
        }
        ButtonState::NoAnswer
    }
}
