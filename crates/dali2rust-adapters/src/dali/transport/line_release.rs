use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

use dali2rust_dali_phy::{PHY_TICK_US, TX_HALF_BIT_TICKS};
use dali2rust_platform::dali::{FORWARD32_HALF_BITS, PHY_FRAME_ACTIVE};
use esp_idf_svc::sys::{
    configTICK_RATE_HZ, esp_register_shutdown_handler, esp_rom_delay_us, vTaskDelay, EspError,
};

use super::phy_interrupt;

const TICK_US: u32 = 1_000_000 / configTICK_RATE_HZ;
const LONGEST_FRAME_US: u32 = FORWARD32_HALF_BITS * TX_HALF_BIT_TICKS * PHY_TICK_US;
const FRAME_END_WAIT_TICKS: u32 = LONGEST_FRAME_US.div_ceil(TICK_US) + 1;

static TX_CLEAR_REG: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());
static TX_MASK: AtomicU32 = AtomicU32::new(0);

/// # Safety
/// `clear_reg` is the mapped W1TC register of the transmit pad `mask` names, valid for the program's life.
pub unsafe fn arm(clear_reg: *mut u32, mask: u32) {
    TX_MASK.store(mask, Ordering::Relaxed);
    TX_CLEAR_REG.store(clear_reg, Ordering::Release);
    // SAFETY: `on_restart` is a plain function that lives for the program.
    let registered = EspError::convert(unsafe { esp_register_shutdown_handler(Some(on_restart)) });
    if let Err(err) = registered {
        log::error!("DALI PHY: a restart will not release the line first: {err}");
    }
}

extern "C" fn on_restart() {
    for _ in 0..FRAME_END_WAIT_TICKS {
        if !PHY_FRAME_ACTIVE.load(Ordering::Relaxed) {
            break;
        }
        // SAFETY: `esp_restart` runs its handlers in the calling task, with the scheduler still on.
        unsafe { vTaskDelay(1) };
    }
    // SAFETY: the chip resets next, so nobody misses the interrupt; the delay lets a running one return.
    unsafe {
        phy_interrupt::disable_alarm_interrupt();
        // busy-wait-ok: one 104 µs period, right before the reset.
        esp_rom_delay_us(PHY_TICK_US);
    }
    release();
}

#[inline(always)]
fn release() {
    let clear_reg = TX_CLEAR_REG.load(Ordering::Acquire);
    if !clear_reg.is_null() {
        // SAFETY: `arm`'s contract; a write-one-to-clear register touches only the pad in the mask.
        unsafe { core::ptr::write_volatile(clear_reg, TX_MASK.load(Ordering::Relaxed)) };
    }
}

unsafe extern "C" {
    fn __real_esp_panic_handler(info: *mut core::ffi::c_void);
}

/// # Safety
/// Called only by ESP-IDF's panic entry, which has stalled the other core; a watchdog's panic leaves interrupts on.
#[unsafe(no_mangle)]
#[link_section = ".iram1.dali_line_release"]
pub unsafe extern "C" fn __wrap_esp_panic_handler(info: *mut core::ffi::c_void) {
    // SAFETY: a register write; the chip resets after the dump, so nobody misses the interrupt.
    unsafe { phy_interrupt::disable_alarm_interrupt() };
    release();
    // SAFETY: the linker's `--wrap` binds this to ESP-IDF's own handler, given its own argument.
    unsafe { __real_esp_panic_handler(info) }
}
