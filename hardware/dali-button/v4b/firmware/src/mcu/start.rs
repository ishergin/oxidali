use dali2rust_button_core::core::Core;
use dali2rust_button_link::boot;
use dali2rust_button_link::capture::Listener;
use dali2rust_button_link::fast_tx::FastTx;
use dali2rust_button_link::service::{Machine, Service};

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::cpu::{masked, no_operation, CHIP};
use super::edges::{pad_high, set_timer, timer, Output, EDGES, IRQ};
use super::panel::{pend_service, watch_keys, KEY_FIELDS};
use super::sensors::factory;
use super::service::{Board, Foreground, BUTTON, FOREGROUND};
use super::wire::{Wire, APP, MIN_LEAD_TICKS, WIRE};
use super::{background, sampler, watchdog, Inputs, INPUTS, RELEASE_LINE};
use crate::identity::{identity, random_seed};
use crate::registers::system::{set_pendsv_priority, set_priority, Priority, NVIC_ISER};
use crate::registers::timer::{
    ARR, CCER, CCMR1, CCR3, CHANNEL_1, CHANNEL_3, CHANNEL_4, CR1, DIER, EGR, FULL_RANGE, LOAD, OVERFLOW, RUN, SR,
};
use crate::registers::{bit, flash, gpio, pwr, rcc, Registers};

const MSI_SETTLE_CYCLES: usize = 16;
const LINE_MODES: u32 = 0x3F;
const LINE_CONFIGURATION: u32 = 0x3A;
const LINE_FUNCTIONS: u32 = 0x22;
const LINE_FUNCTION_FIELDS: u32 = 0xFF;
const KEY_PULL_UPS: u32 = 0x55 << 24;
const CAPTURE_DIRECT: u32 = 1;
const CAPTURE_FILTER: u32 = 11 << 4;
const CAPTURE_BOTH_EDGES: u32 = bit(0) | bit(1) | bit(3);
const COMPARE_OUTPUT: u32 = bit(4);
const BROWNOUT_SHIFT: u32 = 16;
const BROWNOUT_MASK: u32 = 0x0F;

#[export_name = "db4b_brownout"]
static BROWNOUT: AtomicU32 = AtomicU32::new(0);

fn wait_for_regulator() {
    while CHIP.has(pwr::CSR, pwr::VOLTAGE_BUSY) {}
}

pub fn set_clock(range: u32) {
    CHIP.change(rcc::ICSCR, rcc::MSI_RANGE, range);
    while !CHIP.has(rcc::CR, rcc::MSI_READY) {}
}

fn start_clock() {
    CHIP.enable(rcc::APB1ENR, rcc::PWR);
    wait_for_regulator();
    CHIP.change(pwr::CR, pwr::VOLTAGE, pwr::VOLTAGE_RANGE_2);
    wait_for_regulator();
    set_clock(rcc::MSI_4MHZ);
    for _ in 0..MSI_SETTLE_CYCLES {
        no_operation();
    }
}

fn start_pins() {
    CHIP.enable(rcc::IOPENR, rcc::GPIO_A | rcc::GPIO_B);
    CHIP.write(gpio::A + gpio::SET, RELEASE_LINE);
    CHIP.clear(gpio::A + gpio::PULL, LINE_MODES);
    CHIP.change(gpio::A + gpio::FUNCTION_LOW, LINE_FUNCTION_FIELDS, LINE_FUNCTIONS);
    CHIP.change(gpio::A + gpio::MODE, LINE_MODES, LINE_CONFIGURATION);
    CHIP.clear(gpio::B + gpio::MODE, KEY_FIELDS);
    CHIP.change(gpio::B + gpio::PULL, KEY_FIELDS, KEY_PULL_UPS);
}

fn start_timer() {
    CHIP.set(rcc::APB1ENR, rcc::TIM2);
    CHIP.enable(rcc::APB1SMENR, rcc::TIM2);
    for (register, value) in [
        (ARR, FULL_RANGE),
        (EGR, LOAD),
        (SR, 0),
        (CCMR1, CAPTURE_DIRECT | CAPTURE_FILTER | Output::Release as u32),
        (CCER, CAPTURE_BOTH_EDGES | COMPARE_OUTPUT),
        (DIER, OVERFLOW | CHANNEL_1 | CHANNEL_3 | CHANNEL_4),
        (CCR3, MIN_LEAD_TICKS),
    ] {
        set_timer(register, value);
    }
    set_priority(CHIP, IRQ, Priority::Edges);
    set_pendsv_priority(CHIP, Priority::Wire);
    CHIP.write(NVIC_ISER, bit(IRQ));
    set_timer(CR1, RUN);
    timer(CR1);
}

fn start_button() {
    let mut board = Board::new();
    let seed = random_seed(CHIP);
    // SAFETY: no interrupt is enabled before the end of start, so nothing else runs yet.
    let button = unsafe {
        BUTTON.get().write(Service::new(0, boot::is_on_trial(board.flash())));
        &mut *BUTTON.get()
    };
    button.journals.boot(board.cells());
    let core = Core::new(identity(CHIP), &button.stored(), 0, seed);
    // SAFETY: as above.
    unsafe {
        APP.get().write(Listener::new(core, pad_high(), seed));
        WIRE.get().write(Wire::new(factory()));
        INPUTS.get().write(Inputs::default());
        EDGES.fast.get().write(FastTx::NEW);
        FOREGROUND.get().write(Foreground::start(board));
    }
}

#[no_mangle]
extern "C" fn start() -> ! {
    start_clock();
    start_pins();
    watchdog::start();
    BROWNOUT.store(CHIP.read(flash::OPTR) >> BROWNOUT_SHIFT & BROWNOUT_MASK, Relaxed);
    start_button();
    sampler::start();
    masked(|| {
        watch_keys();
        start_timer();
        pend_service();
    });
    background::run()
}
