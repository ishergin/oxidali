use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};

use dali2rust_platform::answer_table::AnswerTableImage;

use crate::answer::AtomicAnswerCell;
use crate::answer_table::{AnswerTableCell, TableLookup};
use crate::backward_window::{
    answer_gate, AnswerGate, ANSWER_ARM_MAX_IDLE_TICKS, ANSWER_ARM_TARGET_IDLE_TICKS,
    BACKWARD_DATA_BITS, BACKWARD_RECEIVE_MIN_TICKS, RX_START_STAMP_LAG_TICKS,
};
use crate::command::{AtomicCommandCell, ExchangeId, TxGates, WindowClose, WindowId};
use crate::cpu::{raw_core_id, ISR_CORE_ID};
use crate::frame_length::{frame_length_class, is_forward24_length, FrameLengthClass};
use crate::fsm::{
    BusState, DaliBitbangPhy, RxCompletedEvent, RxState, TxPollResult, LINE_HELD_TICKS,
};
use crate::gpio::RegisterGpio;
use crate::halfbits::HalfBitBuffer;
use crate::manchester::{
    BestPhaseSearch, IsrDecode, PhaseSearch, SampleWindow, FORWARD24_BITS, SNIFFED_BIT_LENGTHS,
};
use crate::ring::SpscRing;

pub const RX_RING_CAP: usize = 8;
pub const SESSION_RING_CAP: usize = 8;

const READING_BITS: u32 = 9;
const READING_MASK: u32 = (1 << READING_BITS) - 1;
const WINDOW_ID_MASK: u32 = u32::MAX >> READING_BITS;
const FIRST_WINDOW_ID: u32 = 1;
const _: () = assert!((u8::MAX as u32) < READING_MASK);

pub enum SessionEvent {
    TxComplete {
        pre_idle_ticks: u16,
        sniff_seq: u32,
        window: WindowId,
    },
    TxCollision,
    TxRejected,
    TxVoided,
    RxComplete(RxCompletedEvent),
    ForeignForward {
        pre_idle_ticks: u8,
        sample_count: u16,
    },
}

#[derive(Clone, Copy)]
pub struct TxRequest {
    exchange_id: ExchangeId,
    data: [u8; HalfBitBuffer::DATA_LEN],
    len: u8,
    expects_backward: bool,
    min_idle_ticks: u8,
    restart_gate: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TryArmAnswer {
    NotStaged,
    Held,
    Armed,
}

#[derive(Clone, Copy)]
enum LineUnderAnswer {
    Idle,
    Backward,
    Busy,
}

#[derive(Clone, Copy)]
struct AnswerArm {
    since_edge: u16,
    late: bool,
    over_backward: bool,
}

struct AnswerSlot {
    forward_edge_tick: AtomicU32,
    rx_started_tick: AtomicU32,
}

impl AnswerSlot {
    const fn new() -> Self {
        Self {
            forward_edge_tick: AtomicU32::new(0),
            rx_started_tick: AtomicU32::new(0),
        }
    }
}

struct AnswerTally {
    sent: AtomicU32,
    stale: AtomicU32,
    expired: AtomicU32,
    late: AtomicU32,
    rejected: AtomicU32,
    collided: AtomicU32,
    over_backward: AtomicU32,
}

impl AnswerTally {
    const fn new() -> Self {
        Self {
            sent: AtomicU32::new(0),
            stale: AtomicU32::new(0),
            expired: AtomicU32::new(0),
            late: AtomicU32::new(0),
            rejected: AtomicU32::new(0),
            collided: AtomicU32::new(0),
            over_backward: AtomicU32::new(0),
        }
    }

    fn snapshot(&self) -> AnswerCounts {
        AnswerCounts {
            sent: self.sent.load(Ordering::Relaxed),
            stale: self.stale.load(Ordering::Relaxed),
            expired: self.expired.load(Ordering::Relaxed),
            late: self.late.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
            collided: self.collided.load(Ordering::Relaxed),
            over_backward: self.over_backward.load(Ordering::Relaxed),
        }
    }
}

struct ControlState {
    requested: AtomicU32,
    acknowledged: AtomicU32,
    active: AtomicBool,
    rx_max_gap_us: UnsafeCell<u32>,
}

impl ControlState {
    const fn new() -> Self {
        Self {
            requested: AtomicU32::new(0),
            acknowledged: AtomicU32::new(0),
            active: AtomicBool::new(false),
            rx_max_gap_us: UnsafeCell::new(0),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AnswerTableCounts {
    pub answered: u32,
    pub lease_lapsed: u32,
    pub behind: u32,
    pub torn: u32,
    pub cell_busy: u32,
    pub decode_overrun: u32,
}

struct TableCounters {
    answered: AtomicU32,
    cell_busy: AtomicU32,
    decode_overrun: AtomicU32,
}

impl TableCounters {
    const fn new() -> Self {
        Self {
            answered: AtomicU32::new(0),
            cell_busy: AtomicU32::new(0),
            decode_overrun: AtomicU32::new(0),
        }
    }
}

struct HeldCapture {
    held: bool,
    ev: RxCompletedEvent,
    window: SampleWindow,
    search: BestPhaseSearch,
}

impl HeldCapture {
    const fn new() -> Self {
        Self {
            held: false,
            ev: RxCompletedEvent::new(),
            window: SampleWindow::EMPTY,
            search: BestPhaseSearch::new(SNIFFED_BIT_LENGTHS),
        }
    }
}

struct TablePath {
    sniff_seq: AtomicU32,
    held: UnsafeCell<HeldCapture>,
    table: AnswerTableCell,
    counts: TableCounters,
}

impl TablePath {
    const fn new() -> Self {
        Self {
            sniff_seq: AtomicU32::new(0),
            held: UnsafeCell::new(HeldCapture::new()),
            table: AnswerTableCell::new(),
            counts: TableCounters::new(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AnswerCounts {
    pub sent: u32,
    pub stale: u32,
    pub expired: u32,
    pub late: u32,
    pub rejected: u32,
    pub collided: u32,
    pub over_backward: u32,
}

pub struct PhyIsrCore {
    phy: UnsafeCell<DaliBitbangPhy<RegisterGpio>>,
    cmd: AtomicCommandCell,
    pending: UnsafeCell<Option<TxRequest>>,
    control: ControlState,
    session_events: SpscRing<(ExchangeId, SessionEvent), SESSION_RING_CAP>,
    rx_ring: SpscRing<RxCompletedEvent, RX_RING_CAP>,
    answer: AtomicAnswerCell,
    probe: TickProbe,
    table_path: TablePath,
    by_isr: IsrWritten,
    by_task: TaskWritten,
    handed_over: HandedOver,
}

struct IsrWritten {
    active_epoch: AtomicU32,
    idle_ticks: AtomicU32,
    active_expects_backward: AtomicBool,
    session_epoch: AtomicU32,
    window_seq: AtomicU32,
    reception_noted: AtomicBool,
    bus_failure_flags: AtomicU32,
    bus_power_down_entries: AtomicU32,
    system_failure_entries: AtomicU32,
    wire_ticks_total: AtomicU32,
    wire_ticks_active: AtomicU32,
    wire_ticks_tx: AtomicU32,
    bus_epoch: AtomicU8,
    active_is_answer: AtomicBool,
    last_answer_arm_since_edge_ticks: AtomicU32,
    answers: AnswerTally,
    tx: TxCounters,
    answer_slot: AnswerSlot,
}

impl IsrWritten {
    const fn new() -> Self {
        Self {
            active_epoch: AtomicU32::new(0),
            idle_ticks: AtomicU32::new(0),
            active_expects_backward: AtomicBool::new(false),
            session_epoch: AtomicU32::new(0),
            window_seq: AtomicU32::new(0),
            reception_noted: AtomicBool::new(false),
            bus_failure_flags: AtomicU32::new(0),
            bus_power_down_entries: AtomicU32::new(0),
            system_failure_entries: AtomicU32::new(0),
            wire_ticks_total: AtomicU32::new(0),
            wire_ticks_active: AtomicU32::new(0),
            wire_ticks_tx: AtomicU32::new(0),
            bus_epoch: AtomicU8::new(0),
            active_is_answer: AtomicBool::new(false),
            last_answer_arm_since_edge_ticks: AtomicU32::new(0),
            answers: AnswerTally::new(),
            tx: TxCounters::new(),
            answer_slot: AnswerSlot::new(),
        }
    }
}

struct TaskWritten {
    exchange_epoch: AtomicU32,
    stale_session_events: AtomicU32,
}

impl TaskWritten {
    const fn new() -> Self {
        Self {
            exchange_epoch: AtomicU32::new(0),
            stale_session_events: AtomicU32::new(0),
        }
    }
}

struct HandedOver {
    sniff_dropped: AtomicU32,
    session_dropped: AtomicU32,
    line_held_runs: AtomicU32,
    line_held_longest: AtomicU32,
    breaks_on_pulse: AtomicU32,
    echoes_missed: AtomicU32,
    session_window: AtomicU32,
}

impl HandedOver {
    const fn new() -> Self {
        Self {
            sniff_dropped: AtomicU32::new(0),
            session_dropped: AtomicU32::new(0),
            line_held_runs: AtomicU32::new(0),
            line_held_longest: AtomicU32::new(0),
            breaks_on_pulse: AtomicU32::new(0),
            echoes_missed: AtomicU32::new(0),
            session_window: AtomicU32::new(0),
        }
    }
}

struct TxCounters {
    yields: AtomicU32,
    voided: AtomicU32,
    collision_restarts: AtomicU32,
}

impl TxCounters {
    const fn new() -> Self {
        Self {
            yields: AtomicU32::new(0),
            voided: AtomicU32::new(0),
            collision_restarts: AtomicU32::new(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineWatch {
    pub breaks_on_pulse: u32,
    pub echoes_missed: u32,
}

pub const BUS_FAILURE_POWER_DOWN: u32 = 1;
pub const BUS_FAILURE_SYSTEM: u32 = 2;

pub const LATE_TICK_US: u32 = 2 * crate::fsm::PHY_TICK_US;

#[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
unsafe fn read_slot(addr: usize) -> usize {
    if addr == 0 {
        return 0;
    }
    // SAFETY: the caller names a word of process lifetime.
    unsafe { core::ptr::read_volatile(addr as *const usize) }
}

#[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
unsafe fn read_counter(addr: usize) -> u32 {
    if addr == 0 {
        return 0;
    }
    // SAFETY: the caller names a word of process lifetime.
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

const INTERRUPT_FRAME_RA_OFFSET: usize = 4;

#[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
unsafe fn interrupted_site(tcb: usize, depth: u32) -> (u32, u32) {
    if depth != 1 {
        return (0, 0);
    }
    // SAFETY: the TCB's first word is the interrupt frame the port saved on the current task's stack.
    let frame = unsafe { read_slot(tcb) };
    if frame == 0 {
        return (0, 0);
    }
    // SAFETY: the frame's first two words are `mepc` and `ra`.
    unsafe {
        (
            read_counter(frame),
            read_counter(frame.wrapping_add(INTERRUPT_FRAME_RA_OFFSET)),
        )
    }
}

struct TickProbe {
    clock: AtomicUsize,
    tcb: [AtomicUsize; 2],
    nesting: [AtomicUsize; 2],
    last_us: AtomicU32,
    late_ticks: AtomicU32,
    max_gap_us: AtomicU32,
    last_gap_us: AtomicU32,
    last_gap_at_us: AtomicU32,
    last_gap_tcb: AtomicUsize,
    last_gap_pc: AtomicU32,
    last_gap_ra: AtomicU32,
    last_gap_depth: AtomicU32,
}

impl TickProbe {
    const fn new() -> Self {
        Self {
            clock: AtomicUsize::new(0),
            tcb: [AtomicUsize::new(0), AtomicUsize::new(0)],
            nesting: [AtomicUsize::new(0), AtomicUsize::new(0)],
            last_us: AtomicU32::new(0),
            late_ticks: AtomicU32::new(0),
            max_gap_us: AtomicU32::new(0),
            last_gap_us: AtomicU32::new(0),
            last_gap_at_us: AtomicU32::new(0),
            last_gap_tcb: AtomicUsize::new(0),
            last_gap_pc: AtomicU32::new(0),
            last_gap_ra: AtomicU32::new(0),
            last_gap_depth: AtomicU32::new(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LateTick {
    pub gap_us: u32,
    pub at_us: u32,
    pub interrupted_task: usize,
    pub interrupted_pc: u32,
    pub interrupted_ra: u32,
    pub nesting_depth: u32,
}

#[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
fn frame_active(bus_state: BusState, failure_flags: u32) -> bool {
    bus_state != BusState::Idle && failure_flags & BUS_FAILURE_POWER_DOWN == 0
}

// SAFETY: only the ISR touches the FSM; everything else is atomics and SPSC ends with one owner each.
unsafe impl Sync for PhyIsrCore {}

impl PhyIsrCore {
    pub fn new(gpio: RegisterGpio) -> Self {
        Self {
            phy: UnsafeCell::new(DaliBitbangPhy::new(gpio)),
            cmd: AtomicCommandCell::new(),
            pending: UnsafeCell::new(None),
            control: ControlState::new(),
            session_events: SpscRing::new(),
            rx_ring: SpscRing::new(),
            answer: AtomicAnswerCell::new(),
            probe: TickProbe::new(),
            table_path: TablePath::new(),
            by_isr: IsrWritten::new(),
            by_task: TaskWritten::new(),
            handed_over: HandedOver::new(),
        }
    }

    /// # Safety
    /// Only the GPTimer alarm callback may call this: it is the sole mutator of the PHY FSM.
    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    pub unsafe fn tick(&self) {
        let core = raw_core_id();
        ISR_CORE_ID.store(core, Ordering::Relaxed);
        // SAFETY: the caller guarantees this is the GPTimer ISR, the only context that touches the FSM.
        let phy = unsafe { &mut *self.phy.get() };
        let rx_before = phy.rx_state();
        // SAFETY: the probe's pointers were installed before the timer started.
        let sample_gap_us = unsafe { self.probe_tick(core) };

        // SAFETY: this is the interrupt, the sole owner of the pending slot.
        unsafe { self.arm_pending_tx(phy) };
        let was_tx_busy = phy.tx_busy.load(Ordering::Acquire);
        phy.tick();
        // SAFETY: this ISR exclusively owns the timing accumulator.
        unsafe { self.track_rx_timing(rx_before, phy.rx_state(), sample_gap_us) };
        self.publish_tick_state(phy);
        self.note_rx_start(rx_before, phy.rx_state());
        if was_tx_busy && !phy.tx_busy.load(Ordering::Acquire) {
            // SAFETY: this is the interrupt, the sole owner of `pending`.
            unsafe { self.report_tx_completion(phy) };
        }
        // SAFETY: this is the interrupt, the sole owner of the held capture.
        unsafe { self.step_held_capture() };
        // SAFETY: same.
        unsafe { self.drain_completed_rx(phy) };
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn probe_tick(&self, core: u32) -> u32 {
        let clock = self.probe.clock.load(Ordering::Relaxed);
        if clock == 0 {
            return 0;
        }
        // SAFETY: installed as `unsafe extern "C" fn() -> i64` by `install_tick_probe`; only its address was stored.
        let clock: unsafe extern "C" fn() -> i64 = unsafe { core::mem::transmute(clock) };
        // SAFETY: an IRAM clock function installed before the timer started; it makes no kernel call.
        let now = unsafe { clock() } as u32;
        let last = self.probe.last_us.swap(now, Ordering::Relaxed);
        if last == 0 {
            return 0;
        }
        let gap = now.wrapping_sub(last);
        if gap > LATE_TICK_US {
            // SAFETY: same contract as this function.
            unsafe { self.book_late_tick(core, now, gap) };
        }
        gap
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn track_rx_timing(&self, before: RxState, after: RxState, gap_us: u32) {
        // SAFETY: the caller is `tick`, the sole owner of `rx_max_gap_us`.
        let slot = unsafe { &mut *self.control.rx_max_gap_us.get() };
        if before != RxState::Receiving && after == RxState::Receiving {
            *slot = 0;
        }
        if before == RxState::Receiving || after == RxState::Receiving {
            *slot = (*slot).max(gap_us);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn book_late_tick(&self, core: u32, now: u32, gap: u32) {
        self.probe.late_ticks.fetch_add(1, Ordering::Relaxed);
        if gap > self.probe.max_gap_us.load(Ordering::Relaxed) {
            self.probe.max_gap_us.store(gap, Ordering::Relaxed);
        }
        let (tcb_slot, depth_slot) = if core == 0 {
            (
                self.probe.tcb[0].load(Ordering::Relaxed),
                self.probe.nesting[0].load(Ordering::Relaxed),
            )
        } else {
            (
                self.probe.tcb[1].load(Ordering::Relaxed),
                self.probe.nesting[1].load(Ordering::Relaxed),
            )
        };
        // SAFETY: this core's current-task slot and nesting counter are process-lifetime DRAM words, read only.
        let tcb = unsafe { read_slot(tcb_slot) };
        // SAFETY: the port's nesting counter for this core, a DRAM word read only.
        let depth = unsafe { read_counter(depth_slot) };
        // SAFETY: `tcb` is the task running on this core at this instant.
        let (pc, ra) = unsafe { interrupted_site(tcb, depth) };
        self.probe.last_gap_us.store(gap, Ordering::Relaxed);
        self.probe.last_gap_at_us.store(now, Ordering::Relaxed);
        self.probe.last_gap_tcb.store(tcb, Ordering::Relaxed);
        self.probe.last_gap_pc.store(pc, Ordering::Relaxed);
        self.probe.last_gap_ra.store(ra, Ordering::Relaxed);
        self.probe.last_gap_depth.store(depth, Ordering::Relaxed);
    }

    pub fn install_tick_probe(
        &self,
        clock: unsafe extern "C" fn() -> i64,
        tcb_core0: *const usize,
        tcb_core1: *const usize,
        nesting_core0: *const u32,
        nesting_core1: *const u32,
    ) {
        self.probe.tcb[0].store(tcb_core0 as usize, Ordering::Relaxed);
        self.probe.tcb[1].store(tcb_core1 as usize, Ordering::Relaxed);
        self.probe.nesting[0].store(nesting_core0 as usize, Ordering::Relaxed);
        self.probe.nesting[1].store(nesting_core1 as usize, Ordering::Relaxed);
        self.probe.clock.store(clock as usize, Ordering::Release);
    }

    pub fn late_tick_counts(&self) -> (u32, u32) {
        (
            self.probe.late_ticks.load(Ordering::Relaxed),
            self.probe.max_gap_us.load(Ordering::Relaxed),
        )
    }

    pub fn take_late_tick(&self) -> Option<LateTick> {
        let gap_us = self.probe.last_gap_us.swap(0, Ordering::Relaxed);
        if gap_us == 0 {
            return None;
        }
        Some(LateTick {
            gap_us,
            at_us: self.probe.last_gap_at_us.load(Ordering::Relaxed),
            interrupted_task: self.probe.last_gap_tcb.load(Ordering::Relaxed),
            interrupted_pc: self.probe.last_gap_pc.load(Ordering::Relaxed),
            interrupted_ra: self.probe.last_gap_ra.load(Ordering::Relaxed),
            nesting_depth: self.probe.last_gap_depth.load(Ordering::Relaxed),
        })
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn arm_pending_tx(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        // SAFETY: the caller is `tick`, which owns `pending` exclusively.
        unsafe { self.apply_requested_cancel(phy) };
        if phy.tx_busy.load(Ordering::Acquire) {
            return;
        }
        match self.try_arm_answer(phy) {
            TryArmAnswer::Armed | TryArmAnswer::Held => return,
            TryArmAnswer::NotStaged => {}
        }
        if self.handed_over.session_window.load(Ordering::Acquire) != 0 {
            return;
        }
        if phy.bus_state() != BusState::Idle || phy.line_debouncing() {
            return;
        }
        // SAFETY: `tick` is the only caller and the only mutator of `pending`.
        unsafe { self.arm_pending_forward(phy) };
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn apply_requested_cancel(&self, phy: &DaliBitbangPhy<RegisterGpio>) {
        let raw = self.control.requested.load(Ordering::Acquire);
        if raw == 0 {
            return;
        }
        let active = phy.tx_busy.load(Ordering::Acquire)
            && !self.by_isr.active_is_answer.load(Ordering::Acquire)
            && self.by_isr.active_epoch.load(Ordering::Acquire) == raw;
        if active {
            self.control.active.store(true, Ordering::Release);
            self.cmd.take_command();
        } else {
            // SAFETY: called from `tick`, which owns `pending`.
            unsafe { self.discard_held_and_cell() };
            self.control.active.store(false, Ordering::Release);
        }
        if self.by_isr.active_epoch.load(Ordering::Acquire) == raw {
            self.by_isr.active_expects_backward.store(false, Ordering::Release);
        }
        if self.by_isr.session_epoch.load(Ordering::Acquire) == raw {
            self.close_window();
        }
        let _ = self
            .control
            .requested
            .compare_exchange(raw, 0, Ordering::AcqRel, Ordering::Relaxed);
        self.control.acknowledged.store(raw, Ordering::Release);
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn arm_pending_forward(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        // SAFETY: `tick` is the only caller and the only mutator of `pending`.
        let pending = unsafe { &mut *self.pending.get() };
        if pending.is_none() {
            *pending = self.next_request();
        }
        let Some(req) = *pending else {
            return;
        };
        if phy.idle_tick_count() < u16::from(req.min_idle_ticks) {
            return;
        }
        let hb = HalfBitBuffer {
            data: req.data,
            length: req.len,
        };
        self.by_isr.active_epoch
            .store(req.exchange_id.0, Ordering::Release);
        self.by_isr.active_expects_backward
            .store(req.expects_backward, Ordering::Release);
        if phy.start_tx(&hb) {
            self.by_isr.bus_epoch.fetch_add(1, Ordering::Relaxed);
        } else {
            *pending = None;
            self.by_isr.active_expects_backward.store(false, Ordering::Release);
            self.push_session_event(SessionEvent::TxRejected);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn clear_pending(&self) {
        // SAFETY: called from `tick`, the sole mutator of `pending`.
        unsafe { *self.pending.get() = None };
    }

    // IEC 62386-101 Table 17
    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn try_arm_answer(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) -> TryArmAnswer {
        let Some(epoch) = self.answer.staged_epoch() else {
            return TryArmAnswer::NotStaged;
        };
        if epoch != self.by_isr.bus_epoch.load(Ordering::Relaxed) {
            self.answer.discard();
            self.by_isr.answers.stale.fetch_add(1, Ordering::Relaxed);
            return TryArmAnswer::NotStaged;
        }
        let since_edge = self.ticks_since_forward_edge();
        match answer_gate(since_edge, ANSWER_ARM_TARGET_IDLE_TICKS, ANSWER_ARM_MAX_IDLE_TICKS) {
            AnswerGate::Hold => TryArmAnswer::Held,
            AnswerGate::Expired => self.expire_staged_answer(),
            // SAFETY: caller guarantees the ISR context.
            AnswerGate::Arm { late } => unsafe { self.arm_over_line(phy, since_edge, late) },
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn expire_staged_answer(&self) -> TryArmAnswer {
        self.answer.discard();
        self.by_isr.answers.expired.fetch_add(1, Ordering::Relaxed);
        TryArmAnswer::NotStaged
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn arm_over_line(
        &self,
        phy: &mut DaliBitbangPhy<RegisterGpio>,
        since_edge: u16,
        late: bool,
    ) -> TryArmAnswer {
        let over_backward = match self.line_under_answer(phy) {
            LineUnderAnswer::Busy => return TryArmAnswer::Held,
            LineUnderAnswer::Idle => false,
            LineUnderAnswer::Backward => true,
        };
        let arm = AnswerArm { since_edge, late, over_backward };
        // SAFETY: caller guarantees the ISR context.
        unsafe { self.fire_staged_answer(phy, arm) }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn ticks_since_forward_edge(&self) -> u16 {
        let edge = self.by_isr.answer_slot.forward_edge_tick.load(Ordering::Relaxed);
        let elapsed = self.by_isr.wire_ticks_total.load(Ordering::Relaxed).wrapping_sub(edge);
        if elapsed > u16::MAX as u32 {
            u16::MAX
        } else {
            elapsed as u16
        }
    }

    // IEC 62386-101 Table 20
    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn line_under_answer(&self, phy: &DaliBitbangPhy<RegisterGpio>) -> LineUnderAnswer {
        if phy.bus_low_run_ticks() >= LINE_HELD_TICKS {
            return LineUnderAnswer::Busy;
        }
        match phy.bus_state() {
            BusState::Idle if phy.line_debouncing() => LineUnderAnswer::Backward,
            BusState::Idle => LineUnderAnswer::Idle,
            BusState::Rx if self.reception_began_in_the_backward_window() => {
                LineUnderAnswer::Backward
            }
            _ => LineUnderAnswer::Busy,
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn reception_began_in_the_backward_window(&self) -> bool {
        let edge = self.by_isr.answer_slot.forward_edge_tick.load(Ordering::Relaxed);
        let started = self.by_isr.answer_slot.rx_started_tick.load(Ordering::Relaxed);
        let quiet = started.wrapping_sub(edge).saturating_sub(RX_START_STAMP_LAG_TICKS);
        quiet >= BACKWARD_RECEIVE_MIN_TICKS
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn fire_staged_answer(
        &self,
        phy: &mut DaliBitbangPhy<RegisterGpio>,
        arm: AnswerArm,
    ) -> TryArmAnswer {
        let Some((_epoch, hb)) = self.answer.take() else {
            return TryArmAnswer::NotStaged;
        };
        self.by_isr.last_answer_arm_since_edge_ticks
            .store(u32::from(arm.since_edge), Ordering::Relaxed);
        if arm.late {
            self.by_isr.answers.late.fetch_add(1, Ordering::Relaxed);
        }
        self.by_isr.active_is_answer.store(true, Ordering::Release);
        self.by_isr.active_expects_backward.store(false, Ordering::Release);
        if !phy.start_answer(&hb) {
            self.by_isr.active_is_answer.store(false, Ordering::Release);
            self.by_isr.answers.rejected.fetch_add(1, Ordering::Relaxed);
        } else if arm.over_backward {
            self.by_isr.answers.over_backward.fetch_add(1, Ordering::Relaxed);
        }
        TryArmAnswer::Armed
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn note_rx_start(&self, before: RxState, after: RxState) {
        if before != RxState::Receiving && after == RxState::Receiving {
            let now = self.by_isr.wire_ticks_total.load(Ordering::Relaxed);
            self.by_isr.answer_slot.rx_started_tick.store(now, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn next_request(&self) -> Option<TxRequest> {
        let cmd = self.cmd.take_command()?;
        Some(TxRequest {
            exchange_id: cmd.exchange_id,
            data: cmd.data,
            len: cmd.len,
            expects_backward: cmd.expects_backward,
            min_idle_ticks: cmd.min_idle_ticks,
            restart_gate: cmd.restart_gate,
        })
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn void_held_frame(&self) {
        // SAFETY: called from `tick`, the sole mutator of `pending`.
        let pending = unsafe { &mut *self.pending.get() };
        let Some(request) = *pending else {
            return;
        };
        *pending = None;
        self.by_isr.tx.voided.fetch_add(1, Ordering::Relaxed);
        self.push_session_event_for(request.exchange_id, SessionEvent::TxVoided);
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn discard_held_and_cell(&self) {
        // SAFETY: called from `tick`, the sole mutator of `pending`.
        unsafe { self.clear_pending() };
        self.cmd.take_command();
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn publish_tick_state(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        let idle = u32::from(phy.idle_tick_count());
        self.by_isr.idle_ticks.store(idle, Ordering::Release);
        let low_run = phy.bus_low_run_ticks();
        let flags = u32::from(low_run >= crate::fsm::BUS_POWER_DOWN_TICKS)
            | (u32::from(low_run >= crate::fsm::SYSTEM_FAILURE_TICKS) << 1);
        let gap = if flags & BUS_FAILURE_POWER_DOWN != 0 { u32::MAX } else { idle };
        dali2rust_platform::dali::PHY_IDLE_TICKS.store(gap, Ordering::Relaxed);
        if low_run == crate::fsm::LINE_HELD_TICKS {
            self.handed_over.line_held_runs.fetch_add(1, Ordering::Relaxed);
        }
        if low_run >= crate::fsm::LINE_HELD_TICKS {
            self.handed_over.line_held_longest.fetch_max(u32::from(low_run), Ordering::Relaxed);
        }
        let prev = self.by_isr.bus_failure_flags.swap(flags, Ordering::Relaxed);
        if flags & BUS_FAILURE_POWER_DOWN != 0 && prev & BUS_FAILURE_POWER_DOWN == 0 {
            self.by_isr.bus_power_down_entries.fetch_add(1, Ordering::Relaxed);
        }
        if flags & BUS_FAILURE_SYSTEM != 0 && prev & BUS_FAILURE_SYSTEM == 0 {
            self.by_isr.system_failure_entries.fetch_add(1, Ordering::Relaxed);
        }
        let bus_state = phy.bus_state();
        self.note_wire_ticks(bus_state);
        dali2rust_platform::dali::PHY_FRAME_ACTIVE
            .store(frame_active(bus_state, flags), Ordering::Relaxed);
        self.note_session_rx_started(phy);
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn note_session_rx_started(&self, phy: &DaliBitbangPhy<RegisterGpio>) {
        let word = self.handed_over.session_window.load(Ordering::Acquire);
        if word == 0 || word & READING_MASK != 0 || phy.rx_state() != RxState::Receiving {
            return;
        }
        let noted = word | (1 + u32::from(phy.rx_pre_idle_ticks()));
        let written = self
            .handed_over.session_window
            .compare_exchange(word, noted, Ordering::AcqRel, Ordering::Acquire);
        if written.is_ok() {
            self.by_isr.reception_noted.store(true, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn note_wire_ticks(&self, bus_state: BusState) {
        self.by_isr.wire_ticks_total.fetch_add(1, Ordering::Relaxed);
        if bus_state != BusState::Idle {
            self.by_isr.wire_ticks_active.fetch_add(1, Ordering::Relaxed);
        }
        if matches!(bus_state, BusState::Tx | BusState::CollisionTx) {
            self.by_isr.wire_ticks_tx.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn report_tx_completion(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        let poll = phy.poll_tx_state();
        self.note_line_watch(phy);
        if self.by_isr.active_is_answer.swap(false, Ordering::AcqRel) {
            self.report_answer_completion(poll);
            return;
        }
        // SAFETY: called from `tick`, the sole owner of `pending`.
        unsafe { self.report_forward_completion(phy, poll) };
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn note_line_watch(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        if phy.take_pulse_caught() {
            self.handed_over.breaks_on_pulse.fetch_add(1, Ordering::Relaxed);
        }
        if phy.take_echo_missed() {
            self.handed_over.echoes_missed.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn report_answer_completion(&self, poll: TxPollResult) {
        if poll == TxPollResult::Collision {
            self.by_isr.answers.collided.fetch_add(1, Ordering::Relaxed);
        } else if poll == TxPollResult::Yielded {
            self.by_isr.answers.stale.fetch_add(1, Ordering::Relaxed);
        } else {
            self.by_isr.answers.sent.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn report_forward_completion(
        &self,
        phy: &mut DaliBitbangPhy<RegisterGpio>,
        poll: TxPollResult,
    ) {
        if self.control.active.swap(false, Ordering::AcqRel) {
            if poll == TxPollResult::Yielded {
                self.by_isr.bus_epoch.fetch_sub(1, Ordering::Relaxed);
            }
            // SAFETY: called from `tick`, the sole owner of `pending`.
            unsafe { self.clear_pending() };
            self.by_isr.active_expects_backward.store(false, Ordering::Release);
            self.close_window();
            return;
        }
        if poll == TxPollResult::Ok {
            // SAFETY: called from `tick`, the sole owner of `pending`.
            unsafe { self.report_frame_sent(phy) };
        } else if poll == TxPollResult::Collision {
            // SAFETY: called from `tick`, the sole owner of `pending`.
            unsafe { self.report_collision_or_restart(phy) };
        } else if poll == TxPollResult::Yielded {
            self.by_isr.active_expects_backward.store(false, Ordering::Release);
            self.by_isr.bus_epoch.fetch_sub(1, Ordering::Relaxed);
            self.by_isr.tx.yields.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn report_collision_or_restart(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        // SAFETY: called from `tick`, the sole owner of `pending`.
        if phy.take_idle_after_break() && unsafe { self.restart_after_break() } {
            self.by_isr.tx.collision_restarts.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: same.
        unsafe { self.report_collision() };
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn report_frame_sent(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        // SAFETY: called from `tick`, the sole owner of `pending`.
        unsafe { self.clear_pending() };
        let expects = self.by_isr.active_expects_backward.swap(false, Ordering::AcqRel);
        let window = if expects { self.open_window() } else { WindowId::NONE };
        self.push_session_event(SessionEvent::TxComplete {
            pre_idle_ticks: phy.tx_pre_idle_ticks(),
            sniff_seq: self.table_path.sniff_seq.load(Ordering::Relaxed),
            window,
        });
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn open_window(&self) -> WindowId {
        let next = self.by_isr.window_seq.load(Ordering::Relaxed).wrapping_add(1) & WINDOW_ID_MASK;
        let window = WindowId(next.max(FIRST_WINDOW_ID));
        self.by_isr.window_seq.store(window.0, Ordering::Relaxed);
        self.by_isr.session_epoch
            .store(self.by_isr.active_epoch.load(Ordering::Acquire), Ordering::Release);
        self.handed_over.session_window
            .store(window.0 << READING_BITS, Ordering::Release);
        window
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn close_window(&self) -> u32 {
        self.by_isr.reception_noted.store(false, Ordering::Relaxed);
        self.take_window()
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn take_window(&self) -> u32 {
        let mut word = self.handed_over.session_window.load(Ordering::Acquire);
        while word != 0 {
            let taken =
                self.handed_over.session_window
                    .compare_exchange(word, 0, Ordering::AcqRel, Ordering::Acquire);
            match taken {
                Ok(_) => break,
                Err(now) => word = now,
            }
        }
        word
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn report_collision(&self) {
        // SAFETY: called from `tick`, the sole owner of `pending`.
        unsafe { self.clear_pending() };
        self.by_isr.active_expects_backward.store(false, Ordering::Release);
        self.close_window();
        self.push_session_event(SessionEvent::TxCollision);
    }

    // IEC 62386-101 §9.1.4
    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn restart_after_break(&self) -> bool {
        // SAFETY: called from `tick`, the sole mutator of `pending`.
        let pending = unsafe { &mut *self.pending.get() };
        let Some(request) = pending else {
            return false;
        };
        if request.restart_gate == 0 {
            return false;
        }
        request.min_idle_ticks = request.restart_gate;
        request.restart_gate = 0;
        true
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn drain_completed_rx(&self, phy: &mut DaliBitbangPhy<RegisterGpio>) {
        let Some(mut ev) = phy.take_completed_rx_event() else {
            return;
        };
        let now = self.by_isr.wire_ticks_total.load(Ordering::Relaxed);
        let class = frame_length_class(ev.sample_count);
        ev.rx_epoch = match class {
            FrameLengthClass::Forward => self.note_forward_capture(now, phy.idle_tick_count()),
            FrameLengthClass::Backward => self.by_isr.bus_epoch.load(Ordering::Relaxed),
        };
        ev.rx_tick = now;
        // SAFETY: `tick` is the sole owner, and the completed event closes this accumulator before the next capture.
        unsafe { self.stamp_rx_timing(&mut ev) };
        match class {
            // SAFETY: called from `tick`, which owns `pending` exclusively.
            FrameLengthClass::Backward => unsafe { self.route_backward_capture(ev) },
            // SAFETY: same.
            FrameLengthClass::Forward => unsafe { self.route_forward_capture(ev) },
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn note_forward_capture(&self, now: u32, ticks_since_edge: u16) -> u8 {
        let edge = now.wrapping_sub(u32::from(ticks_since_edge));
        self.by_isr.answer_slot.forward_edge_tick.store(edge, Ordering::Relaxed);
        self.by_isr.bus_epoch.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn stamp_rx_timing(&self, ev: &mut RxCompletedEvent) {
        // SAFETY: the caller is `tick`, the sole owner of `rx_max_gap_us`.
        ev.max_sample_gap_us = unsafe { *self.control.rx_max_gap_us.get() };
        ev.timing_degraded = ev.max_sample_gap_us >= LATE_TICK_US;
        // SAFETY: as above.
        unsafe { *self.control.rx_max_gap_us.get() = 0 };
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn route_backward_capture(&self, ev: RxCompletedEvent) {
        let window = self.close_window();
        if window != 0 {
            let exchange = self.by_isr.session_epoch.load(Ordering::Acquire);
            self.push_session_event_for(ExchangeId(exchange), SessionEvent::RxComplete(ev));
            return;
        }
        // SAFETY: called from `tick`, the sole owner of the held capture.
        unsafe { self.push_sniffer_capture(ev) };
    }

    // IEC 62386-102 §11.7.14
    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn route_forward_capture(&self, mut ev: RxCompletedEvent) {
        // SAFETY: called from `tick`, which owns `pending` exclusively.
        unsafe { self.void_held_frame() };
        let began_in_a_window = self.by_isr.reception_noted.swap(false, Ordering::Relaxed);
        let window = self.take_window();
        ev.reported_to_session = window != 0 || began_in_a_window;
        if window != 0 {
            self.push_session_event_for(
                ExchangeId(self.by_isr.session_epoch.load(Ordering::Acquire)),
                SessionEvent::ForeignForward {
                    pre_idle_ticks: ev.pre_idle_ticks,
                    sample_count: ev.sample_count,
                },
            );
        }
        // SAFETY: called from `tick`, the sole owner of the held capture.
        unsafe { self.push_sniffer_capture(ev) };
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn push_sniffer_capture(&self, mut ev: RxCompletedEvent) {
        // SAFETY: the caller is `tick`, the sole owner of the held capture.
        let held = unsafe { &mut *self.table_path.held.get() };
        if held.held {
            held.held = false;
            self.table_path.counts
                .decode_overrun
                .fetch_add(1, Ordering::Relaxed);
            self.push_to_sniffer_ring(held.ev.clone());
        }
        ev.sniff_seq = self.table_path.sniff_seq.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if !is_forward24_length(ev.sample_count) {
            self.push_to_sniffer_ring(ev);
            return;
        }
        held.window = SampleWindow::of_capture(&ev.samples, ev.sample_count);
        held.search = BestPhaseSearch::new(SNIFFED_BIT_LENGTHS);
        held.ev = ev;
        held.held = true;
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    unsafe fn step_held_capture(&self) {
        // SAFETY: the caller is `tick`, the sole owner of the held capture.
        let held = unsafe { &mut *self.table_path.held.get() };
        if !held.held {
            return;
        }
        let PhaseSearch::Done(found) = held.search.step(&held.window) else {
            return;
        };
        held.held = false;
        held.ev.isr_decode = IsrDecode::Decoded(found);
        if let Some(decode) = found {
            if decode.bit_len == FORWARD24_BITS {
                let [address, instance, opcode, ..] = decode.data;
                self.answer_from_table([address, instance, opcode], &held.ev);
            }
        }
        self.push_to_sniffer_ring(held.ev.clone());
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn answer_from_table(&self, frame: [u8; 3], ev: &RxCompletedEvent) {
        let now = self.by_isr.wire_ticks_total.load(Ordering::Relaxed);
        let previous = ev.sniff_seq.wrapping_sub(1);
        let Some(answer) = self.table_path.table.answer(frame, previous, now) else {
            return;
        };
        let hb = HalfBitBuffer::encode(u32::from(answer), BACKWARD_DATA_BITS);
        let counter = if self.answer.stage(ev.rx_epoch, &hb) {
            &self.table_path.counts.answered
        } else {
            &self.table_path.counts.cell_busy
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn push_to_sniffer_ring(&self, ev: RxCompletedEvent) {
        if self.rx_ring.try_push(ev).is_err() {
            self.handed_over.sniff_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn push_session_event(&self, event: SessionEvent) {
        let exchange_id = ExchangeId(self.by_isr.active_epoch.load(Ordering::Relaxed));
        self.push_session_event_for(exchange_id, event);
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn push_session_event_for(&self, exchange_id: ExchangeId, event: SessionEvent) {
        if self.session_events.try_push((exchange_id, event)).is_err() {
            self.handed_over.session_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn submit_tx(
        &self,
        halfbit_data: &[u8; HalfBitBuffer::DATA_LEN],
        halfbit_len: u8,
        expects_backward: bool,
        gates: TxGates,
    ) -> bool {
        let exchange_id = match self.current_exchange() {
            ExchangeId(0) => self.begin_exchange(),
            id => id,
        };
        self.submit_tx_for(halfbit_data, halfbit_len, expects_backward, gates, exchange_id)
    }

    pub fn submit_tx_for(
        &self,
        halfbit_data: &[u8; HalfBitBuffer::DATA_LEN],
        halfbit_len: u8,
        expects_backward: bool,
        gates: TxGates,
        exchange_id: ExchangeId,
    ) -> bool {
        if self.control.requested.load(Ordering::Acquire) != 0 {
            return false;
        }
        self.cmd
            .send_packed_tx(halfbit_data, halfbit_len, expects_backward, gates, exchange_id)
    }

    pub fn submit_answer(&self, rx_epoch: u8, hb: &HalfBitBuffer) -> bool {
        self.answer.stage(rx_epoch, hb)
    }

    pub fn latest_capture(&self) -> u32 {
        self.table_path.sniff_seq.load(Ordering::Acquire)
    }

    pub fn publish_answer_table(&self, image: &AnswerTableImage, accounts_for: u32) {
        let now = self.by_isr.wire_ticks_total.load(Ordering::Relaxed);
        self.table_path.table.publish(image, accounts_for, now);
    }

    pub fn set_answer_lease_for_ms(&self, now_tick: u32, remaining_ms: u32) {
        self.table_path.table.set_lease_for_ms(now_tick, remaining_ms);
    }

    pub fn lookup_answer(&self, frame: [u8; 3], previous_capture: u32) -> TableLookup {
        let now = self.by_isr.wire_ticks_total.load(Ordering::Relaxed);
        self.table_path.table.lookup(frame, previous_capture, now)
    }

    pub fn answer_table_counts(&self) -> AnswerTableCounts {
        let c = &self.table_path.counts;
        let refused = self.table_path.table.refusal_counts();
        AnswerTableCounts {
            answered: c.answered.load(Ordering::Relaxed),
            lease_lapsed: refused.lease_lapsed,
            behind: refused.behind,
            torn: refused.torn,
            cell_busy: c.cell_busy.load(Ordering::Relaxed),
            decode_overrun: c.decode_overrun.load(Ordering::Relaxed),
        }
    }

    pub fn answer_counts(&self) -> AnswerCounts {
        self.by_isr.answers.snapshot()
    }

    pub fn tx_yields(&self) -> u32 {
        self.by_isr.tx.yields.load(Ordering::Relaxed)
    }

    pub fn tx_voided(&self) -> u32 {
        self.by_isr.tx.voided.load(Ordering::Relaxed)
    }

    pub fn collision_restarts(&self) -> u32 {
        self.by_isr.tx.collision_restarts.load(Ordering::Relaxed)
    }

    pub fn last_answer_arm_since_edge_ticks(&self) -> u32 {
        self.by_isr.last_answer_arm_since_edge_ticks.load(Ordering::Relaxed)
    }

    pub fn cancel_pending_tx(&self) {
        self.cancel_exchange(self.current_exchange());
    }

    pub fn cancel_exchange(&self, exchange_id: ExchangeId) {
        self.control
            .requested
            .store(exchange_id.0, Ordering::Release);
    }

    pub fn cancellation_acknowledged(&self, exchange_id: ExchangeId) -> bool {
        self.control.acknowledged.load(Ordering::Acquire) == exchange_id.0
    }

    pub fn pop_session_event_for(&self, exchange_id: ExchangeId) -> Option<SessionEvent> {
        while let Some((stamped, event)) = self.session_events.try_pop() {
            if stamped == exchange_id {
                return Some(event);
            }
            self.by_task.stale_session_events.fetch_add(1, Ordering::Relaxed);
        }
        None
    }

    pub fn pop_any_session_event(&self) -> Option<SessionEvent> {
        self.session_events.try_pop().map(|(_, event)| event)
    }

    pub fn pop_session_event(&self) -> Option<SessionEvent> {
        self.pop_session_event_for(self.current_exchange())
    }

    pub fn begin_exchange(&self) -> ExchangeId {
        let id = self
            .by_task.exchange_epoch
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                Some(old.wrapping_add(1).max(1))
            })
            .unwrap_or_else(|old| old);
        ExchangeId(id.wrapping_add(1).max(1))
    }

    pub fn current_exchange(&self) -> ExchangeId {
        ExchangeId(self.by_task.exchange_epoch.load(Ordering::Acquire))
    }

    pub fn stale_session_events(&self) -> u32 {
        self.by_task.stale_session_events.load(Ordering::Relaxed)
    }

    pub fn pop_rx(&self) -> Option<RxCompletedEvent> {
        self.rx_ring.try_pop()
    }

    pub fn take_sniff_dropped(&self) -> u32 {
        self.handed_over.sniff_dropped.swap(0, Ordering::AcqRel)
    }

    pub fn bus_failure_flags(&self) -> u32 {
        self.by_isr.bus_failure_flags.load(Ordering::Relaxed)
    }

    pub fn take_line_held_counts(&self) -> (u32, u32) {
        let runs = self.handed_over.line_held_runs.swap(0, Ordering::Relaxed);
        (runs, self.handed_over.line_held_longest.swap(0, Ordering::Relaxed))
    }

    pub fn take_line_watch(&self) -> LineWatch {
        LineWatch {
            breaks_on_pulse: self.handed_over.breaks_on_pulse.swap(0, Ordering::Relaxed),
            echoes_missed: self.handed_over.echoes_missed.swap(0, Ordering::Relaxed),
        }
    }

    pub fn bus_power_down_entries(&self) -> u32 {
        self.by_isr.bus_power_down_entries.load(Ordering::Relaxed)
    }

    pub fn system_failure_entries(&self) -> u32 {
        self.by_isr.system_failure_entries.load(Ordering::Relaxed)
    }

    pub fn wire_tick_counts(&self) -> (u32, u32, u32) {
        (
            self.by_isr.wire_ticks_total.load(Ordering::Relaxed),
            self.by_isr.wire_ticks_active.load(Ordering::Relaxed),
            self.by_isr.wire_ticks_tx.load(Ordering::Relaxed),
        )
    }

    pub fn take_session_dropped(&self) -> u32 {
        self.handed_over.session_dropped.swap(0, Ordering::AcqRel)
    }

    pub fn idle_ticks(&self) -> u32 {
        self.by_isr.idle_ticks.load(Ordering::Acquire)
    }

    pub fn session_expects_backward(&self) -> bool {
        self.handed_over.session_window.load(Ordering::Acquire) != 0
    }

    pub fn window_is_open(&self, window: WindowId) -> bool {
        Self::reading_in(self.handed_over.session_window.load(Ordering::Acquire), window).is_some()
    }

    pub fn close_backward_window(&self, window: WindowId) -> WindowClose {
        let closed = self
            .handed_over.session_window
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |word| {
                Self::reading_in(word, window).map(|_| 0)
            });
        match closed {
            Ok(word) => WindowClose::Closed(Self::unpack_rx_started(word & READING_MASK)),
            Err(_) => WindowClose::NotOpen,
        }
    }

    pub fn session_rx_started(&self, window: WindowId) -> Option<u8> {
        Self::reading_in(self.handed_over.session_window.load(Ordering::Acquire), window)
            .and_then(Self::unpack_rx_started)
    }

    fn reading_in(word: u32, window: WindowId) -> Option<u32> {
        let ours = window != WindowId::NONE && word >> READING_BITS == window.0;
        ours.then_some(word & READING_MASK)
    }

    fn unpack_rx_started(packed: u32) -> Option<u8> {
        packed
            .checked_sub(1)
            .map(|ticks| u8::try_from(ticks).unwrap_or(u8::MAX))
    }
}

/// # Safety
/// `user_ctx` is the `PhyIsrCore` registered with the timer, which outlives the timer.
#[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
pub unsafe extern "C" fn dali_phy_alarm_isr(
    _timer: *mut core::ffi::c_void,
    _edata: *const core::ffi::c_void,
    user_ctx: *mut core::ffi::c_void,
) -> bool {
    // SAFETY: `user_ctx` is the `PhyIsrCore` registered with the driver, and this is the GPTimer alarm callback.
    unsafe { (*user_ctx.cast::<PhyIsrCore>()).tick() };
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer_table::TABLE_MAX_AGE_TICKS;
    use crate::frame_length::{
        FORWARD24_LENGTH_MIN_SAMPLES, FORWARD32_LENGTH_MIN_SAMPLES, FORWARD_LENGTH_MIN_SAMPLES,
    };
    use crate::fsm::{PHY_TICK_US, TX_ARM_LEAD_TICKS, TX_HALF_BIT_TICKS};
    use dali2rust_platform::arbitration::LEASE_TTL_MS;

    fn test_core(set: &mut u32, clr: &mut u32, input: &u32) -> PhyIsrCore {
        // SAFETY: the three "registers" outlive the core within each test.
        let gpio = unsafe { RegisterGpio::new(set, clr, input, 0b0001, 0b0010) };
        PhyIsrCore::new(gpio)
    }

    #[test]
    fn a_submitted_frame_is_transmitted_and_reported_complete() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        assert!(!core.submit_tx(&data, 16, false, TxGates::settle(0)));

        let mut completed = false;
        for _ in 0..128 {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
            if let Some(SessionEvent::TxComplete { .. }) = core.pop_session_event() {
                completed = true;
                break;
            }
        }
        assert!(completed, "the interrupt must report the frame complete");
    }

    // IEC 62386-101 §7.4.4
    #[test]
    fn a_thirty_two_bit_frame_leaves_the_interrupt_half_bit_for_half_bit() {
        let (mut set, mut clr) = (0u32, 0u32);
        let (set_ptr, clr_ptr) = (std::ptr::addr_of_mut!(set), std::ptr::addr_of_mut!(clr));
        let input = 0b0010u32;
        // SAFETY: the registers outlive the core; every later access uses the same pointers.
        let core = test_core(unsafe { &mut *set_ptr }, unsafe { &mut *clr_ptr }, &input);
        let hb = HalfBitBuffer::encode(0xBD01_0283, crate::manchester::FORWARD32_BITS);
        assert_eq!(u32::from(hb.length), dali2rust_platform::dali::FORWARD32_HALF_BITS);
        assert!(core.submit_tx(&hb.data, hb.length, false, TxGates::settle(0)));

        let mut dominant = Vec::new();
        for _ in 0..512 {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
            // SAFETY: `set` and `clr` are live locals nothing else borrows between ticks.
            let (low, high) = unsafe { (set_ptr.replace(0), clr_ptr.replace(0)) };
            let level = if low != 0 { true } else { high == 0 && dominant.last() == Some(&true) };
            dominant.push(level);
        }
        let start = dominant.iter().position(|low| *low).expect("the frame starts dominant");
        let sent: Vec<bool> = (0..usize::from(hb.length))
            .map(|half| dominant[start + half * TX_HALF_BIT_TICKS as usize])
            .collect();
        let asked: Vec<bool> = (0..usize::from(hb.length))
            .map(|half| hb.data[half / 8] & (0x80 >> (half % 8)) != 0)
            .collect();
        assert_eq!(sent, asked);
    }

    #[test]
    fn a_gated_frame_waits_for_its_settling_and_then_goes_out_at_once() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        const GATE: u8 = 20;
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(GATE)));

        for _ in 0..u32::from(GATE) - 1 {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
            assert!(
                core.pop_session_event().is_none(),
                "a frame must not start before its settling gate"
            );
        }

        let mut armed_after = None;
        for _ in 0..128 {
            // SAFETY: see above.
            unsafe { core.tick() };
            if let Some(SessionEvent::TxComplete { pre_idle_ticks, .. }) = core.pop_session_event() {
                armed_after = Some(pre_idle_ticks);
                break;
            }
        }
        let armed_after = armed_after.expect("the held frame must eventually go out");
        assert_eq!(
            armed_after,
            u16::from(GATE),
            "the interrupt must arm on the tick the gate opens, not ticks later — \
             an overshoot here is exactly the miss this design removes"
        );
    }

    unsafe fn tick_n(core: &PhyIsrCore, n: usize) {
        for _ in 0..n {
            // SAFETY: a single-threaded test stands in for the ISR context.
            unsafe { core.tick() };
        }
    }

    unsafe fn transmitted_within(core: &PhyIsrCore, ticks: usize) -> bool {
        let mut seen = false;
        for _ in 0..ticks {
            // SAFETY: a single-threaded test stands in for the ISR context.
            unsafe { core.tick() };
            while let Some(event) = core.pop_session_event() {
                if matches!(event, SessionEvent::TxComplete { .. }) {
                    seen = true;
                }
            }
        }
        seen
    }

    #[test]
    fn idle_ticks_count_towards_total_and_nothing_else() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 50) };
        assert_eq!(core.wire_tick_counts(), (50, 0, 0));
    }

    #[test]
    fn a_capture_carries_the_worst_interrupt_gap_seen_while_receiving() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let mut event = RxCompletedEvent::new();
        // SAFETY: test models consecutive calls from the sole ISR owner.
        unsafe {
            core.track_rx_timing(RxState::Empty, RxState::Receiving, PHY_TICK_US);
            core.track_rx_timing(RxState::Receiving, RxState::Receiving, LATE_TICK_US + 1);
            core.stamp_rx_timing(&mut event);
        }
        assert_eq!(event.max_sample_gap_us, LATE_TICK_US + 1);
        assert!(event.timing_degraded);
    }

    #[test]
    fn a_transmission_is_booked_as_active_and_ours() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        const WINDOW: usize = 256;
        // SAFETY: single-threaded test standing in for the ISR context.
        assert!(unsafe { transmitted_within(&core, WINDOW) });
        let (total, active, tx) = core.wire_tick_counts();
        assert_eq!(total as usize, WINDOW);
        assert!(tx > 0, "a frame went out, so some ticks were ours");
        assert!(active >= tx, "every transmitting tick is an active tick");
        assert!(
            active < total,
            "a 16-bit frame is ~152 ticks; the window must contain idle ticks too"
        );
    }

    #[test]
    fn a_frame_cancelled_on_a_busy_bus_never_goes_out_when_the_bus_recovers() {
        const RECESSIVE: u32 = 0b0010;
        const DOMINANT: u32 = 0;
        let (mut set, mut clr) = (0u32, 0u32);
        let input = core::cell::UnsafeCell::new(DOMINANT);
        // SAFETY: the three "registers" outlive the core within this test; the cell lets the test move the bus.
        let gpio =
            unsafe { RegisterGpio::new(&raw mut set, &raw mut clr, input.get(), 0b0001, 0b0010) };
        let core = PhyIsrCore::new(gpio);

        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 20) };

        let data = test_forward_frame();
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        // SAFETY: see above.
        unsafe { tick_n(&core, 20) };
        assert!(
            !core.submit_tx(&data, 16, false, TxGates::settle(0)),
            "precondition: the cell still holds the frame, so this is the case \
             the cancel has to reach"
        );

        core.cancel_pending_tx();
        // SAFETY: see above. One tick is all the cancel needs.
        unsafe { tick_n(&core, 1) };
        assert!(
            core.submit_tx(&data, 16, false, TxGates::settle(0)),
            "the cancel must have emptied the cell — a full cell here is the bug"
        );
        core.cancel_pending_tx();
        // SAFETY: see above.
        unsafe { tick_n(&core, 1) };

        // SAFETY: single-threaded test; nothing else holds a reference.
        unsafe { *input.get() = RECESSIVE };
        // SAFETY: see above.
        let transmitted = unsafe { transmitted_within(&core, 1024) };
        assert!(
            !transmitted,
            "a frame its caller gave up on must never reach the wire, however \
             long the bus takes to recover"
        );

        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        // SAFETY: see above.
        let transmitted = unsafe { transmitted_within(&core, 1024) };
        assert!(
            transmitted,
            "the bus recovered and the PHY transmits — so the silence above was \
             about the cancelled frame, not about a wedged rig"
        );
    }

    #[test]
    fn a_completion_from_an_abandoned_exchange_is_not_this_exchange_s() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;

        let epoch_n = core.begin_exchange();
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 8) };
        assert!(
            core.pop_session_event_for(epoch_n).is_none(),
            "precondition: the frame is still in flight, which is the window \
             this test is about"
        );

        let epoch_next = core.begin_exchange();
        assert_ne!(epoch_n, epoch_next);
        while core.pop_any_session_event().is_some() {}

        // SAFETY: see above.
        unsafe { tick_n(&core, 256) };
        assert!(
            core.pop_session_event_for(epoch_next).is_none(),
            "the new exchange must not be handed the old frame's completion — \
             its `pre_idle_ticks` describes a settling window that belongs to \
             another frame"
        );
        assert!(
            core.stale_session_events() > 0,
            "the discard must be counted, or a timeout that keeps happening is \
             invisible"
        );

        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        assert!(
            // SAFETY: see above.
            unsafe { completes_within(&core, epoch_next, 1024) },
            "an exchange must still hear its OWN frame; the filter is a filter, \
             not a mute"
        );
    }

    #[test]
    fn an_acknowledged_cancel_cannot_delete_the_next_request() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let mut first = [0u8; HalfBitBuffer::DATA_LEN];
        first[0] = 0b0101_0101;
        first[1] = 0b0101_0101;
        let mut next = first;
        next[0] = 0b0110_0110;

        let abandoned = core.begin_exchange();
        assert!(core.submit_tx_for(&first, 16, false, TxGates::settle(0), abandoned));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 8) };
        core.cancel_exchange(abandoned);
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { core.tick() };
        assert!(core.cancellation_acknowledged(abandoned));

        let retry = core.begin_exchange();
        assert!(core.submit_tx_for(&next, 16, false, TxGates::settle(0), retry));
        // SAFETY: single-threaded test standing in for the ISR context.
        let completed = unsafe { completes_within(&core, retry, 512) };
        assert!(
            completed,
            "completion of the cancelled frame must not clear the retry"
        );
        assert!(core.pop_session_event_for(abandoned).is_none());
    }

    #[test]
    fn a_retry_is_rejected_until_the_cancel_is_acknowledged() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let mut first = [0u8; HalfBitBuffer::DATA_LEN];
        first[0] = 0b0101_0101;
        first[1] = 0b0101_0101;
        let mut retry_data = first;
        retry_data[0] = 0b0110_0110;

        let abandoned = core.begin_exchange();
        assert!(core.submit_tx_for(&first, 16, false, TxGates::settle(0), abandoned));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 8) };
        core.cancel_exchange(abandoned);
        let retry = core.begin_exchange();
        assert!(
            !core.submit_tx_for(&retry_data, 16, false, TxGates::settle(0), retry),
            "a delayed cancellation must close the producer gate"
        );

        // SAFETY: apply the cancellation before submitting the retry.
        unsafe { core.tick() };
        assert!(core.cancellation_acknowledged(abandoned));
        assert!(core.submit_tx_for(&retry_data, 16, false, TxGates::settle(0), retry));
        // SAFETY: single-threaded test standing in for the ISR context.
        let completed = unsafe { completes_within(&core, retry, 512) };
        assert!(completed);
    }

    unsafe fn completes_within(core: &PhyIsrCore, epoch: ExchangeId, ticks: usize) -> bool {
        for _ in 0..ticks {
            // SAFETY: a single-threaded test stands in for the ISR context.
            unsafe { core.tick() };
            if matches!(
                core.pop_session_event_for(epoch),
                Some(SessionEvent::TxComplete { .. })
            ) {
                return true;
            }
        }
        false
    }

    #[test]
    fn a_frame_submitted_while_a_backward_window_is_open_waits_for_it_to_close() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        assert!(core.submit_tx(&data, 16, true, TxGates::settle(2)));
        let mut opened = WindowId::NONE;
        for _ in 0..2048 {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
            if let Some(SessionEvent::TxComplete { window, .. }) = core.pop_session_event() {
                opened = window;
                break;
            }
        }
        assert!(core.window_is_open(opened), "the query opens a backward window");

        assert!(core.submit_tx(&data, 16, false, TxGates::settle(2)));
        // SAFETY: single-threaded test standing in for the ISR context.
        let early = unsafe { transmitted_within(&core, 2048) };
        assert!(!early, "the next frame must wait behind the open backward window");
        assert!(core.window_is_open(opened), "the window is still open");

        let _ = core.close_backward_window(opened);
        // SAFETY: single-threaded test standing in for the ISR context.
        let after = unsafe { transmitted_within(&core, 2048) };
        assert!(after, "the frame must go out once the window is closed");
    }

    #[test]
    fn tx_completion_reports_the_idle_ticks_it_was_armed_after() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        let idle_ticks_before_arming = 20u16;
        for _ in 0..idle_ticks_before_arming {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
        }

        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));

        let mut reported = None;
        for _ in 0..128 {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
            if let Some(SessionEvent::TxComplete { pre_idle_ticks, .. }) = core.pop_session_event() {
                reported = Some(pre_idle_ticks);
                break;
            }
        }

        assert_eq!(
            reported,
            Some(idle_ticks_before_arming),
            "the completion event must carry the idle count from the arming tick"
        );
    }

    #[test]
    fn expecting_a_backward_frame_survives_tx_completion() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        assert!(core.submit_tx(&data, 8, true, TxGates::settle(0)));

        for _ in 0..128 {
            // SAFETY: as above.
            unsafe { core.tick() };
            if core.session_expects_backward() {
                break;
            }
        }
        assert!(
            core.session_expects_backward(),
            "a query must leave the window open for its answer"
        );
        let Some(SessionEvent::TxComplete { window, .. }) = core.pop_session_event() else {
            panic!("the sent query reports the window it opened");
        };

        assert_eq!(core.close_backward_window(WindowId::NONE), WindowClose::NotOpen);
        assert!(core.window_is_open(window), "no window is not a window to close");
        let _ = core.close_backward_window(window);
        assert!(!core.session_expects_backward());
    }

    #[test]
    fn idle_ticks_climb_while_the_bus_is_recessive() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        assert_eq!(core.idle_ticks(), 0);
        for _ in 0..20 {
            // SAFETY: as above.
            unsafe { core.tick() };
        }
        assert!(core.idle_ticks() >= 20, "idle ticks: {}", core.idle_ticks());
    }

    #[test]
    fn overflowing_the_session_ring_is_counted_not_lost_silently() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        for _ in 0..SESSION_RING_CAP * 2 {
            core.push_session_event(SessionEvent::TxRejected);
        }
        assert!(core.take_session_dropped() > 0);
        assert_eq!(
            core.take_session_dropped(),
            0,
            "the count is read-and-clear"
        );
    }

    #[test]
    fn a_frame_submitted_during_a_foreign_frame_is_held_not_rejected() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        for _ in 0..64 {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
        }

        // SAFETY: same provenance as the pointer the core reads through.
        unsafe { *input_ptr = 0; tick_n(&core, 8) };

        let data = test_forward_frame();
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        for _ in 0..8 {
            // SAFETY: see above.
            unsafe { core.tick() };
            assert!(
                !matches!(core.pop_session_event(), Some(SessionEvent::TxRejected)),
                "a foreign frame mid-air must HOLD the pending frame, not reject it"
            );
        }

        // SAFETY: same provenance as the pointer the core reads through.
        unsafe { *input_ptr = 0b0010 };
        let mut completed = false;
        for _ in 0..256 {
            // SAFETY: see above.
            unsafe { core.tick() };
            match core.pop_session_event() {
                Some(SessionEvent::TxComplete { .. }) => {
                    completed = true;
                    break;
                }
                Some(SessionEvent::TxRejected) => {
                    panic!("the held frame must not be rejected after the bus clears")
                }
                _ => {}
            }
        }
        assert!(
            completed,
            "the held frame must transmit once the bus is idle again"
        );
    }

    #[test]
    fn a_foreign_edge_inside_the_arming_lead_yields_and_the_frame_goes_out_after_it() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 64) };

        let data = test_forward_frame();
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        // SAFETY: same. One tick: the request is pulled and armed (lead = 3).
        unsafe { core.tick() };
        // SAFETY: same provenance as the pointer the core reads through.
        unsafe { *input_ptr = 0; core.tick() };
        assert_eq!(core.tx_yields(), 1, "the lead must yield to a dominant line");
        assert!(core.pop_session_event().is_none(), "a yield is not reported — the frame is still held");

        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        let mut completed = false;
        for _ in 0..256 {
            // SAFETY: same.
            unsafe { core.tick() };
            match core.pop_session_event() {
                Some(SessionEvent::TxComplete { .. }) => {
                    completed = true;
                    break;
                }
                Some(_) => panic!("the held frame must complete, not be rejected or voided"),
                None => {}
            }
        }
        assert!(
            completed,
            "the yielded frame must go out once the bus is idle again"
        );
        assert_eq!(core.tx_voided(), 0, "a backward frame voids no held frame");
    }

    #[test]
    fn a_foreign_forward_frame_voids_a_held_frame_and_the_session_hears_it() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 16) };

        let data = test_forward_frame();
        let held_exchange = core.begin_exchange();
        assert!(core.submit_tx_for(&data, 16, false, TxGates::settle(200), held_exchange));
        // SAFETY: same.
        unsafe { core.tick() };
        assert!(core.pop_session_event().is_none());

        let later_exchange = core.begin_exchange();

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        let mut voided = false;
        for _ in 0..8 {
            // SAFETY: same.
            unsafe { core.tick() };
            if let Some(SessionEvent::TxVoided) = core.pop_session_event_for(held_exchange) {
                voided = true;
                break;
            }
        }
        assert!(voided, "the void must be reported the tick the foreign frame completes");
        assert!(core.pop_rx().is_some(), "the frame that voids a held one still reaches the sniffer");
        assert!(core.pop_session_event_for(later_exchange).is_none(),
            "a held request must not borrow the exchange open when it is voided");
        assert_eq!(core.tx_voided(), 1);
        // SAFETY: same.
        unsafe { tick_n(&core, 400) };
        assert!(
            core.pop_session_event().is_none(),
            "a voided frame must not transmit later"
        );
        assert!(
            core.submit_tx(&data, 16, false, TxGates::settle(0)),
            "the cell is free after a void"
        );
    }

    static FAKE_CLOCK_US: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(1_000);
    unsafe extern "C" fn fake_clock() -> i64 {
        FAKE_CLOCK_US.load(Ordering::Relaxed)
    }

    #[test]
    fn a_late_tick_is_booked_with_its_gap_and_the_interrupted_task() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let frame: [u32; 2] = [0xCAFE_F00D, 0xBEEF_0004];
        let tcb: usize = frame.as_ptr() as usize;
        let tcb_ptr = core::ptr::addr_of!(tcb) as usize;
        let slot: usize = tcb_ptr;
        static NESTING: AtomicU32 = AtomicU32::new(1);
        FAKE_CLOCK_US.store(1_000, Ordering::Relaxed);
        core.install_tick_probe(fake_clock, &slot, &slot, NESTING.as_ptr(), NESTING.as_ptr());

        for i in 1..=4 {
            FAKE_CLOCK_US.store(
                1_000 + i64::from(i) * i64::from(PHY_TICK_US),
                Ordering::Relaxed,
            );
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
        }
        assert_eq!(core.late_tick_counts(), (0, 0));
        assert!(core.take_late_tick().is_none());

        FAKE_CLOCK_US.fetch_add(3 * i64::from(PHY_TICK_US), Ordering::Relaxed);
        // SAFETY: same.
        unsafe { core.tick() };
        let late = core
            .take_late_tick()
            .expect("a coalesced alarm is a late tick");
        assert_non_nested_late(late, tcb_ptr);
        assert_eq!(core.late_tick_counts(), (1, 3 * PHY_TICK_US));
        assert!(core.take_late_tick().is_none(), "cleared on read");

        NESTING.store(2, Ordering::Relaxed);
        FAKE_CLOCK_US.fetch_add(3 * i64::from(PHY_TICK_US), Ordering::Relaxed);
        // SAFETY: same.
        unsafe { core.tick() };
        let nested = core.take_late_tick().expect("still a late tick");
        assert_eq!(
            (
                nested.interrupted_pc,
                nested.interrupted_ra,
                nested.nesting_depth
            ),
            (0, 0, 2)
        );
    }

    const SIXTEEN_BITS: [bool; 16] = [
        true, false, true, false, true, false, true, false, false, false, false, false, true,
        true, true, true,
    ];
    const EIGHT_BITS: [bool; 8] = [true, false, true, false, true, false, true, false];

    fn assert_non_nested_late(late: LateTick, tcb_ptr: usize) {
        assert_eq!(late.gap_us, 3 * PHY_TICK_US);
        assert_eq!(late.interrupted_task, tcb_ptr, "the current-task slot is read");
        assert_eq!(late.interrupted_pc, 0xCAFE_F00D, "mepc through the TCB frame");
        assert_eq!(late.interrupted_ra, 0xBEEF_0004, "ra is the frame's second word");
        assert_eq!(late.nesting_depth, 1);
    }

    fn test_forward_frame() -> [u8; HalfBitBuffer::DATA_LEN] {
        let mut data = [0; HalfBitBuffer::DATA_LEN];
        data[..2].copy_from_slice(&[0b0101_0101, 0b0101_0101]);
        data
    }

    fn receive_foreign_frame(core: &PhyIsrCore, input_ptr: *mut u32, bits: &[bool]) {
        for &bit in core::iter::once(&true).chain(bits) {
            let (first, second) = if bit { (0, 0b0010) } else { (0b0010, 0) };
            drive(core, input_ptr, first, TX_HALF_BIT_TICKS);
            drive(core, input_ptr, second, TX_HALF_BIT_TICKS);
        }
        drive(core, input_ptr, 0b0010, 24);
    }

    unsafe fn sniff_seq_of_sent_frame(core: &PhyIsrCore) -> u32 {
        assert!(core.submit_tx(&test_forward_frame(), 16, false, TxGates::settle(0)));
        // SAFETY: the caller stands in for the ISR context.
        unsafe { sniff_seq_at_completion(core) }
    }

    unsafe fn sniff_seq_at_completion(core: &PhyIsrCore) -> u32 {
        for _ in 0..512 {
            // SAFETY: a single-threaded test stands in for the ISR context.
            unsafe { core.tick() };
            if let Some(SessionEvent::TxComplete { sniff_seq, .. }) = core.pop_session_event() {
                return sniff_seq;
            }
        }
        panic!("the frame must go out");
    }

    // IEC 62386-101 §9.3
    #[test]
    fn a_sent_frame_counts_every_capture_since_our_previous_one() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let first = unsafe { sniff_seq_of_sent_frame(&core) };
        // SAFETY: as above.
        let quiet = unsafe { sniff_seq_of_sent_frame(&core) };
        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        // SAFETY: as above.
        let after_forward = unsafe { sniff_seq_of_sent_frame(&core) };
        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        // SAFETY: as above.
        let after_backward = unsafe { sniff_seq_of_sent_frame(&core) };
        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: as above.
        let after_frame24 = unsafe { sniff_seq_of_sent_frame(&core) };

        assert_eq!(quiet.wrapping_sub(first), 0, "a quiet line between our frames counts nothing");
        assert_eq!(after_forward.wrapping_sub(quiet), 1, "another master's forward frame");
        assert_eq!(
            after_backward.wrapping_sub(after_forward),
            1,
            "a backward frame no session waited for is an active state between our frames too"
        );
        assert_eq!(after_frame24.wrapping_sub(after_backward), 1, "a 24-bit forward frame");
    }

    #[test]
    fn a_capture_while_our_frame_waits_out_its_settling_counts_before_that_frame() {
        const SETTLE_TICKS: u8 = 200;
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let first = unsafe { sniff_seq_of_sent_frame(&core) };
        assert!(core.submit_tx(&test_forward_frame(), 16, false, TxGates::settle(SETTLE_TICKS)));
        // SAFETY: as above.
        unsafe { core.tick() };
        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        // SAFETY: as above.
        let delayed = unsafe { sniff_seq_at_completion(&core) };
        // SAFETY: as above.
        let next = unsafe { sniff_seq_of_sent_frame(&core) };

        assert_eq!(delayed.wrapping_sub(first), 1, "stamped when it left, not when it was armed");
        assert_eq!(next.wrapping_sub(delayed), 0, "so the capture is not counted twice");
    }

    #[test]
    fn the_answer_our_query_waited_for_is_not_counted_against_our_next_frame() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let before = unsafe { sniff_seq_of_sent_frame(&core) };
        // SAFETY: as above.
        unsafe { send_query(&core) };
        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        assert!(matches!(core.pop_session_event(), Some(SessionEvent::RxComplete(_))));
        // SAFETY: as above.
        let after_answer = unsafe { sniff_seq_of_sent_frame(&core) };

        assert_eq!(
            after_answer.wrapping_sub(before),
            0,
            "the session took the answer; only captures nobody waited for are counted"
        );
    }

    unsafe fn send_query(core: &PhyIsrCore) -> WindowId {
        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        assert!(core.submit_tx(&data, 16, true, TxGates::settle(0)));
        for _ in 0..256 {
            // SAFETY: a single-threaded test stands in for the ISR context.
            unsafe { core.tick() };
            if core.session_expects_backward() {
                break;
            }
        }
        assert!(
            core.session_expects_backward(),
            "the query must leave its window open"
        );
        let Some(SessionEvent::TxComplete { window, .. }) = core.pop_session_event() else {
            panic!("the sent query reports the window it opened");
        };
        assert!(core.window_is_open(window), "the reported window is the open one");
        window
    }

    #[test]
    fn a_reception_that_never_completes_still_reports_when_it_began() {
        fn settling_after_idle(idle_ticks: u32) -> u8 {
            let (mut set, mut clr) = (0u32, 0u32);
            let mut input = 0b0010u32;
            let input_ptr = std::ptr::addr_of_mut!(input);
            // SAFETY: `input` outlives the core; all writes use `input_ptr`.
            let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
            // SAFETY: single-threaded test standing in for the ISR context.
            let window = unsafe { send_query(&core) };
            assert_eq!(
                core.session_rx_started(window),
                None,
                "an open window with nothing on the wire has seen no reception"
            );
            drive(&core, input_ptr, 0b0010, idle_ticks);
            drive(&core, input_ptr, 0, TX_HALF_BIT_TICKS);
            let WindowClose::Closed(Some(began)) = core.close_backward_window(window) else {
                panic!("a reception began inside the open window");
            };
            began
        }

        let short = settling_after_idle(20);
        let long = settling_after_idle(100);
        assert_eq!(
            u32::from(long) - u32::from(short),
            80,
            "reported settling must move with the wire ({short} then {long})"
        );
        assert_eq!(
            settling_after_idle(400),
            u8::MAX,
            "saturated means longer than any Table 22 window"
        );
    }

    #[test]
    fn closing_an_answered_window_late_leaves_the_next_window_of_the_exchange_alone() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let first = unsafe { send_query(&core) };
        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        assert!(matches!(core.pop_session_event(), Some(SessionEvent::RxComplete(_))));
        // SAFETY: as above.
        let second = unsafe { send_query(&core) };
        assert_ne!(first, second, "one exchange, two windows, two ids");
        drive(&core, input_ptr, 0b0010, 40);
        drive(&core, input_ptr, 0, TX_HALF_BIT_TICKS);

        assert_eq!(
            core.close_backward_window(first),
            WindowClose::NotOpen,
            "the first window was answered; the reception on the wire is the second's"
        );
        assert_eq!(core.session_rx_started(first), None);
        assert!(
            core.window_is_open(second),
            "the late close of the first window must not shut the second"
        );
        assert!(
            core.session_rx_started(second).is_some(),
            "nor take the reading that belongs to it"
        );
    }

    #[test]
    fn no_window_is_never_open_and_closing_it_reports_nothing() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);

        assert!(!core.session_expects_backward());
        assert!(
            !core.window_is_open(WindowId::NONE),
            "a closed session is not an open window without an id"
        );
        assert_eq!(core.session_rx_started(WindowId::NONE), None);
        assert_eq!(core.close_backward_window(WindowId::NONE), WindowClose::NotOpen);
    }

    #[test]
    fn window_ids_stay_inside_their_field_and_skip_no_window() {
        for (last, expected) in [(WINDOW_ID_MASK - 1, WINDOW_ID_MASK), (WINDOW_ID_MASK, 1)] {
            let (mut set, mut clr) = (0u32, 0u32);
            let input = 0b0010u32;
            let core = test_core(&mut set, &mut clr, &input);
            core.by_isr.window_seq.store(last, Ordering::Relaxed);

            // SAFETY: single-threaded test standing in for the ISR context.
            let window = unsafe { send_query(&core) };

            assert_eq!(window, WindowId(expected), "after window {last}");
            assert_eq!(
                core.close_backward_window(window),
                WindowClose::Closed(None),
                "the id survives the word it shares with the reading"
            );
        }
    }

    #[test]
    fn a_cancel_closes_the_window_of_its_own_exchange_only() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        // SAFETY: single-threaded test standing in for the ISR context.
        let window = unsafe { send_query(&core) };
        let exchange = core.current_exchange();

        core.cancel_exchange(ExchangeId(exchange.0.wrapping_add(1)));
        // SAFETY: as above.
        unsafe { core.tick() };
        assert!(
            core.window_is_open(window),
            "a cancel of another exchange leaves this window open"
        );

        core.cancel_exchange(exchange);
        // SAFETY: as above.
        unsafe { core.tick() };
        assert!(!core.window_is_open(window), "its own cancel closes it");
        assert_eq!(core.close_backward_window(window), WindowClose::NotOpen);
    }

    #[test]
    fn a_cancelled_window_leaves_its_reception_for_the_sniffer_to_count() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let window = unsafe { send_query(&core) };
        drive(&core, input_ptr, 0b0010, 40);
        drive(&core, input_ptr, 0, TX_HALF_BIT_TICKS);
        assert!(core.session_rx_started(window).is_some());

        core.cancel_exchange(core.current_exchange());
        drive(&core, input_ptr, 0b0010, TX_HALF_BIT_TICKS);
        assert!(!core.window_is_open(window), "the cancel closed the window");
        drive_bits(&core, input_ptr, &SIXTEEN_BITS);
        drive(&core, input_ptr, 0b0010, 64);

        let capture = core.pop_rx().expect("the finished frame goes to the sniffer");
        assert!(
            !capture.reported_to_session,
            "no task closed this window with a reading, so nobody has counted the frame"
        );
    }

    #[test]
    fn a_reception_that_begins_after_the_close_belongs_to_no_session() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let window = unsafe { send_query(&core) };
        assert_eq!(core.close_backward_window(window), WindowClose::Closed(None));

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);

        assert_eq!(core.session_rx_started(window), None);
        let capture = core.pop_rx().expect("the frame goes to the sniffer");
        assert!(
            !capture.reported_to_session,
            "no session saw it begin, so the sniffer counts it"
        );
    }

    #[test]
    fn an_answered_window_leaves_nothing_for_the_next_foreign_frame() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { send_query(&core) };
        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        assert!(matches!(core.pop_session_event(), Some(SessionEvent::RxComplete(_))));

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);

        let capture = core.pop_rx().expect("the later frame goes to the sniffer");
        assert!(
            !capture.reported_to_session,
            "the answer the session took says nothing about a frame that came after it"
        );
    }

    #[test]
    fn a_reception_in_progress_is_read_without_taking_it_from_the_close() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let window = unsafe { send_query(&core) };
        drive(&core, input_ptr, 0b0010, 40);
        drive(&core, input_ptr, 0, TX_HALF_BIT_TICKS);

        let began = core
            .session_rx_started(window)
            .expect("a reception began inside the open window");
        drive(&core, input_ptr, 0, TX_HALF_BIT_TICKS);
        assert_eq!(
            core.session_rx_started(window),
            Some(began),
            "the reading names when the reception began, however long it has run"
        );
        assert_eq!(
            core.close_backward_window(window),
            WindowClose::Closed(Some(began)),
            "the close still reports the reception the wait looked at"
        );
        assert_eq!(core.session_rx_started(window), None, "a closed window has no reception");
        assert_eq!(
            core.close_backward_window(window),
            WindowClose::NotOpen,
            "and closes only once"
        );
    }

    #[test]
    fn a_forward_length_capture_with_no_window_open_is_the_sniffers_alone() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);

        let capture = core
            .pop_rx()
            .expect("a forward-length capture goes to the sniffer");
        assert!(!capture.reported_to_session, "no session was waiting");
    }

    #[test]
    fn a_forward_frame_the_task_closed_its_window_on_is_still_the_sessions_to_count() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        let window = unsafe { send_query(&core) };
        drive(&core, input_ptr, 0b0010, 40);
        drive(&core, input_ptr, 0, TX_HALF_BIT_TICKS);
        assert!(
            matches!(core.close_backward_window(window), WindowClose::Closed(Some(_))),
            "the task gives up while the frame is still on the wire"
        );

        drive(&core, input_ptr, 0b0010, TX_HALF_BIT_TICKS);
        drive_bits(&core, input_ptr, &SIXTEEN_BITS);
        drive(&core, input_ptr, 0b0010, 64);

        let capture = core.pop_rx().expect("the finished frame goes to the sniffer");
        assert!(capture.sample_count >= FORWARD_LENGTH_MIN_SAMPLES);
        assert!(
            capture.reported_to_session,
            "the session saw this reception begin and counted it when it closed"
        );
        assert!(core.pop_session_event().is_none(), "the closed window gets no marker");
    }

    #[test]
    fn a_forward_length_capture_during_an_open_window_reaches_the_sniffer_ring_with_a_marker() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { send_query(&core) };

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);

        let capture = core
            .pop_rx()
            .expect("a forward-length capture goes to the sniffer");
        assert!(
            capture.sample_count >= FORWARD_LENGTH_MIN_SAMPLES,
            "{} samples is not a forward frame",
            capture.sample_count
        );
        assert!(
            capture.reported_to_session,
            "the sniffer must be able to tell this capture already reached a session"
        );
        assert!(
            matches!(
                core.pop_session_event(),
                Some(SessionEvent::ForeignForward { sample_count, .. })
                    if sample_count == capture.sample_count
            ),
            "the session must be told a foreign forward frame landed in its window"
        );
        assert!(
            !core.session_expects_backward(),
            "the marker closes the window: nothing arriving later is our answer"
        );
    }

    #[test]
    fn a_backward_length_capture_during_an_open_window_goes_to_the_session_ring() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { send_query(&core) };

        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);

        match core.pop_session_event() {
            Some(SessionEvent::RxComplete(ev)) => assert!(
                ev.sample_count < FORWARD_LENGTH_MIN_SAMPLES,
                "{} samples is not a backward frame",
                ev.sample_count
            ),
            _ => panic!("a backward-length capture in an open window belongs to the session"),
        }
        assert!(core.pop_rx().is_none(), "…and not to the sniffer");
        assert!(!core.session_expects_backward());
    }

    fn answer_frame() -> HalfBitBuffer {
        HalfBitBuffer {
            data: [0b0101_0101; HalfBitBuffer::DATA_LEN],
            length: 22,
        }
    }

    fn latest_capture_epoch(core: &PhyIsrCore, input_ptr: *mut u32, bits: &[bool]) -> u8 {
        receive_foreign_frame(core, input_ptr, bits);
        core.pop_rx()
            .expect("the foreign forward capture reaches the sniffer")
            .rx_epoch
    }

    const FORWARD_COMPLETES_AFTER_TICKS: u32 = 16;

    fn settled_capture_epoch(core: &PhyIsrCore, input_ptr: *mut u32, settle_ticks: u32) -> u8 {
        drive_bits(core, input_ptr, &SIXTEEN_BITS);
        drive(core, input_ptr, 0b0010, settle_ticks - TX_HALF_BIT_TICKS);
        core.pop_rx()
            .expect("the foreign forward capture reaches the sniffer")
            .rx_epoch
    }

    fn drive_bits(core: &PhyIsrCore, input_ptr: *mut u32, bits: &[bool]) {
        for &bit in core::iter::once(&true).chain(bits) {
            let (first, second) = if bit { (0, 0b0010) } else { (0b0010, 0) };
            drive(core, input_ptr, first, TX_HALF_BIT_TICKS);
            drive(core, input_ptr, second, TX_HALF_BIT_TICKS);
        }
    }

    fn last_edge_ticks_after_receive() -> u32 {
        TX_HALF_BIT_TICKS + 24
    }

    #[test]
    fn an_answer_starts_in_its_slot_over_another_unit_s_answer_and_is_counted() {
        let target = u32::from(ANSWER_ARM_TARGET_IDLE_TICKS);
        for other_starts_at in [54, target - 1] {
            let (mut set, mut clr) = (0u32, 0u32);
            let mut input = 0b0010u32;
            let input_ptr = std::ptr::addr_of_mut!(input);
            // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
            let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

            let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
            assert!(core.submit_answer(epoch, &answer_frame()));
            drive(&core, input_ptr, 0b0010, other_starts_at - last_edge_ticks_after_receive());
            drive_bits(&core, input_ptr, &EIGHT_BITS);
            drive(&core, input_ptr, 0b0010, 160);

            let c = core.answer_counts();
            assert_eq!(c.sent, 1, "the answer goes out in its slot over the other unit's");
            assert_eq!(c.over_backward, 1, "and that is counted");
            assert_eq!(c.stale + c.expired + c.rejected + c.collided, 0);
            assert_eq!(
                core.last_answer_arm_since_edge_ticks(),
                target,
                "the slot counts from the forward frame's last edge: other at {other_starts_at}"
            );
        }
    }

    #[test]
    fn a_frame_of_ours_that_yields_in_its_lead_is_not_counted_on_the_line() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        let before = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        let gate = u8::MAX;
        drive(&core, input_ptr, 0b0010, u32::from(gate));
        assert!(core.submit_tx(&test_forward_frame(), 16, false, TxGates::settle(gate)));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { core.tick() };
        // SAFETY: same provenance as the pointer the core reads through.
        unsafe { *input_ptr = 0; core.tick() };
        assert_eq!(core.tx_yields(), 1);
        let after = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert_eq!(after, before.wrapping_add(1), "only the foreign frame went by");
    }

    #[test]
    fn a_cancelled_frame_that_yields_in_its_lead_is_not_counted_on_the_line() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        let before = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        let gate = u8::MAX;
        drive(&core, input_ptr, 0b0010, u32::from(gate));
        assert!(core.submit_tx(&test_forward_frame(), 16, false, TxGates::settle(gate)));
        let exchange = core.current_exchange();
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { core.tick() };
        core.cancel_exchange(exchange);
        // SAFETY: same provenance as the pointer the core reads through.
        unsafe { *input_ptr = 0; core.tick() };
        assert!(core.cancellation_acknowledged(exchange), "the cancel branch ran");
        assert_eq!(core.tx_yields(), 0, "the frame ended as cancelled, not as a plain yield");
        let after = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert_eq!(after, before.wrapping_add(1), "only the foreign frame went by");
    }

    #[test]
    fn a_backward_capture_before_the_slot_neither_voids_the_answer_nor_moves_its_slot() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        let glitch = 4;
        drive(&core, input_ptr, 0, glitch);
        let answer_ends = u32::from(ANSWER_ARM_TARGET_IDLE_TICKS)
            + u32::from(TX_ARM_LEAD_TICKS)
            + u32::from(answer_frame().length) * TX_HALF_BIT_TICKS
            + 2;
        drive(&core, input_ptr, 0b0010, answer_ends - last_edge_ticks_after_receive() - glitch);

        let c = core.answer_counts();
        assert_eq!(c.stale, 0, "a backward-length capture is not a later forward frame");
        assert_eq!(
            c.sent, 1,
            "the answer is done in the slot of the forward frame, not of the capture in between"
        );
    }

    #[test]
    fn an_answer_does_not_yield_in_its_arming_lead() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        while core.last_answer_arm_since_edge_ticks() == 0 {
            drive(&core, input_ptr, 0b0010, 1);
        }
        drive(&core, input_ptr, 0, u32::from(TX_ARM_LEAD_TICKS) - 1);
        drive(&core, input_ptr, 0b0010, 160);

        let c = core.answer_counts();
        assert_eq!(c.sent, 1, "another unit's opening edge in our lead does not stop ours");
        assert_eq!(c.stale, 0);
    }

    #[test]
    fn an_answer_for_the_latest_capture_goes_out_at_the_target_tick() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        let c = core.answer_counts();
        assert_eq!(c.sent, 1, "the answer must go out exactly once");
        assert_eq!(c.stale + c.expired + c.rejected + c.collided, 0);
        assert_eq!(
            core.last_answer_arm_since_edge_ticks(),
            u32::from(ANSWER_ARM_TARGET_IDLE_TICKS),
            "the answer must arm on the target tick, not ticks later"
        );
        assert!(
            core.pop_session_event().is_none(),
            "an answer is not a session event"
        );
        assert!(
            !core.session_expects_backward(),
            "and it leaves no backward expectation"
        );
    }

    #[test]
    fn a_staged_answer_is_discarded_when_a_newer_capture_arrives() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        let c = core.answer_counts();
        assert_eq!(c.sent, 0, "an answer for a passed window must not go out");
        assert!(c.stale >= 1, "it must be counted stale");
    }

    #[test]
    fn an_answer_staged_before_our_own_frame_went_out_is_stale() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        let mut data = [0u8; HalfBitBuffer::DATA_LEN];
        data[0] = 0b0101_0101;
        data[1] = 0b0101_0101;
        assert!(core.submit_tx(&data, 16, false, TxGates::settle(0)));
        // SAFETY: single-threaded test standing in for the ISR context.
        let transmitted = unsafe { transmitted_within(&core, 200) };
        assert!(transmitted, "our frame must go out");

        assert!(core.submit_answer(epoch, &answer_frame()));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        let c = core.answer_counts();
        assert_eq!(
            c.sent, 0,
            "an answer staged before our own frame is not current"
        );
        assert!(c.stale >= 1);
    }

    #[test]
    fn an_answer_staged_past_the_window_expires_unsent() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 120) };
        assert!(core.submit_answer(epoch, &answer_frame()));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 8) };

        let c = core.answer_counts();
        assert_eq!(c.sent, 0, "nothing may go out past the window");
        assert!(c.expired >= 1, "it must be counted expired");
    }

    #[test]
    fn an_answer_waits_out_a_frame_that_began_before_the_backward_window() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let early = BACKWARD_RECEIVE_MIN_TICKS - 1;
        assert!(early >= FORWARD_COMPLETES_AFTER_TICKS);
        let epoch = settled_capture_epoch(&core, input_ptr, early);
        assert!(core.submit_answer(epoch, &answer_frame()));

        drive(&core, input_ptr, 0, 8);
        let mid = core.answer_counts();
        assert_eq!(mid.sent, 0, "nothing goes out while a frame is on the wire");
        assert_eq!(
            mid.stale + mid.expired,
            0,
            "…and it is not discarded yet, only held"
        );

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };
        let c = core.answer_counts();
        assert_eq!(c.sent + c.over_backward, 0, "a frame of the grey area is not an answer");
        assert!(c.expired >= 1, "so ours waits it out and its window closes");
    }

    #[test]
    fn an_answer_starts_over_a_frame_that_began_on_the_backward_window_s_first_tick() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = settled_capture_epoch(&core, input_ptr, BACKWARD_RECEIVE_MIN_TICKS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        drive_bits(&core, input_ptr, &EIGHT_BITS);
        drive(&core, input_ptr, 0b0010, 160);

        let c = core.answer_counts();
        assert_eq!(c.sent, 1, "a frame begun 2,4 ms after the edge is another unit's answer");
        assert_eq!(c.over_backward, 1, "so ours starts over it and that is counted");
        assert_eq!(c.stale + c.expired + c.rejected, 0);
        assert_eq!(
            core.last_answer_arm_since_edge_ticks(),
            u32::from(ANSWER_ARM_TARGET_IDLE_TICKS),
            "and it starts in its own slot"
        );
    }

    #[test]
    fn a_held_line_inside_the_backward_window_holds_the_answer_until_it_expires() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        assert!(last_edge_ticks_after_receive() > BACKWARD_RECEIVE_MIN_TICKS);
        drive(&core, input_ptr, 0, 600);
        drive(&core, input_ptr, 0b0010, 160);

        let c = core.answer_counts();
        assert_eq!(c.sent + c.over_backward, 0, "a held line is no other unit's answer");
        assert_eq!(c.expired, 1, "so ours waits it out and its window closes");
    }

    #[test]
    fn an_answer_staged_a_counter_wrap_after_its_edge_expires_unsent() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        drive(&core, input_ptr, 0b0010, u32::from(u16::MAX) + 1);
        assert!(core.submit_answer(epoch, &answer_frame()));
        drive(&core, input_ptr, 0b0010, 160);

        let c = core.answer_counts();
        assert_eq!(c.sent, 0, "an edge older than the slot counter reaches is long past");
        assert_eq!(c.expired, 1);
    }

    #[test]
    fn a_cancel_of_the_command_path_leaves_a_staged_answer_alone() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        core.cancel_pending_tx();
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        assert_eq!(
            core.answer_counts().sent,
            1,
            "the cancel must not touch the answer slot"
        );
    }

    #[test]
    fn a_void_on_foreign_reception_leaves_a_staged_answer_alone() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        let held_exchange = core.begin_exchange();
        let data = test_forward_frame();
        assert!(core.submit_tx_for(&data, 16, false, TxGates::settle(200), held_exchange));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { core.tick() };
        assert!(core.submit_answer(epoch, &answer_frame()));
        // SAFETY: single-threaded test standing in for the ISR context, the sole owner of `pending`.
        unsafe { core.void_held_frame() };
        assert_eq!(core.tx_voided(), 1, "the held frame must be voided");
        assert!(
            matches!(core.pop_session_event_for(held_exchange), Some(SessionEvent::TxVoided)),
            "the void is reported to the held frame's exchange"
        );
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };
        assert_eq!(
            core.answer_counts().sent,
            1,
            "the void must leave the answer slot alone"
        );
    }

    #[test]
    fn a_void_on_foreign_reception_leaves_the_command_cell_alone() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 16) };

        let data = test_forward_frame();
        let held_exchange = core.begin_exchange();
        assert!(core.submit_tx_for(&data, 16, false, TxGates::settle(200), held_exchange));
        // SAFETY: same.
        unsafe { core.tick() };
        let next_exchange = core.begin_exchange();
        assert!(core.submit_tx_for(&data, 16, false, TxGates::settle(0), next_exchange));

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        let (mut voided, mut completed) = (0, 0);
        for _ in 0..600 {
            // SAFETY: same.
            unsafe { core.tick() };
            while let Some(event) = core.pop_any_session_event() {
                match event {
                    SessionEvent::TxVoided => voided += 1,
                    SessionEvent::TxComplete { .. } => completed += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(voided, 1, "the foreign forward frame voids the held frame");
        assert_eq!(completed, 1, "the frame waiting in the command cell goes out after it");
    }

    #[test]
    fn staging_a_second_answer_while_one_is_pending_is_refused() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        let epoch = latest_capture_epoch(&core, input_ptr, &SIXTEEN_BITS);
        assert!(core.submit_answer(epoch, &answer_frame()));
        assert!(
            !core.submit_answer(epoch, &answer_frame()),
            "the slot holds one answer"
        );
    }

    fn drive(core: &PhyIsrCore, input_ptr: *mut u32, level: u32, ticks: u32) {
        // SAFETY: same provenance as the pointer the core reads through.
        unsafe { *input_ptr = level };
        for _ in 0..ticks {
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { core.tick() };
        }
    }

    #[test]
    fn a_held_line_is_counted_once_and_measured_then_reset() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        drive(&core, input_ptr, 0b0010, 8);
        assert_eq!(
            core.take_line_held_counts(),
            (0, 0),
            "a healthy bus holds nothing"
        );

        drive(
            &core,
            input_ptr,
            0,
            u32::from(crate::fsm::LINE_HELD_TICKS) - 1,
        );
        assert_eq!(
            core.take_line_held_counts(),
            (0, 0),
            "a run shorter than the threshold is a frame, not a held line"
        );

        let held = u32::from(crate::fsm::LINE_HELD_TICKS) + 40;
        drive(&core, input_ptr, 0, held);
        drive(&core, input_ptr, 0b0010, 8);
        let (runs, longest) = core.take_line_held_counts();
        assert_eq!(runs, 1, "one run, counted once however long it lasts");
        assert!(
            longest >= held && longest <= held + u32::from(crate::fsm::LINE_HELD_TICKS),
            "the longest run is measured, got {longest} ticks for a {held}-tick hold"
        );
        assert_eq!(
            core.take_line_held_counts(),
            (0, 0),
            "read-and-reset: a max that only grew would name the worst hold since \
             boot forever, which no correlation against the other board can use"
        );
    }

    #[test]
    fn a_stuck_active_bus_crosses_power_down_then_system_failure() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        drive(&core, input_ptr, 0b0010, 8);
        assert_eq!(
            core.bus_failure_flags(),
            0,
            "a healthy bus classifies as nothing"
        );

        drive(
            &core,
            input_ptr,
            0,
            u32::from(crate::fsm::BUS_POWER_DOWN_TICKS) - 1,
        );
        assert_eq!(
            core.bus_failure_flags(),
            0,
            "44,9 ms of active line is a long frame, not a failure"
        );
        drive(&core, input_ptr, 0, 1);
        assert_eq!(
            core.bus_failure_flags(),
            BUS_FAILURE_POWER_DOWN,
            "45 ms of active line is bus power down"
        );

        drive(
            &core,
            input_ptr,
            0,
            u32::from(crate::fsm::SYSTEM_FAILURE_TICKS - crate::fsm::BUS_POWER_DOWN_TICKS),
        );
        assert_eq!(
            core.bus_failure_flags(),
            BUS_FAILURE_POWER_DOWN | BUS_FAILURE_SYSTEM,
            "550 ms of active line is a system failure"
        );
    }

    #[test]
    fn a_recovered_bus_clears_its_flags_and_keeps_its_entry_counts() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        drive(
            &core,
            input_ptr,
            0,
            u32::from(crate::fsm::SYSTEM_FAILURE_TICKS),
        );
        assert!(
            !frame_active(BusState::Rx, core.bus_failure_flags()),
            "a DOWN bus must release the frame-active gate — nothing can be mid-frame"
        );

        drive(&core, input_ptr, 0b0010, 64);
        assert_eq!(
            core.bus_failure_flags(),
            0,
            "a recovered line is healthy again"
        );
        assert_eq!(core.bus_power_down_entries(), 1, "one entry, counted once");
        assert_eq!(core.system_failure_entries(), 1);
        assert!(
            frame_active(BusState::Rx, 0),
            "a frame on a healthy bus is active"
        );
        assert!(
            !frame_active(BusState::Idle, 0),
            "an idle bus is not mid-frame"
        );
    }
    mod collision_recovery {
        use super::*;
        use crate::fsm::{restart_gate_for, COLLISION_BREAK_TICKS};

        const RECESSIVE: u32 = 0b0010;
        const RELEASE_TO_EDGE_TICKS: u8 = 41;
        const RUN_LIMIT_TICKS: usize = 400;
        const INSIDE_T_RECOVER_TICKS: usize = 10;

        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum Edge {
            Low,
            High,
            None,
        }

        struct SharedBus {
            set: *mut u32,
            clr: *mut u32,
            input: *mut u32,
            we_drive_low: bool,
            other_low_ticks: u32,
            tick: usize,
        }

        impl SharedBus {
            unsafe fn step(&mut self, core: &PhyIsrCore) -> Edge {
                let other_low = self.other_low_ticks > 0;
                self.other_low_ticks = self.other_low_ticks.saturating_sub(1);
                // SAFETY: the three registers outlive the core and nothing else writes them.
                unsafe {
                    *self.input = if self.we_drive_low || other_low { 0 } else { RECESSIVE };
                    *self.set = 0;
                    *self.clr = 0;
                    core.tick();
                }
                self.tick += 1;
                // SAFETY: same registers.
                let (set, clr) = unsafe { (*self.set, *self.clr) };
                if set != 0 {
                    self.we_drive_low = true;
                    Edge::Low
                } else if clr != 0 {
                    self.we_drive_low = false;
                    Edge::High
                } else {
                    Edge::None
                }
            }

            unsafe fn until(&mut self, core: &PhyIsrCore, wanted: Edge) -> usize {
                for _ in 0..RUN_LIMIT_TICKS {
                    // SAFETY: see `step`.
                    if unsafe { self.step(core) } == wanted {
                        return self.tick;
                    }
                }
                panic!("no {wanted:?} edge within {RUN_LIMIT_TICKS} ticks");
            }
        }

        fn frame() -> [u8; HalfBitBuffer::DATA_LEN] {
            let mut data = [0; HalfBitBuffer::DATA_LEN];
            data[..2].copy_from_slice(&[0b1010_1010, 0b1010_1010]);
            data
        }

        fn restartable() -> TxGates {
            TxGates {
                min_idle_ticks: 0,
                restart_gate: restart_gate_for(RELEASE_TO_EDGE_TICKS),
            }
        }

        unsafe fn collide(bus: &mut SharedBus, core: &PhyIsrCore, other_break_ticks: u32) -> usize {
            // SAFETY: see `SharedBus::step`.
            unsafe { bus.until(core, Edge::Low) };
            // SAFETY: same.
            unsafe { bus.until(core, Edge::High) };
            bus.other_low_ticks = other_break_ticks;
            // SAFETY: same.
            let break_start = unsafe { bus.until(core, Edge::Low) };
            // SAFETY: same.
            let release = unsafe { bus.until(core, Edge::High) };
            assert_eq!(
                release - break_start,
                usize::from(COLLISION_BREAK_TICKS),
                "101 Table 25: the break lasts t_BREAK"
            );
            release
        }

        fn events(core: &PhyIsrCore) -> (u32, u32, u32) {
            let (mut complete, mut collision, mut voided) = (0, 0, 0);
            while let Some(event) = core.pop_session_event() {
                match event {
                    SessionEvent::TxComplete { .. } => complete += 1,
                    SessionEvent::TxCollision => collision += 1,
                    SessionEvent::TxVoided => voided += 1,
                    _ => {}
                }
            }
            (complete, collision, voided)
        }

        fn shared_bus(set: &mut u32, clr: &mut u32, input: &mut u32) -> SharedBus {
            SharedBus {
                set,
                clr,
                input,
                we_drive_low: false,
                other_low_ticks: 0,
                tick: 0,
            }
        }

        #[test]
        fn a_break_that_ends_on_an_idle_bus_restarts_the_frame_after_t_recover() {
            let (mut set, mut clr, mut input) = (0u32, 0u32, RECESSIVE);
            let mut bus = shared_bus(&mut set, &mut clr, &mut input);
            // SAFETY: the registers outlive the core; `bus` is the only writer.
            let core = test_core(unsafe { &mut *bus.set }, unsafe { &mut *bus.clr }, unsafe { &*bus.input });
            assert!(core.submit_tx(&frame(), 16, false, restartable()));

            // SAFETY: single-threaded test standing in for the ISR context.
            let release = unsafe { collide(&mut bus, &core, 4) };
            // SAFETY: same.
            let restart_edge = unsafe { bus.until(&core, Edge::Low) };

            assert_eq!(
                restart_edge - release,
                usize::from(RELEASE_TO_EDGE_TICKS),
                "101 §9.1.4: the restart's first edge is t_RECOVER after the release"
            );
            for _ in 0..RUN_LIMIT_TICKS {
                // SAFETY: same.
                unsafe { bus.step(&core) };
            }
            assert_eq!(events(&core), (1, 0, 0), "the restarted frame completes; no collision is reported");
            assert_eq!(core.collision_restarts(), 1);
        }

        fn line_watch_of_a_frame(latch_hears_us: bool, pulse_after_ticks: Option<usize>) -> (LineWatch, u32) {
            let (mut set, mut clr, mut input) = (0u32, 0u32, RECESSIVE);
            let (mut latched, mut forget) = (0u32, 0u32);
            let (latched, forget) = (&raw mut latched, &raw mut forget);
            let mut bus = shared_bus(&mut set, &mut clr, &mut input);
            // SAFETY: the five registers outlive the core; this function is their only other writer.
            let gpio = unsafe {
                RegisterGpio::new(bus.set, bus.clr, bus.input, 0b0001, RECESSIVE).with_edge_latch(latched, forget)
            };
            let core = PhyIsrCore::new(gpio);
            assert!(core.submit_tx(&frame(), 16, false, restartable()));
            let mut released_at = None;
            for tick in 0..RUN_LIMIT_TICKS {
                if released_at.zip(pulse_after_ticks).is_some_and(|(at, after)| tick == at + after) {
                    // SAFETY: see above.
                    unsafe { *latched = RECESSIVE };
                }
                // SAFETY: single-threaded test standing in for the ISR context.
                let edge = unsafe { bus.step(&core) };
                // SAFETY: see above.
                unsafe {
                    if core::mem::take(&mut *forget) != 0 {
                        *latched = 0;
                    }
                    if edge == Edge::Low && latch_hears_us {
                        *latched = RECESSIVE;
                    }
                }
                if edge == Edge::High && released_at.is_none() {
                    released_at = Some(tick);
                }
            }
            assert_eq!(events(&core), (1, 0, 0), "the frame went out whole in the end");
            let told = core.take_line_watch();
            assert_eq!(core.take_line_watch(), LineWatch { breaks_on_pulse: 0, echoes_missed: 0 }, "told once");
            (told, core.collision_restarts())
        }

        #[test]
        fn a_break_only_the_latch_asked_for_and_a_latch_that_is_deaf_are_told_apart() {
            let watch = |breaks_on_pulse, echoes_missed| LineWatch { breaks_on_pulse, echoes_missed };
            assert_eq!(line_watch_of_a_frame(true, None), (watch(0, 0), 0));
            assert_eq!(line_watch_of_a_frame(true, Some(2)), (watch(1, 0), 1));
            assert_eq!(line_watch_of_a_frame(false, None), (watch(0, 1), 0));
        }

        #[test]
        fn a_break_that_ends_on_a_held_bus_reports_the_collision() {
            let (mut set, mut clr, mut input) = (0u32, 0u32, RECESSIVE);
            let mut bus = shared_bus(&mut set, &mut clr, &mut input);
            // SAFETY: the registers outlive the core; `bus` is the only writer.
            let core = test_core(unsafe { &mut *bus.set }, unsafe { &mut *bus.clr }, unsafe { &*bus.input });
            assert!(core.submit_tx(&frame(), 16, false, restartable()));

            let longer_than_ours = u32::from(COLLISION_BREAK_TICKS) + 6;
            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { collide(&mut bus, &core, longer_than_ours) };
            for _ in 0..RUN_LIMIT_TICKS {
                // SAFETY: same.
                unsafe { bus.step(&core) };
            }
            assert_eq!(events(&core), (0, 1, 0), "the other break outlasted ours: normal avoidance");
            assert_eq!(core.collision_restarts(), 0);
        }

        #[test]
        fn a_frame_without_a_restart_gate_reports_its_collision() {
            let (mut set, mut clr, mut input) = (0u32, 0u32, RECESSIVE);
            let mut bus = shared_bus(&mut set, &mut clr, &mut input);
            // SAFETY: the registers outlive the core; `bus` is the only writer.
            let core = test_core(unsafe { &mut *bus.set }, unsafe { &mut *bus.clr }, unsafe { &*bus.input });
            assert!(core.submit_tx(&frame(), 16, false, TxGates::settle(0)));

            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { collide(&mut bus, &core, 4) };
            for _ in 0..RUN_LIMIT_TICKS {
                // SAFETY: same.
                unsafe { bus.step(&core) };
            }
            assert_eq!(
                events(&core),
                (0, 1, 0),
                "101 §9.3: a pair's second copy is not restarted alone; the task repeats the unit"
            );
        }

        #[test]
        fn a_restarted_frame_that_collides_again_reports_the_collision() {
            let (mut set, mut clr, mut input) = (0u32, 0u32, RECESSIVE);
            let mut bus = shared_bus(&mut set, &mut clr, &mut input);
            // SAFETY: the registers outlive the core; `bus` is the only writer.
            let core = test_core(unsafe { &mut *bus.set }, unsafe { &mut *bus.clr }, unsafe { &*bus.input });
            assert!(core.submit_tx(&frame(), 16, false, restartable()));

            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { collide(&mut bus, &core, 4) };
            // SAFETY: same.
            unsafe { collide(&mut bus, &core, 4) };
            for _ in 0..RUN_LIMIT_TICKS {
                // SAFETY: same.
                unsafe { bus.step(&core) };
            }
            assert_eq!(events(&core), (0, 1, 0), "one restart per frame; the second collision goes to the task");
            assert_eq!(core.collision_restarts(), 1);
        }

        #[test]
        fn a_foreign_frame_inside_t_recover_voids_the_restart() {
            let (mut set, mut clr, mut input) = (0u32, 0u32, RECESSIVE);
            let mut bus = shared_bus(&mut set, &mut clr, &mut input);
            // SAFETY: the registers outlive the core; `bus` is the only writer.
            let core = test_core(unsafe { &mut *bus.set }, unsafe { &mut *bus.clr }, unsafe { &*bus.input });
            assert!(core.submit_tx(&frame(), 16, false, restartable()));

            // SAFETY: single-threaded test standing in for the ISR context.
            unsafe { collide(&mut bus, &core, 4) };
            for _ in 0..INSIDE_T_RECOVER_TICKS {
                // SAFETY: same.
                unsafe { bus.step(&core) };
            }
            receive_foreign_frame(&core, bus.input, &SIXTEEN_BITS);
            for _ in 0..RUN_LIMIT_TICKS {
                // SAFETY: same.
                unsafe { bus.step(&core) };
            }
            assert_eq!(
                events(&core),
                (0, 0, 1),
                "another master restarted first: the frame is voided and the task repeats it"
            );
        }
    }

    const QACE_BROADCAST: [u8; 3] = [0xFF, 0xFE, 0x3D];
    const STATUS_BROADCAST: [u8; 3] = [0xFF, 0xFE, 0x30];

    fn frame24_bits(frame: [u8; 3]) -> Vec<bool> {
        let word = u32::from_be_bytes([0, frame[0], frame[1], frame[2]]);
        (0..24).rev().map(|bit| (word >> bit) & 1 != 0).collect()
    }

    fn qace_table() -> AnswerTableImage {
        let mut image = AnswerTableImage::SILENT;
        image.short_address = 7;
        for query in [QACE_BROADCAST, STATUS_BROADCAST] {
            let entry = dali2rust_platform::answer_table::AnswerEntry::by_lease(Some(0xFF), None);
            assert!(image.set_device_query(query[2], entry));
        }
        image
    }

    fn arm_table(core: &PhyIsrCore, accounts_for: u32) {
        core.publish_answer_table(&qace_table(), accounts_for);
        core.set_answer_lease_for_ms(core.wire_tick_counts().0, LEASE_TTL_MS);
    }

    fn drain_rx(core: &PhyIsrCore) -> Vec<RxCompletedEvent> {
        core::iter::from_fn(|| core.pop_rx()).collect()
    }

    #[test]
    fn the_interrupt_answers_a_query_from_the_table_and_hands_the_drain_its_decode() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        arm_table(&core, 0);

        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        assert_eq!(core.answer_table_counts().answered, 1);
        assert_eq!(core.answer_counts().sent, 1, "the staged answer goes out in its slot");
        let captured = drain_rx(&core);
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].sniff_seq, 1);
        let IsrDecode::Decoded(Some(decode)) = captured[0].isr_decode else {
            panic!("a 24-bit capture carries the interrupt's decode");
        };
        assert_eq!((decode.bit_len, &decode.data[..3]), (24, &QACE_BROADCAST[..]));
    }

    #[test]
    fn a_table_published_late_in_the_uptime_is_as_fresh_as_the_tick_it_was_published_at() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, usize::try_from(2 * TABLE_MAX_AGE_TICKS).expect("fits")) };
        arm_table(&core, 0);

        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: same.
        unsafe { tick_n(&core, 160) };

        assert_eq!(core.answer_table_counts().answered, 1);
        assert_eq!(core.answer_table_counts().behind, 0);
    }

    #[test]
    fn the_latest_capture_is_the_one_the_ring_hands_out_last() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        assert_eq!(core.latest_capture(), 0);
        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        receive_foreign_frame(&core, input_ptr, &EIGHT_BITS);
        let captured = drain_rx(&core);
        assert_eq!(captured.len(), 2);
        assert_eq!(core.latest_capture(), captured[1].sniff_seq);
    }

    #[test]
    fn a_sixteen_bit_capture_is_left_to_the_task_decoder() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        let captured = drain_rx(&core);
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].isr_decode, IsrDecode::NotDecoded);
        assert_eq!(captured[0].sniff_seq, 1);
    }

    #[test]
    fn a_thirty_two_bit_capture_is_left_to_the_task_decoder_and_answers_nothing() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        arm_table(&core, 0);

        let mut bits = frame24_bits(QACE_BROADCAST);
        bits.extend([false; 8]);
        receive_foreign_frame(&core, input_ptr, &bits);
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        let captured = drain_rx(&core);
        assert_eq!(captured.len(), 1);
        assert!(captured[0].sample_count >= FORWARD32_LENGTH_MIN_SAMPLES);
        assert_eq!(captured[0].isr_decode, IsrDecode::NotDecoded);
        assert_eq!(core.answer_table_counts(), AnswerTableCounts::default());
        assert_eq!(core.answer_counts().sent, 0);
    }

    // IEC 62386-101 Table 16
    const FASTEST_HALF_BITS_NS: [usize; 2] = [366_700, 380_000];
    const TYPICAL_TO_SLOWEST_HALF_BITS_NS: [usize; 5] = [400_000, 416_700, 433_300, 450_000, 466_700];
    const TICK_NS: usize = PHY_TICK_US as usize * 1_000;
    const PHASE_STEP_NS: usize = TICK_NS / 8;

    fn receive_at_speed(core: &PhyIsrCore, input_ptr: *mut u32, bits: &[bool], half_ns: usize, phase_ns: usize) {
        let halves: Vec<u32> = core::iter::once(&true)
            .chain(bits)
            .flat_map(|&bit| if bit { [0, 0b0010] } else { [0b0010, 0] })
            .collect();
        for at_ns in (phase_ns..halves.len() * half_ns).step_by(TICK_NS) {
            drive(core, input_ptr, halves[at_ns / half_ns], 1);
        }
        drive(core, input_ptr, 0b0010, 24);
    }

    struct Heard {
        capture: RxCompletedEvent,
        answered: bool,
    }

    impl Heard {
        fn decoded(&self) -> Option<(u8, [u8; 4])> {
            let IsrDecode::Decoded(Some(decode)) = self.capture.isr_decode else {
                return None;
            };
            Some((decode.bit_len, [decode.data[0], decode.data[1], decode.data[2], decode.data[3]]))
        }
    }

    fn heard_at_speed(bits: &[bool], half_ns: usize, phase_ns: usize) -> Heard {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        arm_table(&core, 0);
        receive_at_speed(&core, input_ptr, bits, half_ns, phase_ns);
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };
        let mut captured = drain_rx(&core);
        assert_eq!(captured.len(), 1, "half {half_ns} ns, phase {phase_ns} ns");
        let answered = core.answer_table_counts().answered == 1;
        assert_eq!(core.answer_counts().sent, u32::from(answered));
        Heard { capture: captured.remove(0), answered }
    }

    fn heard_at_speeds(speeds: &[usize], bits: &[bool]) -> Vec<Heard> {
        speeds
            .iter()
            .flat_map(|&half_ns| (0..TICK_NS).step_by(PHASE_STEP_NS).map(move |phase_ns| (half_ns, phase_ns)))
            .map(|(half_ns, phase_ns)| heard_at_speed(bits, half_ns, phase_ns))
            .collect()
    }

    #[test]
    fn a_query_is_answered_from_the_typical_speed_to_the_slowest_at_every_sampling_phase() {
        let mut longest = 0;
        for query in [QACE_BROADCAST, STATUS_BROADCAST] {
            for heard in heard_at_speeds(&TYPICAL_TO_SLOWEST_HALF_BITS_NS, &frame24_bits(query)) {
                longest = longest.max(heard.capture.sample_count);
                assert!(heard.answered, "{query:02X?} in {} samples", heard.capture.sample_count);
            }
        }
        assert_eq!(longest + 1, FORWARD32_LENGTH_MIN_SAMPLES, "the band ends with the slowest 24-bit frame");
    }

    #[test]
    fn a_query_at_the_fastest_speed_is_answered_wherever_it_decodes() {
        for query in [QACE_BROADCAST, STATUS_BROADCAST] {
            let heard = heard_at_speeds(&FASTEST_HALF_BITS_NS, &frame24_bits(query));
            assert!(heard.iter().any(|heard| heard.answered));
            for heard in heard {
                let read = heard.decoded().is_some_and(|(bits, data)| bits == 24 && data[..3] == query);
                assert_eq!(heard.answered, read, "{:?}", heard.decoded());
            }
        }
    }

    #[test]
    fn a_thirty_two_bit_frame_that_opens_with_a_query_is_never_answered_even_as_short_as_a_24_bit_one() {
        let speeds = [&FASTEST_HALF_BITS_NS[..], &TYPICAL_TO_SLOWEST_HALF_BITS_NS].concat();
        let mut decoded_by_the_interrupt = 0;
        for (query, last) in [QACE_BROADCAST, STATUS_BROADCAST].into_iter().flat_map(|query| (0..=u8::MAX).map(move |last| (query, last))) {
            let mut bits = frame24_bits(query);
            bits.extend((0..8).rev().map(|bit| (last >> bit) & 1 != 0));
            for heard in heard_at_speeds(&speeds, &bits) {
                assert!(!heard.answered, "{query:02X?} {last:02X} in {} samples", heard.capture.sample_count);
                let routed = is_forward24_length(heard.capture.sample_count);
                assert_eq!(routed, heard.capture.isr_decode != IsrDecode::NotDecoded);
                decoded_by_the_interrupt += usize::from(heard.decoded().is_some());
            }
        }
        assert!(decoded_by_the_interrupt > 0, "the fastest 32-bit frame is as short as the slowest 24-bit one");
    }

    #[test]
    fn a_table_that_missed_the_previous_capture_answers_nothing() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        arm_table(&core, 0);

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        assert_eq!(core.answer_table_counts().behind, 1);
        assert_eq!(core.answer_table_counts().answered, 0);
        assert_eq!(core.answer_counts().sent, 0, "the drain never answers in its place");
    }

    #[test]
    fn our_own_frame_between_two_foreign_ones_leaves_the_table_current() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        let consumed = drain_rx(&core);
        arm_table(&core, consumed[0].sniff_seq);
        assert!(core.submit_tx(&test_forward_frame(), 16, false, TxGates::settle(0)));
        // SAFETY: single-threaded test standing in for the ISR context.
        assert!(unsafe { transmitted_within(&core, 200) }, "our frame must go out");
        assert!(drain_rx(&core).is_empty(), "our own frame never reaches the sniffer ring");

        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        assert_eq!(core.answer_table_counts().answered, 1);
        assert_eq!(core.answer_counts().sent, 1);
    }

    #[test]
    fn our_own_query_is_never_answered_from_our_own_table() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        arm_table(&core, 0);

        let word = u32::from_be_bytes([0, QACE_BROADCAST[0], QACE_BROADCAST[1], QACE_BROADCAST[2]]);
        let hb = HalfBitBuffer::encode(word, 24);
        assert!(core.submit_tx(&hb.data, hb.length, false, TxGates::settle(0)));
        // SAFETY: single-threaded test standing in for the ISR context.
        assert!(unsafe { transmitted_within(&core, 400) }, "our query must go out");
        // SAFETY: same.
        unsafe { tick_n(&core, 160) };

        assert_eq!(core.answer_table_counts(), AnswerTableCounts::default());
        assert_eq!(core.answer_counts().sent, 0);
        assert!(drain_rx(&core).is_empty());
    }

    #[test]
    fn a_capture_lost_to_a_full_ring_leaves_the_table_behind() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });

        for _ in 0..=RX_RING_CAP {
            receive_foreign_frame(&core, input_ptr, &SIXTEEN_BITS);
        }
        let consumed = drain_rx(&core);
        assert!(core.take_sniff_dropped() >= 1, "the ring must have overflowed");
        arm_table(&core, consumed.last().expect("captures were consumed").sniff_seq);

        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        assert_eq!(core.answer_table_counts().behind, 1);
        assert_eq!(core.answer_counts().sent, 0);
    }

    #[test]
    fn a_capture_completing_mid_decode_hands_the_held_one_on_undecoded_and_in_order() {
        let (mut set, mut clr) = (0u32, 0u32);
        let input = 0b0010u32;
        let core = test_core(&mut set, &mut clr, &input);
        let forward24 = RxCompletedEvent {
            sample_count: FORWARD24_LENGTH_MIN_SAMPLES,
            ..RxCompletedEvent::new()
        };
        let short = RxCompletedEvent { sample_count: 2, ..RxCompletedEvent::new() };
        // SAFETY: single-threaded test standing in for `tick`, the held capture's owner.
        unsafe {
            core.push_sniffer_capture(forward24);
            core.push_sniffer_capture(short);
        }

        assert_eq!(core.answer_table_counts().decode_overrun, 1);
        let seen: Vec<_> = drain_rx(&core)
            .iter()
            .map(|ev| (ev.sniff_seq, ev.isr_decode))
            .collect();
        assert_eq!(seen, [(1, IsrDecode::NotDecoded), (2, IsrDecode::NotDecoded)]);
    }

    #[test]
    fn a_lapsed_lease_silences_an_answer_given_only_while_it_lives() {
        let (mut set, mut clr) = (0u32, 0u32);
        let mut input = 0b0010u32;
        let input_ptr = std::ptr::addr_of_mut!(input);
        // SAFETY: `input` outlives the core; all writes below use `input_ptr`.
        let core = test_core(&mut set, &mut clr, unsafe { &*input_ptr });
        core.publish_answer_table(&qace_table(), 0);
        core.set_answer_lease_for_ms(core.wire_tick_counts().0, 0);

        receive_foreign_frame(&core, input_ptr, &frame24_bits(QACE_BROADCAST));
        // SAFETY: single-threaded test standing in for the ISR context.
        unsafe { tick_n(&core, 160) };

        let lapsed = AnswerTableCounts { lease_lapsed: 1, ..AnswerTableCounts::default() };
        assert_eq!(core.answer_table_counts(), lapsed);
        assert_eq!(core.answer_counts().sent, 0);
    }
}
