use core::sync::atomic::Ordering::Relaxed;

use dali2rust_button_core::core::Core;
use dali2rust_button_core::settings::KEYS;
use dali2rust_button_link::boot;
use dali2rust_button_link::clock::{AppClock, CLOCK_STALE_US};
use dali2rust_button_link::fast_tx::is_ahead;
use dali2rust_button_link::io::Io;
use dali2rust_button_link::journal::ADC_RESTART_US;
use dali2rust_button_link::service::{Machine, Power, Service};
use dali2rust_button_link::time::{reached, sooner, Micros};

use super::cpu::{irq_off, irq_on, masked, Chip, Shared, CHIP};
use super::edges::{acknowledge, counter, pad_high, pend_wire, set_timer, timer, Phase, EDGES};
use super::panel::{acknowledge_keys, keys_moved, pend_service, pressed_keys, Lights};
use super::sensors::Sensors;
use super::wire::{App, APP, MAX_COMPARE_TICKS, MIN_LEAD_TICKS, WIRE};
use super::{background, restart, watchdog, Inputs, HOLD, INPUTS};
use crate::eeprom::DataEeprom;
use crate::flash::Flash;
use crate::registers::timer::{CCR3, CCR4, CHANNEL_3, CHANNEL_4, DIER};

const KEY_POLL_US: Micros = 4_000;
const KEY_IDLE_POLL_US: Micros = 16_000;
const KEYS_ACTIVE_US: Micros = 2_500_000;
const HOLD_LEAD_TICKS: u16 = 1_300;

#[export_name = "db4b_button"]
pub static BUTTON: Shared<Service> = Shared::new();
pub static FOREGROUND: Shared<Foreground> = Shared::new();

pub struct Board {
    cells: DataEeprom<Chip>,
    flash: Flash<Chip>,
    lights: Lights,
}

pub struct Foreground {
    sensors: Sensors,
    board: Board,
    #[cfg(feature = "nfc")]
    tag: super::tag::TagUnit,
    inputs: Inputs,
    key_due: Micros,
    app_due: Micros,
    keys_quiet_at: Micros,
}

fn with_app<T>(work: impl FnOnce(&mut App) -> T) -> T {
    // SAFETY: the wire's level cannot run while interrupts are masked.
    masked(|| work(unsafe { &mut *APP.get() }))
}

fn wall_clock() -> (Micros, AppClock) {
    let (raw, clock) = masked(|| {
        // SAFETY: the wire's level cannot run while interrupts are masked.
        let clock = unsafe { (*WIRE.get()).clock };
        (EDGES.ticks(), clock)
    });
    (clock.micros(raw), clock)
}

fn hold_core() -> bool {
    with_app(|app| {
        let lead = (timer(CCR3) as u16).wrapping_sub(counter());
        let wire_soon = timer(DIER) & CHANNEL_3 != 0 && lead < HOLD_LEAD_TICKS;
        let free = !app.board.is_transmitting() && EDGES.phase() == Phase::OFF && !wire_soon;
        HOLD.core.store(free, Relaxed);
        free
    })
}

fn release_core() {
    masked(|| {
        HOLD.core.store(false, Relaxed);
        if HOLD.wire_waits.load(Relaxed) {
            pend_wire();
        }
        HOLD.wire_waits.store(false, Relaxed);
    });
}

impl Board {
    pub fn new() -> Self {
        Self { cells: DataEeprom(CHIP), flash: Flash(CHIP), lights: Lights::default() }
    }
}

impl Machine for Board {
    type Cells = DataEeprom<Chip>;
    type Flash = Flash<Chip>;

    fn cells(&mut self) -> &mut Self::Cells {
        &mut self.cells
    }

    fn flash(&mut self) -> &mut Self::Flash {
        &mut self.flash
    }

    fn with_core<T>(&mut self, work: impl FnOnce(&mut Core) -> T) -> Option<T> {
        if !hold_core() {
            return None;
        }
        // SAFETY: the wire's level leaves the core alone while `HOLD.core` is set.
        let result = work(unsafe { &mut (*APP.get()).board.application });
        release_core();
        Some(result)
    }

    fn reserve_line(&mut self, now: Micros) -> bool {
        with_app(|app| {
            let still = !EDGES.driver.load(Relaxed) && !EDGES.compare_on.load(Relaxed);
            let permitted = still && app.board.line_free(now) && EDGES.phase() == Phase::OFF && pad_high();
            app.board.persistence_busy |= permitted;
            permitted
        })
    }

    fn release_line(&mut self) {
        with_app(|app| {
            if app.board.persistence_busy {
                app.board.persistence_busy = false;
                pend_wire();
            }
        });
    }

    fn has_heard(&self) -> bool {
        with_app(|app| app.board.frames != 0 || app.board.heard_itself)
    }

    fn light(&mut self, duty: [u8; KEYS]) {
        self.lights.show(duty);
    }

    fn check_image(&mut self, pages: Option<u32>) -> Io {
        background::request_check(pages)
    }

    fn confirm(&mut self) -> bool {
        let running = self.flash.running_slot();
        boot::confirm(&mut self.flash, running)
    }

    fn restart(&mut self, new_image: bool) {
        if new_image {
            let running = self.flash.running_slot();
            boot::try_other(&mut self.flash, running);
        }
        restart()
    }

    fn now(&self) -> Micros {
        wall_clock().0
    }
}

fn publish(inputs: &Inputs) {
    masked(|| {
        // SAFETY: the wire's level reads the inputs only while interrupts are not masked here.
        unsafe { INPUTS.get().write(*inputs) };
        HOLD.serial.store(HOLD.serial.load(Relaxed).wrapping_add(1), Relaxed);
        pend_wire();
    });
}

fn arm_wake(target: u32) -> bool {
    let now = EDGES.ticks();
    let delta = target.wrapping_sub(now);
    if reached(now, target) || delta < MIN_LEAD_TICKS {
        return false;
    }
    let raw = now.wrapping_add(delta.min(MAX_COMPARE_TICKS)) as u16;
    set_timer(CCR4, raw.into());
    acknowledge(CHANNEL_4);
    is_ahead(raw, counter())
}

fn arm_wake_at(now: Micros, clock: &AppClock, when: Micros) -> bool {
    let target = clock.ticks_at(when);
    irq_off();
    !reached(now, when) && arm_wake(target)
}

impl Foreground {
    pub fn start(board: Board) -> Self {
        Self {
            sensors: Sensors::start(),
            board,
            #[cfg(feature = "nfc")]
            tag: super::tag::TagUnit::start(),
            inputs: Inputs::default(),
            key_due: 0,
            app_due: 0,
            keys_quiet_at: 0,
        }
    }

    fn key_period(&mut self, now: Micros) -> Micros {
        if self.inputs.keys == 0 && reached(now, self.keys_quiet_at) {
            self.keys_quiet_at = now;
            KEY_IDLE_POLL_US
        } else {
            KEY_POLL_US
        }
    }

    fn sample_keys(&mut self, now: Micros) -> bool {
        let moved = keys_moved();
        if moved {
            self.keys_quiet_at = now.wrapping_add(KEYS_ACTIVE_US);
        }
        if !moved && !reached(now, self.key_due) {
            return false;
        }
        self.inputs.keys = pressed_keys();
        self.inputs.key_at = now;
        self.key_due = now.wrapping_add(self.key_period(now));
        true
    }

    fn sample_supply(&mut self, now: Micros) -> bool {
        let sample = self.sensors.store(now);
        if let Some(mv) = sample {
            self.inputs.store_mv = mv;
            self.inputs.store_at = now;
        }
        sample.is_some()
    }

    fn sample_clock(&mut self, now: Micros) -> bool {
        let reference = self.sensors.clock(now);
        let news = reference.last != self.inputs.clock_at || reference.span != self.inputs.clock_span;
        self.inputs.clock_span = reference.span;
        self.inputs.clock_at = reference.last;
        news
    }

    fn sample_all(&mut self, now: Micros) -> bool {
        let keys = self.sample_keys(now);
        let supply = self.sample_supply(now);
        self.sample_clock(now) || supply || keys
    }

    fn serve_button(&mut self, button: &mut Service, now: Micros) {
        let inputs = &self.inputs;
        let clock_ok = inputs.clock_span != 0 && now.wrapping_sub(inputs.clock_at) < CLOCK_STALE_US;
        let power = Power { now, store_at: inputs.store_at, store_mv: inputs.store_mv, clock_ok };
        watchdog::refresh();
        self.app_due = button.run(&mut self.board, &power, now.wrapping_add(KEY_IDLE_POLL_US));
        #[cfg(feature = "nfc")]
        {
            self.app_due = self.tag.run(button, &mut self.board, &power, self.app_due);
        }
    }

    fn sleep(&mut self) {
        let (now, clock) = wall_clock();
        if self.sample_supply(now) {
            publish(&self.inputs);
            self.app_due = now;
        }
        let next = sooner(now, sooner(now, self.key_due, self.sensors.due(now)), self.app_due);
        if !arm_wake_at(now, &clock, next) {
            pend_service();
        }
        irq_on();
    }

    fn run(&mut self, button: &mut Service) {
        let (now, _) = wall_clock();
        let changed = self.sample_all(now);
        if changed {
            publish(&self.inputs);
        }
        if changed || reached(now, self.app_due) {
            self.serve_button(button, now);
        }
        if button.is_storing() {
            self.sensors.hasten_store(now, now.wrapping_add(ADC_RESTART_US));
        }
        self.sleep();
    }
}

#[no_mangle]
pub extern "C" fn service_irq() {
    // SAFETY: only this priority level uses both, and it does not preempt itself.
    let (foreground, button) = unsafe { (&mut *FOREGROUND.get(), &mut *BUTTON.get()) };
    foreground.run(button);
}

#[no_mangle]
pub extern "C" fn key_lines_irq() {
    #[cfg(feature = "nfc")]
    {
        // SAFETY: the interrupt has the service's priority, so the two never overlap.
        unsafe { &mut *FOREGROUND.get() }.tag.arrival();
    }
    acknowledge_keys();
}
