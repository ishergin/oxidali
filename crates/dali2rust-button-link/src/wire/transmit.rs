use dali2rust_button_core::frame::{Reply, FORWARD_24};
use dali2rust_button_core::outbox::Transmit;
use dali2rust_button_core::statistics::{count, LineCounts};

use super::timing::{
    BREAK_US, CHECK_US, COLLISION_ACTIVE_TIMEOUT_US, COLLISION_LONG_MAX_US, COLLISION_LONG_MIN_US,
    COLLISION_SHORT_MAX_US, COLLISION_SHORT_MIN_US, REPLY_BITS, TX_ARM_US, TX_HALF_US, TX_STOP_US,
};
use super::{Application, Board};
use crate::time::{reached, Micros};

const NOT_AN_EVENT: u32 = 1 << 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TxState {
    Idle,
    Bits,
    Stop,
    Break,
    Release,
    Recovery,
    Arm,
    Verify,
    Recharge,
    Violate,
    Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compare {
    pub at: Micros,
    pub low: bool,
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Transmitter {
    pub frame: u32,
    pub length: u32,
    pub half: u32,
    pub due: Micros,
    pub check_at: Micros,
    pub settle: Micros,
    pub release_us: Micros,
    pub attempts: u32,
    pub sent: u32,
    pub collisions: u32,
    pub yielded: u32,
    pub recovered: u32,
    pub faults: u32,
    pub dropped: u32,
    pub repeated: u32,
    pub events: u32,
    pub commands: u32,
    pub queries: u32,
    pub state: TxState,
    pub first_echo: bool,
}

impl Transmitter {
    pub const NEW: Self = Self {
        frame: 0,
        length: 0,
        half: 0,
        due: 0,
        check_at: 0,
        settle: 0,
        release_us: 0,
        attempts: 0,
        sent: 0,
        collisions: 0,
        yielded: 0,
        recovered: 0,
        faults: 0,
        dropped: 0,
        repeated: 0,
        events: 0,
        commands: 0,
        queries: 0,
        state: TxState::Idle,
        first_echo: false,
    };

    pub(super) const fn line_counts(&self, frames_received: u32, answers: u32) -> LineCounts {
        LineCounts {
            frames_received,
            answers,
            events: self.events,
            commands: self.commands,
            queries: self.queries,
            lost: self.dropped,
            repeated: self.repeated,
            collisions: self.collisions,
            yielded: self.yielded,
        }
    }

    // IEC 62386-103 Table 1
    pub(super) const fn count_sent(&mut self, frame: &Transmit) {
        let tells = frame.bits == FORWARD_24 && frame.data & NOT_AN_EVENT == 0;
        count(if frame.expects_answer {
            &mut self.queries
        } else if tells {
            &mut self.events
        } else {
            &mut self.commands
        });
    }

    pub(super) const fn count_lost(&mut self) {
        if matches!(
            self.state,
            TxState::Bits | TxState::Stop | TxState::Verify | TxState::Break | TxState::Release | TxState::Answer
        ) {
            count(&mut self.dropped);
        }
    }

    const fn slot_low(&self, half: u32) -> bool {
        if half >= self.length * 2 {
            return false;
        }
        let one = self.frame.wrapping_shr(self.length - 1 - half / 2) & 1 == 1;
        one != (half % 2 != 0)
    }

    const fn release_half(&self) -> u32 {
        if self.half != 0 && !self.slot_low(self.half - 1) { self.half - 1 } else { self.half }
    }

    const fn is_midpoint(&self, active: bool) -> bool {
        let mut half = self.release_half();
        if active && half != 0 {
            half -= 1;
            if half != 0 && self.slot_low(half - 1) {
                half -= 1;
            }
        }
        half % 2 != 0
    }

    fn is_destroyed(&self, width: Micros, active: bool) -> bool {
        if (COLLISION_SHORT_MIN_US..=COLLISION_SHORT_MAX_US).contains(&width) {
            return true;
        }
        if !self.is_midpoint(active) {
            return active && width >= COLLISION_LONG_MIN_US;
        }
        (COLLISION_LONG_MIN_US..=COLLISION_LONG_MAX_US).contains(&width)
            || active && width >= COLLISION_ACTIVE_TIMEOUT_US
    }
}

impl<A: Application> Board<A> {
    pub(super) fn drive_line(&mut self, low: bool, now: Micros) {
        if low != self.drive {
            self.drive = low;
            self.tx.check_at = now.wrapping_add(CHECK_US);
        }
    }

    #[must_use]
    pub fn plan_frame(&self) -> (u32, u32) {
        if self.reply_pending {
            let byte = if let Reply::Byte(byte) = self.reply.reply { byte } else { 0 };
            return (1 << (REPLY_BITS - 1) | u32::from(byte), REPLY_BITS);
        }
        self.next.map_or((1, 1), |next| (1 << u32::from(next.bits) | next.data, u32::from(next.bits) + 1))
    }

    pub(super) fn start(&mut self, now: Micros) {
        self.replying = self.reply_pending;
        (self.tx.frame, self.tx.length) = self.plan_frame();
        self.application.reception_interrupted();
        self.tx.half = 0;
        self.tx.state = TxState::Bits;
        self.tx.release_us = 0;
        self.tx.first_echo = false;
        self.tx.due = now.wrapping_add(TX_HALF_US);
        if !self.replying {
            if self.tx.attempts > 0 {
                count(&mut self.tx.repeated);
            }
            self.tx.attempts += 1;
        }
        self.rx.active = false;
        self.drive_line(true, now);
    }

    fn start_break(&mut self, now: Micros) {
        self.drive_line(true, now);
        self.tx.state = TxState::Break;
        self.tx.due = now.wrapping_add(BREAK_US);
    }

    fn judge_collision(&mut self, now: Micros, active: bool) {
        if self.tx.is_destroyed(self.edge_width, active) {
            self.start_break(now);
        } else {
            count(&mut self.tx.yielded);
            self.rx.own = false;
            self.finish_frame(now, false);
        }
    }

    fn recessive_collision(&mut self, now: Micros) {
        count(&mut self.tx.collisions);
        if reached(self.edge_at, self.tx.check_at.wrapping_sub(CHECK_US)) {
            self.judge_collision(now, false);
            return;
        }
        let timeout = if self.tx.is_midpoint(true) { COLLISION_ACTIVE_TIMEOUT_US } else { COLLISION_LONG_MIN_US };
        self.tx.state = TxState::Verify;
        self.tx.due = self.edge_at.wrapping_add(timeout);
    }

    fn verify_collision(&mut self, now: Micros) {
        if self.high {
            self.judge_collision(now, true);
        } else if reached(now, self.tx.due) {
            self.start_break(now);
        }
    }

    fn echo_matches(&mut self, now: Micros) -> bool {
        if self.replying || !reached(now, self.tx.check_at) || self.drive != self.high {
            return true;
        }
        if self.drive {
            self.tx.faults = self.tx.faults.wrapping_add(1);
            self.finish_frame(now, false);
        } else {
            self.recessive_collision(now);
        }
        false
    }

    fn advance_half(&mut self, now: Micros) {
        self.tx.half += 1;
        if self.tx.half == self.tx.length * 2 {
            self.drive_line(false, now);
            self.tx.due = now.wrapping_add(TX_STOP_US);
            self.tx.state = TxState::Stop;
            return;
        }
        let low = self.tx.slot_low(self.tx.half);
        self.drive_line(low, now);
        let tx = &mut self.tx;
        let trim = if low { tx.release_us } else { tx.release_us.wrapping_neg() };
        tx.due = tx.due.wrapping_add(TX_HALF_US).wrapping_add(trim);
        if tx.half + 1 < tx.length * 2 && tx.slot_low(tx.half + 1) == low {
            tx.half += 1;
            tx.due = tx.due.wrapping_add(TX_HALF_US);
        }
    }

    fn recover(&mut self, now: Micros) {
        if !reached(now, self.tx.due) {
            return;
        }
        if self.tx.state == TxState::Break {
            self.drive_line(false, now);
            self.tx.due = now.wrapping_add(CHECK_US);
            self.tx.state = TxState::Release;
        } else {
            self.retry(now);
        }
    }

    fn step_waiting(&mut self, now: Micros) {
        let free = self.raw && self.high;
        let settled = now.wrapping_sub(self.edge_at) >= self.tx.settle;
        match self.tx.state {
            TxState::Idle if free && settled => {
                self.tx.state = TxState::Arm;
                self.tx.due = now.wrapping_add(TX_ARM_US);
            }
            TxState::Idle => {}
            TxState::Recovery if !free => {
                self.draw_settle();
                self.tx.state = TxState::Idle;
            }
            _ if !free => self.tx.state = TxState::Idle,
            TxState::Arm if reached(now, self.tx.due) => self.start(now),
            TxState::Recovery if settled => {
                self.tx.recovered = self.tx.recovered.wrapping_add(1);
                self.start(now);
            }
            _ => {}
        }
    }

    pub(super) fn step_transmitter(&mut self, now: Micros) {
        match self.tx.state {
            TxState::Idle | TxState::Arm | TxState::Recovery => self.step_waiting(now),
            TxState::Bits => {
                if self.echo_matches(now) && reached(now, self.tx.due) {
                    self.advance_half(now);
                }
            }
            TxState::Stop => {
                if self.echo_matches(now) && reached(now, self.tx.due) {
                    self.stopped(now);
                }
            }
            TxState::Verify => self.verify_collision(now),
            TxState::Break | TxState::Release => self.recover(now),
            TxState::Answer => self.answer_step(now),
            TxState::Violate => self.violation_step(now),
            TxState::Recharge => {}
        }
    }

    #[must_use]
    pub fn compare(&self) -> Option<Compare> {
        if !matches!(self.tx.state, TxState::Bits | TxState::Break | TxState::Violate) {
            return None;
        }
        let low = self.tx.state == TxState::Bits && self.tx.slot_low(self.tx.half + 1);
        (low != self.drive).then_some(Compare { at: self.tx.due, low })
    }

    pub fn compare_done(&mut self, when: Micros) {
        match self.tx.state {
            TxState::Bits => self.advance_half(when),
            TxState::Break => self.recover(when),
            TxState::Violate => self.violation_step(when),
            _ => {}
        }
    }

    pub fn tx_sync(&mut self, half: u32, transition_at: Micros, next_at: Micros, low: bool) {
        self.tx.half = half;
        self.tx.due = next_at;
        self.tx.check_at = transition_at.wrapping_add(CHECK_US);
        self.drive = low;
    }
}
