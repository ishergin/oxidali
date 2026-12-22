use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::with_exposed_provenance_mut;

use crate::flash::HalfPages;
use crate::registers::Registers;
use dali2rust_button_link::service::HALF_WORDS;

pub const CHIP: Chip = Chip;

#[derive(Debug, Clone, Copy)]
pub struct Chip;

impl Registers for Chip {
    #[inline(always)]
    fn read(self, address: u32) -> u32 {
        // SAFETY: the callers name aligned registers and memory of this chip, and a read of them is always allowed.
        unsafe { with_exposed_provenance_mut::<u32>(address as usize).read_volatile() }
    }

    #[inline(always)]
    fn write(self, address: u32, value: u32) {
        // SAFETY: the callers name peripheral registers or memory outside every Rust object.
        unsafe { with_exposed_provenance_mut::<u32>(address as usize).write_volatile(value) }
    }

    #[inline(always)]
    fn alone<T>(self, work: impl FnOnce() -> T) -> T {
        let before: u32;
        // SAFETY: masking interrupts has no other effect.
        unsafe { asm!("mrs {}, primask", "cpsid i", out(reg) before, options(nostack, preserves_flags)) }
        let result = work();
        // SAFETY: this puts back the mask that the caller had.
        unsafe { asm!("msr primask, {}", in(reg) before, options(nostack, preserves_flags)) }
        result
    }
}

global_asm!(
    ".section .text.load_half_page, \"ax\", %progbits",
    ".globl load_half_page",
    ".type load_half_page, %function",
    ".balign 4",
    ".thumb_func",
    "load_half_page:",
    "push {{r4, r5, r6, r7, lr}}",
    "sub sp, #12",
    "adr r3, 3f",
    "mov r4, sp",
    "ldm r3!, {{r5, r6, r7}}",
    "stm r4!, {{r5, r6, r7}}",
    "mov r4, sp",
    "adds r4, #1",
    "mrs r5, primask",
    "cpsid i",
    "dsb",
    "isb",
    "blx r4",
    "msr primask, r5",
    "add sp, #12",
    "pop {{r4, r5, r6, r7, pc}}",
    ".balign 4",
    "3: ldm r1!, {{r3}}",
    "stm r0!, {{r3}}",
    "subs r2, #1",
    "bne 3b",
    "bx lr",
    "nop",
    ".size load_half_page, . - load_half_page",
);

extern "C" {
    fn load_half_page(to: u32, from: *const u32, words: u32);
}

impl HalfPages for Chip {
    fn load_half(self, address: u32, words: &[u32; HALF_WORDS]) {
        // SAFETY: the loader copies itself to its own stack frame and writes one half page of the bank at rest.
        unsafe { load_half_page(address, words.as_ptr(), HALF_WORDS as u32) }
    }
}

#[inline(always)]
pub fn irq_off() {
    // SAFETY: masking interrupts has no other effect.
    unsafe { asm!("cpsid i", options(nostack, preserves_flags)) }
}

#[inline(always)]
pub fn irq_on() {
    // SAFETY: no caller holds a reference that an interrupt could alias past this point.
    unsafe { asm!("cpsie i", options(nostack, preserves_flags)) }
}

#[inline(always)]
pub fn masked<T>(work: impl FnOnce() -> T) -> T {
    irq_off();
    let result = work();
    irq_on();
    result
}

#[inline(always)]
pub fn wait_for_interrupt() {
    // SAFETY: the core sleeps until an interrupt is pending, masked or not.
    unsafe { asm!("dsb", "wfi", options(nostack, preserves_flags)) }
}

#[inline(always)]
pub fn no_operation() {
    // SAFETY: the instruction only takes time.
    unsafe { asm!("nop", options(nomem, nostack, preserves_flags)) }
}

#[inline(always)]
pub fn finish_writes() {
    // SAFETY: a barrier changes no state.
    unsafe { asm!("dsb", options(nostack, preserves_flags)) }
}

pub struct Shared<T>(UnsafeCell<MaybeUninit<T>>);

// SAFETY: one priority level owns each value and lends it only with interrupts masked or by a flag that level obeys.
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    #[allow(clippy::new_without_default, reason = "a static needs a const constructor")]
    #[must_use]
    pub const fn new() -> Self {
        Self(UnsafeCell::new(MaybeUninit::uninit()))
    }

    #[inline(always)]
    pub const fn get(&self) -> *mut T {
        self.0.get().cast()
    }
}
