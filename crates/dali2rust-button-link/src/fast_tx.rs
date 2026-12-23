use crate::wire::{TxPlan, PLAN_EDGES};

const HALF_RANGE: u16 = 1 << 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastTiming {
    pub half: u16,
    pub twice: u16,
    pub check: u16,
    pub reference: u16,
    pub early: u16,
    pub late: u16,
}

impl FastTiming {
    pub const NONE: Self = Self { half: 0, twice: 0, check: 0, reference: 0, early: 0, late: 0 };
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct FastTx {
    pub done: u32,
    pub echoes: u32,
    count: u32,
    pub at: u16,
    pub before: u16,
    pub next: u16,
    pub window: u16,
    pub edge: u16,
    pub previous: u16,
    trim: u16,
    timing: FastTiming,
    pub echoed: bool,
    interval: [u16; PLAN_EDGES],
    pub plan: TxPlan,
}

#[must_use]
pub const fn is_ahead(target: u16, counter: u16) -> bool {
    let lead = target.wrapping_sub(counter);
    lead != 0 && lead < HALF_RANGE
}

impl FastTx {
    pub const NEW: Self = Self {
        done: 0,
        echoes: 0,
        count: 0,
        at: 0,
        before: 0,
        next: 0,
        window: 0,
        edge: 0,
        previous: 0,
        trim: 0,
        timing: FastTiming::NONE,
        echoed: false,
        interval: [0; PLAN_EDGES],
        plan: TxPlan::EMPTY,
    };

    pub fn load(&mut self, timing: &FastTiming) {
        for (ticks, &halves) in self.interval.iter_mut().zip(self.plan.halves()) {
            *ticks = if halves == 1 { timing.half } else { timing.twice };
        }
        self.count = self.plan.count();
        self.window = timing.check;
        self.timing = *timing;
    }

    pub fn begin(&mut self, start: u16) {
        self.done = 0;
        self.echoes = 0;
        self.at = start;
        self.before = start;
        self.next = start;
        self.edge = start;
        self.previous = start;
        self.trim = 0;
        self.echoed = false;
    }

    #[inline]
    #[must_use]
    pub const fn is_low(&self) -> bool {
        self.done & 1 == 0
    }

    #[inline]
    #[must_use]
    pub const fn is_last(&self) -> bool {
        self.done + 1 >= self.count
    }

    #[inline]
    #[must_use]
    pub const fn trim(&self) -> i16 {
        self.trim as i16
    }

    #[inline]
    #[must_use]
    pub const fn is_echo_high(&self) -> bool {
        self.echoes & 1 == 0
    }

    #[inline]
    pub fn schedule(&mut self) -> u16 {
        let interval = self.interval.get(self.done as usize).copied().unwrap_or(0);
        let trim = if self.is_low() { self.trim } else { self.trim.wrapping_neg() };
        self.next = self.at.wrapping_add(interval).wrapping_add(trim);
        self.next
    }

    #[inline]
    pub fn note_echo(&mut self, edge: u16) {
        self.previous = self.edge;
        self.edge = edge;
        self.echoes += 1;
    }

    #[inline]
    pub fn echo(&mut self, edge: u16) -> bool {
        let since = edge.wrapping_sub(self.at);
        if self.echoed || since > self.window {
            return false;
        }
        self.echoed = true;
        self.note_echo(edge);
        if self.done == 0 {
            self.trim = self.trim_for(since);
        }
        self.schedule();
        true
    }

    #[inline]
    fn trim_for(&self, since: u16) -> u16 {
        let FastTiming { reference, early, late, .. } = self.timing;
        let shift = since.wrapping_sub(reference) as i16;
        if shift < -(early as i16) {
            early.wrapping_neg()
        } else if shift > late as i16 {
            late
        } else {
            shift as u16
        }
    }

    #[inline]
    pub fn reply_next(&mut self) -> u16 {
        self.echoed = true;
        self.schedule()
    }

    #[inline]
    pub fn reply_adjust(&mut self, edge: u16, now: u16) -> bool {
        let first = self.interval[0];
        if self.done != 0
            || self.echoes != 0
            || edge.wrapping_sub(self.at) > self.window
            || now.wrapping_sub(self.at) > first / 2
        {
            return false;
        }
        self.echoed = false;
        self.echo(edge)
    }

    #[inline]
    pub fn fired(&mut self) -> bool {
        if !self.echoed {
            return false;
        }
        self.before = self.at;
        self.at = self.next;
        self.done += 1;
        self.echoed = false;
        true
    }
}
