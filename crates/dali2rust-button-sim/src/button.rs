use std::collections::VecDeque;

use dali2rust_button_core::banks::{serial_number, Identity, UID_BYTES};
use dali2rust_button_core::core::Core;
use dali2rust_button_core::settings::KEYS;
use dali2rust_button_link::boot;
use dali2rust_button_link::service::tag::TagService;
use dali2rust_button_link::service::{Power, Service};
use dali2rust_button_link::store;
use dali2rust_button_link::wire::Board;

use crate::chip::{Chip, RestartRequest};
use crate::image::Image;
use crate::line::Meant;
use crate::machine::{SimMachine, TagPort};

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

#[derive(Debug)]
struct Running {
    board: Board<Core>,
    service: Service,
    tag: TagService<TagPort, false>,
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
    chip: Chip,
    running: Option<Box<Running>>,
    start_at: Option<u64>,
    down_since: Option<u64>,
    watchdog_at: Option<u64>,
    pub pressed: u8,
    pub supply_mv: u16,
    pub transmitted: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WireCounts {
    pub sent: u32,
    pub collisions: u32,
    pub yielded: u32,
    pub recovered: u32,
    pub faults: u32,
    pub dropped: u32,
}

const fn local(now: u64) -> u32 {
    CLOCK_START.wrapping_add(now as u32)
}

impl Button {
    #[must_use]
    pub fn new(index: usize, image: &Image, now: u64) -> Self {
        Self {
            index,
            chip: Chip::new(image),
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
    pub const fn chip(&self) -> &Chip {
        &self.chip
    }

    pub fn chip_mut(&mut self) -> &mut Chip {
        &mut self.chip
    }

    #[must_use]
    pub fn wire_counts(&self) -> WireCounts {
        self.running.as_ref().map_or_else(WireCounts::default, |state| {
            let tx = &state.board.tx;
            let (sent, collisions, yielded) = (tx.sent, tx.collisions, tx.yielded);
            WireCounts { sent, collisions, yielded, recovered: tx.recovered, faults: tx.faults, dropped: tx.dropped }
        })
    }

    #[must_use]
    pub fn is_driving(&self) -> bool {
        self.running.as_ref().is_some_and(|state| state.board.drive)
    }

    #[must_use]
    pub fn core(&self) -> Option<&Core> {
        self.running.as_ref().map(|state| &state.board.application)
    }

    #[must_use]
    pub fn wants_the_line(&self) -> bool {
        self.running.as_ref().is_some_and(|state| state.board.has_work())
    }

    #[must_use]
    pub fn meant(&self) -> Option<Meant> {
        let tx = &self.running.as_ref()?.board.tx;
        let bits = tx.length.checked_sub(1)?;
        Some((tx.frame & ((1 << bits) - 1), bits as u8))
    }

    #[must_use]
    pub const fn lights(&self) -> [u8; KEYS] {
        self.chip.lights
    }

    #[must_use]
    pub fn image(&self) -> &[u32] {
        &self.chip.slots[self.chip.running]
    }

    fn boot(&mut self, now: u64, high: bool) {
        self.start_at = None;
        self.chip.reset();
        self.chip.now = now;
        self.chip.run_loader();
        if Image::hangs(self.image()) {
            self.watchdog_at = Some(now + WATCHDOG_US);
        } else {
            self.start_firmware(now, high);
        }
    }

    fn start_firmware(&mut self, now: u64, high: bool) {
        let mut uid = [0; UID_BYTES];
        uid[0] = self.index as u8 + 1;
        let identity = Identity {
            gtin: Image::GTIN,
            firmware: Image::version(self.image()),
            serial: serial_number(&uid),
            hardware: Image::HARDWARE,
        };
        let entropy = (self.index as u32 + 1).wrapping_mul(0x9E37_79B9) ^ now as u32;
        self.running = Some(Box::new(Running::boot(&self.chip, identity, now, entropy, high)));
    }

    pub fn power(&mut self, now: u64, high: bool) {
        self.down_since = if high { None } else { self.down_since.or(Some(now)) };
        if self.running.is_none() && self.watchdog_at.is_none() {
            if high {
                self.start_at.get_or_insert(now + START_US);
            } else {
                self.start_at = None;
            }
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
        let Some(next) = self.watchdog_at.or(own) else { return u64::MAX };
        next.min(power.unwrap_or(u64::MAX))
    }

    pub fn advance(&mut self, now: u64, high: bool) -> bool {
        if self.down_since.is_some_and(|since| now >= since + HOLD_UP_US) {
            self.running = None;
            self.start_at = None;
            self.watchdog_at = None;
            self.chip.reset();
            return false;
        }
        self.resume(now, high);
        let Some(mut state) = self.running.take() else {
            return false;
        };
        self.chip.now = now;
        let before = state.transmitted();
        state.step(&mut self.chip, now, self.pressed, self.supply_mv);
        self.transmitted += state.transmitted().wrapping_sub(before) as usize;
        let drives = state.board.drive;
        self.running = Some(state);
        self.follow_restart(now);
        drives && self.running.is_some()
    }

    fn resume(&mut self, now: u64, high: bool) {
        if self.watchdog_at.is_some_and(|at| now >= at) {
            self.reset(now);
        }
        if self.start_at.is_some_and(|at| now >= at) && self.running.is_none() {
            self.boot(now, high);
        }
    }

    fn follow_restart(&mut self, now: u64) {
        let Some(request) = self.chip.restart.take() else {
            return;
        };
        if request == RestartRequest::New {
            let running = self.chip.running_slot();
            assert!(boot::try_other(&mut self.chip, running), "the choice is stored");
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
    const fn transmitted(&self) -> u32 {
        self.board.tx.sent.wrapping_add(self.board.replies)
    }

    fn boot(chip: &Chip, identity: Identity, now: u64, entropy: u32, high: bool) -> Self {
        let mut service = Service::new(local(now), boot::is_on_trial(chip));
        service.journals.boot(chip);
        let core = Core::new(identity, &service.stored(), local(now), entropy);
        let mut board = Board::new(core, local(now), false, entropy);
        (board.raw, board.high) = (high, high);
        Self {
            board,
            service,
            tag: TagService::new(TagPort::default()),
            booted: now,
            edges: VecDeque::new(),
            keys_due: now,
            supply_due: now + SUPPLY_SAMPLE_US / 2,
            service_due: now,
            wire_due: now,
            spins: 0,
            sampled_at: local(now),
        }
    }

    fn sample(&mut self, now: u64, pressed: u8, supply_mv: u16) {
        let time = local(now);
        while let Some(&(at, high)) = self.edges.front().filter(|&&(at, _)| at <= now) {
            self.board.rx_edge(local(at), high);
            self.edges.pop_front();
        }
        if now >= self.supply_due {
            let clock_ok = self.clock_ok(now);
            store::apply(&mut self.board, clock_ok, supply_mv, 0, time);
            self.sampled_at = time;
            self.supply_due = now + SUPPLY_SAMPLE_US;
            self.service_due = now;
        }
        if now >= self.keys_due {
            self.board.keys(time, pressed);
            self.keys_due = now + KEY_POLL_US;
        }
    }

    const fn clock_ok(&self, now: u64) -> bool {
        now >= self.booted + CLOCK_READY_US
    }

    fn serve(&mut self, chip: &mut Chip, now: u64, supply_mv: u16) {
        let time = local(now);
        let power = Power { now: time, store_at: self.sampled_at, store_mv: supply_mv, clock_ok: self.clock_ok(now) };
        *self.tag.tag.bus_mut() = TagPort { tag: chip.tag.take(), now };
        let mut machine = SimMachine { chip, board: &mut self.board, now: time };
        let next = self.service.run(&mut machine, &power, time.wrapping_add(SUPPLY_SAMPLE_US as u32));
        let next = self.tag.run(&mut self.service, &mut machine, &power, next);
        chip.tag = self.tag.tag.bus_mut().tag.take();
        self.service_due = now + u64::from(next.wrapping_sub(time)).max(1);
    }

    fn step(&mut self, chip: &mut Chip, now: u64, pressed: u8, supply_mv: u16) {
        let time = local(now);
        self.sample(now, pressed, supply_mv);
        self.board.rx_idle(time);
        self.board.run(time, self.board.high);
        if now >= self.service_due {
            self.serve(chip, now, supply_mv);
        }
        let next = self.board.deadline(time);
        self.spins = if next == time { self.spins + 1 } else { 0 };
        assert!(self.spins < SPIN_LIMIT, "the wire service leaves no time for anything else");
        self.wire_due = now + u64::from(next.wrapping_sub(time)).max(1);
    }
}
