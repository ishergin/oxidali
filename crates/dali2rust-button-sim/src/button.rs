use std::collections::VecDeque;

use dali2rust_button_core::banks::{serial_number, UID_BYTES};
use dali2rust_button_core::settings::KEYS;
use dali2rust_button_ffi::ButtonIdentity;

use crate::chip::{run_loader, with_chip, Chip, RestartRequest};
use crate::firmware;
use crate::image::Image;

const KEY_POLL_US: u64 = 4_000;
const SUPPLY_SAMPLE_US: u64 = 16_000;
const CLOCK_READY_US: u64 = 300_000;
const START_US: u64 = 460_000;
const RESET_US: u64 = 60_000;
const WATCHDOG_US: u64 = 28_000_000;
const HOLD_UP_US: u64 = 700_000;
const SUPPLY_MV: u16 = 9_000;
const SPIN_LIMIT: u32 = 100;
const CLOCK_START: u32 = u32::MAX - 30_000_000;

#[repr(C)]
pub struct AppPower {
    now: u32,
    store_at: u32,
    store_mv: u16,
    clock_ok: bool,
}

#[derive(Debug)]
struct Running {
    board: Box<[u64]>,
    app: Box<[u64]>,
    booted: u64,
    edges: VecDeque<(u64, bool)>,
    keys_due: u64,
    supply_due: u64,
    service_due: u64,
    wire_due: u64,
    spins: u32,
    sampled_at: u32,
}

#[derive(Debug)]
pub struct Button {
    index: usize,
    chip: Option<Box<Chip>>,
    running: Option<Running>,
    start_at: Option<u64>,
    down_since: Option<u64>,
    watchdog_at: Option<u64>,
    pub pressed: u8,
    pub supply_mv: u16,
    pub transmitted: usize,
}

fn storage(bytes: usize) -> Box<[u64]> {
    vec![0; bytes.div_ceil(size_of::<u64>())].into_boxed_slice()
}

const fn local(now: u64) -> u32 {
    CLOCK_START.wrapping_add(now as u32)
}

impl Button {
    #[must_use]
    pub fn new(index: usize, image: &Image, now: u64) -> Self {
        Self {
            index,
            chip: Some(Box::new(Chip::new(image))),
            running: None,
            start_at: Some(now + START_US),
            down_since: None,
            watchdog_at: None,
            pressed: 0,
            supply_mv: SUPPLY_MV,
            transmitted: 0,
        }
    }

    #[must_use]
    pub fn chip(&self) -> &Chip {
        self.chip.as_ref().expect("the chip is lent only during a call")
    }

    pub fn chip_mut(&mut self) -> &mut Chip {
        self.chip.as_mut().expect("the chip is lent only during a call")
    }

    #[must_use]
    pub fn lights(&self) -> [u8; KEYS] {
        self.chip().lights
    }

    #[must_use]
    pub fn image(&self) -> &[u32] {
        let chip = self.chip();
        &chip.slots[chip.running]
    }

    fn boot(&mut self, now: u64, high: bool) {
        self.start_at = None;
        self.chip_mut().reset();
        self.chip_mut().now = now;
        run_loader(&mut self.chip);
        if Image::hangs(self.image()) {
            self.watchdog_at = Some(now + WATCHDOG_US);
        } else {
            self.start_firmware(now, high);
        }
    }

    fn start_firmware(&mut self, now: u64, high: bool) {
        let version = Image::version(self.image());
        let mut uid = [0; UID_BYTES];
        uid[0] = self.index as u8 + 1;
        let identity = ButtonIdentity {
            gtin: Image::GTIN,
            firmware: version,
            serial: serial_number(&uid),
            hardware: Image::HARDWARE,
        };
        let mut state = Running {
            board: storage(firmware::board_bytes()),
            app: storage(firmware::app_bytes()),
            booted: now,
            edges: VecDeque::new(),
            keys_due: now,
            supply_due: now + SUPPLY_SAMPLE_US / 2,
            service_due: now,
            wire_due: now,
            spins: 0,
            sampled_at: local(now),
        };
        let entropy = (self.index as u32 + 1).wrapping_mul(0x9E37_79B9) ^ now as u32;
        with_chip(&mut self.chip, || {
            firmware::boot(&mut state.board, &mut state.app, &identity, local(now), entropy, high);
        });
        self.running = Some(state);
    }

    pub fn power(&mut self, now: u64, high: bool) {
        self.down_since = if high { None } else { self.down_since.or(Some(now)) };
        if high && self.running.is_none() && self.start_at.is_none() {
            self.start_at = Some(now + START_US);
        }
    }

    pub fn edge(&mut self, at: u64, high: bool) {
        if let Some(state) = &mut self.running {
            state.edges.push_back((at, high));
        }
    }

    pub fn set_keys(&mut self, pressed: u8, now: u64) {
        self.pressed = pressed;
        if let Some(state) = &mut self.running {
            state.keys_due = now;
        }
    }

    #[must_use]
    pub fn next(&self) -> u64 {
        let power = self.down_since.map(|since| since + HOLD_UP_US);
        let own = self.running.as_ref().map_or(self.start_at, |state| {
            let edge = state.edges.front().map_or(u64::MAX, |&(at, _)| at);
            Some(edge.min(state.keys_due).min(state.supply_due).min(state.service_due).min(state.wire_due))
        });
        let own = self.watchdog_at.or(own);
        own.unwrap_or(u64::MAX).min(power.filter(|_| self.running.is_some()).unwrap_or(u64::MAX))
    }

    pub fn advance(&mut self, now: u64, high: bool) -> bool {
        if self.down_since.is_some_and(|since| now >= since + HOLD_UP_US) {
            self.running = None;
            self.start_at = None;
            self.chip_mut().reset();
        }
        if self.watchdog_at.is_some_and(|at| now >= at) {
            self.reset(now);
        }
        if self.start_at.is_some_and(|at| now >= at) && self.running.is_none() {
            self.boot(now, high);
        }
        let Some(mut state) = self.running.take() else {
            return false;
        };
        self.chip_mut().now = now;
        let (pressed, supply_mv) = (self.pressed, self.supply_mv);
        with_chip(&mut self.chip, || state.step(now, pressed, supply_mv));
        let drives = firmware::drives(&state.board);
        self.running = Some(state);
        self.follow_restart(now);
        drives && self.running.is_some()
    }

    fn follow_restart(&mut self, now: u64) {
        let Some(request) = self.chip_mut().restart.take() else {
            return;
        };
        if request == RestartRequest::New {
            assert!(with_chip(&mut self.chip, firmware::try_other_slot), "the choice is stored");
        }
        self.reset(now);
    }

    pub fn reset(&mut self, now: u64) {
        self.running = None;
        self.watchdog_at = None;
        self.start_at = Some(now + RESET_US);
    }
}

impl Running {
    fn step(&mut self, now: u64, pressed: u8, supply_mv: u16) {
        let time = local(now);
        while let Some(&(at, high)) = self.edges.front().filter(|&&(at, _)| at <= now) {
            firmware::edge(&mut self.board, local(at), high);
            self.edges.pop_front();
        }
        let clock_ok = now >= self.booted + CLOCK_READY_US;
        if now >= self.supply_due {
            firmware::supply(&mut self.board, clock_ok, supply_mv, time);
            self.sampled_at = time;
            self.supply_due = now + SUPPLY_SAMPLE_US;
            self.service_due = now;
        }
        if now >= self.keys_due {
            firmware::keys(&mut self.board, time, pressed);
            self.keys_due = now + KEY_POLL_US;
        }
        let high = firmware::hears_high(&self.board);
        firmware::run(&mut self.board, time, high);
        if now >= self.service_due {
            let power = AppPower { now: time, store_at: self.sampled_at, store_mv: supply_mv, clock_ok };
            let next = firmware::service(&mut self.app, &mut self.board, &power, time.wrapping_add(SUPPLY_SAMPLE_US as u32));
            self.service_due = now + u64::from(next.wrapping_sub(time)).max(1);
        }
        let next = firmware::deadline(&self.board, time);
        self.spins = if next == time { self.spins + 1 } else { 0 };
        assert!(self.spins < SPIN_LIMIT, "the wire service leaves no time for anything else");
        self.wire_due = now + u64::from(next.wrapping_sub(time)).max(1);
    }
}
