use dali2rust_contracts::msg::{
    DeviceCommandScope, DeviceFirmwareAction, DeviceFirmwareAnswer, DeviceFirmwareStep, FirmwareBlockOutcome,
    FirmwareSessionAction,
};

use crate::package::{Serial, Version};
use crate::record::{ButtonState, Phase, UpdateRecord};

mod blocks;
mod participants;
mod trial;

use blocks::{Pass, Unsent};
use trial::RestartOrder;

const ASK_TRIES: u32 = 5;
const ASK_RETRY_MS: u32 = 100;
const CANCEL_ROUNDS: u32 = 3;
const TAKE_BACK_ROUNDS: u32 = 3;
const SERIAL_READS: u32 = 3;
const RESUME_PATIENCE_MS: u32 = 60_000;
const RESUME_RETRY_MS: u32 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Passive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading<T> {
    Got(T),
    Silence,
    NotAsked,
}

impl<T> Reading<T> {
    pub fn got(self) -> Option<T> {
        match self {
            Self::Got(value) => Some(value),
            Self::Silence | Self::NotAsked => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub serial: Serial,
    pub version: Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Occupant {
    Chosen(Version),
    Stranger,
    Unread,
}

pub trait UpdateLink {
    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive>;
    fn block(&mut self, block: u32, from_frame: u8) -> Result<Option<FirmwareBlockOutcome>, Passive>;
    fn presence(&mut self, short_address: u8) -> Result<Reading<()>, Passive>;
    fn identity(&mut self, short_address: u8) -> Result<Reading<Found>, Passive>;
    fn now_ms(&self) -> u32;
    fn wait(&mut self, ms: u32) -> Result<(), Passive>;
    fn is_cancelled(&self) -> bool;
    fn keep(&mut self, record: &UpdateRecord);
    fn show(&mut self, record: &UpdateRecord, pace: Pace);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    pub blocks_left: u32,
    pub block_ms: Option<u32>,
}

impl Pace {
    #[must_use]
    pub fn seconds_left(self) -> Option<u32> {
        self.block_ms.map(|block_ms| self.blocks_left.saturating_mul(block_ms) / 1_000)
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
    passes: u8,
    partial_passes: u8,
    took_part: bool,
    came_midway: bool,
    unread_restarts: u8,
    absent_since: Option<u32>,
    last_block: u32,
    restart: RestartOrder,
}

pub struct Transfer<'a, L: UpdateLink> {
    link: &'a mut L,
    record: UpdateRecord,
    resumed: bool,
    kept: Option<UpdateRecord>,
    attendance: Vec<Attendance>,
    unsent: Unsent,
    pass: Pass,
    lost_in_a_row: u32,
    until_the_next_look: u32,
    block_ms: Option<u32>,
}

pub(crate) const fn elapsed(now: u32, since: u32) -> u32 {
    now.wrapping_sub(since)
}

const fn device(short_address: u8, action: DeviceFirmwareAction) -> DeviceFirmwareStep {
    DeviceFirmwareStep::Device { scope: DeviceCommandScope::Short(short_address), action }
}

const SOMEONE_RECEIVES: DeviceFirmwareStep = DeviceFirmwareStep::Session(FirmwareSessionAction::QueryRunning);

impl<'a, L: UpdateLink> Transfer<'a, L> {
    #[must_use]
    pub fn new(link: &'a mut L, record: UpdateRecord) -> Self {
        Self {
            attendance: vec![Attendance::default(); record.buttons.len()],
            unsent: Unsent::from(record.next_block, record.pages),
            link,
            record,
            resumed: false,
            kept: None,
            pass: Pass::default(),
            lost_in_a_row: 0,
            until_the_next_look: 0,
            block_ms: None,
        }
    }

    #[must_use]
    pub fn resumed(mut self) -> Self {
        let kept = Some(self.record.clone());
        for (button, seen) in self.record.buttons.iter().zip(&mut self.attendance) {
            if button.state == ButtonState::Restarting {
                seen.restart = RestartOrder::Unknown;
            }
        }
        Self { resumed: true, kept, ..self }
    }

    #[must_use]
    pub fn run(mut self) -> UpdateRecord {
        if self.record.phase == Phase::Sending {
            self.keep();
            let sent = self.take_the_bus().and_then(|()| self.send_the_image());
            self.close(sent.err());
        }
        if self.record.phase == Phase::Trying {
            self.try_the_image();
            self.enter(self.record.last_phase());
        }
        self.record
    }

    fn take_the_bus(&mut self) -> Result<(), Stop> {
        let begun = self.link.now_ms();
        while self.link.step(SOMEONE_RECEIVES).is_err() {
            if !self.resumed || elapsed(self.link.now_ms(), begun) >= RESUME_PATIENCE_MS {
                return Err(Stop::Passive);
            }
            self.pause(RESUME_RETRY_MS)?;
        }
        self.stop_if_cancelled()?;
        self.start_afresh_if_nobody_joined()
    }

    fn send_the_image(&mut self) -> Result<(), Stop> {
        self.read_versions()?;
        self.renew_the_information()?;
        loop {
            self.stop_if_cancelled()?;
            self.restart_the_ready()?;
            if !self.record.any(ButtonState::wants_the_image) {
                return Ok(());
            }
            self.gather()?;
            match self.unsent.next() {
                _ if self.has(ButtonState::Ready) || !self.has(ButtonState::Receiving) => {}
                Some(block) => self.send(block)?,
                None => self.finish()?,
            }
        }
    }

    fn close(&mut self, stopped: Option<Stop>) {
        if stopped != Some(Stop::Passive) {
            self.record.session_open = self.leaves_the_session_open(stopped);
        }
        self.record.cancelled |= self.link.is_cancelled();
        if stopped.is_some() {
            self.record.interrupt();
        }
        if self.record.any(ButtonState::got_the_image) {
            self.record.sent = self.record.pages;
        }
        self.enter(self.record.phase_after_the_transfer());
    }

    fn leaves_the_session_open(&mut self, stopped: Option<Stop>) -> bool {
        if stopped == Some(Stop::Cancelled) && self.take_the_image_back().is_err() {
            return true;
        }
        let proved = stopped.is_none() && !self.record.any(ButtonState::may_be_in_the_session);
        self.record.session_open && !proved && !self.cancel_the_session().unwrap_or(false)
    }

    fn take_the_image_back(&mut self) -> Result<(), Passive> {
        for short_address in self.in_state(ButtonState::Ready) {
            match self.occupant(short_address)? {
                Occupant::Chosen(_) => self.wipe_the_image(short_address)?,
                Occupant::Stranger => self.mark(short_address, ButtonState::Replaced),
                Occupant::Unread => {}
            }
        }
        Ok(())
    }

    fn wipe_the_image(&mut self, short_address: u8) -> Result<(), Passive> {
        for _ in 0..TAKE_BACK_ROUNDS {
            self.step(device(short_address, DeviceFirmwareAction::StartTransfer))?;
            if !self.holds_the_image(short_address)? {
                break;
            }
        }
        Ok(())
    }

    fn cancel_the_session(&mut self) -> Result<bool, Passive> {
        for _ in 0..CANCEL_ROUNDS {
            self.step(DeviceFirmwareStep::Session(FirmwareSessionAction::Cancel))?;
            if self.step(SOMEONE_RECEIVES)? == Some(DeviceFirmwareAnswer::Silence) {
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
        self.record.cancelled |= self.link.is_cancelled();
        self.count_what_is_sent();
        if self.kept.as_ref() != Some(&self.record) {
            self.link.keep(&self.record);
            self.kept = Some(self.record.clone());
        }
        self.show();
    }

    fn count_what_is_sent(&mut self) {
        if self.record.phase == Phase::Sending {
            self.record.next_block = self.unsent.first();
            self.record.sent = self.record.pages.saturating_sub(self.unsent.count());
        }
    }

    fn show(&mut self) {
        self.count_what_is_sent();
        let sending = self.record.phase == Phase::Sending;
        let pace = Pace {
            blocks_left: if sending { self.unsent.count() } else { 0 },
            block_ms: self.block_ms.filter(|_| sending && self.has(ButtonState::Receiving)),
        };
        self.link.show(&self.record, pace);
    }

    fn has(&self, state: ButtonState) -> bool {
        self.record.any(|other| other == state)
    }

    fn in_state(&self, state: ButtonState) -> Vec<u8> {
        self.record.buttons.iter().filter(|button| button.state == state).map(|button| button.short_address).collect()
    }

    fn mark(&mut self, short_address: u8, state: ButtonState) {
        self.record.buttons.iter_mut().filter(|button| button.short_address == short_address).for_each(|button| button.state = state);
        self.show();
    }

    fn pause(&mut self, ms: u32) -> Result<(), Stop> {
        self.link.wait(ms)?;
        self.stop_if_cancelled()
    }

    fn stop_if_cancelled(&self) -> Result<(), Stop> {
        if self.record.cancelled || self.link.is_cancelled() { Err(Stop::Cancelled) } else { Ok(()) }
    }

    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive> {
        for _ in 0..ASK_TRIES {
            let answer = self.link.step(step)?;
            if answer.is_some() {
                return Ok(answer);
            }
            self.link.wait(ASK_RETRY_MS)?;
        }
        Ok(None)
    }

    fn says_yes(&mut self, step: DeviceFirmwareStep) -> Result<bool, Passive> {
        Ok(self.step(step)?.is_some_and(DeviceFirmwareAnswer::is_yes))
    }

    fn read<T>(&mut self, ask: impl Fn(&mut L) -> Result<Reading<T>, Passive>) -> Result<Option<T>, Passive> {
        for _ in 0..ASK_TRIES {
            match ask(self.link)? {
                Reading::NotAsked => self.link.wait(ASK_RETRY_MS)?,
                reading => return Ok(reading.got()),
            }
        }
        Ok(None)
    }

    fn occupant(&mut self, short_address: u8) -> Result<Occupant, Passive> {
        let mut stranger = None;
        for _ in 0..SERIAL_READS {
            let Some(found) = self.read(|link| link.identity(short_address))? else {
                break;
            };
            if self.record.chose(short_address, found.serial) {
                return Ok(Occupant::Chosen(found.version));
            }
            if stranger.replace(found.serial) == Some(found.serial) {
                return Ok(Occupant::Stranger);
            }
        }
        Ok(Occupant::Unread)
    }
}

pub fn close_the_left_session(link: &mut impl UpdateLink, record: &UpdateRecord) -> bool {
    Transfer::new(link, record.clone()).cancel_the_session().unwrap_or(false)
}

#[cfg(test)]
mod tests;
