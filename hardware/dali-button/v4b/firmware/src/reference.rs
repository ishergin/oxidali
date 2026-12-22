use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering::Relaxed};

use dali2rust_button_link::clock;
use dali2rust_button_link::time::{reached, Micros};

use crate::registers::system::{set_priority, Priority, NVIC_ISER};
use crate::registers::timer::{
    ARR, CCER, CCMR1, CCR1, CHANNEL_1, CHANNEL_1_OVERRUN, CR1, DIER, FULL_RANGE, OPTION, RUN, SR, TIM21,
};
use crate::registers::{bit, pwr, rcc, Registers};

pub const IRQ: u32 = 20;

const PERIOD_US: Micros = 1_000_000;
const RETRY_US: Micros = 100_000;
const MEASURE_US: Micros = 4_000;
const SAMPLES: u32 = 9;
const INPUT_IS_LSE: u32 = 4 << 2;
const CAPTURE_EVERY_8TH: u32 = 0x0D;
const CAPTURE_ON: u32 = 1;

pub struct Captures {
    samples: AtomicU32,
    first: AtomicU16,
    last: AtomicU16,
    overrun: AtomicBool,
}

impl Captures {
    #[allow(clippy::new_without_default, reason = "a static needs a const constructor")]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            samples: AtomicU32::new(0),
            first: AtomicU16::new(0),
            last: AtomicU16::new(0),
            overrun: AtomicBool::new(false),
        }
    }

    fn restart(&self) {
        self.samples.store(0, Relaxed);
        self.overrun.store(false, Relaxed);
    }

    fn span(&self) -> u32 {
        if self.samples.load(Relaxed) != SAMPLES || self.overrun.load(Relaxed) {
            return 0;
        }
        self.last.load(Relaxed).wrapping_sub(self.first.load(Relaxed)).into()
    }

    pub fn capture(&self, registers: impl Registers) {
        let status = registers.read(TIM21 + SR);
        let capture = registers.read(TIM21 + CCR1) as u16;
        if (status | registers.read(TIM21 + SR)) & CHANNEL_1_OVERRUN != 0 {
            self.overrun.store(true, Relaxed);
            registers.write(TIM21 + DIER, 0);
            return;
        }
        if status & CHANNEL_1 == 0 {
            return;
        }
        let samples = self.samples.load(Relaxed);
        if samples == 0 {
            self.first.store(capture, Relaxed);
        }
        self.last.store(capture, Relaxed);
        self.samples.store(samples + 1, Relaxed);
        if samples + 1 == SAMPLES {
            registers.write(TIM21 + DIER, 0);
        }
    }
}

pub struct Reference<R> {
    registers: R,
    captures: &'static Captures,
    pub measured: clock::Reference,
}

impl<R: Registers> Reference<R> {
    pub fn start(registers: R, captures: &'static Captures) -> Self {
        registers.enable(pwr::CR, pwr::BACKUP_ACCESS);
        registers.set(rcc::CSR, rcc::LSE_DRIVE_MEDIUM_HIGH);
        registers.set(rcc::CSR, rcc::LSE_ON);
        registers.clear(pwr::CR, pwr::BACKUP_ACCESS);
        set_priority(registers, IRQ, Priority::Reference);
        registers.write(NVIC_ISER, bit(IRQ));
        Self { registers, captures, measured: clock::Reference::default() }
    }

    fn begin(&mut self, now: Micros) {
        let registers = self.registers;
        if !registers.has(rcc::CSR, rcc::LSE_READY) {
            self.measured.due = now.wrapping_add(RETRY_US);
            return;
        }
        registers.enable(rcc::APB2ENR, rcc::TIM21);
        self.captures.restart();
        registers.write(TIM21 + OPTION, INPUT_IS_LSE);
        registers.write(TIM21 + CCMR1, CAPTURE_EVERY_8TH);
        registers.write(TIM21 + ARR, FULL_RANGE);
        registers.write(TIM21 + SR, 0);
        registers.write(TIM21 + DIER, CHANNEL_1);
        registers.write(TIM21 + CCER, CAPTURE_ON);
        registers.write(TIM21 + CR1, RUN);
        self.measured.measuring = true;
        self.measured.due = now.wrapping_add(MEASURE_US);
    }

    fn end(&mut self, now: Micros) {
        let registers = self.registers;
        let span = self.captures.span();
        for register in [CR1, DIER, CCER] {
            registers.write(TIM21 + register, 0);
        }
        registers.clear(rcc::APB2ENR, rcc::TIM21);
        self.measured.measuring = false;
        let valid = self.measured.accept(now, span);
        self.measured.due = now.wrapping_add(if valid { PERIOD_US } else { RETRY_US });
    }

    pub fn service(&mut self, now: Micros) {
        if reached(now, self.measured.due) {
            if self.measured.measuring {
                self.end(now);
            } else {
                self.begin(now);
            }
        }
        self.measured.expire(now);
    }
}
