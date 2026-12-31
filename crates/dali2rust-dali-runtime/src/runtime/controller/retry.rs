use super::*;

const LINE_WAIT_TRANSACTIONS: u64 = 3;
pub(super) const LINE_WAIT_MS: u64 = LINE_WAIT_TRANSACTIONS * TRANSACTION_BUDGET_MS;

#[derive(Debug, Clone, Copy)]
pub(super) struct LineWaitScope {
    wait: LineWait,
    since_ms: u64,
}

impl<T: DaliTransport + Send> DaliController<T> {
    pub(super) fn next_retry_jitter(&mut self) -> u64 {
        let mut state = self.retry_seed;
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        if state == 0 {
            state = 1;
        }
        self.retry_seed = state;
        state
    }

    pub(super) fn exchange_with_attempts(
        &mut self,
        frame: WireFrame,
        expects_backward: bool,
        attempts: u8,
    ) -> Result<ExchangeObservation, FrameError> {
        if let Some(error) = self.unit_broken_by() {
            return Err(error);
        }
        let opened = self.open_line_wait(LineWait::SinceTheLastFrame);
        let exchanged = self.exchange_within_the_wait(frame, expects_backward, attempts);
        self.close_line_wait(opened);
        exchanged
    }

    #[inline(always)]
    fn exchange_within_the_wait(
        &mut self,
        frame: WireFrame,
        expects_backward: bool,
        attempts: u8,
    ) -> Result<ExchangeObservation, FrameError> {
        let mut contended = false;
        let mut attempt = 0;
        while attempt < attempts {
            let under_way = self.unit_under_way();
            let exchange = self.try_once(frame, expects_backward)?;
            contended |= exchange.contended;
            if self.waits_for_the_line(exchange.outcome) {
                continue;
            }
            self.note_outcome_counter(exchange.outcome);
            self.tap_exchange(frame, exchange.outcome, attempt);
            self.cut_into(under_way, exchange.outcome)?;
            if let Some(result) =
                self.resolve_exchange_outcome(exchange, expects_backward, attempt, attempts, frame)?
            {
                return Ok(ExchangeObservation {
                    outcome: result,
                    contended,
                });
            }
            attempt += 1;
        }
        self.wire_counters.retry_exhausted.fetch_add(1, Relaxed);
        Err(FrameError::TransportError)
    }

    fn try_once(&mut self, frame: WireFrame, expects_backward: bool) -> Result<ExchangeObservation, FrameError> {
        self.stop_before_frame()?;
        if self.wait_out_stray_half(frame) {
            self.stop_before_frame()?;
        }
        self.credit_natural_release();
        let (priority, settle_us) = self.next_settle();
        self.session_wait(settle_us)?;
        let exchange = self.perform_exchange(frame, expects_backward, settle_us)?;
        self.note_frame_transmitted(exchange.outcome, priority);
        Ok(exchange)
    }

    // IEC 62386-101 §9.1.2
    fn waits_for_the_line(&self, outcome: TransferOutcome) -> bool {
        outcome == TransferOutcome::Overtaken
            && !self.tx.first_frame_sent
            && !self.lease.as_ref().is_some_and(WireLease::should_yield)
            && self.line_wait.is_some_and(|scope| !self.is_over(scope))
    }

    fn is_over(&self, scope: LineWaitScope) -> bool {
        self.clock.monotonic_ms().saturating_sub(scope.since_ms) >= LINE_WAIT_MS
    }

    pub(super) fn past_the_deadline_of_the_command(&self) -> bool {
        self.line_wait.is_some_and(|scope| scope.wait == LineWait::WholeCommand && self.is_over(scope))
    }

    pub(super) fn open_line_wait(&mut self, wait: LineWait) -> bool {
        let opens = self.line_wait.is_none();
        if opens {
            self.line_wait = Some(LineWaitScope { wait, since_ms: self.clock.monotonic_ms() });
        }
        opens
    }

    pub(super) fn close_line_wait(&mut self, opened: bool) {
        if opened {
            self.line_wait = None;
        }
    }

    pub(super) fn renew_line_wait(&mut self, now_ms: u64) {
        if let Some(scope) = self.line_wait.as_mut().filter(|scope| scope.wait == LineWait::SinceTheLastFrame) {
            scope.since_ms = now_ms;
        }
    }

    pub(super) fn reopen_line_wait(&mut self) {
        let since_ms = self.clock.monotonic_ms();
        if let Some(scope) = self.line_wait.as_mut() {
            scope.since_ms = since_ms;
        }
    }

    fn stop_before_frame(&self) -> Result<(), FrameError> {
        if let Some(cause) = self.held_by() {
            return Err(FrameError::Held(cause));
        }
        if self.must_yield() {
            return Err(FrameError::Preempted);
        }
        Ok(())
    }

    pub(super) fn should_retry_contended_query_no_answer(
        &self,
        exchange: ExchangeObservation,
        expects_backward: bool,
    ) -> bool {
        expects_backward
            && exchange.outcome == TransferOutcome::NoAnswer
            && exchange.contended
            && self.retry_policy.query_contention_retry
    }

    pub(super) fn retry_query_no_answer(
        &mut self,
        attempt: u8,
        attempts: u8,
    ) -> Result<Option<TransferOutcome>, FrameError> {
        log::info!("DALI session: retrying query after contended no-answer");
        self.retry_or_fail(attempt, attempts, FrameError::ContendedNoAnswer)
    }

    pub(super) fn retry_or_fail(
        &mut self,
        attempt: u8,
        attempts: u8,
        error: FrameError,
    ) -> Result<Option<TransferOutcome>, FrameError> {
        if !self.has_retry_remaining(attempt, attempts) || self.past_the_deadline_of_the_command() {
            self.break_unit(error);
            return Err(error);
        }
        self.wire_counters.exchange_retries.fetch_add(1, Relaxed);
        let retry_index = attempt;
        let jitter = self.next_retry_jitter();
        let delay = self.retry_delay_for(error, retry_index, jitter);
        if !delay.is_zero() {
            self.clock.sleep(delay);
        }
        Ok(None)
    }

    fn has_retry_remaining(&self, attempt: u8, attempts: u8) -> bool {
        attempt.saturating_add(1) < attempts
    }

    pub(super) fn retry_delay_for(
        &self,
        error: FrameError,
        retry_index: u8,
        jitter: u64,
    ) -> Duration {
        if matches!(error, FrameError::Collision | FrameError::ContendedNoAnswer) {
            return Duration::ZERO;
        }
        self.retry_policy.backoff_delay(retry_index, jitter)
    }
}

pub(super) fn unit_retryable(error: FrameError) -> bool {
    matches!(
        error,
        FrameError::Collision
            | FrameError::BusBusy
            | FrameError::ContendedNoAnswer
            | FrameError::PairSplit
    )
}
