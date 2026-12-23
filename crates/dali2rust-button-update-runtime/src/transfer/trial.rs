use dali2rust_contracts::msg::DeviceFirmwareAction;

use super::{device, elapsed, Passive, Transfer, UpdateLink};
use crate::record::ButtonState;

// IEC 62386-105 §11.3.1.2
pub(super) const RESTART_MS: u32 = 30_000;
pub(super) const RESTART_POLL_MS: u32 = 2_000;
const TRIAL_MS: u32 = 30 * 60 * 1_000;
const VERDICT_TRIES: u32 = 5;
const VERDICT_RETRY_MS: u32 = 5_000;

impl<L: UpdateLink> Transfer<'_, L> {
    pub(super) fn restart_the_ready(&mut self) -> Result<(), Passive> {
        let ready = self.in_state(ButtonState::Ready);
        if !ready.is_empty() {
            self.record.settle(|state| state == ButtonState::Ready, ButtonState::Restarting);
            self.keep();
        }
        for short_address in ready {
            self.step(device(short_address, DeviceFirmwareAction::Restart))?;
        }
        self.meet_the_restarting()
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
            } else if self.says_yes(device(short_address, DeviceFirmwareAction::QueryRestartEnabled))? {
                self.step(device(short_address, DeviceFirmwareAction::Restart))?;
            }
        }
        Ok(())
    }

    fn judge_the_silent(&mut self) -> Result<(), Passive> {
        for short_address in self.in_state(ButtonState::Restarting) {
            let state = match self.version(short_address)? {
                Some(version) if version != self.record.version => ButtonState::WentBack,
                _ => ButtonState::Trying,
            };
            self.mark(short_address, state);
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
