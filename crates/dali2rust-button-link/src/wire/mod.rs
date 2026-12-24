mod application;
mod plan;
mod polled;
mod receive;
pub mod timing;
mod transmit;

use dali2rust_button_core::frame::{Received, Reply};
use dali2rust_button_core::outbox::{Outcome, Transmit};
use dali2rust_button_core::statistics::{count, LineCounts};

pub use application::Application;
pub use plan::{TxPlan, PLAN_EDGES};
pub use receive::{Frame, Receiver};
pub use transmit::{Compare, Transmitter, TxState};

use crate::time::{reached, sooner, Micros};
use timing::{
    settle, Window, ANSWER_LATEST_US, ATTEMPT_LIMIT, BUS_DOWN_US, BUS_FAILURE_US, BUS_RECHECK_US, EDGE_AHEAD_US,
    NO_DEADLINE_US, QUIET_AFTER_POWER_US, REPLY_LATEST_US, REPLY_TARGET_US, RETRY, RX_PIN_CONFIRM_US, RX_STOP_US,
    VIOLATION_US,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Awaited,
    Foreign,
    Given(Reply),
}

#[derive(Debug, Clone, Copy)]
struct PendingReply {
    reply: Reply,
    at: Micros,
    until: Micros,
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Board<A> {
    pub tx: Transmitter,
    pub rx: Receiver,
    pub raw_at: Micros,
    pub edge_at: Micros,
    pub edge_width: Micros,
    pub random: u32,
    pub quiet_until: Micros,
    pub frames: u32,
    pub power_losses: u32,
    pub replies: u32,
    pub replies_dropped: u32,
    next: Option<Transmit>,
    reply: PendingReply,
    answer: Answer,
    pub drive: bool,
    pub raw: bool,
    pub high: bool,
    pub power_lost: bool,
    pub calibrated: bool,
    pub supply_good: bool,
    pub reply_pending: bool,
    pub replying: bool,
    pub heard_itself: bool,
    pub persistence_busy: bool,
    quiet: bool,
    failed: bool,
    pub application: A,
}

impl<A: Application> Board<A> {
    pub const fn new(application: A, now: Micros, calibrated: bool, seed: u32) -> Self {
        Self {
            tx: Transmitter::NEW,
            rx: Receiver::NEW,
            raw_at: now,
            edge_at: now,
            edge_width: 0,
            random: if seed == 0 { 1 } else { seed },
            quiet_until: 0,
            frames: 0,
            power_losses: 0,
            replies: 0,
            replies_dropped: 0,
            next: None,
            reply: PendingReply { reply: Reply::None, at: 0, until: 0 },
            answer: Answer::Awaited,
            drive: false,
            raw: true,
            high: true,
            power_lost: false,
            calibrated,
            supply_good: calibrated,
            reply_pending: false,
            replying: false,
            heard_itself: false,
            persistence_busy: false,
            quiet: false,
            failed: false,
            application,
        }
    }

    fn entropy(&mut self) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random
    }

    fn draw(&mut self, window: Window) -> Micros {
        window.at(self.entropy())
    }

    fn draw_settle(&mut self) {
        let priority = self.next.map_or(0, |next| next.priority);
        self.tx.settle = self.draw(settle(priority));
    }

    #[must_use]
    pub fn has_work(&self) -> bool {
        self.next.is_some() || self.reply_pending || self.tx.state != TxState::Idle
    }

    #[must_use]
    pub const fn is_transmitting(&self) -> bool {
        !matches!(self.tx.state, TxState::Idle | TxState::Arm | TxState::Recharge | TxState::Answer)
    }

    #[must_use]
    pub const fn line_free(&self, now: Micros) -> bool {
        let idle = now.wrapping_sub(self.edge_at);
        matches!(self.tx.state, TxState::Idle)
            && !self.reply_pending
            && !self.drive
            && self.raw
            && self.high
            && !self.power_lost
            && idle >= RX_STOP_US
            && idle < Micros::MAX - EDGE_AHEAD_US
    }

    fn discard_reply(&mut self) {
        if self.reply_pending {
            self.replies_dropped = self.replies_dropped.wrapping_add(1);
        }
        self.reply_pending = false;
        self.replying = false;
    }

    fn fetch_next(&mut self, now: Micros) {
        let next = self.application.next(now);
        let same = matches!((next, self.next), (Some(new), Some(old))
            if new.data == old.data && new.bits == old.bits && new.priority == old.priority);
        self.next = next;
        if same {
            return;
        }
        self.draw_settle();
        if self.tx.state == TxState::Arm {
            self.tx.state = TxState::Idle;
        }
    }

    fn refresh_next(&mut self, now: Micros) {
        if matches!(self.tx.state, TxState::Idle | TxState::Arm | TxState::Recharge) {
            self.fetch_next(now);
        }
    }

    fn report_outcome(&mut self, now: Micros, outcome: Outcome) {
        self.application.transmitted(now, outcome);
        match outcome {
            Outcome::Sent(_) => self.tx.attempts = 0,
            Outcome::Lost => self.tx.count_lost(),
        }
        self.next = None;
        self.drive = false;
        self.tx.state = TxState::Idle;
        self.fetch_next(now);
    }

    fn take_answer(&mut self, answer: Answer) {
        if self.tx.state == TxState::Answer && self.answer == Answer::Awaited {
            self.answer = answer;
        }
    }

    fn reception_failed(&mut self) {
        self.application.reception_interrupted();
        self.take_answer(Answer::Given(Reply::Violation));
    }

    const fn line_counts(&self) -> LineCounts {
        let tx = &self.tx;
        LineCounts {
            frames_received: self.frames,
            answers: self.replies,
            events: tx.events,
            commands: tx.commands,
            queries: tx.queries,
            lost: tx.dropped,
            repeated: tx.repeated,
            collisions: tx.collisions,
            yielded: tx.yielded,
        }
    }

    fn process_command(&mut self, end: Micros) {
        let Frame { data, bits } = self.rx.last;
        self.random = self.random.wrapping_add(end);
        if self.random == 0 {
            self.random = 1;
        }
        self.take_answer(if bits == 8 { Answer::Given(Reply::Byte(data as u8)) } else { Answer::Foreign });
        let entropy = self.entropy();
        let received = Received { data, bits: bits as u8, start: self.rx.start, end };
        let line = self.line_counts();
        let reply = self.application.receive(&received, &line, entropy);
        self.refresh_next(end);
        if reply != Reply::None {
            self.schedule_reply(reply, end);
        }
    }

    fn schedule_reply(&mut self, reply: Reply, end: Micros) {
        self.discard_reply();
        if !self.supply_good || self.power_lost {
            self.replies_dropped = self.replies_dropped.wrapping_add(1);
            return;
        }
        self.reply = PendingReply {
            reply,
            at: end.wrapping_add(REPLY_TARGET_US),
            until: end.wrapping_add(REPLY_LATEST_US),
        };
        self.reply_pending = true;
    }

    fn bus_returned(&mut self, now: Micros) {
        self.quiet = true;
        self.quiet_until = self.edge_at.wrapping_add(QUIET_AFTER_POWER_US);
        if self.failed {
            let entropy = self.entropy();
            self.application.power_cycle(now, entropy);
        }
        self.failed = false;
    }

    fn bus_lost(&mut self) {
        self.power_lost = true;
        self.power_losses = self.power_losses.wrapping_add(1);
        self.count_the_cut();
        self.drive = false;
        self.tx.state = TxState::Idle;
        self.tx.attempts = 0;
        self.discard_reply();
        self.application.bus_down();
        self.next = None;
    }

    const fn count_the_cut(&mut self) {
        if !self.replying {
            self.tx.count_lost();
        }
    }

    fn power_step(&mut self, now: Micros) {
        let since_edge = now.wrapping_sub(self.edge_at);
        if self.high && self.power_lost {
            self.bus_returned(now);
        }
        if self.power_lost && !self.high && since_edge >= BUS_FAILURE_US {
            self.failed = true;
        }
        if self.quiet && reached(now, self.quiet_until) {
            self.quiet = false;
        }
        if self.high {
            self.power_lost = false;
        } else if !self.power_lost && since_edge >= BUS_DOWN_US {
            self.bus_lost();
        }
    }

    pub fn keys(&mut self, now: Micros, pressed: u8) {
        if self.power_lost {
            return;
        }
        self.application.inputs(now, pressed);
        self.refresh_next(now);
    }

    pub fn defer_retry(&mut self, until: Micros) {
        self.tx.state = TxState::Recharge;
        self.tx.due = until;
        self.draw_settle();
        self.supply_good = false;
        self.drive = false;
    }

    pub fn supply(&mut self, calibrated: bool, supply_good: bool) {
        self.calibrated = calibrated;
        self.supply_good = supply_good;
        if !(calibrated && supply_good) {
            self.count_the_cut();
        }
        if !supply_good {
            self.discard_reply();
        }
        if !calibrated {
            self.application.reception_interrupted();
        }
        if (calibrated || self.replying) && supply_good || self.tx.state == TxState::Idle {
            return;
        }
        self.drive = false;
        self.tx.state = TxState::Idle;
        self.draw_settle();
    }

    fn run_reply(&mut self, now: Micros) -> bool {
        if !self.reply_pending || self.replying {
            return false;
        }
        if reached(now, self.reply.until) {
            self.discard_reply();
            return false;
        }
        if self.tx.state != TxState::Idle {
            return false;
        }
        if !reached(now, self.reply.at) {
            return true;
        }
        if self.reply.reply == Reply::Violation {
            self.violate(now);
        } else {
            self.start(now);
        }
        true
    }

    pub fn run(&mut self, now: Micros, raw_high: bool) {
        self.raw = raw_high;
        self.power_step(now);
        if !self.supply_good || self.persistence_busy || self.power_lost || self.quiet || self.run_reply(now) {
            return;
        }
        if (self.calibrated || self.replying) && self.has_work() {
            self.step_transmitter(now);
        }
    }

    const fn may_send(&self) -> bool {
        self.supply_good && (self.calibrated || self.replying || self.reply_pending)
    }

    fn line_deadline(&self, now: Micros) -> Micros {
        let mut next = now.wrapping_add(NO_DEADLINE_US);
        let mut wait = |wanted: bool, at: Micros| {
            if wanted {
                next = sooner(now, next, at);
            }
        };
        wait(self.raw != self.high, self.raw_at.wrapping_add(RX_PIN_CONFIRM_US));
        wait(self.rx.active, self.edge_at.wrapping_add(RX_STOP_US));
        wait(!self.high && !self.power_lost, self.edge_at.wrapping_add(BUS_DOWN_US));
        wait(!self.high && self.power_lost && !self.failed, self.edge_at.wrapping_add(BUS_FAILURE_US));
        wait(self.quiet, self.quiet_until);
        next
    }

    #[must_use]
    pub fn deadline(&self, now: Micros) -> Micros {
        let next = self.line_deadline(now);
        let idle = self.tx.state == TxState::Idle;
        if (self.persistence_busy || self.quiet) && idle || !self.may_send() {
            return next;
        }
        if self.reply_pending && !self.replying && idle {
            return sooner(now, next, self.reply.at);
        }
        if !self.has_work() {
            return next;
        }
        self.transmit_deadline(now, next)
    }

    fn transmit_deadline(&self, now: Micros, next: Micros) -> Micros {
        let tx = &self.tx;
        if matches!(tx.state, TxState::Idle | TxState::Recovery) {
            if !self.high {
                return next;
            }
            let free = if self.raw { self.edge_at.wrapping_add(tx.settle) } else { now.wrapping_add(BUS_RECHECK_US) };
            return sooner(now, next, free);
        }
        let mut next = next;
        if tx.state != TxState::Answer || !self.rx.active {
            next = sooner(now, next, tx.due);
        }
        if matches!(tx.state, TxState::Bits | TxState::Stop) && !reached(now, tx.check_at) {
            next = sooner(now, next, tx.check_at);
        }
        next
    }

    pub fn missed_edge(&mut self, now: Micros, high: bool) {
        self.rx.active = false;
        self.edge_at = now;
        self.raw_at = now;
        self.edge_width = 0;
        self.raw = high;
        self.high = high;
        self.tx.faults = self.tx.faults.wrapping_add(1);
        if self.replying {
            self.tx.state = TxState::Idle;
            self.drive = false;
        } else if !matches!(self.tx.state, TxState::Idle | TxState::Arm | TxState::Recharge) {
            self.finish_frame(now, false);
        }
        self.discard_reply();
        self.application.reception_interrupted();
    }

    fn finish_frame(&mut self, now: Micros, sent: bool) {
        if !self.replying {
            self.report_outcome(now, if sent { Outcome::Sent(Reply::None) } else { Outcome::Lost });
            return;
        }
        self.replying = false;
        self.reply_pending = false;
        self.tx.state = TxState::Idle;
        self.drive = false;
    }

    fn stopped(&mut self, now: Micros) {
        if self.replying {
            count(&mut self.replies);
        } else {
            self.tx.sent = self.tx.sent.wrapping_add(1);
            if let Some(next) = &self.next {
                self.tx.count_sent(next);
            }
            if self.next.is_some_and(|next| next.expects_answer) {
                self.answer = Answer::Awaited;
                self.tx.state = TxState::Answer;
                self.tx.due = self.edge_at.wrapping_add(ANSWER_LATEST_US);
                return;
            }
        }
        self.finish_frame(now, true);
    }

    fn answer_step(&mut self, now: Micros) {
        let outcome = match self.answer {
            Answer::Awaited if self.rx.active || !reached(now, self.tx.due) => return,
            Answer::Awaited => Outcome::Sent(Reply::None),
            Answer::Given(reply) => Outcome::Sent(reply),
            Answer::Foreign => Outcome::Lost,
        };
        self.report_outcome(now, outcome);
    }

    fn violation_step(&mut self, now: Micros) {
        if reached(now, self.tx.due) {
            count(&mut self.replies);
            self.finish_frame(now, true);
        }
    }

    fn violate(&mut self, now: Micros) {
        self.replying = true;
        self.application.reception_interrupted();
        self.rx.active = false;
        self.tx.state = TxState::Violate;
        self.tx.due = now.wrapping_add(VIOLATION_US);
        self.drive_line(true, now);
    }

    fn retry(&mut self, now: Micros) {
        if self.tx.attempts >= ATTEMPT_LIMIT || !self.high || !self.raw {
            self.finish_frame(now, false);
            return;
        }
        self.report_outcome(now, Outcome::Lost);
        if self.next.is_none() {
            return;
        }
        self.tx.settle = self.draw(RETRY);
        self.tx.state = TxState::Recovery;
    }
}
