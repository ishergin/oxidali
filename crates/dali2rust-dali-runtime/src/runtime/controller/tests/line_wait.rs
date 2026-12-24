use core::sync::atomic::AtomicBool;

use dali2rust_contracts::msg::{ColorMode, ColorValue, LightSetpoint, PowerState};
use dali2rust_domain::dali::controller::LineWait;
use dali2rust_platform::dali::{WireLease, WirePriority, YieldGranularity};

use super::*;
use crate::runtime::executor::target_state::{
    apply_short_target_state, apply_with_sequence_retry, ColorWritePolicy,
};

const TRY_MS: u64 = 30;
const TRIES_AFTER_THE_WAIT: u64 = 8;
const OPERATOR_COMES_AT_TRY: usize = 3;
const PRODUCTION_SEQUENCE_RETRIES: u8 = 1;

type Prevents = dyn Fn(usize, u64) -> Option<(TransferOutcome, u64)> + Send;

struct ContestedLine {
    inner: MockDaliTransport,
    now_ms: Arc<AtomicU64>,
    prevents: Box<Prevents>,
    on_try: Box<dyn Fn(usize) + Send>,
    tries: usize,
}

impl ContestedLine {
    fn prevented(&mut self) -> Option<TransferOutcome> {
        self.tries += 1;
        (self.on_try)(self.tries);
        let prevented = (self.prevents)(self.tries, self.now_ms.load(Ordering::SeqCst));
        self.now_ms.fetch_add(prevented.map_or(TRY_MS, |(_, took_ms)| took_ms), Ordering::SeqCst);
        prevented.map(|(outcome, _)| outcome)
    }
}

impl DaliTransport for ContestedLine {
    type Error = <MockDaliTransport as DaliTransport>::Error;

    fn exchange_frame_with_settle(&mut self, frame: u16, asks: bool, idle_us: u32) -> Result<TransferOutcome, Self::Error> {
        if let Some(outcome) = self.prevented() {
            return Ok(outcome);
        }
        self.inner.exchange_frame_with_settle(frame, asks, idle_us)
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        asks: bool,
        idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        if let Some(outcome) = self.prevented() {
            return Ok(outcome);
        }
        self.inner.exchange_frame24_with_settle(frame, asks, idle_us)
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

type Line = Arc<Mutex<ContestedLine>>;

struct Contest {
    line: Line,
    now_ms: Arc<AtomicU64>,
    controller: DaliController<ContestedLine>,
}

impl Contest {
    fn new(lets_through: impl Fn(usize) -> bool + Send + 'static, on_try: impl Fn(usize) + Send + 'static) -> Self {
        Self::on_a_line_that(move |tried, _| (!lets_through(tried)).then_some((TransferOutcome::Overtaken, TRY_MS)), on_try)
    }

    fn on_a_line_that(
        prevents: impl Fn(usize, u64) -> Option<(TransferOutcome, u64)> + Send + 'static,
        on_try: impl Fn(usize) + Send + 'static,
    ) -> Self {
        let now_ms = Arc::new(AtomicU64::new(0));
        let line = Arc::new(Mutex::new(ContestedLine {
            inner: MockDaliTransport::new(),
            now_ms: Arc::clone(&now_ms),
            prevents: Box::new(prevents),
            on_try: Box::new(on_try),
            tries: 0,
        }));
        let clock = Box::new(ManualClock { now_ms: Arc::clone(&now_ms) });
        let controller = DaliController::new(Arc::clone(&line), clock);
        Self { line, now_ms, controller }
    }

    fn never_free() -> Self {
        Self::new(|_| false, |_| ())
    }

    fn took_ms(&mut self, job: impl FnOnce(&mut DaliController<ContestedLine>)) -> u64 {
        let from = self.now_ms.load(Ordering::SeqCst);
        job(&mut self.controller);
        self.now_ms.load(Ordering::SeqCst) - from
    }

    fn sent(&self) -> usize {
        self.line.lock().unwrap().inner.sent_frames().len()
    }
}

fn warm_white() -> LightSetpoint {
    let color = ColorValue { mode: ColorMode::Cct, color_temperature_kelvin: 2_700, ..ColorValue::default() };
    LightSetpoint { power: PowerState::On, level: Some(100), color: Some(color) }
}

fn set_target_state(c: &mut DaliController<ContestedLine>) {
    let _ = apply_with_sequence_retry(c, PRODUCTION_SEQUENCE_RETRIES, |c| {
        apply_short_target_state(c, 1, &warm_white(), ColorWritePolicy::NONE)
    });
}

#[test]
fn every_kind_of_work_gives_a_line_that_is_never_free_one_wait() {
    type Job = fn(&mut DaliController<ContestedLine>);
    let jobs: [(&str, Job); 5] = [
        ("query", |c| assert!(c.send_command(&query_status_command(1)).is_err())),
        ("send-twice pair", |c| assert!(c.send_command(&reset_short_0()).is_err())),
        ("24-bit pair", |c| assert!(c.send_frame24_twice(PROBE_24).is_err())),
        ("transaction", |c| assert!(c.transaction(|c| c.send_command(&query_status_command(1))).is_err())),
        ("unit", |c| assert!(c.unit(|c| c.send_command(&query_status_command(1))).is_err())),
    ];
    for (what, job) in jobs {
        let mut contest = Contest::never_free();
        for round in 0..2 {
            let took = contest.took_ms(job);
            let limit = LINE_WAIT_MS + TRIES_AFTER_THE_WAIT * TRY_MS;
            assert!((LINE_WAIT_MS..=limit).contains(&took), "{what}, round {round}: {took} ms");
        }
    }
}

#[test]
fn a_lamp_command_gives_up_before_its_client_does() {
    let deadline = dali2rust_bus::BusConfig::default().confirmation_timeout_ms;
    let mut contest = Contest::never_free();
    let took = contest.took_ms(|c| c.with_line_wait(LineWait::WholeCommand, set_target_state));
    assert!((LINE_WAIT_MS..deadline).contains(&took), "{took} ms of {deadline}");
}

// IEC 62386-101 §9.1.4
#[test]
fn past_its_deadline_a_lamp_command_starts_nothing_again() {
    const LINE_FREE_AT_MS: u64 = 1_170;
    const CUT_AT_FRAME: usize = 6;
    const ACQUIRE_TIMEOUT_MS: u64 = 500;
    let deadline = dali2rust_bus::BusConfig::default().confirmation_timeout_ms;
    let sent = std::sync::atomic::AtomicUsize::new(0);
    let cut_at_the_sixth = move |_, now_ms| {
        if now_ms < LINE_FREE_AT_MS {
            return Some((TransferOutcome::Overtaken, TRY_MS));
        }
        let frame = sent.fetch_add(1, Ordering::SeqCst) + 1;
        (frame % CUT_AT_FRAME == 0).then_some((TransferOutcome::Collision, TRY_MS))
    };
    let mut contest = Contest::on_a_line_that(cut_at_the_sixth, |_| ());
    let took = contest.took_ms(|c| c.with_line_wait(LineWait::WholeCommand, set_target_state));
    assert_eq!(contest.sent(), CUT_AT_FRAME - 1, "one run of the command");
    assert!(took < LINE_FREE_AT_MS + (CUT_AT_FRAME as u64 + 1) * TRY_MS, "{took} ms");

    let mut contest = Contest::on_a_line_that(|_, _| Some((TransferOutcome::BusBusy, ACQUIRE_TIMEOUT_MS)), |_| ());
    let took = contest.took_ms(|c| c.with_line_wait(LineWait::WholeCommand, set_target_state));
    assert_eq!(took, LINE_WAIT_MS.next_multiple_of(ACQUIRE_TIMEOUT_MS), "the try under way at the deadline is the last");
    assert!(took < deadline);
}

#[test]
fn a_long_job_repeats_its_unit_however_long_it_has_lasted() {
    const LINE_FREE_AT_MS: u64 = 1_170;
    let broken = AtomicBool::new(false);
    let mut contest = Contest::on_a_line_that(
        move |_, now_ms| match now_ms {
            ..LINE_FREE_AT_MS => Some((TransferOutcome::Overtaken, TRY_MS)),
            _ => (!broken.swap(true, Ordering::SeqCst)).then_some((TransferOutcome::Collision, TRY_MS)),
        },
        |_| (),
    );
    assert!(contest.controller.unit(|c| c.send_command(&query_status_command(1))).is_ok());
}

#[test]
fn a_command_that_must_answer_soon_waits_once_and_a_long_job_waits_anew_after_each_frame() {
    const FRAMES: usize = 6;
    const TRIES_PER_FRAME: usize = 30;
    let asked = |wait: LineWait| {
        let mut contest = Contest::new(|tried| tried % TRIES_PER_FRAME == 0, |_| ());
        let mut answered = 0;
        let took = contest.took_ms(|c| {
            c.with_line_wait(wait, |c| {
                answered = (0..FRAMES).filter(|_| c.send_command(&query_status_command(1)).is_ok()).count();
            });
        });
        (answered, took)
    };
    assert_eq!(asked(LineWait::SinceTheLastFrame).0, FRAMES);
    let (answered, took) = asked(LineWait::WholeCommand);
    assert_eq!(answered, 1, "the second wait would pass the whole command's limit");
    assert!(took <= LINE_WAIT_MS + (FRAMES as u64) * 3 * TRY_MS, "{took} ms");
}

#[test]
fn step_work_that_is_still_waiting_for_the_line_yields_to_an_operator() {
    let gate = Arc::new(dali2rust_platform::dali::WireActivity::new());
    let arrival = Arc::clone(&gate);
    let mut contest = Contest::new(|_| false, move |tried| {
        if tried == OPERATOR_COMES_AT_TRY {
            arrival.note_arrival(WirePriority::Interactive);
        }
    });
    let mut outcome = Ok(DaliResponse::NoAnswer);
    let took = contest.took_ms(|c| {
        outcome = c.with_wire_lease(step_lease(&gate), |c| c.step(|c| c.send_command(&query_status_command(1))));
    });
    assert_eq!(outcome, Err(FrameError::Preempted));
    assert_eq!(took, OPERATOR_COMES_AT_TRY as u64 * TRY_MS);
    assert_eq!(contest.sent(), 0);
}

#[test]
fn work_that_cannot_yield_stops_waiting_once_an_operator_waits_behind_it() {
    const FRAMES: usize = 10;
    const FREE_ONCE_IN: usize = 36;
    for granularity in [YieldGranularity::Step, YieldGranularity::Never] {
        let gate = Arc::new(dali2rust_platform::dali::WireActivity::new());
        let arrival = Arc::clone(&gate);
        let operator_comes_at = FREE_ONCE_IN + 1;
        let mut contest = Contest::new(
            |tried| tried % FREE_ONCE_IN == 0,
            move |tried| {
                if tried == operator_comes_at {
                    arrival.note_arrival(WirePriority::Interactive);
                }
            },
        );
        let lease = WireLease::new(Arc::clone(&gate), WirePriority::Attended, granularity);
        let mut outcomes = Vec::new();
        let took = contest.took_ms(|c| {
            c.with_wire_lease(lease, |c| {
                c.step(|c| outcomes.extend((0..FRAMES).map(|_| c.send_command(&query_status_command(1)))));
            });
        });
        let held_up = took - operator_comes_at as u64 * TRY_MS;
        let attempts = u64::from(RetryPolicy::default().effective_max_attempts());
        assert!(held_up <= FRAMES as u64 * attempts * TRY_MS, "{granularity:?}: the operator waited {held_up} ms");
        assert!(outcomes[0].is_ok(), "alone, the job waited for the line");
        assert!(!outcomes.contains(&Err(FrameError::Preempted)), "{granularity:?}: a started step is never cut");
    }
}

struct HeldOnce(Arc<AtomicBool>);

impl WireHold for HeldOnce {
    fn held(&self) -> Option<HoldCause> {
        self.0.load(Ordering::SeqCst).then_some(HoldCause::Quiescent)
    }
}

#[test]
fn a_step_that_is_still_waiting_for_the_line_honours_a_quiescent_hold() {
    let quiet = Arc::new(AtomicBool::new(false));
    let begins = Arc::clone(&quiet);
    let mut contest = Contest::new(|_| false, move |tried| {
        begins.fetch_or(tried == OPERATOR_COMES_AT_TRY, Ordering::SeqCst);
    });
    let hold = Arc::new(HeldOnce(quiet));
    let outcome = contest.controller.with_wire_hold(hold, |c| c.step(|c| c.send_command(&query_status_command(1))));
    assert_eq!(outcome, Err(FrameError::Held(HoldCause::Quiescent)));
    assert_eq!(contest.line.lock().unwrap().tries, OPERATOR_COMES_AT_TRY);
}

#[test]
fn waiting_is_no_failure_and_only_giving_up_is_counted() {
    let mut contest = Contest::new(|tried| tried > 10, |_| ());
    assert!(contest.controller.send_command(&query_status_command(1)).is_ok());
    let counted = |c: &DaliController<ContestedLine>| {
        (c.wire_counters.bus_acquire_timeout.load(Ordering::Relaxed), c.wire_counters.bus_busy_voided.load(Ordering::Relaxed))
    };
    assert_eq!(counted(&contest.controller), (0, 0));

    let mut contest = Contest::never_free();
    contest.controller.retry_policy = retry_policy(1);
    assert!(contest.controller.send_command(&query_status_command(1)).is_err());
    assert_eq!(counted(&contest.controller), (1, 1), "the total is the sum of its causes");
}
