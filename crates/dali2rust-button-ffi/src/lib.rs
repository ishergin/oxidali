#![cfg_attr(target_os = "none", no_std)]

use core::mem::{align_of, size_of, MaybeUninit};

use dali2rust_button_core::banks::{serial_number, Identity, SERIAL_BYTES, UID_BYTES};
use dali2rust_button_core::core::{Core, Stored, Unsaved};
use dali2rust_button_core::frame::{Received, Reply};
use dali2rust_button_core::outbox::{Outcome, Transmit};
use dali2rust_button_core::settings::{KEYS, SETTINGS_BYTES, SETTINGS_WORDS};
use dali2rust_button_core::sha256::sha256;
use dali2rust_button_core::update::{Progress, Restart, PAGE_BYTES};
use dali2rust_button_core::variables::VARIABLE_WORDS;

pub const CORE_WORDS: usize = 320;
pub const SETTINGS_RECORD_WORDS: usize = SETTINGS_WORDS + 1;
pub const PAGE_WORDS: usize = PAGE_BYTES / 4;
pub const NO_REPLY: i32 = -1;
pub const VIOLATION: i32 = 256;

const UNSAVED_VARIABLES: u32 = 1;
const UNSAVED_SETTINGS: u32 = 2;
const SAVE_NOW: u32 = 4;

#[repr(C)]
pub struct ButtonCore {
    words: [MaybeUninit<u32>; CORE_WORDS],
}

const _: () = assert!(size_of::<Core>() <= size_of::<ButtonCore>());
const _: () = assert!(align_of::<Core>() <= align_of::<ButtonCore>());

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ButtonTransmit {
    pub data: u32,
    pub bits: u8,
    pub priority: u8,
    pub expects_answer: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ButtonIdentity {
    pub gtin: [u8; 6],
    pub firmware: [u8; 2],
    pub serial: [u8; SERIAL_BYTES],
    pub hardware: [u8; 2],
}

fn logic(core: &mut ButtonCore) -> &mut Core {
    // SAFETY: `button_start` wrote a `Core` here before any other call; size and alignment are asserted above.
    unsafe { &mut *core.words.as_mut_ptr().cast::<Core>() }
}

const fn answer_code(reply: Reply) -> i32 {
    match reply {
        Reply::None => NO_REPLY,
        Reply::Byte(byte) => byte as i32,
        Reply::Violation => VIOLATION,
    }
}

const fn answer_from(code: i32) -> Reply {
    match code {
        0..=255 => Reply::Byte(code as u8),
        VIOLATION => Reply::Violation,
        _ => Reply::None,
    }
}

#[no_mangle]
pub extern "C" fn button_start(
    core: &mut ButtonCore,
    identity: &ButtonIdentity,
    variables: Option<&[u32; VARIABLE_WORDS]>,
    settings: Option<&[u32; SETTINGS_RECORD_WORDS]>,
    now: u32,
    entropy: u32,
) {
    let settings = settings.and_then(|record| {
        let (generation, words) = record.split_last()?;
        Some((words.first_chunk()?, *generation as u16))
    });
    let identity = Identity {
        gtin: identity.gtin,
        firmware: identity.firmware,
        serial: identity.serial,
        hardware: identity.hardware,
    };
    let started = Core::new(identity, &Stored { variables, settings }, now, entropy);
    // SAFETY: the buffer is exclusively borrowed and fits a `Core`, as asserted above.
    unsafe { core.words.as_mut_ptr().cast::<Core>().write(started) }
}

#[no_mangle]
pub extern "C" fn button_power_cycle(core: &mut ButtonCore, now: u32, entropy: u32) {
    logic(core).power_cycle(now, entropy);
}

#[no_mangle]
pub extern "C" fn button_bus_down(core: &mut ButtonCore) {
    logic(core).bus_down();
}

#[no_mangle]
pub extern "C" fn button_reception_interrupted(core: &mut ButtonCore) {
    logic(core).reception_interrupted();
}

#[no_mangle]
pub extern "C" fn button_receive(
    core: &mut ButtonCore, data: u32, bits: u32, start: u32, end: u32, entropy: u32,
) -> i32 {
    answer_code(logic(core).receive(&Received { data, bits: bits as u8, start, end }, entropy))
}

#[no_mangle]
pub extern "C" fn button_inputs(core: &mut ButtonCore, now: u32, pressed: u32) {
    logic(core).inputs(now, pressed as u8);
}

#[no_mangle]
pub extern "C" fn button_next(core: &mut ButtonCore, now: u32, out: &mut ButtonTransmit) -> bool {
    let Some(Transmit { data, bits, priority, expects_answer }) = logic(core).next(now) else {
        return false;
    };
    *out = ButtonTransmit { data, bits, priority, expects_answer };
    true
}

#[no_mangle]
pub extern "C" fn button_transmitted(core: &mut ButtonCore, now: u32, sent: bool, answer: i32) {
    let outcome = if sent { Outcome::Sent(answer_from(answer)) } else { Outcome::Lost };
    logic(core).transmitted(now, outcome);
}

#[no_mangle]
pub extern "C" fn button_supply(core: &mut ButtonCore, store_mv: u32) {
    logic(core).supply(store_mv.min(u32::from(u16::MAX)) as u16);
}

#[no_mangle]
pub extern "C" fn button_lights(core: &mut ButtonCore, now: u32, duty: &mut [u8; KEYS]) {
    *duty = logic(core).lights(now);
}

#[no_mangle]
pub extern "C" fn button_unsaved(core: &mut ButtonCore) -> u32 {
    let unsaved = logic(core).unsaved();
    (u32::from(unsaved.variables) * UNSAVED_VARIABLES)
        | (u32::from(unsaved.settings) * UNSAVED_SETTINGS)
        | (u32::from(unsaved.now) * SAVE_NOW)
}

#[no_mangle]
pub extern "C" fn button_saved(core: &mut ButtonCore, flags: u32) {
    logic(core).saved(Unsaved {
        variables: flags & UNSAVED_VARIABLES != 0,
        settings: flags & UNSAVED_SETTINGS != 0,
        now: flags & SAVE_NOW != 0,
    });
}

#[no_mangle]
pub extern "C" fn button_variables(core: &mut ButtonCore, record: &mut [u32; VARIABLE_WORDS]) {
    *record = logic(core).variable_words();
}

#[no_mangle]
pub extern "C" fn button_settings(core: &mut ButtonCore, record: &mut [u32; SETTINGS_RECORD_WORDS]) {
    let (words, generation) = logic(core).setting_words();
    record[..SETTINGS_WORDS].copy_from_slice(&words);
    record[SETTINGS_WORDS] = u32::from(generation);
}

#[no_mangle]
pub extern "C" fn button_address(core: &mut ButtonCore) -> u32 {
    u32::from(logic(core).address())
}

#[no_mangle]
pub extern "C" fn button_has_encoder(core: &mut ButtonCore) -> bool {
    logic(core).has_encoder()
}

#[no_mangle]
pub extern "C" fn button_offer_settings(core: &mut ButtonCore, bytes: &[u8; SETTINGS_BYTES], now: u32) -> bool {
    logic(core).offer_settings(bytes, now)
}

#[no_mangle]
unsafe extern "C" fn button_offer_block(
    core: &mut ButtonCore, number: u32, bytes: *const u8, length: u32,
) -> bool {
    // SAFETY: the caller guarantees `length` readable bytes.
    let block = unsafe { core::slice::from_raw_parts(bytes, length as usize) };
    logic(core).offer_block(number, block)
}

#[no_mangle]
pub extern "C" fn button_install(core: &mut ButtonCore) -> bool {
    logic(core).update.install()
}

#[no_mangle]
pub extern "C" fn button_update_progress(core: &mut ButtonCore) -> u32 {
    match logic(core).update.progress() {
        Progress::None => 0,
        Progress::Receiving => 1,
        Progress::Storing => 2,
        Progress::Checking => 3,
        Progress::Ready => 4,
    }
}

#[no_mangle]
pub extern "C" fn button_page(core: &mut ButtonCore, index: &mut u32, data: &mut [u32; PAGE_WORDS]) -> bool {
    let Some(page) = logic(core).update.page() else {
        return false;
    };
    *index = page.index;
    for (word, bytes) in data.iter_mut().zip(page.data.chunks_exact(4)) {
        *word = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    true
}

#[no_mangle]
pub extern "C" fn button_page_done(core: &mut ButtonCore, index: u32, written: bool) {
    logic(core).update.page_done(index, written);
}

#[no_mangle]
pub extern "C" fn button_pages_to_check(core: &mut ButtonCore) -> u32 {
    logic(core).update.pages_to_check().unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn button_checked(core: &mut ButtonCore, authentic: bool) {
    logic(core).update.checked(authentic);
}

#[no_mangle]
pub extern "C" fn button_restart(core: &mut ButtonCore) -> u32 {
    match logic(core).update.restart() {
        Restart::None => 0,
        Restart::SameImage => 1,
        Restart::NewImage => 2,
    }
}

#[no_mangle]
unsafe extern "C" fn button_sha256(message: *const u8, length: u32, digest: &mut [u8; 32]) {
    // SAFETY: the caller guarantees `length` readable bytes.
    *digest = sha256(unsafe { core::slice::from_raw_parts(message, length as usize) });
}

#[no_mangle]
pub extern "C" fn button_serial(uid: &[u8; UID_BYTES], serial: &mut [u8; SERIAL_BYTES]) {
    *serial = serial_number(uid);
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    extern "C" {
        fn button_fault() -> !;
    }
    // SAFETY: `button_fault` is the C fault handler; it takes nothing and never returns.
    unsafe { button_fault() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_started_core_answers_through_the_c_interface() {
        let mut core = ButtonCore { words: [MaybeUninit::uninit(); CORE_WORDS] };
        let identity = ButtonIdentity { gtin: [0; 6], firmware: [1, 0], serial: [0; 8], hardware: [1, 0] };
        button_start(&mut core, &identity, None, None, 0, 1);
        assert_eq!(button_receive(&mut core, 0xFF_FE34, 24, 0, 21_000, 1), 8);
        assert_eq!(button_receive(&mut core, 0xFF_FE40, 24, 50_000, 71_000, 1), NO_REPLY);
        println!("core bytes {}", size_of::<Core>());
    }
}
