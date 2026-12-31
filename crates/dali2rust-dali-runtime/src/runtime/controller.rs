use core::time::Duration;
use std::sync::{Arc, Mutex};

use dali2rust_domain::dali::commands::{DaliCommand, DaliResponse};
use dali2rust_domain::dali::controller::{
    DaliApplicationController, DaliProductController, Frame24Contention, Frame24Fault,
    Frame32Fault, LineWait, ReadbackWorkaround, WireHold,
};
use dali2rust_domain::dali::frame::{ForwardFrame, FrameError, HoldCause};
use dali2rust_domain::dali::pres::special::SpecialCommand;
use dali2rust_domain::dali::ses::{
    DaliPriority, DaliSession, RetryPolicy, TransactionPriority,
};
use dali2rust_platform::clock::Clock;
use dali2rust_platform::dali::{
    DaliTransport, DaliWireCounters, FrameDirection, ObservedRawFrameKind,
    SnifferTap, TransferOutcome, WireLease, YieldGranularity,
};
use std::sync::atomic::Ordering::Relaxed;

mod transaction;
mod retry;
mod send_twice;
mod sniffer;
mod unit;

#[cfg(test)]
use transaction::BUS_RELEASE_SETTLE_US;
pub use transaction::TRANSACTION_BUDGET_MS;
use retry::{unit_retryable, LineWaitScope};
use send_twice::{StrayHalf, US_PER_MS};
use unit::UnitAttempt;

use dali2rust_platform::dali::{
    BACKWARD_WAIT_MS, FORWARD32_HALF_BITS, PHY_TICK_US, TX_ARM_LEAD_TICKS, TX_HALF_BIT_TICKS,
};

const MAX_SETTLE_MS: u64 = 20;
const LONGEST_FRAME_US: u32 = FORWARD32_HALF_BITS * TX_HALF_BIT_TICKS * PHY_TICK_US;
const MAX_EXCHANGE_MS: u64 = LONGEST_FRAME_US.div_ceil(US_PER_MS) as u64 + BACKWARD_WAIT_MS;
pub const BACKGROUND_YIELD_BUDGET_MS: u64 = MAX_SETTLE_MS + MAX_EXCHANGE_MS;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WireFrame {
    Forward16(ForwardFrame),
    Forward24([u8; 3]),
    Forward32([u8; 4]),
}

impl WireFrame {
    const fn is_long(self) -> bool {
        matches!(self, Self::Forward24(_) | Self::Forward32(_))
    }
}

#[derive(Clone, Copy)]
struct ExchangeObservation {
    outcome: TransferOutcome,
    contended: bool,
}

pub struct DaliController<T: DaliTransport + Send> {
    transport: Arc<Mutex<T>>,
    session: DaliSession,
    clock: Box<dyn Clock>,
    retry_policy: RetryPolicy,
    retry_seed: u64,
    lease: Option<WireLease>,
    hold: Option<Arc<dyn WireHold>>,
    at_step_boundary: bool,
    step_depth: u8,
    sniffer: Option<Arc<SnifferTap>>,
    sniffer_adapter_id: u8,
    transport_honours_settle: bool,
    wire_class: TransactionPriority,
    tx: TransactionState,
    unit: Option<UnitAttempt>,
    line_wait: Option<LineWaitScope>,
    stray_half: Option<StrayHalf>,
    last_release_ms: u64,
    busy_since_release: bool,
    wire_counters: Arc<DaliWireCounters>,
}

#[derive(Debug, Default)]
struct TransactionState {
    depth: u16,
    first_frame_sent: bool,
    shielded_across_release: bool,
    exempt: bool,
    closes_pair: bool,
    first_frame_at_ms: u64,
    last_frame_at_ms: u64,
}

impl<T: DaliTransport + Send> DaliController<T> {
    pub fn new(transport: Arc<Mutex<T>>, clock: Box<dyn Clock>) -> Self {
        Self::with_retry_policy(transport, clock, RetryPolicy::default())
    }

    pub fn with_retry_policy(
        transport: Arc<Mutex<T>>,
        clock: Box<dyn Clock>,
        retry_policy: RetryPolicy,
    ) -> Self {
        let clock_now = clock.monotonic_ms();
        let (transport_honours_settle, entropy) = {
            let wire = transport.lock().expect("DaliController: transport mutex poisoned before first use");
            (wire.honours_settle(), wire.entropy())
        };
        let retry_seed = entropy.map_or(clock_now, u64::from).max(1);
        log::info!(
            "DALI controller: transport {} the settling time itself",
            if transport_honours_settle {
                "enforces"
            } else {
                "does NOT enforce"
            }
        );
        Self {
            transport,
            session: DaliSession::new(),
            clock,
            retry_policy,
            retry_seed,
            lease: None,
            hold: None,
            at_step_boundary: false,
            step_depth: 0,
            sniffer: None,
            sniffer_adapter_id: 0,
            transport_honours_settle,
            wire_class: TransactionPriority::Configuration,
            tx: TransactionState::default(),
            unit: None,
            line_wait: None,
            stray_half: None,
            last_release_ms: clock_now,
            busy_since_release: false,
            wire_counters: Arc::new(DaliWireCounters::default()),
        }
    }

    pub fn set_wire_counters(&mut self, counters: Arc<DaliWireCounters>) {
        self.wire_counters = counters;
    }

}

impl<T: DaliTransport + Send> DaliProductController for DaliController<T> {
    type Error = FrameError;

    fn send_command(&mut self, cmd: &DaliCommand) -> Result<DaliResponse, Self::Error> {
        self.send_command_observed(cmd).map(|(response, _)| response)
    }

    fn send_command_observed(
        &mut self,
        cmd: &DaliCommand,
    ) -> Result<(DaliResponse, bool), Self::Error> {
        self.send_command_impl(cmd)
    }

    fn session(&self) -> &DaliSession {
        &self.session
    }
}

impl<T: DaliTransport + Send> DaliApplicationController for DaliController<T> {
    fn send_raw(
        &mut self,
        frame: ForwardFrame,
        expects_backward: bool,
    ) -> Result<DaliResponse, Self::Error> {
        self.send_raw_observed(frame, expects_backward)
            .map(|(response, _)| response)
    }

    fn send_raw_observed(
        &mut self,
        frame: ForwardFrame,
        expects_backward: bool,
    ) -> Result<(DaliResponse, bool), Self::Error> {
        self.transmit_frame_observed(frame, expects_backward)
    }

    fn send_raw_once(
        &mut self,
        frame: ForwardFrame,
        expects_backward: bool,
    ) -> Result<(DaliResponse, bool), Self::Error> {
        self.exchange_once(frame, expects_backward)
    }

    fn send_frame24(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
    ) -> Result<DaliResponse, Frame24Fault> {
        let attempts = self.attempts_here(self.retry_policy.effective_max_attempts());
        self.exchange_long(WireFrame::Forward24(frame), expects_backward, attempts).map(|(response, _)| response)
    }

    fn send_frame24_once(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
    ) -> Result<(DaliResponse, bool), Frame24Fault> {
        self.exchange_long(WireFrame::Forward24(frame), expects_backward, 1)
    }

    fn send_frame24_twice(&mut self, frame: [u8; 3]) -> Result<(), Frame24Fault> {
        self.send_long_twice(WireFrame::Forward24(frame), false).map(drop)
    }

    fn send_frame32(&mut self, frame: [u8; 4], expects_backward: bool) -> Result<DaliResponse, Frame32Fault> {
        let attempts = self.attempts_here(self.retry_policy.effective_max_attempts());
        self.exchange_long(WireFrame::Forward32(frame), expects_backward, attempts).map(|(response, _)| response)
    }

    fn send_frame32_twice(&mut self, frame: [u8; 4], expects_backward: bool) -> Result<DaliResponse, Frame32Fault> {
        self.send_long_twice(WireFrame::Forward32(frame), expects_backward)
    }

    fn supports_frame32(&self) -> bool {
        self.transport
            .lock()
            .expect("DaliController: transport mutex poisoned")
            .supports_frame32()
    }

    fn supports_frame24(&self) -> bool {
        self.transport
            .lock()
            .expect("DaliController: transport mutex poisoned")
            .supports_frame24()
    }

    fn send_raw_pair(
        &mut self,
        frame: ForwardFrame,
        expects_backward: bool,
    ) -> Result<(DaliResponse, bool), Self::Error> {
        self.run_transaction(false, |c| c.send_unit(None, frame, expects_backward, true))
    }

    fn send_raw_enabled_query(
        &mut self,
        enable: ForwardFrame,
        frame: ForwardFrame,
    ) -> Result<(DaliResponse, bool), Self::Error> {
        self.run_transaction(false, |c| c.send_unit(Some(enable), frame, true, false))
    }

    fn pause(&mut self, step: Duration) {
        self.clock.sleep(step);
    }

    fn with_wire_lease<R>(&mut self, lease: WireLease, run: impl FnOnce(&mut Self) -> R) -> R {
        let previous = self.lease.replace(lease);
        let previous_boundary = std::mem::take(&mut self.at_step_boundary);
        let result = run(self);
        self.lease = previous;
        self.at_step_boundary = previous_boundary;
        result
    }

    fn with_wire_hold<R>(&mut self, hold: Arc<dyn WireHold>, run: impl FnOnce(&mut Self) -> R) -> R {
        let previous = self.hold.replace(hold);
        let result = run(self);
        self.hold = previous;
        result
    }

    fn with_wire_class<R>(
        &mut self,
        class: Option<TransactionPriority>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = class.map(|class| std::mem::replace(&mut self.wire_class, class));
        let result = run(self);
        if let Some(previous) = previous {
            self.wire_class = previous;
        }
        if self.tx.depth > 0 {
            self.wire_counters.transaction_leaks.fetch_add(1, Relaxed);
            debug_assert_eq!(self.tx.depth, 0, "transaction leaked past its command");
            self.tx = TransactionState::default();
            self.unit = None;
        }
        result
    }

    fn with_line_wait<R>(&mut self, wait: LineWait, run: impl FnOnce(&mut Self) -> R) -> R {
        let opened = self.open_line_wait(wait);
        let result = run(self);
        self.close_line_wait(opened);
        result
    }

    fn restart_line_wait(&mut self) {
        self.reopen_line_wait();
    }

    fn may_repeat(&self) -> bool {
        !self.past_the_deadline_of_the_command()
    }

    fn step_boundary(&mut self) {
        self.at_step_boundary = true;
        if self.tx.depth > 0 && self.tx.first_frame_sent && self.yield_pending() {
            self.close_transaction_for_yield();
        }
    }

    fn step<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        self.with_lease_no_finer_than(YieldGranularity::Step, |c| {
            c.step_boundary();
            c.step_depth = c.step_depth.saturating_add(1);
            let result = run(c);
            c.step_depth = c.step_depth.saturating_sub(1);
            result
        })
    }

    fn unyielding<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        self.with_lease_no_finer_than(YieldGranularity::Never, run)
    }

    fn transaction<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        self.run_transaction(false, run)
    }

    fn transaction_exempt<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        self.run_transaction(true, run)
    }

    fn unit<R>(&mut self, run: impl FnMut(&mut Self) -> R) -> R {
        self.run_unit(false, run)
    }

    fn unit_exempt<R>(&mut self, run: impl FnMut(&mut Self) -> R) -> R {
        self.run_unit(true, run)
    }

    fn note_workaround(&mut self, workaround: ReadbackWorkaround) {
        let counters = &self.wire_counters;
        let counter = match workaround {
            ReadbackWorkaround::GroupsCorrected => &counters.readback_groups_corrected,
            ReadbackWorkaround::ColourFeaturesCorrected => {
                &counters.readback_colour_features_corrected
            }
            ReadbackWorkaround::ExtendedFadeCorrected => &counters.readback_extended_fade_corrected,
            ReadbackWorkaround::ProgramRepair => &counters.program_repairs,
        };
        counter.fetch_add(1, Relaxed);
    }
}

impl<T: DaliTransport + Send> DaliController<T> {
    #[inline(always)]
    fn with_lease_no_finer_than<R>(&mut self, granularity: YieldGranularity, run: impl FnOnce(&mut Self) -> R) -> R {
        let narrowed = self.lease.as_ref().map(|lease| lease.no_finer_than(granularity));
        let outer = std::mem::replace(&mut self.lease, narrowed);
        let result = run(self);
        self.lease = outer;
        result
    }

    fn send_command_impl(&mut self, cmd: &DaliCommand) -> Result<(DaliResponse, bool), FrameError> {
        let frame = cmd.to_forward_frame();
        let expects_backward = cmd.is_query();
        let repeats = cmd.requires_repeat();
        let enable = match cmd {
            DaliCommand::Extended { command, .. } => Some(
                SpecialCommand::EnableDeviceType(command.enable_device_type())
                    .to_forward_frame(),
            ),
            _ => None,
        };

        let (response, contended) =
            self.run_transaction(false, |c| c.send_unit(enable, frame, expects_backward, repeats))?;
        Ok((response_if_expected(response, expects_backward), contended))
    }

    fn send_unit(
        &mut self,
        enable: Option<ForwardFrame>,
        frame: ForwardFrame,
        expects_backward: bool,
        repeats: bool,
    ) -> Result<(DaliResponse, bool), FrameError> {
        let attempts = self.attempts_here(self.retry_policy.effective_max_attempts());
        for attempt in 0..attempts {
            match self.try_unit_once(enable, frame, expects_backward, repeats) {
                Ok(result) => return Ok(result),
                Err(error) if !unit_retryable(error) => return Err(error),
                Err(error) => {
                    self.retry_or_fail(attempt, attempts, error)?;
                    self.note_unit_reopened();
                }
            }
        }
        Err(FrameError::TransportError)
    }

    fn supports(&self, frame: WireFrame) -> bool {
        match frame {
            WireFrame::Forward16(_) => true,
            WireFrame::Forward24(_) => self.supports_frame24(),
            WireFrame::Forward32(_) => self.supports_frame32(),
        }
    }

    fn send_long_twice(&mut self, frame: WireFrame, expects_backward: bool) -> Result<DaliResponse, Frame24Fault> {
        if !self.supports(frame) {
            return Err(Frame24Fault::Unsupported);
        }
        let outcome = self
            .run_transaction(false, |c| c.send_long_pair(frame, expects_backward))
            .map_err(fault24_from_error)?;
        response24_from_outcome(outcome)
    }

    fn send_long_pair(&mut self, frame: WireFrame, expects_backward: bool) -> Result<TransferOutcome, FrameError> {
        let attempts = self.attempts_here(self.retry_policy.effective_max_attempts());
        for attempt in 0..attempts {
            match self.try_long_pair_once(frame, expects_backward) {
                // IEC 62386-105 §11.3.1
                Ok(TransferOutcome::NoAnswer) if expects_backward && attempt > 0 => {
                    return Err(FrameError::ContendedNoAnswer);
                }
                Ok(outcome) => return Ok(outcome),
                Err(error) if !unit_retryable(error) => return Err(error),
                Err(error) => {
                    self.retry_or_fail(attempt, attempts, error)?;
                    self.note_unit_reopened();
                }
            }
        }
        Err(FrameError::TransportError)
    }

    fn try_long_pair_once(&mut self, half: WireFrame, expects_backward: bool) -> Result<TransferOutcome, FrameError> {
        self.exchange_with_attempts(half, false, 1)?;
        let second = self.exchange_second_half(half, expects_backward)?.outcome;
        let answered = matches!(second, TransferOutcome::Answer(_) | TransferOutcome::CorruptedInWindow);
        if !(expects_backward && answered) {
            self.judge_send_twice_pair(half)?;
        }
        Ok(if expects_backward { second } else { TransferOutcome::NoAnswer })
    }

    fn try_unit_once(
        &mut self,
        enable: Option<ForwardFrame>,
        frame: ForwardFrame,
        expects_backward: bool,
        repeats: bool,
    ) -> Result<(DaliResponse, bool), FrameError> {
        let mut contended = false;
        if let Some(enable) = enable {
            contended |= self.exchange_once(enable, false)?.1;
        }
        let (mut backward, observed) = self.exchange_once(frame, expects_backward)?;
        contended |= observed;
        // IEC 62386-102 §9.18
        if enable.is_some() && self.a_command_came_between() {
            return Err(FrameError::BusBusy);
        }
        if repeats {
            let repeat = self.exchange_second_half(WireFrame::Forward16(frame), expects_backward)?;
            backward = response_from_outcome(repeat.outcome);
            contended |= repeat.contended;
            self.judge_send_twice_pair(WireFrame::Forward16(frame))?;
        }
        Ok((backward, contended))
    }

    fn exchange_once(
        &mut self,
        frame: ForwardFrame,
        expects_backward: bool,
    ) -> Result<(DaliResponse, bool), FrameError> {
        let obs = self.exchange_with_attempts(WireFrame::Forward16(frame), expects_backward, 1)?;
        Ok((response_from_outcome(obs.outcome), obs.contended))
    }

    fn session_wait(&mut self, settle_us: u32) -> Result<(), FrameError> {
        if self.transport_honours_settle {
            return Ok(());
        }
        let wait = self
            .session
            .min_wait_before_next(settle_us, self.clock.as_ref());
        if !wait.is_zero() {
            self.clock.sleep(wait);
        }
        Ok(())
    }

    fn transmit_frame_observed(
        &mut self,
        frame: ForwardFrame,
        expects_backward: bool,
    ) -> Result<(DaliResponse, bool), FrameError> {
        let attempts = self.attempts_here(self.retry_policy.effective_max_attempts());
        let outcome =
            self.exchange_with_attempts(WireFrame::Forward16(frame), expects_backward, attempts)?;
        Ok((response_from_outcome(outcome.outcome), outcome.contended))
    }

    fn exchange_long(
        &mut self,
        frame: WireFrame,
        expects_backward: bool,
        attempts: u8,
    ) -> Result<(DaliResponse, bool), Frame24Fault> {
        if !self.supports(frame) {
            return Err(Frame24Fault::Unsupported);
        }
        let observation = self
            .exchange_with_attempts(frame, expects_backward, attempts)
            .map_err(fault24_from_error)?;
        Ok((response24_from_outcome(observation.outcome)?, observation.contended))
    }

    fn perform_exchange(
        &mut self,
        frame: WireFrame,
        expects_backward: bool,
        settle_us: u32,
    ) -> Result<ExchangeObservation, FrameError> {
        let mut t = self
            .transport
            .lock()
            .expect("DaliController: transport mutex poisoned (previous panic in transport code)");
        let foreign_before = t.foreign_activity();
        let outcome = match frame {
            WireFrame::Forward16(f) => t
                .exchange_frame_with_settle(f.raw(), expects_backward, settle_us)
                .map_err(|_| FrameError::TransportError)?,
            WireFrame::Forward24(bytes) => t
                .exchange_frame24_with_settle(bytes, expects_backward, settle_us)
                .map_err(|_| FrameError::TransportError)?,
            WireFrame::Forward32(bytes) => t
                .exchange_frame32_with_settle(bytes, expects_backward, settle_us)
                .map_err(|_| FrameError::TransportError)?,
        };
        let foreign_after = t.foreign_activity();
        Ok(ExchangeObservation {
            outcome,
            contended: foreign_after != foreign_before,
        })
    }

    // IEC 62386-101 §9.1.3, §9.1.4
    fn note_frame_transmitted(&mut self, outcome: TransferOutcome, priority: DaliPriority) {
        if matches!(
            outcome,
            TransferOutcome::BusBusy | TransferOutcome::Overtaken | TransferOutcome::Collision
        ) {
            return;
        }
        self.session.record_transmission(self.clock.as_ref());
        self.stray_half = None;
        self.at_step_boundary = false;
        self.note_unit_started();
        self.busy_since_release = true;
        self.wire_counters.note_frame_sent(priority as u8);
        self.note_settle_window(priority);
        let now = self.clock.monotonic_ms();
        self.renew_line_wait(now);
        self.tx.last_frame_at_ms = now;
        if self.tx.depth > 0 && !self.tx.first_frame_sent {
            self.tx.first_frame_sent = true;
            self.tx.first_frame_at_ms = now;
            self.wire_counters
                .note_transaction_started(self.wire_class as u8);
        }
    }

    fn note_outcome_counter(&self, outcome: TransferOutcome) {
        if outcome == TransferOutcome::Overtaken {
            self.wire_counters.bus_busy_voided.fetch_add(1, Relaxed);
        }
        let counter = match outcome {
            TransferOutcome::BusBusy | TransferOutcome::Overtaken => &self.wire_counters.bus_acquire_timeout,
            TransferOutcome::Collision => &self.wire_counters.collisions,
            TransferOutcome::ForeignInWindow => &self.wire_counters.foreign_in_window,
            TransferOutcome::CorruptedInWindow => &self.wire_counters.corrupted_in_window,
            TransferOutcome::Answer(_) | TransferOutcome::NoAnswer => return,
        };
        counter.fetch_add(1, Relaxed);
    }

    fn resolve_exchange_outcome(
        &mut self,
        exchange: ExchangeObservation,
        expects_backward: bool,
        attempt: u8,
        attempts: u8,
        frame: WireFrame,
    ) -> Result<Option<TransferOutcome>, FrameError> {
        if self.should_retry_contended_query_no_answer(exchange, expects_backward) {
            return self.retry_query_no_answer(attempt, attempts);
        }
        match exchange.outcome {
            TransferOutcome::Answer(_) | TransferOutcome::NoAnswer => Ok(Some(exchange.outcome)),
            TransferOutcome::Collision => self.retry_or_fail(attempt, attempts, FrameError::Collision),
            TransferOutcome::BusBusy | TransferOutcome::Overtaken => {
                self.retry_or_fail(attempt, attempts, FrameError::BusBusy)
            }
            TransferOutcome::ForeignInWindow | TransferOutcome::CorruptedInWindow
                if frame.is_long() =>
            {
                Ok(Some(exchange.outcome))
            }
            // IEC 62386-101 §8.2.5
            TransferOutcome::CorruptedInWindow if expects_backward => Ok(Some(exchange.outcome)),
            TransferOutcome::ForeignInWindow if expects_backward => {
                self.retry_or_fail(attempt, attempts, FrameError::Collision)
            }
            TransferOutcome::ForeignInWindow | TransferOutcome::CorruptedInWindow => {
                Ok(Some(TransferOutcome::NoAnswer))
            }
        }
    }

}

fn response_from_outcome(outcome: TransferOutcome) -> DaliResponse {
    match outcome {
        TransferOutcome::Answer(backward) => DaliResponse::Answer(backward),
        TransferOutcome::NoAnswer => DaliResponse::NoAnswer,
        TransferOutcome::CorruptedInWindow => DaliResponse::Violation,
        TransferOutcome::Collision
        | TransferOutcome::BusBusy
        | TransferOutcome::Overtaken
        | TransferOutcome::ForeignInWindow => DaliResponse::NoAnswer,
    }
}

fn fault24_from_error(error: FrameError) -> Frame24Fault {
    match error {
        FrameError::Preempted => Frame24Fault::Preempted,
        FrameError::Held(cause) => Frame24Fault::Held(cause),
        FrameError::Collision => Frame24Fault::Contended(Frame24Contention::Collision),
        FrameError::BusBusy => Frame24Fault::Contended(Frame24Contention::BusBusy),
        FrameError::ContendedNoAnswer => {
            Frame24Fault::Contended(Frame24Contention::ContendedNoAnswer)
        }
        FrameError::PairSplit => Frame24Fault::Contended(Frame24Contention::PairSplit),
        FrameError::TransportError | FrameError::BackwardTimeout | FrameError::BackwardNack => {
            Frame24Fault::Transport
        }
    }
}

fn response24_from_outcome(outcome: TransferOutcome) -> Result<DaliResponse, Frame24Fault> {
    match outcome {
        TransferOutcome::Collision => Err(Frame24Fault::Contended(Frame24Contention::Collision)),
        TransferOutcome::BusBusy | TransferOutcome::Overtaken => {
            Err(Frame24Fault::Contended(Frame24Contention::BusBusy))
        }
        TransferOutcome::ForeignInWindow => {
            Err(Frame24Fault::Contended(Frame24Contention::ForeignInWindow))
        }
        terminal => Ok(response_from_outcome(terminal)),
    }
}

fn response_if_expected(response: DaliResponse, expects_backward: bool) -> DaliResponse {
    if expects_backward {
        response
    } else {
        DaliResponse::NoAnswer
    }
}

#[cfg(test)]
mod tests;
