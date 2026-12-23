use super::cpu::{wait_for_interrupt, CHIP};
use super::edges::{timer_irq, IRQ};
use super::panel::{KEY_LINES_IRQ, SERVICE_IRQ};
use super::sampler::{self, sampler_irq};
use super::sensors::reference_irq;
use super::service::{key_lines_irq, service_irq};
use super::wire::wire_service;
use super::RELEASE_LINE;
use crate::reference;
use crate::registers::{gpio, Registers};

pub const APPLICATION_VECTORS: usize = 48;

const FIRST_IRQ: usize = 16;
const PENDSV: usize = 14;
const LINE_MODE: u32 = 3 << 2;

#[derive(Clone, Copy)]
pub union Vector {
    pub handler: unsafe extern "C" fn(),
    pub stack: *const u32,
}

// SAFETY: the table is read-only and only the core reads it.
unsafe impl Sync for Vector {}

extern "C" {
    pub static stack_top: u32;
    pub fn reset();
}

pub extern "C" fn stop() {
    CHIP.write(gpio::A + gpio::SET, RELEASE_LINE);
    CHIP.clear(gpio::A + gpio::MODE, LINE_MODE);
    loop {
        wait_for_interrupt();
    }
}

#[must_use]
pub const fn application() -> [Vector; APPLICATION_VECTORS] {
    let mut vectors = [Vector { handler: stop }; APPLICATION_VECTORS];
    vectors[0] = Vector { stack: &raw const stack_top };
    vectors[1] = Vector { handler: reset };
    vectors[PENDSV] = Vector { handler: wire_service };
    vectors[FIRST_IRQ + KEY_LINES_IRQ as usize] = Vector { handler: key_lines_irq };
    vectors[FIRST_IRQ + IRQ as usize] = Vector { handler: timer_irq };
    vectors[FIRST_IRQ + sampler::IRQ as usize] = Vector { handler: sampler_irq };
    vectors[FIRST_IRQ + reference::IRQ as usize] = Vector { handler: reference_irq };
    vectors[FIRST_IRQ + SERVICE_IRQ as usize] = Vector { handler: service_irq };
    vectors
}
