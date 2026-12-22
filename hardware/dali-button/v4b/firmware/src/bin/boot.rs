#![no_std]
#![no_main]

use core::arch::global_asm;

use dali2rust_button_link::boot::{self, Slot};
use dali2rust_button_link::image::{self, IMAGE_ADDRESS, OTHER_ADDRESS};
use db4b_firmware::crc::CrcUnit;
use db4b_firmware::flash::Flash;
use db4b_firmware::mcu::background::slot;
use db4b_firmware::mcu::cpu::{wait_for_interrupt, CHIP};
use db4b_firmware::mcu::start::set_clock;
use db4b_firmware::mcu::vectors::{stack_top, Vector};
use db4b_firmware::mcu::watchdog;
use db4b_firmware::registers::{flash, rcc, syscfg, system, Registers};

const VECTORS: usize = 16;

global_asm!(
    ".section .ram_code, \"ax\", %progbits",
    ".globl enter_image",
    ".type enter_image, %function",
    ".balign 4",
    ".thumb_func",
    "enter_image:",
    "ldr r2, ={flash_acr}",
    "movs r3, #32",
    "str r3, [r2]",
    "ldr r3, [r2]",
    "ldr r3, ={syscfg_cfgr1}",
    "ldr r4, [r3]",
    "orrs r4, r0",
    "str r4, [r3]",
    "ldr r4, [r3]",
    "dsb",
    "isb",
    "movs r3, #0",
    "str r3, [r2]",
    "ldr r2, ={vtor}",
    "str r1, [r2]",
    "ldr r2, [r1]",
    "ldr r3, [r1, #4]",
    "msr msp, r2",
    "dsb",
    "isb",
    "bx r3",
    ".pool",
    ".size enter_image, . - enter_image",
    flash_acr = const flash::ACR,
    syscfg_cfgr1 = const syscfg::CFGR1,
    vtor = const system::VTOR,
);

extern "C" {
    static ram_code_load: u32;
    static mut ram_code_start: u32;
    static ram_code_end: u32;
    fn enter_image(bank_swap: u32, image: u32) -> !;
}

#[link_section = ".vectors"]
#[used]
static TABLE: [Vector; VECTORS] = {
    let mut vectors = [Vector { handler: stay_safe }; VECTORS];
    vectors[0] = Vector { stack: &raw const stack_top };
    vectors[1] = Vector { handler: reset };
    vectors
};

extern "C" fn stay_safe() {
    loop {
        wait_for_interrupt();
    }
}

fn load_ram_code() {
    let (mut from, mut to) = (&raw const ram_code_load, &raw mut ram_code_start);
    while to.cast_const() < &raw const ram_code_end {
        // SAFETY: the linker script reserves the code's RAM and stores as many words behind the text.
        unsafe {
            to.write_volatile(from.read_volatile());
            from = from.add(1);
            to = to.add(1);
        }
    }
}

fn is_valid(choice: Slot) -> bool {
    let address = if choice == Slot::Second { OTHER_ADDRESS } else { IMAGE_ADDRESS };
    image::is_intact(slot(address), &mut CrcUnit(CHIP))
}

#[no_mangle]
extern "C" fn reset() {
    load_ram_code();
    CHIP.enable(rcc::APB2ENR, rcc::SYSCFG);
    set_clock(rcc::MSI_4MHZ);
    let Some(state) = boot::choose(&mut Flash(CHIP), is_valid) else {
        return stay_safe();
    };
    if state.attempts_left.is_some() {
        watchdog::start_and_wait();
    }
    set_clock(rcc::MSI_2MHZ);
    let bank_swap = if state.slot == Slot::Second { syscfg::SECOND_BANK } else { 0 };
    // SAFETY: the RAM code is loaded, and the chosen slot holds an intact image with its vectors first.
    unsafe { enter_image(bank_swap, IMAGE_ADDRESS) }
}
