use core::sync::atomic::{AtomicU16, AtomicU32, Ordering::Relaxed};

use dali2rust_button_link::journal::ADC_RESTART_US;

use super::cpu::{masked, Shared, CHIP};
use super::edges::EDGES;
use super::panel::pend_service;
use super::sensors::{store, Store};
use super::wire::announce;
use crate::adc::{ticks, Codes, TICK_CYCLES};
use crate::registers::system::{set_priority, Priority, NVIC_ISER};
use crate::registers::timer::{
    ARR, CNT, CR1, DIER, EGR, LOAD, ONE_PULSE, ONLY_OVERFLOWS, OVERFLOW, PSC, RUN, SR, TIM6,
};
use crate::registers::{bit, rcc, Registers};

pub const IRQ: u32 = 17;

const PACE: u32 = ONLY_OVERFLOWS | ONE_PULSE;
const RESTART: u32 = ticks(ADC_RESTART_US);

#[derive(Clone, Copy)]
pub struct Sample {
    pub ticks: u32,
    pub codes: Codes,
}

struct Latest {
    ticks: AtomicU32,
    sense: AtomicU16,
    reference: AtomicU16,
}

static STORE: Shared<Store> = Shared::new();
static LATEST: Latest =
    Latest { ticks: AtomicU32::new(0), sense: AtomicU16::new(0), reference: AtomicU16::new(0) };

fn wake_after(wait: u32) {
    CHIP.write(TIM6 + ARR, wait);
    CHIP.write(TIM6 + EGR, LOAD);
    CHIP.write(TIM6 + CR1, PACE | RUN);
}

pub fn start() {
    // SAFETY: the interrupt that owns the converter is enabled only below.
    unsafe { STORE.get().write(store()) };
    CHIP.enable(rcc::APB1ENR, rcc::TIM6);
    CHIP.enable(rcc::APB1SMENR, rcc::TIM6);
    CHIP.write(TIM6 + CR1, PACE);
    CHIP.write(TIM6 + PSC, TICK_CYCLES - 1);
    CHIP.write(TIM6 + DIER, OVERFLOW);
    set_priority(CHIP, IRQ, Priority::Sensors);
    CHIP.write(NVIC_ISER, bit(IRQ));
    wake_after(1);
}

pub fn latest_masked() -> Sample {
    let codes = Codes { sense: LATEST.sense.load(Relaxed), reference: LATEST.reference.load(Relaxed) };
    Sample { ticks: LATEST.ticks.load(Relaxed), codes }
}

pub fn hasten() {
    masked(|| {
        // SAFETY: the converter's interrupt cannot run while interrupts are masked.
        let idle = unsafe { &*STORE.get() }.is_idle();
        let end = CHIP.read(TIM6 + ARR);
        if idle && end.saturating_sub(CHIP.read(TIM6 + CNT)) > RESTART {
            CHIP.write(TIM6 + CNT, end - RESTART);
        }
    });
}

fn publish(codes: Codes) {
    masked(|| {
        LATEST.ticks.store(EDGES.ticks(), Relaxed);
        LATEST.sense.store(codes.sense, Relaxed);
        LATEST.reference.store(codes.reference, Relaxed);
        announce();
    });
    pend_service();
}

#[no_mangle]
pub extern "C" fn sampler_irq() {
    CHIP.write(TIM6 + SR, 0);
    // SAFETY: only this interrupt changes the converter, and it does not preempt itself.
    let step = unsafe { &mut *STORE.get() }.step();
    wake_after(step.wait);
    if let Some(codes) = step.measured {
        publish(codes);
    }
}
