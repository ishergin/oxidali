use dali2rust_button_ffi::ButtonIdentity;

use crate::button::AppPower;

type Memory = *mut u64;

extern "C" {
    fn sim_choose_slot() -> u32;
    fn sim_try_other_slot() -> bool;
    fn sim_board_bytes() -> usize;
    fn sim_app_bytes() -> usize;
    fn sim_boot(board: Memory, app: Memory, identity: &ButtonIdentity, now: u32, entropy: u32, high: bool);
    fn sim_edge(board: Memory, at: u32, high: bool);
    fn sim_run(board: Memory, now: u32, high: bool);
    fn sim_keys(board: Memory, now: u32, pressed: u32);
    fn sim_supply(board: Memory, clock_ok: bool, store_mv: u16, now: u32);
    fn sim_deadline(board: *const u64, now: u32) -> u32;
    fn sim_drives(board: *const u64) -> bool;
    fn sim_hears_high(board: *const u64) -> bool;
    fn sim_service(app: Memory, board: Memory, power: &AppPower, next: u32) -> u32;
}

pub fn choose_slot() -> usize {
    // SAFETY: the caller lends the chip whose memory the loader reads and writes.
    unsafe { sim_choose_slot() as usize }
}

pub fn try_other_slot() -> bool {
    // SAFETY: the caller lends the chip whose boot state the firmware writes.
    unsafe { sim_try_other_slot() }
}

pub fn board_bytes() -> usize {
    // SAFETY: a pure function of the firmware without arguments.
    unsafe { sim_board_bytes() }
}

pub fn app_bytes() -> usize {
    // SAFETY: a pure function of the firmware without arguments.
    unsafe { sim_app_bytes() }
}

pub fn boot(board: &mut [u64], app: &mut [u64], identity: &ButtonIdentity, now: u32, entropy: u32, high: bool) {
    assert!(size_of_val(board) >= board_bytes() && size_of_val(app) >= app_bytes());
    // SAFETY: both buffers hold the sizes the firmware states, aligned to 8 bytes.
    unsafe { sim_boot(board.as_mut_ptr(), app.as_mut_ptr(), identity, now, entropy, high) }
}

pub fn edge(board: &mut [u64], at: u32, high: bool) {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_edge(board.as_mut_ptr(), at, high) }
}

pub fn run(board: &mut [u64], now: u32, high: bool) {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_run(board.as_mut_ptr(), now, high) }
}

pub fn keys(board: &mut [u64], now: u32, pressed: u8) {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_keys(board.as_mut_ptr(), now, u32::from(pressed)) }
}

pub fn supply(board: &mut [u64], clock_ok: bool, store_mv: u16, now: u32) {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_supply(board.as_mut_ptr(), clock_ok, store_mv, now) }
}

pub fn deadline(board: &[u64], now: u32) -> u32 {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_deadline(board.as_ptr(), now) }
}

pub fn drives(board: &[u64]) -> bool {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_drives(board.as_ptr()) }
}

pub fn hears_high(board: &[u64]) -> bool {
    // SAFETY: `boot` initialised the board in this buffer.
    unsafe { sim_hears_high(board.as_ptr()) }
}

pub fn service(app: &mut [u64], board: &mut [u64], power: &AppPower, next: u32) -> u32 {
    // SAFETY: `boot` initialised both buffers.
    unsafe { sim_service(app.as_mut_ptr(), board.as_mut_ptr(), power, next) }
}
