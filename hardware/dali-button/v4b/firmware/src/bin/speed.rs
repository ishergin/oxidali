#![no_std]
#![no_main]

use core::arch::asm;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use db4b_firmware::mcu::cpu::CHIP;
use db4b_firmware::mcu::vectors::{stack_top, Vector};
use db4b_firmware::registers::timer::{ARR, CNT, CR1, FULL_RANGE, RUN, TIM2};
use db4b_firmware::registers::{rcc, Registers};

#[export_name = "db4b_speed"]
static SPEED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

#[link_section = ".vectors"]
#[used]
static VECTORS: [Vector; 2] = [Vector { stack: &raw const stack_top }, Vector { handler: reset }];

macro_rules! sled {
    ($name:ident, $count:literal) => {
        #[inline(never)]
        fn $name() {
            // SAFETY: the instructions only take time.
            unsafe { asm!(concat!(".rept ", $count), "nop", ".endr", options(nostack, preserves_flags)) };
        }
    };
}

sled!(short_sled, 1000);
sled!(long_sled, 2000);

fn timed(sled: fn()) -> u32 {
    let before = CHIP.read(TIM2 + CNT) as u16;
    sled();
    (CHIP.read(TIM2 + CNT) as u16).wrapping_sub(before).into()
}

#[no_mangle]
extern "C" fn reset() {
    CHIP.enable(rcc::APB1ENR, rcc::TIM2);
    CHIP.write(TIM2 + ARR, FULL_RANGE);
    CHIP.write(TIM2 + CR1, RUN);
    SPEED[0].store(timed(short_sled), Relaxed);
    SPEED[1].store(timed(long_sled), Relaxed);
    loop {
        core::hint::spin_loop();
    }
}
