use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use dali2rust_button_core::settings::KEYS;

use super::cpu::CHIP;
use crate::registers::system::{set_priority, Priority, NVIC_ISER, NVIC_ISPR};
use crate::registers::timer::{ARR, CCER, CCMR1, CCMR2, CCR1, CR1, EGR, LOAD, PSC, RUN, TIM3};
use crate::registers::{bit, exti, gpio, rcc, syscfg, Registers};

pub const KEY_LINES_IRQ: u32 = 7;
pub const SERVICE_IRQ: u32 = 26;
pub const KEY_PIN: u32 = 12;
pub const KEY_FIELDS: u32 = 0xFF << 24;

const KEY_LINES: u32 = 0x0F << KEY_PIN;
const KEY_PORTS: u32 = 0xFFFF;
const KEY_PORT_B: u32 = 0x1111;
const LIGHT_PERIOD: u32 = 254;
const LIGHT_PRESCALER: u32 = 63;
const LIGHT_PWM_PAIR: u32 = 0x6868;
const LIGHT_OUTPUTS: u32 = 0x1111;
const FUNCTIONS_A: u32 = 0x2200_0000;
const FUNCTIONS_A_MASK: u32 = 0xFF00_0000;
const FUNCTIONS_B: u32 = 0x22;
const FUNCTIONS_B_MASK: u32 = 0xFF;
const MODES_A: u32 = 0x0F << 12;
const MODES_A_FUNCTION: u32 = 0x0A << 12;
const MODES_B: u32 = 0x0F;
const MODES_B_FUNCTION: u32 = 0x0A;

static KEYS_MOVED: AtomicBool = AtomicBool::new(false);

#[inline(always)]
pub fn pend_service() {
    CHIP.write(NVIC_ISPR, bit(SERVICE_IRQ));
}

pub fn watch_keys() {
    CHIP.enable(rcc::APB2ENR, rcc::SYSCFG);
    CHIP.change(syscfg::EXTICR4, KEY_PORTS, KEY_PORT_B);
    CHIP.set(exti::RTSR, KEY_LINES);
    CHIP.set(exti::FTSR, KEY_LINES);
    CHIP.write(exti::PR, KEY_LINES);
    CHIP.set(exti::IMR, KEY_LINES);
    set_priority(CHIP, KEY_LINES_IRQ, Priority::Service);
    set_priority(CHIP, SERVICE_IRQ, Priority::Service);
    CHIP.write(NVIC_ISER, bit(KEY_LINES_IRQ) | bit(SERVICE_IRQ));
}

pub fn acknowledge_keys() {
    if CHIP.has(exti::PR, KEY_LINES) {
        KEYS_MOVED.store(true, Relaxed);
    }
    CHIP.write(exti::PR, KEY_LINES);
    pend_service();
}

pub fn keys_moved() -> bool {
    let moved = KEYS_MOVED.load(Relaxed);
    KEYS_MOVED.store(false, Relaxed);
    moved
}

pub fn pressed_keys() -> u8 {
    const PRESSED: u32 = KEY_LINES >> KEY_PIN;
    (!CHIP.read(gpio::B + gpio::INPUT) >> KEY_PIN & PRESSED) as u8
}

#[derive(Default)]
pub struct Lights {
    lit: bool,
}

impl Lights {
    fn on() {
        CHIP.set(rcc::APB1ENR, rcc::TIM3);
        CHIP.enable(rcc::APB1SMENR, rcc::TIM3);
        for (register, value) in [
            (PSC, LIGHT_PRESCALER),
            (ARR, LIGHT_PERIOD),
            (CCMR1, LIGHT_PWM_PAIR),
            (CCMR2, LIGHT_PWM_PAIR),
            (CCER, LIGHT_OUTPUTS),
            (EGR, LOAD),
            (CR1, RUN),
        ] {
            CHIP.write(TIM3 + register, value);
        }
        CHIP.change(gpio::A + gpio::FUNCTION_LOW, FUNCTIONS_A_MASK, FUNCTIONS_A);
        CHIP.change(gpio::B + gpio::FUNCTION_LOW, FUNCTIONS_B_MASK, FUNCTIONS_B);
        CHIP.change(gpio::A + gpio::MODE, MODES_A, MODES_A_FUNCTION);
        CHIP.change(gpio::B + gpio::MODE, MODES_B, MODES_B_FUNCTION);
    }

    fn off() {
        CHIP.set(gpio::A + gpio::MODE, MODES_A);
        CHIP.set(gpio::B + gpio::MODE, MODES_B);
        CHIP.write(TIM3 + CR1, 0);
        CHIP.clear(rcc::APB1ENR, rcc::TIM3);
    }

    pub fn show(&mut self, duty: [u8; KEYS]) {
        let wanted = duty != [0; KEYS];
        if wanted && !self.lit {
            Self::on();
        }
        if wanted {
            for (duty, channel) in duty.into_iter().zip((TIM3 + CCR1..).step_by(4)) {
                CHIP.write(channel, duty.into());
            }
        }
        if !wanted && self.lit {
            Self::off();
        }
        self.lit = wanted;
    }
}
