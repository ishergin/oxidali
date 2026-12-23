use core::sync::atomic::Ordering::Relaxed;

use dali2rust_button_core::core::Core;
use dali2rust_button_link::capture::Listener;
use dali2rust_button_link::clock::{AppClock, CLOCK_STALE_US};
use dali2rust_button_link::fast_tx::{is_ahead, FastTiming, FastTx};
use dali2rust_button_link::store;
use dali2rust_button_link::time::{reached, Micros};
use dali2rust_button_link::wire::timing::{CHECK_US, TX_HALF_US};
use dali2rust_button_link::wire::{Compare, TxState};

use super::cpu::{irq_off, irq_on, masked, Shared};
use super::edges::{
    acknowledge, arm_toggle, counter, interrupts_off, interrupts_on, output, pad_high, pend_wire, set_timer,
    start_toggling, timer, Event, Output, Phase, EDGES, OUTPUT_MASK, TIMER_WRAP,
};
use super::sampler::{latest_masked, Sample};
use super::{Inputs, HOLD, INPUTS, STATUS};
use crate::registers::timer::{CCMR1, CCR2, CCR3, CHANNEL_1, CHANNEL_1_OVERRUN, CHANNEL_2, CHANNEL_3, SR};

pub const MIN_LEAD_TICKS: u32 = 96;
pub const MAX_COMPARE_TICKS: u32 = 30_000;

const LATE_TICKS: u32 = 4_194;

pub type App = Listener<Core>;

#[export_name = "db4b_app"]
pub static APP: Shared<App> = Shared::new();
pub static WIRE: Shared<Wire> = Shared::new();

#[derive(Clone, Copy, Default)]
pub struct Supply {
    pub at: Micros,
    pub mv: u16,
    ticks: u32,
}

pub struct Wire {
    pub clock: AppClock,
    pub supply: Supply,
    factory: u32,
    timing: FastTiming,
    plan_frame: u32,
    reference_used: Micros,
    keys_used: Micros,
    serial: u32,
    compares: u32,
    compare: Compare,
}

struct Pass {
    raw: u32,
    now: Micros,
    head: u32,
    high: bool,
}

const fn captured_at(now: u32, capture: u16) -> u32 {
    now.wrapping_sub((now as u16).wrapping_sub(capture) as u32)
}

fn fast_tx() -> &'static mut FastTx {
    // SAFETY: the wire's priority level owns the plan while the phase is not ON, or with interrupts masked.
    unsafe { &mut *EDGES.fast.get() }
}

pub fn set_driver(low: bool) {
    masked(|| {
        output(if low { Output::Pull } else { Output::Release });
        EDGES.driver.store(low, Relaxed);
        EDGES.compare_on.store(false, Relaxed);
        interrupts_off(CHANNEL_2);
    });
}

fn miss_compare(app: &mut App, now: Micros) {
    let misses = STATUS.compare_misses.load(Relaxed);
    STATUS.compare_misses.store(misses.wrapping_add(1), Relaxed);
    app.board.missed_edge(now, pad_high());
    set_driver(false);
}

pub fn announce() {
    HOLD.serial.store(HOLD.serial.load(Relaxed).wrapping_add(1), Relaxed);
    pend_wire();
}

fn arm_deadline(target: u32) {
    let ahead = masked(|| {
        let now = EDGES.ticks();
        let late = now.wrapping_sub(target);
        let delta = if reached(now, target) {
            if late >= LATE_TICKS { LATE_TICKS } else { MIN_LEAD_TICKS }
        } else {
            target.wrapping_sub(now).clamp(MIN_LEAD_TICKS, MAX_COMPARE_TICKS)
        };
        let raw = now.wrapping_add(delta) as u16;
        set_timer(CCR3, raw.into());
        acknowledge(CHANNEL_3);
        interrupts_on(CHANNEL_3);
        is_ahead(raw, counter())
    });
    if !ahead {
        pend_wire();
    }
}

impl Wire {
    pub const fn new(factory: u32) -> Self {
        let clock = AppClock::NOMINAL;
        Self {
            factory,
            clock,
            supply: Supply { at: 0, mv: 0, ticks: 0 },
            timing: clock.fast_timing(),
            plan_frame: 0,
            reference_used: 0,
            keys_used: 0,
            serial: 0,
            compares: 0,
            compare: Compare { at: 0, low: false },
        }
    }

    fn compare_fired(&self) -> bool {
        self.compares != EDGES.compares.load(Relaxed)
    }

    fn arm_compare(&mut self, raw: u16, compare: Compare) -> bool {
        masked(|| {
            if self.compare_fired() {
                return true;
            }
            set_timer(CCR2, raw.into());
            let ahead = is_ahead(raw, counter());
            if ahead {
                EDGES.compare_raw.store(raw, Relaxed);
                EDGES.compare_low.store(compare.low, Relaxed);
                EDGES.compare_on.store(true, Relaxed);
                start_toggling();
                self.compare = compare;
            }
            ahead
        })
    }

    fn schedule_compare(&mut self, app: &mut App, now: Micros) {
        let armed = EDGES.compare_on.load(Relaxed);
        let Some(compare) = app.board.compare() else {
            if armed || timer(CCMR1) & OUTPUT_MASK == Output::Toggle as u32 {
                set_driver(EDGES.driver.load(Relaxed));
            }
            return;
        };
        if armed && self.compare == compare {
            return;
        }
        if !self.arm_compare(self.clock.ticks_at(compare.at) as u16, compare) && EDGES.waiting() == 0 {
            miss_compare(app, now);
        }
    }

    fn prepare_plan(&mut self, app: &App) {
        let (frame, length) = app.board.plan_frame();
        if frame == self.plan_frame {
            return;
        }
        let fast = fast_tx();
        fast.plan.load(frame, length);
        fast.load(&self.timing);
        self.plan_frame = frame;
    }

    fn begin_fast(app: &App) -> (u32, bool) {
        let fast = fast_tx();
        output(Output::Pull);
        let raw = EDGES.ticks();
        fast.begin(raw as u16);
        EDGES.driver.store(true, Relaxed);
        EDGES.compare_on.store(false, Relaxed);
        interrupts_off(CHANNEL_2);
        EDGES.set_phase(Phase::ON);
        EDGES.reply.store(app.board.replying, Relaxed);
        EDGES.reply_high.store(app.board.high, Relaxed);
        if !app.board.replying {
            let ahead = EDGES.arm_echo_check(fast);
            if !ahead {
                EDGES.freeze(fast);
            }
            return (raw, !ahead);
        }
        let ahead = arm_toggle(fast.reply_next());
        start_toggling();
        (raw, !ahead && EDGES.too_late())
    }

    fn start_fast(&mut self, app: &mut App) {
        self.prepare_plan(app);
        let (raw, late) = masked(|| Self::begin_fast(app));
        if late {
            pend_wire();
        }
        let start = self.clock.micros(raw);
        app.board.tx_sync(0, start, start.wrapping_add(TX_HALF_US), true);
    }

    fn micros_at(&self, raw: u32, at: u16) -> Micros {
        self.clock.micros(captured_at(raw, at))
    }

    fn sync_echo(&self, app: &mut App, raw: u32, high: bool) {
        let fast = fast_tx();
        if fast.echoes == 0 {
            return;
        }
        let edge = self.micros_at(raw, fast.edge);
        let previous = if fast.echoes > 1 { self.micros_at(raw, fast.previous) } else { app.board.edge_at };
        app.board.echo_sync(edge, edge.wrapping_sub(previous), high);
    }

    fn adopt_reception(app: &mut App) {
        let fast = fast_tx();
        let Some(last) = fast.echoes.checked_sub(1) else {
            return;
        };
        let half = last.checked_sub(1).map_or(0, |edge| fast.plan.half_after(edge) + 1);
        app.board.rx_adopt(half, app.board.edge_at.wrapping_sub(half * TX_HALF_US));
    }

    fn finish_echo(&self, app: &mut App, phase: u8, raw: u32) {
        if EDGES.reply.load(Relaxed) {
            self.sync_echo(app, raw, EDGES.reply_high.load(Relaxed));
            return;
        }
        self.sync_echo(app, raw, fast_tx().is_echo_high());
        if phase == Phase::FROZEN {
            Self::adopt_reception(app);
        }
    }

    fn finish_plan(&self, app: &mut App, raw: u32) {
        let fast = fast_tx();
        let half = fast.plan.half_after(fast.done.wrapping_sub(1));
        let at = self.micros_at(raw, fast.at);
        app.board.tx_sync(half, self.micros_at(raw, fast.before), at, true);
        app.board.compare_done(at);
    }

    fn resume_plan(&mut self, app: &mut App, raw: u32) {
        let fast = fast_tx();
        let at = self.micros_at(raw, fast.at);
        let next = if fast.echoed {
            let interval = fast.next.wrapping_sub(fast.at);
            self.clock.micros(captured_at(raw, fast.at).wrapping_add(interval.into()))
        } else {
            at.wrapping_add(TX_HALF_US)
        };
        app.board.tx_sync(fast.plan.half_after(fast.done), at, next, fast.is_low());
        if !EDGES.checked.load(Relaxed) {
            return;
        }
        let checked = at.wrapping_add(CHECK_US);
        let high = app.board.high;
        app.board.run(checked, high);
        self.apply_drive(app, checked);
    }

    fn finish_fast(&mut self, app: &mut App, phase: u8, raw: u32, now: Micros) {
        EDGES.set_phase(Phase::OFF);
        if phase == Phase::LATE {
            miss_compare(app, now);
            return;
        }
        EDGES.driver.store(phase == Phase::FROZEN && fast_tx().is_low(), Relaxed);
        self.finish_echo(app, phase, raw);
        if app.board.tx.state != TxState::Bits {
            return;
        }
        if phase == Phase::ENDED {
            self.finish_plan(app, raw);
        } else {
            self.resume_plan(app, raw);
        }
    }

    fn follow_drive(&self, app: &mut App) {
        let stamp = masked(|| EDGES.ticks());
        set_driver(app.board.drive);
        let actual = self.clock.micros(stamp);
        let tx = &mut app.board.tx;
        let planned = tx.check_at.wrapping_sub(CHECK_US);
        let latency = if reached(actual, planned) { actual.wrapping_sub(planned) } else { 0 };
        if matches!(tx.state, TxState::Break | TxState::Violate) {
            tx.due = tx.due.wrapping_add(latency);
            tx.check_at = tx.check_at.wrapping_add(latency);
        }
    }

    fn apply_drive(&mut self, app: &mut App, now: Micros) {
        let driver = EDGES.driver.load(Relaxed);
        let board = &app.board;
        if board.tx.state == TxState::Bits && board.tx.half == 0 && board.drive && !driver {
            self.start_fast(app);
            return;
        }
        if board.drive != driver {
            self.follow_drive(app);
        }
        self.schedule_compare(app, now);
    }

    fn follow_reference(&mut self, app: &App, inputs: &Inputs, raw: u32, now: Micros) -> bool {
        let sound = inputs.clock_span != 0 && now.wrapping_sub(inputs.clock_at) < CLOCK_STALE_US;
        if !sound {
            STATUS.clock_span.store(0, Relaxed);
            return false;
        }
        let fresh = inputs.clock_at != self.reference_used || STATUS.clock_span.load(Relaxed) == 0;
        if app.board.tx.state == TxState::Idle && fresh {
            self.clock.calibrate(raw, inputs.clock_span);
            self.timing = self.clock.fast_timing();
            self.plan_frame = 0;
            self.reference_used = inputs.clock_at;
            STATUS.clock_span.store(inputs.clock_span, Relaxed);
        }
        true
    }

    fn take_supply(&mut self, sample: Sample) -> Supply {
        if sample.ticks != self.supply.ticks {
            let at = self.clock.micros(sample.ticks);
            self.supply = Supply { at, mv: sample.codes.millivolts(self.factory), ticks: sample.ticks };
        }
        self.supply
    }

    fn apply_inputs(&mut self, app: &mut App, raw: u32, sample: Sample, now: Micros) {
        // SAFETY: the service writes the inputs with interrupts masked, and this level preempts it.
        let inputs = unsafe { &*INPUTS.get() };
        let clock_ok = self.follow_reference(app, inputs, raw, now);
        let Supply { at, mv, .. } = self.take_supply(sample);
        let age = now.wrapping_sub(at);
        let good = store::apply(&mut app.board, clock_ok, mv, age, now);
        STATUS.store_mv.store(mv.into(), Relaxed);
        STATUS.store_permitted.store(good.into(), Relaxed);
        if inputs.key_at != self.keys_used {
            self.keys_used = inputs.key_at;
            app.board.keys(now, inputs.keys);
        }
    }

    fn deliver(&self, app: &mut App, event: u32, raw: u32) {
        let (event, at) = Event::unpack(event);
        let at = self.micros_at(raw, at);
        match event {
            Event::Capture => {
                let before = app.board.frames;
                let high = !app.board.high;
                app.board.rx_edge(at, high);
                app.record(before, at);
                if app.board.tx.state == TxState::Bits {
                    app.board.run(at, high);
                }
            }
            Event::Compare => app.board.compare_done(self.compare.at),
            Event::Missed => {
                app.overruns = app.overruns.wrapping_add(1);
                app.board.missed_edge(at, pad_high());
            }
        }
    }

    fn drain(&self, app: &mut App, head: u32, raw: u32, now: Micros) {
        let mut tail = EDGES.tail.load(Relaxed);
        while tail != head {
            self.deliver(app, EDGES.event(tail), raw);
            tail = tail.wrapping_add(1);
            EDGES.tail.store(tail, Relaxed);
        }
        if EDGES.lost.load(Relaxed) {
            EDGES.lost.store(false, Relaxed);
            app.overruns = app.overruns.wrapping_add(1);
            app.board.missed_edge(now, pad_high());
        }
    }

    fn catch_up(&self, app: &mut App, pass: &mut Pass) {
        let raw = masked(|| {
            pass.head = EDGES.head.load(Relaxed);
            EDGES.ticks()
        });
        pass.now = self.clock.micros(raw);
        self.drain(app, pass.head, raw, pass.now);
        pass.high = pad_high();
    }

    fn sample_line(&self, app: &mut App, pass: &mut Pass) {
        pass.high = pad_high();
        if pass.high != app.board.high && EDGES.batched.load(Relaxed) && EDGES.waiting() != 0 {
            self.catch_up(app, pass);
        }
        if pass.high == app.board.high {
            app.board.raw = pass.high;
            return;
        }
        irq_off();
        let raw = EDGES.ticks();
        pass.high = pad_high();
        let pending =
            pass.head != EDGES.head.load(Relaxed) || timer(SR) & (CHANNEL_1 | CHANNEL_1_OVERRUN) != 0;
        irq_on();
        let at = self.clock.micros(raw);
        if pending {
            app.board.raw_at = at;
            app.board.raw = pass.high;
        } else if app.board.reconcile_level(at, pass.high) {
            pass.now = at;
            app.overruns = app.overruns.wrapping_add(1);
        }
    }

    fn run(&mut self, app: &mut App, pass: &Pass) {
        let now = pass.now;
        let before = app.board.frames;
        if pass.high == app.board.high {
            app.board.rx_idle(now);
        }
        app.record(before, now);
        if app.board.has_work() {
            self.prepare_plan(app);
        }
        app.board.run(now, pass.high);
        if self.compare_fired() {
            return;
        }
        self.apply_drive(app, now);
        self.arm_next(app, pass);
    }

    #[inline(always)]
    fn arm_next(&mut self, app: &App, pass: &Pass) {
        let calm = matches!(app.board.tx.state, TxState::Idle | TxState::Recharge | TxState::Answer);
        EDGES.batched.store(calm, Relaxed);
        if EDGES.phase() == Phase::ON {
            return;
        }
        arm_deadline(self.clock.ticks_at(app.board.deadline(pass.now)));
        if pass.raw.wrapping_sub(self.clock.raw) >= TIMER_WRAP {
            self.clock.rebase(pass.raw);
        }
    }

    fn rests(&self, app: &App, phase: u8, serial: u32, now: Micros) -> bool {
        if phase != Phase::OFF || serial != self.serial || app.board.tx.state != TxState::Idle {
            return false;
        }
        let next = app.board.deadline(now);
        let rests = !reached(now, next);
        if rests {
            arm_deadline(self.clock.ticks_at(next));
        }
        rests
    }

    #[inline(always)]
    fn take_over(&self, app: &mut App, pass: &mut Pass) -> bool {
        if app.board.tx.state == TxState::Bits || !abort_fast() {
            return false;
        }
        self.sync_echo(app, pass.raw, fast_tx().is_echo_high());
        self.sample_line(app, pass);
        true
    }

    fn serve(&mut self, app: &mut App) {
        let Snapshot { head, cut, serial, compares, phase, raw, sample } = snapshot();
        self.compares = compares;
        let now = self.clock.micros(raw);
        if phase >= Phase::ENDED {
            self.drain(app, cut, raw, now);
            self.finish_fast(app, phase, raw, now);
        }
        self.drain(app, head, raw, now);
        let mut pass = Pass { raw, now, head, high: true };
        if phase != Phase::ON {
            self.sample_line(app, &mut pass);
        }
        if self.rests(app, phase, serial, pass.now) {
            return;
        }
        self.serial = serial;
        self.apply_inputs(app, raw, sample, pass.now);
        if phase != Phase::ON || self.take_over(app, &mut pass) {
            self.run(app, &pass);
        }
    }
}

struct Snapshot {
    head: u32,
    cut: u32,
    serial: u32,
    compares: u32,
    phase: u8,
    raw: u32,
    sample: Sample,
}

#[inline(always)]
fn snapshot() -> Snapshot {
    irq_off();
    let (head, cut) = (EDGES.head.load(Relaxed), EDGES.cut.load(Relaxed));
    let serial = HOLD.serial.load(Relaxed);
    let compares = EDGES.compares.load(Relaxed);
    let phase = EDGES.phase();
    let raw = EDGES.ticks();
    let sample = latest_masked();
    irq_on();
    Snapshot { head, cut, serial, compares, phase, raw, sample }
}

fn abort_fast() -> bool {
    masked(|| {
        let running = EDGES.phase() == Phase::ON;
        if running {
            EDGES.stop_fast(Phase::OFF, Output::Release);
            EDGES.driver.store(false, Relaxed);
        }
        running
    })
}

#[no_mangle]
pub extern "C" fn wire_service() {
    if HOLD.core.load(Relaxed) {
        HOLD.wire_waits.store(true, Relaxed);
        return;
    }
    // SAFETY: this level owns both; the service borrows the core only under `HOLD.core` or with interrupts masked.
    let (wire, app) = unsafe { (&mut *WIRE.get(), &mut *APP.get()) };
    wire.serve(app);
}
