use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU8, Ordering::Relaxed};

use dali2rust_button_link::fast_tx::{is_ahead, FastTx};

use super::cpu::{Shared, CHIP};
use super::panel::pend_service;
use super::STATUS;
use crate::registers::system::{ICSR, NVIC_ICPR, PENDSV_SET};
use crate::registers::timer::{
    CCMR1, CCR1, CCR2, CCR3, CHANNEL_1, CHANNEL_1_OVERRUN, CHANNEL_2, CHANNEL_3, CHANNEL_4, CNT, DIER, OVERFLOW, SR,
    TIM2,
};
use crate::registers::{bit, gpio, Registers};

pub const IRQ: u32 = 15;
pub const OUTPUT_SHIFT: u32 = 12;
pub const OUTPUT_MASK: u32 = 7 << OUTPUT_SHIFT;
pub const TIMER_WRAP: u32 = 1 << u16::BITS;

const EVENT_COUNT: usize = 32;
const EVENT_BATCH: u32 = 8;
const EVENT_KIND_SHIFT: u32 = 16;
const LINE_INPUT: u32 = bit(0);

pub static EDGES: Edges = Edges::new();

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Output {
    Toggle = 3 << OUTPUT_SHIFT,
    Release = 4 << OUTPUT_SHIFT,
    Pull = 5 << OUTPUT_SHIFT,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Event {
    Capture,
    Compare,
    Missed,
}

impl Event {
    pub const fn unpack(event: u32) -> (Self, u16) {
        let kind = match event >> EVENT_KIND_SHIFT {
            0 => Self::Capture,
            1 => Self::Compare,
            _ => Self::Missed,
        };
        (kind, event as u16)
    }
}

pub struct Phase;

impl Phase {
    pub const OFF: u8 = 0;
    pub const ON: u8 = 1;
    pub const ENDED: u8 = 2;
    pub const FROZEN: u8 = 3;
    pub const LATE: u8 = 4;
}

pub struct Edges {
    phase: AtomicU8,
    pub checked: AtomicBool,
    echo_check: AtomicBool,
    pub batched: AtomicBool,
    pub reply: AtomicBool,
    pub reply_high: AtomicBool,
    pub driver: AtomicBool,
    pub compare_on: AtomicBool,
    pub compare_low: AtomicBool,
    pub lost: AtomicBool,
    pub compare_raw: AtomicU16,
    epoch: AtomicU32,
    pub head: AtomicU32,
    pub tail: AtomicU32,
    pub cut: AtomicU32,
    pub compares: AtomicU32,
    events: [AtomicU32; EVENT_COUNT],
    pub fast: Shared<FastTx>,
}

#[inline(always)]
pub fn timer(register: u32) -> u32 {
    CHIP.read(TIM2 + register)
}

#[inline(always)]
pub fn set_timer(register: u32, value: u32) {
    CHIP.write(TIM2 + register, value);
}

#[inline(always)]
pub fn counter() -> u16 {
    timer(CNT) as u16
}

#[inline(always)]
pub fn output(mode: Output) {
    CHIP.change(TIM2 + CCMR1, OUTPUT_MASK, mode as u32);
}

#[inline(always)]
pub fn interrupts_on(channels: u32) {
    CHIP.set(TIM2 + DIER, channels);
}

#[inline(always)]
pub fn interrupts_off(channels: u32) {
    CHIP.clear(TIM2 + DIER, channels);
}

#[inline(always)]
pub fn acknowledge(flags: u32) {
    set_timer(SR, !flags);
}

#[inline(always)]
pub fn pend_wire() {
    CHIP.write(ICSR, PENDSV_SET);
}

#[inline(always)]
pub fn pad_high() -> bool {
    CHIP.has(gpio::A + gpio::INPUT, LINE_INPUT)
}

#[inline(always)]
pub fn arm_toggle(target: u16) -> bool {
    set_timer(CCR2, target.into());
    is_ahead(target, counter())
}

#[inline(always)]
pub fn start_toggling() {
    acknowledge(CHANNEL_2);
    output(Output::Toggle);
    interrupts_on(CHANNEL_2);
}

#[inline(always)]
fn bump(counter: &AtomicU32) {
    counter.store(counter.load(Relaxed).wrapping_add(1), Relaxed);
}

impl Edges {
    const fn new() -> Self {
        Self {
            phase: AtomicU8::new(Phase::OFF),
            checked: AtomicBool::new(false),
            echo_check: AtomicBool::new(false),
            batched: AtomicBool::new(false),
            reply: AtomicBool::new(false),
            reply_high: AtomicBool::new(false),
            driver: AtomicBool::new(false),
            compare_on: AtomicBool::new(false),
            compare_low: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            compare_raw: AtomicU16::new(0),
            epoch: AtomicU32::new(0),
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            cut: AtomicU32::new(0),
            compares: AtomicU32::new(0),
            events: [const { AtomicU32::new(0) }; EVENT_COUNT],
            fast: Shared::new(),
        }
    }

    #[inline(always)]
    pub fn phase(&self) -> u8 {
        self.phase.load(Relaxed)
    }

    #[inline(always)]
    pub fn set_phase(&self, phase: u8) {
        self.phase.store(phase, Relaxed);
    }

    #[inline(always)]
    pub fn event(&self, index: u32) -> u32 {
        self.events.get(index as usize % EVENT_COUNT).map_or(0, |event| event.load(Relaxed))
    }

    #[inline(always)]
    pub fn ticks(&self) -> u32 {
        let low = timer(CNT) & u32::from(u16::MAX);
        let epoch = self.epoch.load(Relaxed);
        if timer(SR) & OVERFLOW == 0 {
            return epoch.wrapping_add(low);
        }
        epoch.wrapping_add(TIMER_WRAP).wrapping_add(counter().into())
    }

    #[inline(always)]
    pub fn waiting(&self) -> u32 {
        self.head.load(Relaxed).wrapping_sub(self.tail.load(Relaxed))
    }

    #[inline(always)]
    fn push(&self, event: Event, at: u16) {
        if self.waiting() >= EVENT_COUNT as u32 {
            self.lost.store(true, Relaxed);
            return;
        }
        let head = self.head.load(Relaxed);
        if let Some(cell) = self.events.get(head as usize % EVENT_COUNT) {
            cell.store((event as u32) << EVENT_KIND_SHIFT | u32::from(at), Relaxed);
        }
        self.head.store(head.wrapping_add(1), Relaxed);
    }

    #[inline(always)]
    pub fn stop_fast(&self, phase: u8, mode: Output) {
        output(mode);
        interrupts_off(CHANNEL_2 | CHANNEL_3);
        self.cut.store(self.head.load(Relaxed), Relaxed);
        self.set_phase(phase);
    }

    #[inline(always)]
    pub fn too_late(&self) -> bool {
        self.stop_fast(Phase::LATE, Output::Release);
        true
    }

    #[inline(always)]
    pub fn freeze(&self, fast: &FastTx) {
        self.checked.store(!fast.echoed, Relaxed);
        self.stop_fast(Phase::FROZEN, if fast.is_low() { Output::Pull } else { Output::Release });
    }

    #[inline(always)]
    pub fn arm_echo_check(&self, fast: &FastTx) -> bool {
        let target = fast.at.wrapping_add(fast.window);
        set_timer(CCR3, target.into());
        acknowledge(CHANNEL_3);
        interrupts_on(CHANNEL_3);
        self.echo_check.store(true, Relaxed);
        is_ahead(target, counter())
    }

    #[inline(always)]
    #[allow(clippy::mut_from_ref, reason = "the phase, not the borrow, makes this interrupt the only user")]
    fn fast_tx(&self) -> &mut FastTx {
        // SAFETY: this interrupt alone uses the plan while the phase is ON; the callers run in it and check the phase.
        unsafe { &mut *self.fast.get() }
    }

    #[inline(always)]
    fn reply_edge(&self, edge: u16) -> bool {
        let fast = self.fast_tx();
        if !fast.reply_adjust(edge, counter()) {
            fast.note_echo(edge);
        } else if !arm_toggle(fast.next) {
            return self.too_late();
        }
        self.reply_high.store(!self.reply_high.load(Relaxed), Relaxed);
        false
    }

    #[inline(always)]
    fn echo_edge(&self, edge: u16) -> bool {
        let fast = self.fast_tx();
        if !fast.echo(edge) {
            self.freeze(fast);
            self.push(Event::Capture, edge);
            return true;
        }
        if self.echo_check.load(Relaxed) {
            self.echo_check.store(false, Relaxed);
            interrupts_off(CHANNEL_3);
        }
        if !fast.is_last() && !arm_toggle(fast.next) {
            return self.too_late();
        }
        if fast.done == 0 {
            start_toggling();
        }
        false
    }

    #[inline(always)]
    fn missed(&self, edge: u16) -> bool {
        timer(CCR1);
        acknowledge(CHANNEL_1_OVERRUN);
        if self.phase() == Phase::ON {
            self.freeze(self.fast_tx());
        }
        self.push(Event::Missed, edge);
        true
    }

    #[inline(always)]
    fn capture(&self, sr: u32, edge: u16) -> bool {
        if (sr | timer(SR)) & CHANNEL_1_OVERRUN != 0 {
            return self.missed(edge);
        }
        if self.phase() != Phase::ON {
            self.push(Event::Capture, edge);
            return !self.batched.load(Relaxed) || self.waiting() >= EVENT_BATCH;
        }
        if self.reply.load(Relaxed) { self.reply_edge(edge) } else { self.echo_edge(edge) }
    }

    #[inline(always)]
    fn fast_compare(&self) -> bool {
        let fast = self.fast_tx();
        if !fast.fired() {
            return self.too_late();
        }
        if fast.is_last() {
            self.stop_fast(Phase::ENDED, Output::Release);
            return true;
        }
        self.reply.load(Relaxed) && !arm_toggle(fast.reply_next()) && self.too_late()
    }

    #[inline(always)]
    fn compare(&self) -> bool {
        if self.phase() == Phase::ON {
            return self.fast_compare();
        }
        if !self.compare_on.load(Relaxed) {
            return false;
        }
        self.compare_on.store(false, Relaxed);
        self.driver.store(self.compare_low.load(Relaxed), Relaxed);
        bump(&self.compares);
        interrupts_off(CHANNEL_2);
        self.push(Event::Compare, self.compare_raw.load(Relaxed));
        true
    }

    #[inline(always)]
    fn deadline(&self) -> bool {
        if self.phase() != Phase::ON {
            return true;
        }
        self.echo_check.store(false, Relaxed);
        let fast = self.fast_tx();
        if fast.echoed {
            return false;
        }
        self.freeze(fast);
        true
    }

    #[inline(always)]
    fn awaits_echo(&self) -> bool {
        if self.phase() != Phase::ON || self.echo_check.load(Relaxed) {
            return false;
        }
        let fast = self.fast_tx();
        if fast.echoed || self.arm_echo_check(fast) || timer(SR) & CHANNEL_1 != 0 {
            return false;
        }
        self.freeze(fast);
        true
    }

    #[inline(always)]
    fn events(&self, sr: u32) -> bool {
        acknowledge(sr & (OVERFLOW | CHANNEL_2 | CHANNEL_3 | CHANNEL_4));
        if sr & OVERFLOW != 0 {
            self.epoch.store(self.epoch.load(Relaxed).wrapping_add(TIMER_WRAP), Relaxed);
        }
        if sr & CHANNEL_4 != 0 {
            pend_service();
        }
        let captured = sr & (CHANNEL_1 | CHANNEL_1_OVERRUN) != 0;
        let edge = if captured { timer(CCR1) as u16 } else { 0 };
        let later = captured && sr & CHANNEL_2 != 0 && edge.wrapping_sub(timer(CCR2) as u16) as i16 > 0;
        let mut wake = captured && !later && capture_edge(sr, edge);
        if sr & CHANNEL_2 != 0 {
            wake |= tx_compare();
        }
        if later {
            wake |= capture_edge(sr, edge);
        }
        if sr & CHANNEL_3 != 0 {
            wake |= wire_deadline();
        }
        wake
    }
}

#[no_mangle]
#[inline(never)]
extern "C" fn capture_edge(sr: u32, edge: u16) -> bool {
    EDGES.capture(sr, edge)
}

#[no_mangle]
#[inline(never)]
extern "C" fn tx_compare() -> bool {
    EDGES.compare()
}

#[no_mangle]
#[inline(never)]
extern "C" fn wire_deadline() -> bool {
    EDGES.deadline()
}

#[inline(always)]
fn pending() -> u32 {
    timer(SR) & (timer(DIER) | CHANNEL_1_OVERRUN)
}

#[no_mangle]
pub extern "C" fn timer_irq() {
    bump(&STATUS.timer_irqs);
    let mut wake = false;
    let mut sr = pending();
    while sr != 0 {
        wake |= EDGES.events(sr);
        sr = pending();
        if sr == 0 {
            CHIP.write(NVIC_ICPR, bit(IRQ));
            sr = pending();
        }
    }
    if EDGES.awaits_echo() || wake {
        pend_wire();
    }
}
