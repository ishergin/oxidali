use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dali2rust_bus::{BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{
    CommandEnvelope, ErrorCode, EventEnvelope, OperationStatus, OperationWorkerSignalEvent,
    Origin, OPERATION_TTL_MS,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::OperationReadPort;
use log::warn;

use super::apply_orchestrator_worker::ApplyWorker;

pub(crate) const CELL_OUTCOME_TIMEOUT_MS: u64 = 5_000;
pub(crate) const OUTCOME_TIMEOUT: &str = "outcome_timeout";
pub const PREEMPT_RETRIES: u8 = 16;
pub(crate) const SKIP_BATCH: usize = 8;
const INGRESS_BACKOFF_MS: [u64; 10] = [0, 25, 50, 100, 150, 200, 250, 250, 250, 250];

#[derive(Debug, Default)]
pub struct ApplyOrchestratorCounters {
    pub runs_started: AtomicU32,
    pub cells_published: AtomicU32,
    pub skips_published: AtomicU32,
    pub cell_retries: AtomicU32,
    pub outcome_timeouts: AtomicU32,
    pub ingress_backoffs: AtomicU32,
    pub runs_aborted: AtomicU32,
    pub runs_aborted_ended: AtomicU32,
    pub runs_aborted_deadline: AtomicU32,
    pub runs_aborted_closed: AtomicU32,
    pub ignored_commands: AtomicU32,
    pub terminal_signal_publish_failed: AtomicU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbortCause {
    Ended,
    Deadline,
    Closed,
}

impl ApplyOrchestratorCounters {
    pub fn note_aborted(&self, cause: AbortCause) {
        let part = match cause {
            AbortCause::Ended => &self.runs_aborted_ended,
            AbortCause::Deadline => &self.runs_aborted_deadline,
            AbortCause::Closed => &self.runs_aborted_closed,
        };
        part.fetch_add(1, Ordering::Relaxed);
        self.runs_aborted.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) type Failure = Option<(ErrorCode, String)>;

pub(crate) trait PacedCell: Copy {
    const OUTCOME_EVENT: &'static str;
    const SKIP: ErrorCode;
    const YIELDS: u8 = 0;

    fn is_bound(&self) -> bool;
    fn program_command(&self, run: &RunState<'_>) -> CommandEnvelope;
    fn synthetic_outcome(
        &self,
        run: &RunState<'_>,
        code: ErrorCode,
        message: &str,
    ) -> EventEnvelope;
    fn match_outcome(&self, ev: &EventEnvelope) -> Option<Option<(ErrorCode, String)>>;
    fn left_after(&self, _outcome: &EventEnvelope) -> Self {
        *self
    }
    fn describe(&self) -> String;
}

pub(crate) enum CellWait {
    Done { hard_error: Option<(ErrorCode, String)> },
    TimedOut,
    Aborted(AbortCause),
}

pub(crate) enum WaitStep {
    Continue,
    Done,
}

#[derive(Clone, Copy)]
pub(crate) struct RunState<'a> {
    pub ev_rx: &'a BusSubscriberRx,
    pub publisher: &'a BusPublisher,
    pub bus_id: BusId,
    pub counters: &'a ApplyOrchestratorCounters,
    pub workflow: u64,
    pub registry_adapter_id: u8,
    pub operation_key: &'a str,
    pub operations: &'a dyn OperationReadPort,
    deadline: Instant,
}

impl<'a> RunState<'a> {
    pub(crate) fn begin(
        cx: &ApplyWorker<'a>,
        workflow: u64,
        registry_adapter_id: u8,
        operation_key: &'a str,
    ) -> Self {
        Self {
            ev_rx: cx.ev_rx,
            publisher: cx.publisher,
            bus_id: cx.bus_id,
            counters: cx.counters,
            workflow,
            registry_adapter_id,
            operation_key,
            operations: cx.operations,
            deadline: Instant::now() + Duration::from_millis(u64::from(OPERATION_TTL_MS)),
        }
    }

    pub(crate) const fn for_adapter(&self, registry_adapter_id: u8) -> Self {
        Self { registry_adapter_id, ..*self }
    }

    pub(crate) fn operation_is_terminal(&self) -> bool {
        self.operations
            .operation_status(self.operation_key)
            .is_some_and(|status| {
                OperationStatus::from_rest_name(status.as_ref())
                    .is_some_and(OperationStatus::is_terminal)
            })
    }
}

pub(crate) fn execute_apply<C: PacedCell>(run: &RunState<'_>, diff: Option<Vec<C>>) {
    let Some(diff) = diff else {
        publish_terminal_signal(run, Some((ErrorCode::NotFound, "adapter_not_found".to_string())));
        return;
    };
    if run.operation_is_terminal() {
        return run.counters.note_aborted(AbortCause::Ended);
    }
    match pace_cells(run, &diff) {
        Ok(hard_error) => publish_terminal_signal(run, hard_error),
        Err(cause) => run.counters.note_aborted(cause),
    }
}

pub(crate) fn pace_cells<C: PacedCell>(run: &RunState<'_>, diff: &[C]) -> Result<Failure, AbortCause> {
    let mut hard_error: Option<(ErrorCode, String)> = None;
    let mut i = 0;
    while i < diff.len() {
        let (wait, advance) = if diff[i].is_bound() {
            (pace_one_cell(run, diff[i]), 1)
        } else {
            let batch_len = diff[i..]
                .iter()
                .take_while(|cell| !cell.is_bound())
                .count()
                .min(SKIP_BATCH);
            (pace_skip_batch(run, &diff[i..i + batch_len]), batch_len)
        };
        match wait {
            CellWait::Done { hard_error: err } => {
                if hard_error.is_none() {
                    hard_error = err;
                }
                i += advance;
            }
            CellWait::Aborted(cause) => return Err(cause),
            CellWait::TimedOut => {
                i += advance;
            }
        }
    }
    Ok(hard_error)
}

fn pace_skip_batch<C: PacedCell>(run: &RunState<'_>, cells: &[C]) -> CellWait {
    for cell in cells {
        run.counters.skips_published.fetch_add(1, Ordering::Relaxed);
        let skipped = cell.synthetic_outcome(run, C::SKIP, C::SKIP.rest_name());
        if !publish_with_backoff(run, BusChannel::Events, BusFrame::event(skipped)) {
            return CellWait::Done {
                hard_error: Some((
                    ErrorCode::CommandsIngressOverload,
                    "skip_ingress_overload".to_string(),
                )),
            };
        }
    }
    wait_skip_loopbacks(run, cells)
}

fn wait_skip_loopbacks<C: PacedCell>(run: &RunState<'_>, cells: &[C]) -> CellWait {
    let mut seen = vec![false; cells.len()];
    let mut remaining_cells = cells.len();
    if remaining_cells == 0 {
        return CellWait::Done { hard_error: None };
    }
    let wait_deadline = Instant::now() + Duration::from_millis(CELL_OUTCOME_TIMEOUT_MS);
    let wait = pump_events_until(run, wait_deadline, |ev| {
        if ev.meta.correlation_id != run.workflow {
            return WaitStep::Continue;
        }
        for (idx, cell) in cells.iter().enumerate() {
            if !seen[idx] && cell.match_outcome(ev).is_some() {
                seen[idx] = true;
                remaining_cells -= 1;
                break;
            }
        }
        if remaining_cells == 0 {
            WaitStep::Done
        } else {
            WaitStep::Continue
        }
    });
    match wait {
        CellWait::TimedOut => {
            run.counters.outcome_timeouts.fetch_add(1, Ordering::Relaxed);
            warn!(
                "apply-orchestrator: {remaining_cells} skip loopbacks not observed before timeout"
            );
            CellWait::Done { hard_error: None }
        }
        other => other,
    }
}

pub(crate) fn pace_one_cell<C: PacedCell>(run: &RunState<'_>, cell: C) -> CellWait {
    debug_assert!(
        super::apply_orchestrator_worker::APPLY_ORCHESTRATOR_HANDLED_EVENTS
            .contains(&C::OUTCOME_EVENT),
        "a paced family must be routed its own outcome kind (ADR-015)",
    );
    let mut left = cell;
    for _ in 0..C::YIELDS {
        match pace_until_an_outcome(run, &mut left) {
            CellWait::Done { hard_error: Some((ErrorCode::Preempted, _)) } => {
                run.counters.cell_retries.fetch_add(1, Ordering::Relaxed);
            }
            ended => return ended,
        }
    }
    pace_until_an_outcome(run, &mut left)
}

fn pace_until_an_outcome<C: PacedCell>(run: &RunState<'_>, cell: &mut C) -> CellWait {
    for attempt in 0..2 {
        if attempt > 0 {
            run.counters.cell_retries.fetch_add(1, Ordering::Relaxed);
        }
        let command = cell.program_command(run);
        run.counters.cells_published.fetch_add(1, Ordering::Relaxed);
        if !publish_with_backoff(run, BusChannel::Commands, BusFrame::command(command)) {
            return synthesize_failed_outcome(run, *cell, "cell_ingress_overload");
        }
        match wait_for_cell_outcome(run, cell) {
            CellWait::TimedOut => {
                run.counters.outcome_timeouts.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            done => return done,
        }
    }
    synthesize_failed_outcome(run, *cell, OUTCOME_TIMEOUT)
}

fn synthesize_failed_outcome<C: PacedCell>(
    run: &RunState<'_>,
    mut cell: C,
    message: &'static str,
) -> CellWait {
    let outcome = cell.synthetic_outcome(run, ErrorCode::ExecutionFailed, message);
    if !publish_with_backoff(run, BusChannel::Events, BusFrame::event(outcome)) {
        warn!(
            "apply-orchestrator: failed to publish synthetic outcome for {}",
            cell.describe()
        );
    }
    match wait_for_cell_outcome(run, &mut cell) {
        CellWait::Aborted(cause) => CellWait::Aborted(cause),
        _ => CellWait::Done {
            hard_error: Some((ErrorCode::ExecutionFailed, message.to_string())),
        },
    }
}

fn wait_for_cell_outcome<C: PacedCell>(run: &RunState<'_>, cell: &mut C) -> CellWait {
    let mut hard_error: Option<(ErrorCode, String)> = None;
    let wait_deadline = Instant::now() + Duration::from_millis(CELL_OUTCOME_TIMEOUT_MS);
    let wait = pump_events_until(run, wait_deadline, |ev| {
        if ev.meta.correlation_id != run.workflow {
            return WaitStep::Continue;
        }
        let Some(outcome_error) = cell.match_outcome(ev) else {
            return WaitStep::Continue;
        };
        hard_error = outcome_error;
        *cell = cell.left_after(ev);
        WaitStep::Done
    });
    match wait {
        CellWait::Done { .. } => CellWait::Done { hard_error },
        other => other,
    }
}

pub(crate) fn pump_events_until(
    run: &RunState<'_>,
    wait_deadline: Instant,
    mut on_event: impl FnMut(&EventEnvelope) -> WaitStep,
) -> CellWait {
    loop {
        if Instant::now() >= run.deadline {
            return CellWait::Aborted(AbortCause::Deadline);
        }
        if run.operation_is_terminal() {
            return CellWait::Aborted(AbortCause::Ended);
        }
        let remaining = wait_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return CellWait::TimedOut;
        }
        let frame = match run.ev_rx.recv_timeout(remaining.min(ABORT_POLL)) {
            Ok(frame) => frame,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if Instant::now() >= wait_deadline {
                    return CellWait::TimedOut;
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return CellWait::Aborted(AbortCause::Closed)
            }
        };
        let BusFrame::Event(ev_arc) = frame else {
            continue;
        };
        if matches!(on_event(ev_arc.as_ref()), WaitStep::Done) {
            return CellWait::Done { hard_error: None };
        }
    }
}

const ABORT_POLL: Duration = Duration::from_millis(250);


pub(crate) fn publish_terminal_signal(run: &RunState<'_>, hard_error: Option<(ErrorCode, String)>) {
    let signal = match hard_error {
        None => OperationWorkerSignalEvent::succeeded(run.workflow),
        Some((code, message)) => {
            OperationWorkerSignalEvent::failed(run.workflow, code, message.as_str())
        }
    };
    let ev = event_envelope(
        SOURCE_ID_UNSPECIFIED,
        run.workflow,
        run.bus_id.0,
        Some(Origin::Internal),
        signal,
    );
    if !publish_with_backoff(run, BusChannel::Events, BusFrame::event(ev)) {
        note_terminal_signal_dropped(run.counters, run.operation_key);
    }
}

pub(crate) fn note_terminal_signal_dropped(
    counters: &ApplyOrchestratorCounters,
    operation_key: &str,
) {
    counters
        .terminal_signal_publish_failed
        .fetch_add(1, Ordering::Relaxed);
    warn!("apply-orchestrator: terminal signal publish dropped after backoff for {operation_key}");
}

pub const APPLY_ORCHESTRATOR_REQUIRED_EVENTS: &[&str] = &[
    "OperationWorkerSignalEvent",
    "ClusterLampsProgressEvent",
    "DaliGroupMembershipProgrammedEvent",
    "DaliSceneProgrammedEvent",
    "DaliAttributesWrittenEvent",
    "RoomFadeOutcomeEvent",
];

pub(crate) fn publish_with_backoff(run: &RunState<'_>, channel: BusChannel, frame: BusFrame) -> bool {
    debug_assert!(
        !matches!(frame, BusFrame::Event(ref ev)
            if !APPLY_ORCHESTRATOR_REQUIRED_EVENTS.contains(&ev.payload.variant_name())),
        "an event published on the required path is missing from \
         APPLY_ORCHESTRATOR_REQUIRED_EVENTS",
    );
    let outcome = dali2rust_bus::publish_required(
        run.publisher,
        channel,
        frame,
        &INGRESS_BACKOFF_MS,
        dali2rust_bus::REQUIRED_PUBLISH_UNCAPPED,
        "apply-orchestrator",
    );
    if outcome.retries > 0 {
        run.counters
            .ingress_backoffs
            .fetch_add(outcome.retries, Ordering::Relaxed);
    }
    outcome.queued
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABORT_CAUSES: [AbortCause; 3] = [AbortCause::Ended, AbortCause::Deadline, AbortCause::Closed];

    fn abort_parts(counters: &ApplyOrchestratorCounters) -> [u32; 3] {
        [&counters.runs_aborted_ended, &counters.runs_aborted_deadline, &counters.runs_aborted_closed]
            .map(|part| part.load(Ordering::Relaxed))
    }

    #[test]
    fn each_abort_cause_adds_to_its_own_part_and_once_to_the_total() {
        for (index, cause) in ABORT_CAUSES.into_iter().enumerate() {
            let counters = ApplyOrchestratorCounters::default();
            counters.note_aborted(cause);
            let mut expected = [0; 3];
            expected[index] = 1;
            assert_eq!(abort_parts(&counters), expected, "{cause:?}");
            assert_eq!(counters.runs_aborted.load(Ordering::Relaxed), 1, "{cause:?}");
        }
    }

    #[test]
    fn the_abort_parts_sum_to_the_total() {
        let counters = ApplyOrchestratorCounters::default();
        for (repeats, cause) in [(1, AbortCause::Ended), (2, AbortCause::Deadline), (4, AbortCause::Closed)] {
            (0..repeats).for_each(|_| counters.note_aborted(cause));
        }
        assert_eq!(abort_parts(&counters), [1, 2, 4]);
        assert_eq!(counters.runs_aborted.load(Ordering::Relaxed), abort_parts(&counters).iter().sum::<u32>());
    }

    #[test]
    fn terminal_signal_drop_is_counted() {
        let counters = ApplyOrchestratorCounters::default();
        note_terminal_signal_dropped(&counters, "grp-apply-0-1");
        note_terminal_signal_dropped(&counters, "grp-apply-0-1");
        assert_eq!(
            counters
                .terminal_signal_publish_failed
                .load(Ordering::Relaxed),
            2
        );
    }
}
