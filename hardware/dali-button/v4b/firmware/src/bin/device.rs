#![no_std]
#![no_main]

use core::arch::global_asm;

use dali2rust_button_link::image::ImageHeader;
use db4b_firmware::identity::{HARDWARE, PURPOSE};
use db4b_firmware::mcu::vectors::{application, Vector, APPLICATION_VECTORS};

#[link_section = ".vectors"]
#[used]
static VECTORS: [Vector; APPLICATION_VECTORS] = application();

#[link_section = ".image_header"]
#[used]
static HEADER: ImageHeader = ImageHeader::unsealed(HARDWARE, PURPOSE);

global_asm!(
    ".section .text.reset, \"ax\", %progbits",
    ".globl reset",
    ".type reset, %function",
    ".thumb_func",
    "reset:",
    "ldr r0, =bss_start",
    "ldr r1, =bss_end",
    "movs r2, #0",
    "1: cmp r0, r1",
    "bhs 2f",
    "stm r0!, {{r2}}",
    "b 1b",
    "2: bl start",
    "bkpt #0",
    ".pool",
    ".size reset, . - reset",
);
