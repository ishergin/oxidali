use dali2rust_button_core::frame::{FORWARD_16, FORWARD_24, FORWARD_32};
use dali2rust_button_core::statistics::count;

use super::timing::{
    CHECK_US, EARLY_US, ECHO_REFERENCE_US, LATE_US, RX_DOUBLE_MAX, RX_DOUBLE_MIN, RX_HALF_MAX, RX_HALF_MIN,
    RX_MAX_BITS, RX_PIN_CONFIRM_US, RX_STOP_US, TX_HALF_US,
};
use super::{Application, Board, TxState};
use crate::time::Micros;

const BACKWARD_BITS: u32 = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Frame {
    pub data: u32,
    pub bits: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Receiver {
    pub changed: Micros,
    pub bits: u32,
    pub last: Frame,
    pub count: u32,
    pub errors: u32,
    pub start: Micros,
    pub active: bool,
    pub middle: bool,
    pub own: bool,
}

impl Receiver {
    pub const NEW: Self = Self {
        changed: 0,
        bits: 0,
        last: Frame { data: 0, bits: 0 },
        count: 0,
        errors: 0,
        start: 0,
        active: false,
        middle: false,
        own: false,
    };

    fn begin(&mut self, at: Micros, own: bool) {
        self.active = true;
        self.start = at;
        self.own = own;
        self.middle = false;
        self.bits = 0;
        self.count = 0;
    }

    fn shift(&mut self, width: Micros, high: bool) -> bool {
        let half = (RX_HALF_MIN..=RX_HALF_MAX).contains(&width);
        let full = self.middle && (RX_DOUBLE_MIN..=RX_DOUBLE_MAX).contains(&width);
        if !half && !full {
            return false;
        }
        self.middle = !self.middle || full;
        if !self.middle {
            return true;
        }
        if self.count == 0 && !high || self.count > RX_MAX_BITS {
            return false;
        }
        self.bits = self.bits << 1 | u32::from(high);
        self.count += 1;
        true
    }

    fn frame(&self) -> Option<Frame> {
        let bits = self.count.checked_sub(1)?;
        let whole = [BACKWARD_BITS, FORWARD_16 as u32, FORWARD_24 as u32, FORWARD_32 as u32].contains(&bits);
        whole.then(|| Frame { data: self.bits & (u32::MAX >> (RX_MAX_BITS - bits)), bits })
    }
}

impl<A: Application> Board<A> {
    fn reject(&mut self) {
        self.rx.active = false;
        self.rx.errors = self.rx.errors.wrapping_add(1);
        self.reception_failed();
    }

    pub(super) fn receive_edge(&mut self, idle: Micros) {
        let width = self.edge_at.wrapping_sub(self.rx.changed);
        self.rx.changed = self.edge_at;
        if self.rx.active {
            if !self.rx.shift(width, self.high) {
                self.reject();
            }
        } else if !self.high && idle >= RX_STOP_US {
            let own = self.tx.state == TxState::Bits;
            self.rx.begin(self.edge_at, own);
            // IEC 62386-101 Table 22
            if !own {
                self.draw_settle();
            }
        }
    }

    pub(super) fn receive_timeout(&mut self, elapsed: Micros, high: bool) {
        if !self.rx.active || elapsed < RX_STOP_US {
            return;
        }
        let Some(frame) = self.rx.frame().filter(|_| high) else {
            self.reject();
            return;
        };
        self.rx.active = false;
        if !self.rx.own {
            self.rx.last = frame;
            count(&mut self.frames);
            self.process_command(self.rx.changed);
        } else if self.rx.bits == self.tx.frame {
            self.heard_itself = true;
        }
    }

    pub(super) fn first_echo(&mut self, at: Micros) {
        let tx = &mut self.tx;
        if self.replying || tx.state != TxState::Bits || tx.half != 0 || !self.drive || tx.first_echo {
            return;
        }
        let started = tx.check_at.wrapping_sub(CHECK_US);
        let elapsed = at.wrapping_sub(started);
        if elapsed > CHECK_US {
            return;
        }
        let shift = elapsed.clamp(ECHO_REFERENCE_US - EARLY_US, ECHO_REFERENCE_US + LATE_US);
        tx.release_us = shift.wrapping_sub(ECHO_REFERENCE_US);
        tx.due = started.wrapping_add(TX_HALF_US).wrapping_add(tx.release_us);
        tx.first_echo = true;
    }

    pub fn rx_edge(&mut self, at: Micros, high: bool) {
        if high == self.high {
            return;
        }
        if !high {
            self.first_echo(at);
        }
        let elapsed = at.wrapping_sub(self.edge_at);
        self.receive_timeout(elapsed, self.high);
        self.edge_width = elapsed;
        self.edge_at = at;
        self.raw = high;
        self.high = high;
        self.receive_edge(elapsed);
    }

    pub fn rx_idle(&mut self, now: Micros) {
        self.receive_timeout(now.wrapping_sub(self.edge_at), self.high);
    }

    pub fn reconcile_level(&mut self, now: Micros, high: bool) -> bool {
        if self.raw != high {
            self.raw = high;
            self.raw_at = now;
        }
        if high == self.high || now.wrapping_sub(self.raw_at) < RX_PIN_CONFIRM_US {
            return false;
        }
        self.missed_edge(now, high);
        true
    }

    pub fn rx_adopt(&mut self, half: u32, start: Micros) {
        let count = half.div_ceil(2);
        self.rx.active = true;
        self.rx.own = true;
        self.rx.start = start;
        self.rx.changed = self.edge_at;
        self.rx.middle = half % 2 != 0;
        self.rx.count = count;
        self.rx.bits = self.tx.frame.wrapping_shr(self.tx.length.wrapping_sub(count));
    }

    pub fn echo_sync(&mut self, at: Micros, width: Micros, high: bool) {
        self.rx.active = false;
        self.edge_at = at;
        self.edge_width = width;
        self.raw = high;
        self.high = high;
    }
}
