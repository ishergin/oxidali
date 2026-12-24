use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::time::Duration;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dali2rust_dali_codec::codec::{encode_forward16_raw, encode_forward24_raw, encode_forward32_raw};
use dali2rust_dali_codec::rx_decode::RxDecode;
use dali2rust_dali_phy::{
    settle_ticks_on_wire, ExchangeId, HalfBitBuffer, PhyIsrCore, RegisterGpio, RxCompletedEvent, SessionEvent,
    TxGates, WindowClose, WindowId, BUS_POWER_DOWN_TICKS, PHY_TICK_US, RECEIVER_SETTLE_MIN_US, TX_ARM_LEAD_TICKS,
    TX_HALF_BIT_TICKS,
};
use dali2rust_domain::dali::ses::DaliPriority;
use dali2rust_platform::arbitration::AnswerInputs;
use dali2rust_platform::bus_unit::BusUnitIdentity;
use dali2rust_platform::dali::{
    DaliWireCounters, ObservedFrameSender, PhySnifferCounters, TransferOutcome, BACKWARD_WAIT_MS,
};

use super::own_frames::{OwnFrame, OwnFrameQueue};
use super::{
    arrived_too_early_for_a_backward_frame, arrived_too_late_for_a_backward_frame, backward_timing,
    busy_cause_of_backward, classify_tx_event, classify_undecodable_in_window, collision_restart_gate,
    foreign_forward_outcome, note_busy_cause, settle_then_close, BackwardCause, BackwardTiming, BackwardWindow,
    BusyCause, GiveUp, TxAttemptOutcome, TxEventCause, WindowTally,
};
use short_captures::ShortCaptures;
use log_lines::{log_random_address_rx_samples, log_undecodable_in_window};

mod captures;
mod log_lines;
mod mirrors;
mod short_captures;

pub use captures::SnifferTask;

const SESSION_TIMEOUT_MS: u64 = 500;
const CANCEL_ACK_TIMEOUT_MS: u64 = 10;
const SESSION_QUERY_BACKWARD_LEAD_MS: u64 = 10;
const SESSION_POLL_MS: u32 = 1;
const TX_SETTLE_UNMEASURED: u32 = u32::MAX;
const NO_PREVIOUS_FRAME: u32 = u32::MAX;
const FRAME24_KEY_MARK: u32 = 1 << 24;
// IEC 62386-101 Table 20
const LATEST_ANSWER_OWED_US: u32 = 12_400;
const SILENCE_AFTER_US: u32 = 12_500;
const TASK_WAKES_LATE_US: u32 = 500;
const LATEST_FRAME_AFTER_SILENCE_US: u32 = SILENCE_AFTER_US
    + SESSION_POLL_MS * 1_000
    + TASK_WAKES_LATE_US
    + (TX_ARM_LEAD_TICKS as u32 + 3) * PHY_TICK_US;
const _: () = assert!(SILENCE_AFTER_US > LATEST_ANSWER_OWED_US);
// IEC 62386-101 §9.2, Table 22
const _: () = assert!(LATEST_FRAME_AFTER_SILENCE_US <= DaliPriority::Transaction.max_settle_us());

pub trait SessionHost {
    const TICK_MS: u32;

    fn entropy() -> u32;
    fn now(&self) -> Duration;
    fn sleep(&self, at_least: Duration);
    fn park_to_next_tick(&self);
    fn frame_active(&self) -> bool;
    fn observation_ms(&self) -> u32;
    fn lease_ms(&self) -> u32;
    fn unix_ms(&self) -> u64;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionFault(pub &'static str);

const fn settle_us_to_idle_ticks(settle_us: u32) -> u32 {
    settle_us.div_ceil(PHY_TICK_US)
}

#[derive(Clone, Copy)]
enum TxFrameLabel {
    Forward16(u16),
    Forward24([u8; 3]),
    Forward32([u8; 4]),
}

impl TxFrameLabel {
    fn key(self) -> u32 {
        match self {
            Self::Forward16(frame) => u32::from(frame),
            Self::Forward24([b0, b1, b2]) => FRAME24_KEY_MARK | u32::from_be_bytes([0, b0, b1, b2]),
            Self::Forward32(bytes) => u32::from_be_bytes(bytes),
        }
    }

    fn forward16(self) -> Option<u16> {
        match self {
            Self::Forward16(frame) => Some(frame),
            Self::Forward24(_) | Self::Forward32(_) => None,
        }
    }

    fn addresses_single_gear(self) -> bool {
        let first = match self {
            Self::Forward16(frame) => (frame >> 8) as u8,
            Self::Forward24(bytes) => bytes[0],
            Self::Forward32(bytes) => bytes[0],
        };
        super::forward_addresses_single_gear(first)
    }
}

impl core::fmt::Display for TxFrameLabel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Forward16(frame) => write!(f, "forward16 0x{frame:04x}"),
            Self::Forward24(b) => {
                write!(f, "forward24 0x{:02x}{:02x}{:02x}", b[0], b[1], b[2])
            }
            Self::Forward32(b) => write!(f, "forward32 0x{:08x}", u32::from_be_bytes(*b)),
        }
    }
}

pub struct WireSession<H: SessionHost> {
    pub isr: PhyIsrCore,
    host: H,
    foreign_activity: AtomicU32,
    exchange_floor: AtomicU32,
    own_frame_sent: AtomicBool,
    last_tx_settle_ticks: AtomicU32,
    last_tx_sniff_seq: AtomicU32,
    captures_between_last_two_tx: AtomicU32,
    forward_captures_between_last_two_tx: AtomicU32,
    short_captures: ShortCaptures,
    previous_forward: AtomicU32,
    cancel_unacknowledged: AtomicU32,
    forward_single_gear: AtomicBool,
    pub observed_tx: OnceLock<ObservedFrameSender>,
    observed_lost: AtomicBool,
    own_frames: Mutex<OwnFrameQueue>,
    pub sniffer_counters: OnceLock<Arc<PhySnifferCounters>>,
    pub wire_counters: OnceLock<Arc<DaliWireCounters>>,
    pub answer_inputs: OnceLock<Arc<AnswerInputs>>,
    pub bus_unit_identity: OnceLock<BusUnitIdentity>,
}

struct LiveWindow<'a, H: SessionHost> {
    session: &'a WireSession<H>,
    window: WindowId,
    deadline: Duration,
}

impl<'a, H: SessionHost> LiveWindow<'a, H> {
    fn settling(session: &'a WireSession<H>, window: WindowId) -> Self {
        let bound = u64::from(BUS_POWER_DOWN_TICKS) * u64::from(PHY_TICK_US);
        let deadline = session.host.now() + Duration::from_micros(bound);
        Self { session, window, deadline }
    }
}

impl<H: SessionHost> BackwardWindow for LiveWindow<'_, H> {
    fn take_late_outcome(&mut self) -> Option<TransferOutcome> {
        self.session.take_late_session_outcome()
    }

    fn reception_began(&self) -> Option<u8> {
        self.session.isr.session_rx_started(self.window)
    }

    fn bus_failure_flags(&self) -> u32 {
        self.session.isr.bus_failure_flags()
    }

    fn frame_active(&self) -> bool {
        self.session.host.frame_active()
    }

    fn wait_a_step(&mut self) -> bool {
        self.session.wait_for_notification_or_deadline(self.deadline)
    }

    fn close(&mut self) -> WindowClose {
        self.session.isr.close_backward_window(self.window)
    }
}

impl<H: SessionHost> WireSession<H> {
    pub fn new(gpio: RegisterGpio, host: H) -> Self {
        Self {
            isr: PhyIsrCore::new(gpio),
            host,
            foreign_activity: AtomicU32::new(0),
            exchange_floor: AtomicU32::new(0),
            own_frame_sent: AtomicBool::new(false),
            last_tx_settle_ticks: AtomicU32::new(TX_SETTLE_UNMEASURED),
            last_tx_sniff_seq: AtomicU32::new(0),
            captures_between_last_two_tx: AtomicU32::new(0),
            forward_captures_between_last_two_tx: AtomicU32::new(0),
            short_captures: ShortCaptures::default(),
            previous_forward: AtomicU32::new(NO_PREVIOUS_FRAME),
            cancel_unacknowledged: AtomicU32::new(0),
            forward_single_gear: AtomicBool::new(true),
            observed_tx: OnceLock::new(),
            observed_lost: AtomicBool::new(false),
            own_frames: Mutex::new(OwnFrameQueue::default()),
            sniffer_counters: OnceLock::new(),
            wire_counters: OnceLock::new(),
            answer_inputs: OnceLock::new(),
            bus_unit_identity: OnceLock::new(),
        }
    }

    pub fn exchange_forward16(
        &self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, SessionFault> {
        let own = (TxFrameLabel::Forward16(frame), OwnFrame::Forward16(frame));
        self.exchange(&encode_forward16_raw(frame), own, expects_backward, min_idle_us)
    }

    pub fn exchange_forward24(
        &self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, SessionFault> {
        let hb = encode_forward24_raw(frame[0], frame[1], frame[2]);
        self.exchange(&hb, (TxFrameLabel::Forward24(frame), OwnFrame::Forward24), expects_backward, min_idle_us)
    }

    pub fn exchange_forward32(
        &self,
        frame: [u8; 4],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, SessionFault> {
        let own = (TxFrameLabel::Forward32(frame), OwnFrame::Forward32);
        self.exchange(&encode_forward32_raw(frame), own, expects_backward, min_idle_us)
    }

    pub fn foreign_activity(&self) -> u32 {
        self.foreign_activity.load(Ordering::Acquire)
    }

    pub fn last_tx_settle_ticks(&self) -> Option<u16> {
        u16::try_from(self.last_tx_settle_ticks.load(Ordering::Acquire)).ok()
    }

    pub fn captures_between_last_two_tx(&self) -> u32 {
        self.captures_between_last_two_tx.load(Ordering::Acquire)
    }

    pub fn forward_captures_between_last_two_tx(&self) -> u32 {
        self.forward_captures_between_last_two_tx.load(Ordering::Acquire)
    }

    fn take_session_event(&self) -> Option<SessionEvent> {
        self.isr.pop_session_event()
    }

    fn sleep_while_frame_is_on_the_wire(&self, half_bits: u8, deadline: Duration) {
        let ticks = u32::from(TX_ARM_LEAD_TICKS) + u32::from(half_bits) * TX_HALF_BIT_TICKS;
        let on_wire = Duration::from_micros(u64::from(ticks) * u64::from(PHY_TICK_US));
        let remaining = deadline.saturating_sub(self.host.now());
        // sleep-ok: the frame's own measured time on the wire, not a poll step
        self.host.sleep(on_wire.min(remaining));
    }

    fn wait_for_notification_or_deadline(
        &self,
        deadline: Duration,
    ) -> bool {
        const { assert!(H::TICK_MS == SESSION_POLL_MS) };
        if self.host.now() >= deadline {
            return false;
        }
        self.host.park_to_next_tick();
        true
    }

    fn drain_session_events(&self) {
        while self.isr.pop_any_session_event().is_some() {}
        let dropped = self.isr.take_session_dropped();
        if dropped > 0 {
            log::warn!("DALI PHY session: {dropped} event(s) dropped");
        }
    }

    fn prepare_session_exchange(&self) -> Result<ExchangeId, SessionFault> {
        self.own_frame_sent.store(false, Ordering::Release);
        let pending = self.cancel_unacknowledged.load(Ordering::Acquire);
        if pending != 0 {
            let cancelled = ExchangeId(pending);
            if !self.isr.cancellation_acknowledged(cancelled) {
                return Err(SessionFault(
                    "DALI TX cancellation acknowledgement pending",
                ));
            }
            self.cancel_unacknowledged.store(0, Ordering::Release);
        }
        let exchange_id = self.isr.begin_exchange();
        self.drain_session_events();
        Ok(exchange_id)
    }

    fn cancel_current_exchange(&self) -> Result<(), SessionFault> {
        let exchange_id = self.isr.current_exchange();
        self.cancel_unacknowledged
            .store(exchange_id.0, Ordering::Release);
        self.isr.cancel_exchange(exchange_id);
        let deadline = self.host.now() + Duration::from_millis(CANCEL_ACK_TIMEOUT_MS);
        while !self.isr.cancellation_acknowledged(exchange_id) {
            if !self.wait_for_notification_or_deadline(deadline) {
                return Err(SessionFault(
                    "DALI TX cancellation acknowledgement timeout",
                ));
            }
        }
        self.cancel_unacknowledged.store(0, Ordering::Release);
        Ok(())
    }

    fn cancel_keeping_verdict(&self) {
        if let Err(error) = self.cancel_current_exchange() {
            log::warn!(
                "DALI TX: {error:?}; the next exchange refuses to open until the interrupt applies it"
            );
        }
    }

    fn wait_for_tx_outcome(
        &self,
        deadline: Duration,
        label: &str,
    ) -> Result<TxAttemptOutcome, SessionFault> {
        loop {
            while let Some(event) = self.take_session_event() {
                if let Some(outcome) = Self::tx_outcome_of(event, label) {
                    return Ok(outcome);
                }
            }
            if self.host.now() >= deadline
                || !self.wait_for_notification_or_deadline(deadline)
            {
                self.cancel_keeping_verdict();
                return Ok(TxAttemptOutcome::BusBusy(BusyCause::AcquireDeadline));
            }
        }
    }

    fn tx_outcome_of(event: SessionEvent, label: &str) -> Option<TxAttemptOutcome> {
        let (outcome, cause) = classify_tx_event(&event);
        match cause {
            TxEventCause::Completed => log::info!("DALI PHY TX: {label} (ISR-owned bitbang)"),
            TxEventCause::Collision => log::warn!("DALI PHY TX: collision on {label}"),
            TxEventCause::Rejected => log::warn!("DALI PHY TX: start_tx rejected for {label}"),
            TxEventCause::Voided => {
                log::warn!("DALI PHY TX: {label} voided by a foreign forward frame");
            }
            TxEventCause::UnexpectedBackward => {
                log::warn!("DALI PHY TX: unexpected backward RX while waiting for TX completion");
            }
        }
        outcome
    }

    // IEC 62386-101 §9.1.4, §9.3
    fn tx_gates(&self, frame: TxFrameLabel, min_idle_ticks: u32) -> TxGates {
        let key = frame.key();
        let previous = self.previous_forward.load(Ordering::Relaxed);
        let previous = (previous != NO_PREVIOUS_FRAME).then_some(previous);
        TxGates {
            min_idle_ticks: u8::try_from(min_idle_ticks).unwrap_or(u8::MAX),
            restart_gate: collision_restart_gate(key, previous, H::entropy()),
        }
    }

    fn do_send_once(
        &self,
        exchange_id: ExchangeId,
        hb: &HalfBitBuffer,
        frame: TxFrameLabel,
        expects_backward: bool,
        min_idle_ticks: u32,
    ) -> Result<TxAttemptOutcome, SessionFault> {
        let deadline = self.host.now() + Duration::from_millis(SESSION_TIMEOUT_MS);
        self.forward_single_gear
            .store(frame.addresses_single_gear(), Ordering::Relaxed);
        let gates = self.tx_gates(frame, min_idle_ticks);
        while !self.isr.submit_tx_for(&hb.data, hb.length, expects_backward, gates, exchange_id)
        {
            if self.host.now() >= deadline {
                return Err(SessionFault(
                    "DALI TX command slot busy (timeout)",
                ));
            }
            self.wait_for_notification_or_deadline(deadline);
        }
        self.sleep_while_frame_is_on_the_wire(hb.length, deadline);
        self.wait_for_tx_outcome(deadline, &frame.to_string())
    }

    fn record_tx_settle(&self, pre_idle_ticks: u16) {
        let on_wire = settle_ticks_on_wire(pre_idle_ticks, TX_ARM_LEAD_TICKS);
        self.last_tx_settle_ticks
            .store(u32::from(on_wire), Ordering::Release);
    }

    fn record_sent_frame(&self, pre_idle_ticks: u16, sniff_seq: u32) {
        self.record_tx_settle(pre_idle_ticks);
        self.exchange_floor.store(sniff_seq, Ordering::Relaxed);
        self.own_frame_sent.store(true, Ordering::Release);
        let previous = self.last_tx_sniff_seq.swap(sniff_seq, Ordering::AcqRel);
        self.captures_between_last_two_tx
            .store(sniff_seq.wrapping_sub(previous), Ordering::Release);
        self.forward_captures_between_last_two_tx
            .store(self.short_captures.others_between(previous, sniff_seq), Ordering::Release);
    }

    fn bus_busy(&self, cause: BusyCause) -> TransferOutcome {
        if let Some(w) = self.wire_counters.get() {
            note_busy_cause(w, cause);
        }
        TransferOutcome::BusBusy
    }

    fn exchange_backward_outcome(
        &self,
        forward_frame: Option<u16>,
        window: WindowId,
    ) -> Result<TransferOutcome, SessionFault> {
        let outcome = self.do_receive_backward_outcome(forward_frame, window)?;
        Ok(busy_cause_of_backward(outcome).map_or(outcome, |cause| self.bus_busy(cause)))
    }

    fn backward_window_has_closed(&self) -> bool {
        let idle_ticks = self.isr.idle_ticks();
        idle_ticks.saturating_mul(PHY_TICK_US) >= SILENCE_AFTER_US
    }

    fn do_receive_backward_outcome(
        &self,
        forward_frame: Option<u16>,
        window: WindowId,
    ) -> Result<TransferOutcome, SessionFault> {
        let start = self.host.now();
        let lead = Duration::from_millis(SESSION_QUERY_BACKWARD_LEAD_MS);
        let open_wait = Duration::from_millis(BACKWARD_WAIT_MS);
        let mut deadline = start + lead;
        let mut window_was_open = false;

        loop {
            if let Some(outcome) = self.take_backward_session_outcome(forward_frame) {
                return Ok(outcome);
            }
            let closed = self.backward_window_has_closed();
            if !closed && self.isr.window_is_open(window) {
                window_was_open = true;
                deadline = start + open_wait;
            }
            if closed
                || self.host.now() >= deadline
                || !self.wait_for_notification_or_deadline(deadline)
            {
                let outcome =
                    self.last_look_then_give_up(forward_frame, window_was_open, window);
                return Ok(outcome);
            }
        }
    }

    fn last_look_then_give_up(
        &self,
        forward_frame: Option<u16>,
        window_was_open: bool,
        window: WindowId,
    ) -> TransferOutcome {
        self.take_backward_session_outcome(forward_frame)
            .unwrap_or_else(|| self.log_backward_timeout_and_clear(window_was_open, window))
    }

    fn take_backward_session_outcome(
        &self,
        forward_frame: Option<u16>,
    ) -> Option<TransferOutcome> {
        self.take_window_outcome(|ev| self.backward_outcome_of_capture(forward_frame, ev))
    }

    fn take_late_session_outcome(&self) -> Option<TransferOutcome> {
        let outcome = self.take_window_outcome(|ev| self.late_capture_outcome(ev))?;
        self.count_resolved_late();
        log::info!("DALI PHY RX: capture completed after the backward wait -> {outcome:?}");
        Some(outcome)
    }

    fn take_window_outcome(&self, of_capture: impl Fn(&RxCompletedEvent) -> TransferOutcome,
    ) -> Option<TransferOutcome> {
        while let Some(event) = self.take_session_event() {
            match event {
                SessionEvent::RxComplete(ev) => return Some(of_capture(&ev)),
                SessionEvent::ForeignForward {
                    pre_idle_ticks,
                    sample_count,
                } => {
                    return Some(self.foreign_forward_in_window(pre_idle_ticks, sample_count));
                }
                SessionEvent::TxComplete { .. }
                | SessionEvent::TxCollision
                | SessionEvent::TxRejected
                | SessionEvent::TxVoided => {}
            }
        }
        None
    }

    // IEC 62386-101 §8.2.5
    fn late_capture_outcome(&self, ev: &RxCompletedEvent) -> TransferOutcome {
        self.outside_the_backward_window(ev)
            .unwrap_or_else(|| self.undecodable_in_window(ev))
    }

    fn backward_outcome_of_capture(
        &self,
        forward_frame: Option<u16>,
        ev: &RxCompletedEvent,
    ) -> TransferOutcome {
        if let Some(outcome) = self.outside_the_backward_window(ev) {
            return outcome;
        }
        if ev.timing_degraded {
            log::warn!(
                "DALI PHY RX: {} us ISR sample gap during backward capture; retaining decode",
                ev.max_sample_gap_us
            );
        }
        let b = ev.decode_backward_byte();
        log::info!("DALI PHY RX: backward decode -> {b:?}");
        if let Some(frame) = forward_frame {
            log_random_address_rx_samples(frame, ev, b);
        }
        if let Some(backward) = b {
            return TransferOutcome::Answer(backward);
        }
        self.undecodable_in_window(ev)
    }

    fn outside_the_backward_window(
        &self,
        ev: &RxCompletedEvent,
    ) -> Option<TransferOutcome> {
        if arrived_too_late_for_a_backward_frame(ev) {
            self.note_foreign_activity();
            self.count_backward_cause(BackwardCause::LateRejected);
            log::info!(
                "DALI PHY RX: frame arrived {} ticks after ours — past the \
                 IEC 62386-101 Table 20 backward window, not our answer",
                ev.pre_idle_ticks
            );
            return Some(TransferOutcome::ForeignInWindow);
        }
        if arrived_too_early_for_a_backward_frame(ev) {
            self.note_foreign_activity();
            self.count_backward_cause(BackwardCause::EarlyRejected);
            log::info!(
                "DALI PHY RX: frame arrived {} ticks after ours — below the \
                 IEC 62386-101 Table 20 floor ({} us), counted as foreign",
                ev.pre_idle_ticks,
                RECEIVER_SETTLE_MIN_US
            );
            return Some(TransferOutcome::ForeignInWindow);
        }
        None
    }

    fn exchange(
        &self,
        hb: &HalfBitBuffer,
        (label, own): (TxFrameLabel, OwnFrame),
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, SessionFault> {
        let min_idle_ticks = settle_us_to_idle_ticks(min_idle_us);
        let exchange_id = self.prepare_session_exchange()?;
        match self.do_send_once(exchange_id, hb, label, expects_backward, min_idle_ticks)? {
            TxAttemptOutcome::BusBusy(cause) => Ok(self.bus_busy(cause)),
            TxAttemptOutcome::Overtaken => Ok(TransferOutcome::Overtaken),
            TxAttemptOutcome::Collision => Ok(TransferOutcome::Collision),
            TxAttemptOutcome::Sent { pre_idle_ticks, sniff_seq, window } => {
                self.previous_forward.store(label.key(), Ordering::Relaxed);
                self.record_sent_frame(pre_idle_ticks, sniff_seq);
                self.note_own_frame(sniff_seq, own);
                if expects_backward {
                    self.exchange_backward_outcome(label.forward16(), window)
                } else {
                    Ok(TransferOutcome::NoAnswer)
                }
            }
        }
    }

    fn undecodable_in_window(&self, ev: &RxCompletedEvent) -> TransferOutcome {
        let decoded = ev.decode_sniffed_with_phase();
        let (outcome, cause) = classify_undecodable_in_window(ev, decoded.frame);
        match cause.tally() {
            WindowTally::ForeignFrame => self.note_foreign_activity(),
            WindowTally::Backward(backward) => self.count_backward_cause(backward),
        }
        log_undecodable_in_window(cause, decoded.phase_ticks);
        outcome
    }

    fn foreign_forward_in_window(
        &self,
        pre_idle_ticks: u8,
        sample_count: u16,
    ) -> TransferOutcome {
        self.note_foreign_activity();
        match backward_timing(pre_idle_ticks) {
            BackwardTiming::TooEarly => self.count_backward_cause(BackwardCause::EarlyRejected),
            BackwardTiming::TooLate => self.count_backward_cause(BackwardCause::LateRejected),
            BackwardTiming::InWindow => {}
        }
        let outcome = foreign_forward_outcome(pre_idle_ticks);
        log::info!(
            "DALI PHY RX: foreign forward frame ({sample_count} samples) {pre_idle_ticks} ticks \
             after ours — {}",
            match outcome {
                TransferOutcome::NoAnswer => "past the IEC 62386-101 Table 20 window, our query unanswered",
                _ => "inside our backward window, counted as foreign",
            }
        );
        outcome
    }

    fn log_backward_timeout_and_clear(
        &self,
        window_was_open: bool,
        window: WindowId,
    ) -> TransferOutcome {
        let waited_ms = if window_was_open {
            BACKWARD_WAIT_MS
        } else {
            SESSION_QUERY_BACKWARD_LEAD_MS
        };
        match settle_then_close(&mut LiveWindow::settling(self, window)) {
            GiveUp::Named(outcome) => outcome,
            GiveUp::Incomplete { rx_pre_idle, outcome } => {
                self.note_foreign_activity();
                self.log_incomplete_reception(waited_ms, rx_pre_idle);
                outcome
            }
            GiveUp::Silent => {
                log::info!("DALI PHY RX: backward timeout ({waited_ms} ms)");
                TransferOutcome::NoAnswer
            }
        }
    }

    fn log_incomplete_reception(&self, waited_ms: u64, rx_pre_idle: u8) {
        let (idle_ticks, failure_flags) =
            (self.isr.idle_ticks(), self.isr.bus_failure_flags());
        let (cause, verdict) = match backward_timing(rx_pre_idle) {
            BackwardTiming::TooEarly => (
                BackwardCause::EarlyRejected,
                "before Table 20, not a conforming answer",
            ),
            BackwardTiming::InWindow => (
                BackwardCause::Incomplete,
                "inside Table 20, §8.2.5 backward frame",
            ),
            BackwardTiming::TooLate => {
                (BackwardCause::LateRejected, "past Table 20, not our answer")
            }
        };
        self.count_backward_cause(cause);
        log::warn!(
            "DALI PHY RX: reception began and never completed ({waited_ms} ms; \
             rx_pre_idle={rx_pre_idle} ticks ({} us, {verdict}) \
             idle_ticks={idle_ticks} bus_failure=0x{failure_flags:x})",
            u32::from(rx_pre_idle).saturating_mul(PHY_TICK_US)
        );
    }

    fn count_backward_cause(&self, cause: BackwardCause) {
        let Some(sink) = self.sniffer_counters.get() else {
            return;
        };
        let single_gear = self.forward_single_gear.load(Ordering::Relaxed);
        let counter = match cause {
            BackwardCause::Undecodable | BackwardCause::FrameSize if !single_gear => {
                &sink.backward_multi_answer
            }
            BackwardCause::Undecodable => &sink.backward_undecodable,
            BackwardCause::FrameSize => &sink.backward_frame_size,
            BackwardCause::Incomplete => &sink.backward_incomplete,
            BackwardCause::EarlyRejected => &sink.backward_early_rejected,
            BackwardCause::LateRejected => &sink.backward_late_rejected,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    fn note_foreign_activity(&self) {
        self.foreign_activity.fetch_add(1, Ordering::Relaxed);
    }

    fn count_resolved_late(&self) {
        if let Some(sink) = self.sniffer_counters.get() {
            sink.backward_resolved_late.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn note_own_frame(&self, after_capture: u32, frame: OwnFrame) {
        if self.observed_tx.get().is_some() {
            self.lock_own_frames().note(after_capture, frame);
        }
    }

    fn lock_own_frames(&self) -> MutexGuard<'_, OwnFrameQueue> {
        self.own_frames.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
