pub mod background;
pub mod cpu;
mod edges;
mod layout;
mod panel;
#[cfg_attr(feature = "emulation", path = "scripted.rs")]
mod sensors;
mod service;
pub mod start;
#[cfg(feature = "nfc")]
mod tag;
#[cfg(feature = "provision")]
mod provision;
pub mod vectors;
pub mod watchdog;
mod wire;

use core::sync::atomic::{AtomicBool, AtomicU32};

use dali2rust_button_link::time::Micros;

use crate::registers::{gpio, system, Registers};
use cpu::{Shared, CHIP};

const RELEASE_LINE: u32 = 1 << 1 << gpio::RESET_SHIFT;

#[derive(Clone, Copy, Default)]
pub struct Inputs {
    clock_span: u32,
    clock_at: Micros,
    store_at: Micros,
    key_at: Micros,
    store_mv: u16,
    keys: u8,
}

pub struct Hold {
    core: AtomicBool,
    wire_waits: AtomicBool,
    serial: AtomicU32,
}

#[repr(C)]
pub struct Status {
    compare_misses: AtomicU32,
    clock_span: AtomicU32,
    store_mv: AtomicU32,
    store_permitted: AtomicU32,
    timer_irqs: AtomicU32,
    tag_requests: AtomicU32,
    tag_result: AtomicU32,
}

static INPUTS: Shared<Inputs> = Shared::new();
static HOLD: Hold =
    Hold { core: AtomicBool::new(false), wire_waits: AtomicBool::new(false), serial: AtomicU32::new(0) };

#[export_name = "db4b_status"]
static STATUS: Status = Status {
    compare_misses: AtomicU32::new(0),
    clock_span: AtomicU32::new(0),
    store_mv: AtomicU32::new(0),
    store_permitted: AtomicU32::new(0),
    timer_irqs: AtomicU32::new(0),
    tag_requests: AtomicU32::new(0),
    tag_result: AtomicU32::new(0),
};

pub fn restart() -> ! {
    cpu::finish_writes();
    CHIP.write(system::AIRCR, system::RESET_REQUEST);
    loop {
        cpu::finish_writes();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    cpu::irq_off();
    CHIP.write(gpio::A + gpio::SET, RELEASE_LINE);
    restart()
}
