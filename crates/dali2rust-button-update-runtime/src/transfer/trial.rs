use dali2rust_contracts::msg::DeviceFirmwareAction;

use super::{device, elapsed, Passive, Transfer, UpdateLink};
use crate::record::ButtonState;

// IEC 62386-105 §11.3.1.2
const RESTART_MS: u32 = 30_000;
const RESTART_POLL_MS: u32 = 2_000;
const TRIAL_MS: u32 = 30 * 60 * 1_000;
const VERDICT_TRIES: u32 = 5;
const VERDICT_RETRY_MS: u32 = 5_000;

impl<L: UpdateLink> Transfer<'_, L> {
    pub(super) fn restart_the_ready(&mut self) -> Result<(), Passive> {
        for short_address in self.in_state(ButtonState::Ready) {
            self.step(device(short_address, DeviceFirmwareAction::Restart))?;
        }
        let begun = self.link.now_ms();
        while self.any(|state| state == ButtonState::Ready) && elapsed(self.link.now_ms(), begun) < RESTART_MS {
            self.link.wait(RESTART_POLL_MS)?;
            self.meet_the_restarted()?;
        }
        self.judge_the_silent()?;
        self.keep();
        Ok(())
    }

    fn in_state(&self, state: ButtonState) -> Vec<u8> {
        self.record.buttons.iter().filter(|button| button.state == state).map(|button| button.short_address).collect()
    }

    fn mark(&mut self, short_address: u8, state: ButtonState) {
        let found = self.record.buttons.iter_mut().find(|button| button.short_address == short_address);
        if let Some(button) = found {
            button.state = state;
        }
        self.show();
    }

    fn meet_the_restarted(&mut self) -> Result<(), Passive> {
        for short_address in self.in_state(ButtonState::Ready) {
            if self.link.version(short_address)? == Some(self.record.version) {
                self.mark(short_address, ButtonState::Trying);
            } else if self.says_yes(device(short_address, DeviceFirmwareAction::QueryRestartEnabled))? {
                self.step(device(short_address, DeviceFirmwareAction::Restart))?;
            }
        }
        Ok(())
    }

    fn judge_the_silent(&mut self) -> Result<(), Passive> {
        for short_address in self.in_state(ButtonState::Ready) {
            let state = match self.link.version(short_address)? {
                Some(version) if version != self.record.version => ButtonState::WentBack,
                _ => ButtonState::Trying,
            };
            self.mark(short_address, state);
        }
        Ok(())
    }

    pub(super) fn try_the_image(&mut self) {
        if self.restart_the_ready().is_err() {
            self.settle(|state| state == ButtonState::Ready, ButtonState::Interrupted);
        }
        self.wait_out_the_trial();
        for short_address in self.in_state(ButtonState::Trying) {
            let state = self.judge(short_address);
            self.mark(short_address, state);
        }
    }

    fn wait_out_the_trial(&mut self) {
        let begun = self.link.now_ms();
        while self.any(|state| state == ButtonState::Trying) {
            let waited = elapsed(self.link.now_ms(), begun);
            if waited >= TRIAL_MS || self.link.wait(TRIAL_MS - waited).is_err() {
                break;
            }
        }
    }

    fn judge(&mut self, short_address: u8) -> ButtonState {
        for _ in 0..VERDICT_TRIES {
            match self.link.version(short_address) {
                Ok(Some(version)) if version == self.record.version => return ButtonState::Updated,
                Ok(Some(_)) => return ButtonState::WentBack,
                Ok(None) if self.link.wait(VERDICT_RETRY_MS).is_ok() => {}
                Ok(None) | Err(Passive) => return ButtonState::Interrupted,
            }
        }
        ButtonState::NoAnswer
    }
}
