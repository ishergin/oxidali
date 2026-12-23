use dali2rust_contracts::msg::{
    DeviceCommandScope, DeviceFirmwareAction, DeviceFirmwareAnswer, DeviceFirmwareStep, FirmwareBlockOutcome,
    FirmwareSessionAction,
};

use crate::package::Version;
use crate::record::{ButtonState, Phase, UpdateRecord};

mod blocks;
mod participants;
mod trial;

use blocks::Unsent;

const STEP_TRIES: u32 = 5;
const STEP_RETRY_MS: u32 = 100;
const CANCEL_ROUNDS: u32 = 3;
const RESUME_PATIENCE_MS: u32 = 60_000;
const RESUME_RETRY_MS: u32 = 1_000;
const FIRST_BLOCK_ESTIMATE_MS: u32 = 2_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Passive;

pub trait UpdateLink {
    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive>;
    fn block(&mut self, block: u32, from_frame: u8) -> Result<Option<FirmwareBlockOutcome>, Passive>;
    fn answers(&mut self, short_address: u8) -> Result<bool, Passive>;
    fn version(&mut self, short_address: u8) -> Result<Option<Version>, Passive>;
    fn now_ms(&self) -> u32;
    fn wait(&mut self, ms: u32) -> Result<(), Passive>;
    fn is_cancelled(&self) -> bool;
    fn keep(&mut self, record: &UpdateRecord);
    fn show(&mut self, record: &UpdateRecord, pace: Pace);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    pub blocks_left: u32,
    pub block_ms: u32,
}

impl Pace {
    #[must_use]
    pub const fn seconds_left(self) -> u32 {
        self.blocks_left.saturating_mul(self.block_ms) / 1_000
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Cancelled,
    Passive,
}

impl From<Passive> for Stop {
    fn from(_: Passive) -> Self {
        Self::Passive
    }
}

#[derive(Clone, Copy, Default)]
struct Attendance {
    openings: u8,
    absent_since: Option<u32>,
    last_block: u32,
}

pub struct Transfer<'a, L: UpdateLink> {
    link: &'a mut L,
    record: UpdateRecord,
    attendance: Vec<Attendance>,
    unsent: Unsent,
    rounds: u32,
    lost_in_a_row: u32,
    until_the_next_look: u32,
    block_ms: u32,
}

pub(crate) const fn elapsed(now: u32, since: u32) -> u32 {
    now.wrapping_sub(since)
}

const fn device(short_address: u8, action: DeviceFirmwareAction) -> DeviceFirmwareStep {
    DeviceFirmwareStep::Device { scope: DeviceCommandScope::Short(short_address), action }
}

impl<'a, L: UpdateLink> Transfer<'a, L> {
    #[must_use]
    pub fn new(link: &'a mut L, record: UpdateRecord) -> Self {
        Self {
            attendance: vec![Attendance::default(); record.buttons.len()],
            unsent: Unsent::from(record.next_block, record.pages),
            link,
            record,
            rounds: 0,
            lost_in_a_row: 0,
            until_the_next_look: 0,
            block_ms: FIRST_BLOCK_ESTIMATE_MS,
        }
    }

    #[must_use]
    pub fn run(mut self) -> UpdateRecord {
        if self.record.phase == Phase::Sending {
            let sent = self.wait_for_the_bus().and_then(|()| self.send_the_image());
            self.close(sent.err());
        }
        if self.record.phase == Phase::Trying {
            self.try_the_image();
            self.enter(self.last_phase());
        }
        self.record
    }

    fn wait_for_the_bus(&mut self) -> Result<(), Stop> {
        let begun = self.link.now_ms();
        let resumed = self.any(|state| state != ButtonState::Waiting);
        while self.link.step(DeviceFirmwareStep::Session(FirmwareSessionAction::QueryRunning)).is_err() {
            if !resumed || elapsed(self.link.now_ms(), begun) >= RESUME_PATIENCE_MS {
                return Err(Stop::Passive);
            }
            self.pause(RESUME_RETRY_MS)?;
        }
        Ok(())
    }

    fn send_the_image(&mut self) -> Result<(), Stop> {
        self.read_versions()?;
        while self.any(ButtonState::wants_the_image) {
            self.gather()?;
            match self.unsent.next() {
                _ if !self.any(|state| state == ButtonState::Receiving) => {}
                Some(block) => self.send(block)?,
                None => self.finish()?,
            }
        }
        Ok(())
    }

    fn close(&mut self, stopped: Option<Stop>) {
        let in_session = self.any(|state| matches!(state, ButtonState::Receiving | ButtonState::Incomplete));
        self.record.session_left_open = match stopped {
            Some(Stop::Passive) => in_session,
            Some(Stop::Cancelled) => !self.cancel_the_session().unwrap_or(false),
            None => in_session && !self.cancel_the_session().unwrap_or(false),
        };
        match stopped {
            Some(Stop::Cancelled) => self.settle(ButtonState::wants_the_image, ButtonState::Cancelled),
            Some(Stop::Passive) => self.settle(ButtonState::is_untried, ButtonState::Interrupted),
            None => {}
        }
        let trying = self.any(ButtonState::is_open);
        self.enter(if trying { Phase::Trying } else { self.last_phase() });
    }

    fn last_phase(&self) -> Phase {
        if self.any(|state| state == ButtonState::Cancelled) {
            Phase::Cancelled
        } else if self.any(|state| state == ButtonState::Interrupted) {
            Phase::Interrupted
        } else {
            Phase::Completed
        }
    }

    fn cancel_the_session(&mut self) -> Result<bool, Passive> {
        for _ in 0..CANCEL_ROUNDS {
            self.step(DeviceFirmwareStep::Session(FirmwareSessionAction::Cancel))?;
            let running = self.step(DeviceFirmwareStep::Session(FirmwareSessionAction::QueryRunning))?;
            if running == Some(DeviceFirmwareAnswer::Silence) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn enter(&mut self, phase: Phase) {
        self.record.phase = phase;
        self.keep();
    }

    fn keep(&mut self) {
        self.record.next_block = self.unsent.first();
        self.link.keep(&self.record);
        self.show();
    }

    fn show(&mut self) {
        let sending = self.record.phase == Phase::Sending;
        let blocks_left = if sending { self.unsent.count() } else { 0 };
        self.link.show(&self.record, Pace { blocks_left, block_ms: self.block_ms });
    }

    fn any(&self, wanted: impl Fn(ButtonState) -> bool) -> bool {
        self.record.buttons.iter().any(|button| wanted(button.state))
    }

    fn settle(&mut self, wanted: impl Fn(ButtonState) -> bool, state: ButtonState) {
        self.record.buttons.iter_mut().filter(|button| wanted(button.state)).for_each(|button| button.state = state);
    }

    fn pause(&mut self, ms: u32) -> Result<(), Stop> {
        self.link.wait(ms)?;
        if self.link.is_cancelled() { Err(Stop::Cancelled) } else { Ok(()) }
    }

    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive> {
        for _ in 0..STEP_TRIES {
            let answer = self.link.step(step)?;
            if answer.is_some() {
                return Ok(answer);
            }
            self.link.wait(STEP_RETRY_MS)?;
        }
        Ok(None)
    }

    fn says_yes(&mut self, step: DeviceFirmwareStep) -> Result<bool, Passive> {
        Ok(self.step(step)?.is_some_and(DeviceFirmwareAnswer::is_yes))
    }
}

pub fn close_the_left_session(link: &mut impl UpdateLink, record: &UpdateRecord) -> bool {
    Transfer::new(link, record.clone()).cancel_the_session().unwrap_or(false)
}

#[cfg(test)]
mod tests;
