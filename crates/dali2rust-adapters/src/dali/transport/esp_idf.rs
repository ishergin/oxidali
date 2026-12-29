use core::ptr;
use core::time::Duration;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Arc;

use esp_idf_svc::hal::gpio::{Input, InterruptType, Output, PinDriver, Pull};
use esp_idf_svc::sys::EspError;
use esp_idf_svc::sys::{
    esp_intr_free, esp_random, gptimer_alarm_cb_t, gptimer_config_t,
    gptimer_count_direction_t_GPTIMER_COUNT_UP, gptimer_del_timer, gptimer_disable, gptimer_enable,
    gptimer_event_callbacks_t, gptimer_handle_t, gptimer_new_timer,
    gptimer_register_event_callbacks, gptimer_start, gptimer_stop, heap_caps_aligned_alloc,
    intr_handle_t, soc_periph_gptimer_clk_src_t_GPTIMER_CLK_SRC_DEFAULT, GPIO_IN1_REG, GPIO_IN_REG,
    GPIO_OUT1_W1TC_REG, GPIO_OUT1_W1TS_REG, GPIO_OUT_W1TC_REG, GPIO_OUT_W1TS_REG, GPIO_STATUS1_REG,
    GPIO_STATUS1_W1TC_REG, GPIO_STATUS_REG, GPIO_STATUS_W1TC_REG, MALLOC_CAP_8BIT, MALLOC_CAP_INTERNAL,
};

use super::line_release;
use super::phy_interrupt::{self, PhyIsrLevel};
use dali2rust_dali_phy::timer_alarm::PhyAlarmIsr;

use dali2rust_platform::dali::{DaliTransport, Frame24Error, Frame32Error, TransferOutcome};

use dali2rust_dali_phy::{
    dali_phy_alarm_isr, PhyIsrCore, RegisterGpio, PHY_TICK_US, RX_RING_CAP, TABLE_MAX_AGE_TICKS, TX_HALF_BIT_TICKS,
};

use super::sniffer_diagnostics::gap_to_u32;
use super::wire_session::{SessionFault, SessionHost, SnifferTask, WireSession};
use super::{LATE_REPORT_BYTES, MICROS_PER_MILLI};

pub fn isr_core_id() -> Option<u32> {
    dali2rust_dali_phy::isr_core_id()
}

const TIMER_RES_HZ: u32 = 1_000_000;
const TIMER_ALARM_TICKS: u64 = PHY_TICK_US as u64;
const TX_HALF_BIT_MIN_US: u32 = 400;
const TX_HALF_BIT_MAX_US: u32 = 433;
const TX_DOUBLE_HALF_BIT_MIN_US: u32 = 800;
const TX_DOUBLE_HALF_BIT_MAX_US: u32 = 866;
const TX_HALF_BIT_US: u32 = PHY_TICK_US * TX_HALF_BIT_TICKS;
const TX_DOUBLE_HALF_BIT_US: u32 = TX_HALF_BIT_US * 2;

const SNIFFER_POLL_MS: u32 = 10;

unsafe extern "C" {
    static pxCurrentTCBs: [*mut core::ffi::c_void; 2];
    static port_uxInterruptNesting: [u32; 2];
}

/// # Safety
/// `isr` must be the transport's core and the GPTimer must not be running.
unsafe fn arm_late_tick_probe(isr: &PhyIsrCore) {
    // SAFETY: the kernel's and the port's per-core tables are process-lifetime globals, used only as addresses.
    unsafe {
        isr.install_tick_probe(
            esp_idf_svc::sys::esp_timer_get_time,
            core::ptr::addr_of!(pxCurrentTCBs[0]).cast::<usize>(),
            core::ptr::addr_of!(pxCurrentTCBs[1]).cast::<usize>(),
            core::ptr::addr_of!(port_uxInterruptNesting[0]),
            core::ptr::addr_of!(port_uxInterruptNesting[1]),
        );
    }
    log::info!("DALI ISR late-tick probe armed (esp_timer clock, per-core task + nesting slots)");
}


fn out_regs(pin: u8) -> (*mut u32, *mut u32, u32) {
    if pin < 32 {
        (
            GPIO_OUT_W1TS_REG as *mut u32,
            GPIO_OUT_W1TC_REG as *mut u32,
            1u32 << pin,
        )
    } else {
        (
            GPIO_OUT1_W1TS_REG as *mut u32,
            GPIO_OUT1_W1TC_REG as *mut u32,
            1u32 << (pin - 32),
        )
    }
}

fn edge_regs(pin: u8) -> (*const u32, *mut u32) {
    if pin < 32 {
        (GPIO_STATUS_REG as *const u32, GPIO_STATUS_W1TC_REG as *mut u32)
    } else {
        (GPIO_STATUS1_REG as *const u32, GPIO_STATUS1_W1TC_REG as *mut u32)
    }
}

fn in_reg(pin: u8) -> (*const u32, u32) {
    if pin < 32 {
        (GPIO_IN_REG as *const u32, 1u32 << pin)
    } else {
        (GPIO_IN1_REG as *const u32, 1u32 << (pin - 32))
    }
}

struct TransportInner {
    line: WireSession<EspHost>,
    timer: gptimer_handle_t,
    intr: AtomicPtr<esp_idf_svc::sys::intr_handle_data_t>,
    alarm_isr: PhyAlarmIsr,
    _tx_pin: PinDriver<'static, Output>,
    _rx_pin: PinDriver<'static, Input>,
}

#[derive(Clone, Copy)]
struct Inner(*mut TransportInner);

impl Inner {
    /// # Safety
    /// `raw` is fully built, every plain field written, and is freed only after the last `get` on any copy.
    unsafe fn new(raw: *mut TransportInner) -> Self {
        Self(raw)
    }

    fn get(&self) -> &TransportInner {
        // SAFETY: `new`'s contract; after it the block changes only in atomics, `OnceLock`s, the own-frame mutex and ISR cells.
        unsafe { &*self.0 }
    }

    fn line(&self) -> &WireSession<EspHost> {
        &self.get().line
    }
}

fn new_phy_timer(level: PhyIsrLevel) -> Result<gptimer_handle_t, EspError> {
    // SAFETY: plain FFI construction; `zeroed` gives the driver's documented defaults for `flags`.
    unsafe {
        let mut cfg: gptimer_config_t = core::mem::zeroed();
        cfg.clk_src = soc_periph_gptimer_clk_src_t_GPTIMER_CLK_SRC_DEFAULT;
        cfg.direction = gptimer_count_direction_t_GPTIMER_COUNT_UP;
        cfg.intr_priority = level.driver_priority();
        cfg.resolution_hz = TIMER_RES_HZ;
        let mut handle: gptimer_handle_t = ptr::null_mut();
        EspError::convert(gptimer_new_timer(&cfg, &mut handle))?;
        Ok(handle)
    }
}

/// # Safety
/// As [`start_phy_timer_driver`]; on the raw path also `phy_interrupt::start_raw`.
unsafe fn start_phy_timer(
    inner: *mut TransportInner,
    level: PhyIsrLevel,
) -> Result<intr_handle_t, EspIdfDaliError> {
    if level == PhyIsrLevel::Driver3 {
        // SAFETY: the caller's contract.
        unsafe { start_phy_timer_driver(inner)? };
        return Ok(ptr::null_mut());
    }
    // SAFETY: the caller's contract; `alarm_isr` shares `isr`'s internal-RAM block and outlives the interrupt.
    unsafe {
        let arg = core::ptr::addr_of_mut!((*inner).alarm_isr).cast();
        phy_interrupt::start_raw((*inner).timer, arg, &(*inner).line.isr, level, TIMER_ALARM_TICKS)
    }
}

/// # Safety
/// `inner` is live, outlives the timer, and the consumers of its rings are already running.
unsafe fn start_phy_timer_driver(inner: *mut TransportInner) -> Result<(), EspError> {
    const _: () = assert!(
        core::mem::size_of::<gptimer_handle_t>() == core::mem::size_of::<*mut core::ffi::c_void>()
    );
    // SAFETY: fn-pointer cast between `extern "C"` signatures asserted ABI-identical above.
    let on_alarm: gptimer_alarm_cb_t = Some(core::mem::transmute::<
        unsafe extern "C" fn(
            *mut core::ffi::c_void,
            *const core::ffi::c_void,
            *mut core::ffi::c_void,
        ) -> bool,
        unsafe extern "C" fn(
            gptimer_handle_t,
            *const esp_idf_svc::sys::gptimer_alarm_event_data_t,
            *mut core::ffi::c_void,
        ) -> bool,
    >(dali_phy_alarm_isr));
    let cbs = gptimer_event_callbacks_t { on_alarm };
    EspError::convert(gptimer_register_event_callbacks(
        (*inner).timer,
        &cbs,
        core::ptr::addr_of!((*inner).line.isr) as *mut core::ffi::c_void,
    ))?;
    phy_interrupt::set_phy_alarm((*inner).timer, TIMER_ALARM_TICKS)?;
    EspError::convert(gptimer_enable((*inner).timer))?;
    EspError::convert(gptimer_start((*inner).timer))?;
    log::info!("DALI PHY interrupt: level 3, gptimer driver handler");
    Ok(())
}

struct EspHost;

impl SessionHost for EspHost {
    const TICK_MS: u32 = TICK_MS;

    fn entropy() -> u32 {
        // SAFETY: `esp_random` reads the hardware RNG register and has no preconditions.
        unsafe { esp_random() }
    }

    fn now(&self) -> Duration {
        // SAFETY: `esp_timer_get_time` reads the system timer and has no preconditions.
        Duration::from_micros(unsafe { esp_idf_svc::sys::esp_timer_get_time() }.unsigned_abs())
    }

    fn sleep(&self, at_least: Duration) {
        // sleep-ok: the frame's own time on the wire, decided by its caller
        std::thread::sleep(at_least);
    }

    fn park_to_next_tick(&self) {
        // SAFETY: only tasks run the session, and `vTaskDelay` needs nothing else.
        unsafe { esp_idf_svc::sys::vTaskDelay(1) };
    }

    fn frame_active(&self) -> bool {
        dali2rust_platform::dali::PHY_FRAME_ACTIVE.load(Ordering::Relaxed)
    }

    fn observation_ms(&self) -> u32 {
        dali2rust_bsp::monotonic_clock::observation_stamp_ms()
    }

    fn lease_ms(&self) -> u32 {
        dali2rust_platform::liveness::monotonic_ms()
    }

    fn unix_ms(&self) -> u64 {
        dali2rust_bsp::unix_clock::unix_wall_clock_millis()
    }
}

pub struct EspIdfDaliTransport {
    inner: Inner,
    sniffer_stop: Arc<AtomicBool>,
    sniffer: Option<std::thread::JoinHandle<()>>,
}

// SAFETY: task code reaches `inner` only through atomics and SPSC ends; `Drop` joins the sniffer first.
unsafe impl Send for EspIdfDaliTransport {}

#[derive(Debug)]
pub enum EspIdfDaliError {
    Hal(EspError),
    Other(&'static str),
}

impl From<SessionFault> for EspIdfDaliError {
    fn from(SessionFault(reason): SessionFault) -> Self {
        Self::Other(reason)
    }
}

impl From<EspError> for EspIdfDaliError {
    fn from(e: EspError) -> Self {
        Self::Hal(e)
    }
}

impl EspIdfDaliTransport {
    fn spawn_sniffer(
        raw: *mut TransportInner,
        stop: Arc<AtomicBool>,
    ) -> Result<std::thread::JoinHandle<()>, EspIdfDaliError> {
        let sniff_ctx = raw as usize;
        match dali2rust_bsp::esp_thread::try_spawn_named_stack_above_workers(
            c"dali-sniff",
            dali2rust_bsp::std_thread_stack::RING_CONSUMER_STACK,
            move || dali_sniffer_loop(sniff_ctx, stop),
        ) {
            Ok(handle) => Ok(handle),
            Err(_) => {
                // SAFETY: the sniffer failed to spawn and the timer never started, so nothing else holds `raw`.
                unsafe {
                    free_internal(raw);
                }
                Err(EspIdfDaliError::Other("dali sniffer thread spawn failed"))
            }
        }
    }

    fn announce_phy_timing() {
        debug_assert!((TX_HALF_BIT_MIN_US..=TX_HALF_BIT_MAX_US).contains(&TX_HALF_BIT_US));
        debug_assert!((TX_DOUBLE_HALF_BIT_MIN_US..=TX_DOUBLE_HALF_BIT_MAX_US)
            .contains(&TX_DOUBLE_HALF_BIT_US));

        log::info!(
            "DALI PHY (bitbang): GPTimer {} Hz, alarm {} ticks (~{:.1} µs/tick); GPIO TX inverted, RX floating",
            TIMER_RES_HZ,
            TIMER_ALARM_TICKS,
            TIMER_ALARM_TICKS as f64 * 1_000_000f64 / TIMER_RES_HZ as f64
        );

        log::info!(
            "DALI PHY timing: half-bit {} µs (IEC 400..433), double-half-bit {} µs (IEC 800..866)",
            TX_HALF_BIT_US,
            TX_DOUBLE_HALF_BIT_US
        );

        log::info!(
            "DALI sniff: ISR→ring→task (up to {} queued frames); decode logs on success",
            RX_RING_CAP - 1
        );
    }

    fn alloc_transport_inner(
        gpio: RegisterGpio,
        timer: gptimer_handle_t,
        tx: PinDriver<'static, Output>,
        rx: PinDriver<'static, Input>,
    ) -> Result<*mut TransportInner, EspIdfDaliError> {
        // SAFETY: released by `free_internal` exactly once, in `Drop` or on the spawn-failure path.
        unsafe {
            alloc_internal(TransportInner {
                line: WireSession::new(gpio, EspHost),
                timer,
                intr: AtomicPtr::new(ptr::null_mut()),
                alarm_isr: PhyAlarmIsr::unarmed(),
                _tx_pin: tx,
                _rx_pin: rx,
            })
        }
    }

    pub fn try_new<Tx, Rx>(tx_pin: Tx, rx_pin: Rx) -> Result<Self, EspIdfDaliError>
    where
        Tx: esp_idf_svc::hal::gpio::OutputPin + 'static,
        Rx: esp_idf_svc::hal::gpio::InputPin + 'static,
    {
        Self::try_new_with_level(tx_pin, rx_pin, PhyIsrLevel::Raw5)
    }

    pub fn try_new_with_level<Tx, Rx>(
        tx_pin: Tx,
        rx_pin: Rx,
        level: PhyIsrLevel,
    ) -> Result<Self, EspIdfDaliError>
    where
        Tx: esp_idf_svc::hal::gpio::OutputPin + 'static,
        Rx: esp_idf_svc::hal::gpio::InputPin + 'static,
    {
        let tx_num = tx_pin.pin() as u8;
        let rx_num = rx_pin.pin() as u8;
        let tx = PinDriver::output(tx_pin)?;
        let mut rx = PinDriver::input(rx_pin, Pull::Floating)?;
        rx.set_interrupt_type(InterruptType::NegEdge)?;
        let (tx_set_reg, tx_clr_reg, tx_mask) = out_regs(tx_num);
        let (rx_in_reg, rx_mask) = in_reg(rx_num);
        let (edge_reg, edge_clr_reg) = edge_regs(rx_num);
        // SAFETY: GPIO bank addresses are ESP-IDF constants mapped for life; `TransportInner` keeps the pins.
        let gpio = unsafe {
            RegisterGpio::new(tx_set_reg, tx_clr_reg, rx_in_reg, tx_mask, rx_mask)
                .with_edge_latch(edge_reg, edge_clr_reg)
        };
        // SAFETY: the same mapped register and pad as above.
        unsafe { line_release::arm(tx_clr_reg, tx_mask) };

        let timer = new_phy_timer(level)?;

        let raw = Self::alloc_transport_inner(gpio, timer, tx, rx)?;

        // SAFETY: `raw` is valid and the timer not started; `alarm_isr` lives in the same block as the ISR core.
        unsafe {
            arm_late_tick_probe(&(*raw).line.isr);
            (*raw).alarm_isr = PhyAlarmIsr::new(
                core::ptr::addr_of!((*raw).line.isr),
                phy_interrupt::timer_alarm_regs(),
            );
        }

        let sniffer_stop = Arc::new(AtomicBool::new(false));
        let sniffer = Self::spawn_sniffer(raw, Arc::clone(&sniffer_stop))?;

        let transport = Self {
            // SAFETY: `alarm_isr` is written above, `intr` is atomic, and `Drop` frees the block last.
            inner: unsafe { Inner::new(raw) },
            sniffer_stop,
            sniffer: Some(sniffer),
        };

        // SAFETY: `raw` is valid and the sniffer already drains the rings; the ISR, which writes them, starts last.
        let intr = unsafe { start_phy_timer(raw, level)? };
        transport.inner.get().intr.store(intr, Ordering::Release);

        Self::announce_phy_timing();

        Ok(transport)
    }
}

impl DaliTransport for EspIdfDaliTransport {
    type Error = EspIdfDaliError;

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        Ok(self.inner.line().exchange_forward16(frame, expects_backward, min_idle_us)?)
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        let sent = self.inner.line().exchange_forward24(frame, expects_backward, min_idle_us);
        sent.map_err(|fault| Frame24Error::Transport(fault.into()))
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
        let sent = self.inner.line().exchange_forward32(frame, expects_backward, min_idle_us);
        sent.map_err(|fault| Frame32Error::Transport(fault.into()))
    }

    fn supports_frame32(&self) -> bool {
        true
    }

    fn set_observed_frame_sender(&mut self, sender: dali2rust_platform::dali::ObservedFrameSender) {
        let _ = self.inner.line().observed_tx.set(sender);
    }

    fn set_sniffer_counters(&mut self, sink: Arc<dali2rust_platform::dali::PhySnifferCounters>) {
        let _ = self.inner.line().sniffer_counters.set(sink);
    }

    fn set_wire_counters(&mut self, sink: Arc<dali2rust_platform::dali::DaliWireCounters>) {
        let _ = self.inner.line().wire_counters.set(sink);
    }

    fn set_answer_inputs(&mut self, inputs: Arc<dali2rust_platform::arbitration::AnswerInputs>) {
        let _ = self.inner.line().answer_inputs.set(inputs);
    }

    fn set_bus_unit_identity(&mut self, identity: dali2rust_platform::bus_unit::BusUnitIdentity) {
        let _ = self.inner.line().bus_unit_identity.set(identity);
    }

    fn foreign_activity(&self) -> u32 {
        self.inner.line().foreign_activity()
    }

    fn last_tx_settle_ticks(&self) -> Option<u16> {
        self.inner.line().last_tx_settle_ticks()
    }

    fn captures_between_last_two_tx(&self) -> Option<u32> {
        Some(self.inner.line().captures_between_last_two_tx())
    }

    fn forward_captures_between_last_two_tx(&self) -> Option<u32> {
        Some(self.inner.line().forward_captures_between_last_two_tx())
    }

    fn honours_settle(&self) -> bool {
        true
    }

    fn entropy(&self) -> Option<u32> {
        Some(<EspHost as SessionHost>::entropy())
    }
}

/// # Safety
/// The returned pointer owns `value` and must be released with [`free_internal`] exactly once.
unsafe fn alloc_internal<T>(value: T) -> Result<*mut T, EspIdfDaliError> {
    let align = core::mem::align_of::<T>().max(4);
    // SAFETY: plain capability-tagged allocation of a valid size/alignment pair.
    let p = unsafe {
        heap_caps_aligned_alloc(
            align,
            core::mem::size_of::<T>(),
            MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT,
        )
    }
    .cast::<T>();
    if p.is_null() {
        return Err(EspIdfDaliError::Other("dali phy state: no internal SRAM"));
    }
    // SAFETY: `p` is a live, uninitialised, unaliased allocation sized and aligned for `T`.
    unsafe { p.write(value) };
    Ok(p)
}

/// # Safety
/// `p` must come from [`alloc_internal`] and must not be used afterwards.
unsafe fn free_internal<T>(p: *mut T) {
    // SAFETY: the caller's contract — `p` is initialised and owned here.
    unsafe {
        core::ptr::drop_in_place(p);
        esp_idf_svc::sys::heap_caps_free(p.cast());
    }
}

impl Drop for EspIdfDaliTransport {
    fn drop(&mut self) {
        self.sniffer_stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.sniffer.take() {
            let _ = h.join();
        }
        let p = self.inner.0;
        // SAFETY: the sniffer is joined and the timer stopped before the free; `p` came from `alloc_internal`.
        unsafe {
            let timer = (*p).timer;
            let intr = (*p).intr.load(Ordering::Acquire);
            if !intr.is_null() {
                let _ = esp_intr_free(intr);
                phy_interrupt::disable_alarm_interrupt();
            }
            let _ = gptimer_stop(timer);
            let _ = gptimer_disable(timer);
            let _ = gptimer_del_timer(timer);
            free_internal(p);
        }
    }
}

fn mirror_isr_timing(
    inner: Inner,
    window: (u32, u32),
    probe: (u32, u32),
    raw: (u32, u32),
) {
    let Some(sink) = inner.line().sniffer_counters.get() else {
        return;
    };
    let (lost, extra) = window;
    if lost > 0 {
        sink.isr_ticks_lost.fetch_add(lost, Ordering::Relaxed);
    }
    if extra > 0 {
        sink.isr_ticks_extra.fetch_add(extra, Ordering::Relaxed);
    }
    let (deficit, surplus) = raw;
    if deficit > 0 {
        sink.isr_ticks_deficit_raw
            .fetch_add(deficit, Ordering::Relaxed);
    }
    if surplus > 0 {
        sink.isr_ticks_surplus_raw
            .fetch_add(surplus, Ordering::Relaxed);
    }
    let (late, max_gap) = probe;
    sink.isr_late_ticks.store(late, Ordering::Relaxed);
    sink.isr_max_gap_us.fetch_max(max_gap, Ordering::Relaxed);
}

fn mirror_poll_gap(inner: Inner, gap_us: Option<i64>, poll_ms: u32) {
    let Some(gap_us) = gap_us else {
        return;
    };
    let Some(sink) = inner.line().sniffer_counters.get() else {
        return;
    };
    let gap = gap_to_u32(gap_us);
    sink.sniff_poll_gap_max_us.fetch_max(gap, Ordering::Relaxed);
    if dali2rust_platform::dali::sniffer_poll_is_late(gap, poll_ms) {
        sink.sniff_poll_late.fetch_add(1, Ordering::Relaxed);
    }
}

const TICK_MS: u32 = 1_000 / esp_idf_svc::sys::configTICK_RATE_HZ;
const _: () = assert!(dali2rust_platform::dali::sleep_parks_the_task(SNIFFER_POLL_MS, TICK_MS));
const _: () = assert!(SNIFFER_POLL_MS * MICROS_PER_MILLI / PHY_TICK_US < TABLE_MAX_AGE_TICKS);

fn dali_sniffer_loop(inner_addr: usize, stop: Arc<AtomicBool>) {
    // SAFETY: the transport built the block before spawning this thread, and `Drop` joins it before the free.
    let inner = unsafe { Inner::new(inner_addr as *mut TransportInner) };
    let mut late_scratch = vec![0u8; LATE_REPORT_BYTES].into_boxed_slice();
    let mut task = Box::<SnifferTask>::default();
    let poll_ms = SNIFFER_POLL_MS;
    while !stop.load(Ordering::Acquire) {
        // sleep-ok: >= one tick
        std::thread::sleep(Duration::from_millis(u64::from(poll_ms)));
        if stop.load(Ordering::Acquire) {
            break;
        }
        inner.line().mirror_isr_state(&mut task);
        let sample = coherent_isr_tick_sample(inner);
        let now_us = sample
            .map(|(clock, _)| clock)
            // SAFETY: `esp_timer_get_time` reads the system timer and has no preconditions.
            .unwrap_or_else(|| unsafe { esp_idf_svc::sys::esp_timer_get_time() });
        let gap_us = task.diagnostics.note_poll(now_us, poll_ms);
        mirror_poll_gap(inner, gap_us, poll_ms);
        let window = sample
            .map(|(clock, ticks)| task.diagnostics.account_isr_ticks(clock, ticks))
            .unwrap_or((0, 0, 0, 0));
        let probe_counts = inner.line().isr.late_tick_counts();
        task.diagnostics.note_probe_counts(probe_counts);
        mirror_isr_timing(inner, (window.0, window.1), probe_counts, (window.2, window.3));
        if let Some(late) = inner.line().isr.take_late_tick() {
            task.diagnostics.note_late_tick(late);
        }
        inner.line().drain_captures(&mut task);
        task.diagnostics.maybe_report(std::time::Instant::now(), &mut late_scratch);
    }
}

fn coherent_isr_tick_sample(inner: Inner) -> Option<(i64, u32)> {
    let before = inner.line().isr.wire_tick_counts().0;
    // SAFETY: `esp_timer_get_time` reads the system timer and has no preconditions.
    let now_us = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    let after = inner.line().isr.wire_tick_counts().0;
    (before == after).then_some((now_us, before))
}

