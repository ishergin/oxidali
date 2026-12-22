use crate::fast_tx::FastTiming;
use crate::time::{reached, Micros};
use crate::wire::timing::{CHECK_US, EARLY_US, LATE_US, TX_HALF_US};

pub const NOMINAL_SPAN: u32 = 8_192;
pub const CLOCK_STALE_US: Micros = 1_600_000;
pub const SPAN_MIN: u32 = 7_400;
pub const SPAN_MAX: u32 = 8_800;

const CAPTURE_FILTER_MIDPOINT_TICKS: u16 = 88;
const ECHO_ANALOG_REFERENCE_US: Micros = 8;
const FRACTION_BITS: u32 = 16;
const FRACTION_MASK: u32 = (1 << FRACTION_BITS) - 1;
const US_PER_TICK_SPAN: u32 = 128_000_000;
const TICKS_PER_US_FACTOR: u32 = 137_439;
const TICKS_PER_US_DIVISOR: u32 = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppClock {
    pub raw: u32,
    pub us: Micros,
    us_per_tick: u32,
    ticks_per_us: u32,
}

const fn scale(value: u32, factor: u32) -> u32 {
    let (high, low) = (value >> FRACTION_BITS, value & FRACTION_MASK);
    high.wrapping_mul(factor)
        .wrapping_add(low.wrapping_mul(factor >> FRACTION_BITS))
        .wrapping_add(low.wrapping_mul(factor & FRACTION_MASK) >> FRACTION_BITS)
}

impl Default for AppClock {
    fn default() -> Self {
        Self::NOMINAL
    }
}

impl AppClock {
    pub const NOMINAL: Self = {
        let mut clock = Self { raw: 0, us: 0, us_per_tick: 0, ticks_per_us: 0 };
        clock.set_span(NOMINAL_SPAN);
        clock
    };

    const fn set_span(&mut self, span: u32) {
        self.us_per_tick = (US_PER_TICK_SPAN + span / 2) / span;
        self.ticks_per_us = (span * TICKS_PER_US_FACTOR + TICKS_PER_US_DIVISOR / 2) / TICKS_PER_US_DIVISOR;
    }

    #[must_use]
    pub const fn micros(&self, raw: u32) -> Micros {
        if reached(raw, self.raw) {
            self.us.wrapping_add(scale(raw.wrapping_sub(self.raw), self.us_per_tick))
        } else {
            self.us.wrapping_sub(scale(self.raw.wrapping_sub(raw), self.us_per_tick))
        }
    }

    #[must_use]
    pub const fn ticks_at(&self, us: Micros) -> u32 {
        self.raw.wrapping_add(scale(us.wrapping_sub(self.us), self.ticks_per_us))
    }

    #[must_use]
    pub const fn ticks(&self, us: Micros) -> u16 {
        scale(us, self.ticks_per_us) as u16
    }

    pub const fn rebase(&mut self, raw: u32) {
        self.us = self.micros(raw);
        self.raw = raw;
    }

    pub const fn calibrate(&mut self, raw: u32, span: u32) {
        self.rebase(raw);
        if span != 0 {
            self.set_span(span);
        }
    }

    #[must_use]
    pub const fn echo_reference(&self) -> u16 {
        CAPTURE_FILTER_MIDPOINT_TICKS + self.ticks(ECHO_ANALOG_REFERENCE_US)
    }

    #[must_use]
    pub const fn fast_timing(&self) -> FastTiming {
        FastTiming {
            half: self.ticks(TX_HALF_US),
            twice: self.ticks(2 * TX_HALF_US),
            check: self.ticks(CHECK_US),
            reference: self.echo_reference(),
            early: self.ticks(EARLY_US),
            late: self.ticks(LATE_US),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reference {
    pub due: Micros,
    pub last: Micros,
    pub span: u32,
    pub measuring: bool,
}

impl Reference {
    pub fn expire(&mut self, now: Micros) {
        if self.span != 0 && now.wrapping_sub(self.last) >= CLOCK_STALE_US {
            self.span = 0;
        }
    }

    #[must_use]
    pub fn accept(&mut self, now: Micros, span: u32) -> bool {
        let valid = (SPAN_MIN..=SPAN_MAX).contains(&span);
        if valid {
            self.span = span;
            self.last = now;
        }
        valid
    }
}
