use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dali2rust_adapters::dali::transport::wire_session::{SessionFault, SessionHost, SnifferTask, WireSession};
use dali2rust_dali_phy::isr::BUS_FAILURE_POWER_DOWN;
use dali2rust_dali_phy::{PhyIsrCore, RegisterGpio, PHY_TICK_US};
use dali2rust_dali_runtime::DaliController;
use dali2rust_domain::dali::controller::WireHold;
use dali2rust_domain::dali::frame::HoldCause;
use dali2rust_platform::arbitration::{AnswerInputs, LEASE_TTL_MS};
use dali2rust_platform::bus_unit::{BusUnitIdentity, BusUnitNvm, BusUnitSnapshot};
use dali2rust_platform::clock::Clock;
use dali2rust_platform::dali::{
    DaliTransport, DaliWireCounters, Frame24Error, Frame32Error, ObservedItem, PhySnifferCounters, TransferOutcome,
};

use crate::actor::{draw, Actor, Berth, Stage};
use crate::line::Meant;

const LINE_BIT: u32 = 1;
const TASK_TICK_US: u64 = 1_000;
const SNIFFER_POLL_US: u64 = 11_000;
const NANOS: u64 = 1_000;
const OBSERVED_DEPTH: usize = 64;
const MILLION: i64 = 1_000_000;
const PHASE_STEP: u32 = 0x9E37_79B9;
const MEANT_16: u8 = 16;
const MEANT_24: u8 = 24;
const MEANT_32: u8 = 32;

pub type Controller = DaliController<SessionTransport>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exchange {
    pub from: u64,
    pub until: u64,
    pub meant: Meant,
    pub min_idle_us: u32,
    pub outcome: Option<TransferOutcome>,
}

#[derive(Debug, Clone, Copy)]
pub struct MasterSetup {
    pub seed: u32,
    pub clock_ppm: i64,
    pub task_delay_us: u64,
    pub bus_unit: Option<BusUnitNvm>,
    pub boot_listen_ms: u32,
    pub poll: Poll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Poll {
    ParksToNextTick,
    SleepsAFullTick,
}

impl Default for MasterSetup {
    fn default() -> Self {
        Self { seed: 1, clock_ppm: 0, task_delay_us: 200, bus_unit: None, boot_listen_ms: 0, poll: Poll::ParksToNextTick }
    }
}

#[derive(Debug, Default)]
struct Quiet(AtomicBool);

// IEC 62386-103 §9.9.3
impl WireHold for Quiet {
    fn held(&self) -> Option<HoldCause> {
        self.0.load(Ordering::Relaxed).then_some(HoldCause::Quiescent)
    }
}

#[derive(Debug, Default)]
struct Pins {
    pull: AtomicU32,
    release: AtomicU32,
    line: AtomicU32,
    fell: AtomicU32,
    forget: AtomicU32,
}

impl Pins {
    fn gpio(&self) -> RegisterGpio {
        // SAFETY: the five words live in the `Arc` the master holds for as long as the session does.
        unsafe {
            RegisterGpio::new(self.pull.as_ptr(), self.release.as_ptr(), self.line.as_ptr(), LINE_BIT, LINE_BIT)
                .with_edge_latch(self.fell.as_ptr(), self.forget.as_ptr())
        }
    }
}

impl Pins {
    fn see(&self, high: bool) {
        if !high {
            self.fell.store(LINE_BIT, Ordering::Relaxed);
        }
        self.line.store(u32::from(high), Ordering::Relaxed);
    }

    fn forget_the_edge_if_told(&self) {
        if self.forget.swap(0, Ordering::Relaxed) != 0 {
            self.fell.store(0, Ordering::Relaxed);
        }
    }
}

pub struct SimHost {
    berth: Arc<Berth>,
    frame_active: Arc<AtomicBool>,
    task_delay_us: u64,
    poll: Poll,
}

impl SimHost {
    fn park(&self, ticks: u64) {
        let tick = self.berth.now() / TASK_TICK_US;
        let delay = u64::from(draw()) % (self.task_delay_us + 1);
        self.berth.sleep_until((tick + ticks) * TASK_TICK_US + delay);
    }

    fn sleep(&self, at_least: Duration) {
        let until = self.berth.now() + at_least.as_micros() as u64;
        if at_least.as_micros() < u128::from(TASK_TICK_US) {
            self.berth.sleep_until(until);
            return;
        }
        while self.berth.now() < until {
            self.park((until - self.berth.now()).div_ceil(TASK_TICK_US));
        }
    }
}

impl SessionHost for SimHost {
    const TICK_MS: u32 = 1;

    fn entropy() -> u32 {
        draw()
    }

    fn now(&self) -> Duration {
        Duration::from_micros(self.berth.now())
    }

    fn sleep(&self, step: Duration) {
        Self::sleep(self, step);
    }

    fn park_to_next_tick(&self) {
        match self.poll {
            Poll::ParksToNextTick => self.park(1),
            Poll::SleepsAFullTick => Self::sleep(self, Duration::from_micros(TASK_TICK_US)),
        }
    }

    fn frame_active(&self) -> bool {
        self.frame_active.load(Ordering::Relaxed)
    }

    fn observation_ms(&self) -> u32 {
        (self.berth.now() / TASK_TICK_US) as u32
    }

    fn lease_ms(&self) -> u32 {
        self.observation_ms()
    }

    fn unix_ms(&self) -> u64 {
        self.berth.now() / TASK_TICK_US
    }
}

impl Clock for SimHost {
    fn monotonic_ms(&self) -> u64 {
        self.berth.now() / TASK_TICK_US
    }

    fn sleep(&self, step: Duration) {
        Self::sleep(self, step);
    }
}

struct SharedLine {
    pins: Arc<Pins>,
    session: WireSession<SimHost>,
}

// SAFETY: the raw pointers inside lead into `pins` of the same block; the actor's turns keep the two sides apart.
unsafe impl Send for SharedLine {}
// SAFETY: as above; the interrupt side runs only between the actor's turns.
unsafe impl Sync for SharedLine {}

pub struct SessionTransport {
    line: Arc<SharedLine>,
    berth: Arc<Berth>,
    exchanges: Arc<Mutex<Vec<Exchange>>>,
}

impl SessionTransport {
    fn logged(
        &self,
        meant: Meant,
        min_idle_us: u32,
        send: impl FnOnce(&WireSession<SimHost>) -> Result<TransferOutcome, SessionFault>,
    ) -> Result<TransferOutcome, SessionFault> {
        let from = self.berth.now();
        let open = Exchange { from, until: u64::MAX, meant, min_idle_us, outcome: None };
        locked(&self.exchanges).push(open);
        let sent = send(&self.line.session);
        let closed = Exchange { until: self.berth.now(), outcome: sent.ok(), ..open };
        *locked(&self.exchanges).last_mut().expect("the exchange was opened above") = closed;
        sent
    }
}

impl DaliTransport for SessionTransport {
    type Error = SessionFault;

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        self.logged((u32::from(frame), MEANT_16), min_idle_us, |line| {
            line.exchange_forward16(frame, expects_backward, min_idle_us)
        })
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        let [first, second, third] = frame;
        let meant = (u32::from_be_bytes([0, first, second, third]), MEANT_24);
        self.logged(meant, min_idle_us, |line| line.exchange_forward24(frame, expects_backward, min_idle_us))
            .map_err(Frame24Error::Transport)
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn exchange_frame32_with_settle(
        &mut self,
        frame: [u8; 4],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame32Error<Self::Error>> {
        let meant = (u32::from_be_bytes(frame), MEANT_32);
        self.logged(meant, min_idle_us, |line| line.exchange_forward32(frame, expects_backward, min_idle_us))
            .map_err(Frame32Error::Transport)
    }

    fn supports_frame32(&self) -> bool {
        true
    }

    fn foreign_activity(&self) -> u32 {
        self.line.session.foreign_activity()
    }

    fn last_tx_settle_ticks(&self) -> Option<u16> {
        self.line.session.last_tx_settle_ticks()
    }

    fn captures_between_last_two_tx(&self) -> Option<u32> {
        Some(self.line.session.captures_between_last_two_tx())
    }

    fn forward_captures_between_last_two_tx(&self) -> Option<u32> {
        Some(self.line.session.forward_captures_between_last_two_tx())
    }

    fn honours_settle(&self) -> bool {
        true
    }

    fn entropy(&self) -> Option<u32> {
        Some(draw())
    }
}

fn locked<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Parts {
    actor: Actor<Controller>,
    berth: Arc<Berth>,
    frame_active: Arc<AtomicBool>,
    exchanges: Arc<Mutex<Vec<Exchange>>>,
}

pub struct Master {
    wiring: Wiring,
    parts: Parts,
    sniffer: SnifferTask,
    pub observed: Vec<ObservedItem>,
    unit: Option<BusUnitSnapshot>,
    quiet: Arc<Quiet>,
    active_ticks: u32,
    tick_ns: u64,
    next_tick_ns: u64,
    sniff_at: u64,
    edges: VecDeque<(u64, bool)>,
    drives: bool,
}

impl std::fmt::Debug for Master {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Master").field("exchanges", &locked(&self.parts.exchanges).len()).finish_non_exhaustive()
    }
}

const IDENTITY: BusUnitIdentity =
    BusUnitIdentity { firmware_version: [1, 0], hardware_version: [1, 0], identification_number: [0; 8] };

struct Wiring {
    line: Arc<SharedLine>,
    observed_rx: Receiver<ObservedItem>,
    counters: Arc<DaliWireCounters>,
    captures: Arc<PhySnifferCounters>,
    inputs: Arc<AnswerInputs>,
}

fn wire(host: SimHost, high: bool, answers: bool) -> Wiring {
    let pins = Arc::new(Pins::default());
    pins.line.store(u32::from(high), Ordering::Relaxed);
    let session = WireSession::new(pins.gpio(), host);
    let (observed_tx, observed_rx) = sync_channel(OBSERVED_DEPTH);
    let (counters, captures, inputs) = (Arc::default(), Arc::default(), Arc::default());
    let _ = session.observed_tx.set(observed_tx);
    let _ = session.wire_counters.set(Arc::clone(&counters));
    let _ = session.sniffer_counters.set(Arc::clone(&captures));
    if answers {
        let _ = session.answer_inputs.set(Arc::clone(&inputs));
        let _ = session.bus_unit_identity.set(IDENTITY);
    }
    Wiring { line: Arc::new(SharedLine { pins, session }), observed_rx, counters, captures, inputs }
}

const fn tick_ns(clock_ppm: i64) -> u64 {
    (PHY_TICK_US as i64 * NANOS as i64 * (MILLION + clock_ppm) / MILLION) as u64
}

fn on_stage(stage: Stage, seed: u32, transport: SessionTransport, clock: SimHost, wiring: &Wiring) -> Actor<Controller> {
    let counters = Arc::clone(&wiring.counters);
    stage.open(seed, move || {
        let mut controller = DaliController::new(Arc::new(Mutex::new(transport)), Box::new(clock));
        controller.set_wire_counters(counters);
        controller
    })
}

impl Master {
    #[must_use]
    pub fn new(now: u64, high: bool, setup: MasterSetup) -> Self {
        let stage = Stage::new(now);
        let (berth, frame_active) = (stage.berth(), Arc::<AtomicBool>::default());
        let host = || SimHost {
            berth: Arc::clone(&berth),
            frame_active: Arc::clone(&frame_active),
            task_delay_us: setup.task_delay_us,
            poll: setup.poll,
        };
        let wiring = wire(host(), high, setup.bus_unit.is_some());
        let exchanges = Arc::<Mutex<Vec<Exchange>>>::default();
        let (line, log) = (Arc::clone(&wiring.line), Arc::clone(&exchanges));
        let transport = SessionTransport { line, berth: Arc::clone(&berth), exchanges: log };
        let actor = on_stage(stage, setup.seed, transport, host(), &wiring);
        Self::assembled(now, setup, wiring, Parts { actor, berth, frame_active, exchanges })
    }

    fn assembled(now: u64, setup: MasterSetup, wiring: Wiring, parts: Parts) -> Self {
        let tick_ns = tick_ns(setup.clock_ppm);
        let phase_ns = u64::from(setup.seed.wrapping_mul(PHASE_STEP)) % tick_ns;
        Self {
            wiring,
            parts,
            sniffer: SnifferTask::default(),
            observed: Vec::new(),
            unit: setup.bus_unit.map(|nvm| first_snapshot(nvm, setup.boot_listen_ms)),
            quiet: Arc::default(),
            active_ticks: 0,
            tick_ns,
            next_tick_ns: now * NANOS + phase_ns,
            sniff_at: now + SNIFFER_POLL_US,
            edges: VecDeque::new(),
            drives: false,
        }
    }

    #[must_use]
    pub fn counters(&self) -> &DaliWireCounters {
        &self.wiring.counters
    }

    #[must_use]
    pub fn captures(&self) -> &PhySnifferCounters {
        &self.wiring.captures
    }

    pub fn start(&mut self, now: u64, job: impl FnOnce(&mut Controller) + Send + 'static) {
        self.parts.actor.start(now, Box::new(job));
    }

    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.parts.actor.wake().is_some()
    }

    #[must_use]
    pub fn exchanges(&self) -> Vec<Exchange> {
        locked(&self.parts.exchanges).clone()
    }

    #[must_use]
    pub fn meant_at(&self, start: u64) -> Option<Meant> {
        let exchanges = locked(&self.parts.exchanges);
        let mut recent = exchanges.iter().rev();
        recent.find(|exchange| exchange.from <= start && start <= exchange.until).map(|exchange| exchange.meant)
    }

    #[must_use]
    pub fn berth(&self) -> Arc<Berth> {
        Arc::clone(&self.parts.berth)
    }

    #[must_use]
    pub fn isr(&self) -> &PhyIsrCore {
        &self.wiring.line.session.isr
    }

    pub fn edge(&mut self, at: u64, high: bool) {
        self.edges.push_back((at, high));
    }

    pub fn stall_sniffer_until(&mut self, at: u64) {
        self.sniff_at = at;
    }

    #[must_use]
    pub fn next(&self) -> u64 {
        let tick = self.next_tick_ns.div_ceil(NANOS);
        tick.min(self.sniff_at).min(self.parts.actor.wake().unwrap_or(u64::MAX))
    }

    pub fn advance(&mut self, now: u64) -> bool {
        self.parts.berth.set_now(now);
        while self.next_tick_ns.div_ceil(NANOS) <= now {
            self.tick(now);
        }
        if now >= self.sniff_at {
            self.sniff(now);
        }
        self.parts.actor.advance(now);
        self.drives
    }

    fn tick(&mut self, now: u64) {
        self.next_tick_ns += self.tick_ns;
        while self.edges.front().is_some_and(|&(at, _)| at <= now) {
            let (_, high) = self.edges.pop_front().expect("an edge was just seen");
            self.wiring.line.pins.see(high);
        }
        let isr = &self.wiring.line.session.isr;
        // SAFETY: the bus is the only caller, one tick at a time, as the timer is on the board.
        unsafe { isr.tick() };
        self.wiring.line.pins.forget_the_edge_if_told();
        let (pull, release) =
            (self.wiring.line.pins.pull.swap(0, Ordering::Relaxed), self.wiring.line.pins.release.swap(0, Ordering::Relaxed));
        if pull != 0 || release != 0 {
            self.drives = pull != 0;
        }
        let active_ticks = isr.wire_tick_counts().1;
        let busy = active_ticks != self.active_ticks && isr.bus_failure_flags() & BUS_FAILURE_POWER_DOWN == 0;
        self.active_ticks = active_ticks;
        self.parts.frame_active.store(busy, Ordering::Relaxed);
    }

    fn sniff(&mut self, now: u64) {
        self.sniff_at = now + SNIFFER_POLL_US;
        if let Some(unit) = self.unit {
            self.wiring.inputs.publish_bus_unit(unit);
            self.wiring.inputs.extend_lease((now / TASK_TICK_US) as u32, LEASE_TTL_MS);
        }
        self.wiring.line.session.mirror_isr_state(&mut self.sniffer);
        self.wiring.line.session.drain_captures(&mut self.sniffer);
        while let Ok(item) = self.wiring.observed_rx.try_recv() {
            self.adopt(item);
            self.observed.push(item);
        }
    }

    fn adopt(&mut self, item: ObservedItem) {
        let Some(unit) = self.unit.as_mut() else {
            return;
        };
        match item {
            ObservedItem::BusUnit(evidence) => {
                unit.nvm = evidence.observed;
                unit.revision += 1;
                unit.acknowledged_wire_sequence = evidence.wire_sequence;
            }
            ObservedItem::BusUnitQuiescence(report) => {
                unit.acknowledged_quiescence = report.sequence;
                self.quiet.0.store(report.remaining_ms.is_some(), Ordering::Relaxed);
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn hold(&self) -> Arc<dyn WireHold> {
        Arc::clone(&self.quiet) as Arc<dyn WireHold>
    }

    pub fn take_role(&mut self, active: bool) {
        if let Some(unit) = self.unit.as_mut() {
            unit.nvm.application_active = active;
            unit.revision += 1;
        }
    }

    #[must_use]
    pub fn unit(&self) -> Option<BusUnitNvm> {
        self.unit.map(|unit| unit.nvm)
    }
}

const fn first_snapshot(nvm: BusUnitNvm, boot_listen_ms: u32) -> BusUnitSnapshot {
    BusUnitSnapshot {
        nvm,
        revision: 1,
        acknowledged_wire_sequence: 0,
        acknowledged_quiescence: 0,
        acknowledged_identification: 0,
        boot_listen_ms,
    }
}
