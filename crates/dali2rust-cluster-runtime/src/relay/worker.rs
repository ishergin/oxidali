use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::PoisonError;
use std::time::Duration;

use dali2rust_bus::{publish_required, BusChannel, BusFrame, PublishResult, REQUIRED_PUBLISH_BACKOFF_MS};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{fixed_text_32, ClusterRelayOutcome, ClusterRelayOutcomeEvent, EventEnvelope, Origin};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::cluster_relay::RelayJob;
use dali2rust_platform::http_fetch::FetchRequest;
use dali2rust_platform::liveness::{elapsed_ms, monotonic_ms};

use super::queue::{Shared, Unknown};
use super::verdict::{classify, Verdict};

const RELAY_PUBLISH_BUDGET_MS: u32 = 100;

const CONTROLLER_PASSIVE: &str = "controller_passive";

const NODE_SILENT: &str = "cluster_node_silent";

const NO_ADDRESS: &str = "cluster_no_address";

const OUTLIVED: &str = "outlived";

enum Step {
    Job(Box<RelayJob>),
    Judge,
    Closed,
}

struct Running<'a>(&'a Shared);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut queue = self.0.lock();
        if let Some(key) = queue.in_flight.take() {
            queue.release(key);
        }
        queue.started = false;
    }
}

pub(super) fn serve(shared: &Shared) {
    let _running = Running(shared);
    loop {
        match next(shared) {
            Step::Job(job) => {
                run(shared, &job);
                judge(shared);
            }
            Step::Judge => judge(shared),
            Step::Closed => return,
        }
    }
}

fn next(shared: &Shared) -> Step {
    let every = Duration::from_millis(u64::from(shared.ports.composition.timing.judge_every_ms));
    let mut queue = shared.lock();
    loop {
        if queue.closed {
            return Step::Closed;
        }
        if let Some(job) = queue.jobs.pop_front() {
            queue.in_flight = Some(job.key);
            return Step::Job(job);
        }
        if queue.unknown.is_empty() {
            queue = shared.arrived.wait(queue).unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        let (guard, waited) = shared.arrived.wait_timeout(queue, every).unwrap_or_else(PoisonError::into_inner);
        queue = guard;
        if waited.timed_out() {
            return Step::Judge;
        }
    }
}

fn run(shared: &Shared, job: &RelayJob) {
    let (verdict, sent_ms) = match before_send(shared, job) {
        Err(verdict) => (verdict, monotonic_ms()),
        Ok(base) => {
            announce_sent(shared, job);
            let sent_ms = monotonic_ms();
            (exchange(shared, job, &base), sent_ms)
        }
    };
    publish(shared, job.workflow, job.node, &verdict);
    let mut queue = shared.lock();
    queue.in_flight = None;
    if verdict.outcome == ClusterRelayOutcome::Unknown {
        queue.unknown.push(unknown(job, verdict, sent_ms));
    } else {
        queue.release(job.key);
    }
    shared.ports.counters.relays_unknown_open.store(open_count(queue.unknown.len()), Relaxed);
}

fn before_send(shared: &Shared, job: &RelayJob) -> Result<String, Verdict> {
    let unreachable = |cause| Verdict::caused(ClusterRelayOutcome::Unreachable, 0, cause);
    if shared.standby() {
        return Err(unreachable(CONTROLLER_PASSIVE));
    }
    let view = shared.ports.presence.heard_node(job.node).filter(|view| view.live);
    let view = view.ok_or_else(|| unreachable(NODE_SILENT))?;
    shared.ports.composition.address.base_url(view.node, view.source).ok_or_else(|| unreachable(NO_ADDRESS))
}

fn exchange(shared: &Shared, job: &RelayJob, base: &str) -> Verdict {
    let composition = &shared.ports.composition;
    let path = core::str::from_utf8(job.path.as_slice()).unwrap_or_default();
    let request =
        FetchRequest { method: job.method.as_str(), path, body: job.body.as_slice(), bounds: composition.timing.bounds };
    classify(&job.expect, composition.fetch.exchange(base, &request))
}

fn unknown(job: &RelayJob, verdict: Verdict, sent_ms: u32) -> Unknown {
    Unknown {
        workflow: job.workflow,
        key: job.key,
        node: job.node,
        expect: job.expect.clone(),
        sent_ms,
        ended_ms: monotonic_ms(),
        cause: verdict.error,
        status: verdict.status,
    }
}

fn judge(shared: &Shared) {
    for (ended, outcome) in resolved(shared) {
        let verdict = Verdict { outcome, status: ended.status, error: ended.cause, message: String::new() };
        publish(shared, ended.workflow, ended.node, &verdict);
    }
}

fn resolved(shared: &Shared) -> Vec<(Unknown, ClusterRelayOutcome)> {
    let timing = shared.ports.composition.timing;
    let now_ms = monotonic_ms();
    let mut queue = shared.lock();
    let mut ended = Vec::new();
    let mut index = 0;
    while let Some(open) = queue.unknown.get(index) {
        let Some(outcome) = judged(shared, open, now_ms, timing.settle_ms, timing.unknown_ttl_ms) else {
            index += 1;
            continue;
        };
        let open = queue.unknown.swap_remove(index);
        queue.release(open.key);
        ended.extend(outcome.map(|outcome| (open, outcome)));
    }
    shared.ports.counters.relays_unknown_open.store(open_count(queue.unknown.len()), Relaxed);
    ended
}

fn judged(shared: &Shared, open: &Unknown, now_ms: u32, settle_ms: u32, ttl_ms: u32) -> Option<Option<ClusterRelayOutcome>> {
    let since_ended = elapsed_ms(now_ms, open.ended_ms);
    if since_ended >= ttl_ms {
        log::warn!("cluster relay to node {} {}: no announcement resolved it", open.node, OUTLIVED);
        return Some(None);
    }
    let shown = shared.ports.shown.judge_shown(open.node, &open.expect, now_ms)?;
    let opened_after_send = shown.opened_age_ms < elapsed_ms(now_ms, open.sent_ms);
    if shown.holds && opened_after_send {
        return Some(Some(ClusterRelayOutcome::Applied));
    }
    let opened_after_settle = shown.opened_age_ms.saturating_add(settle_ms) <= since_ended;
    opened_after_settle.then_some(Some(ClusterRelayOutcome::NotApplied))
}

fn announce_sent(shared: &Shared, job: &RelayJob) {
    let sent = Verdict::caused(ClusterRelayOutcome::Sent, 0, "");
    count(&shared.ports.counters, sent.outcome);
    let frame = BusFrame::event(envelope_of(shared, job.workflow, job.node, &sent));
    if shared.ports.publisher.try_publish(BusChannel::Events, frame) != PublishResult::Queued {
        log::debug!("cluster relay to node {}: the sent step was not queued", job.node);
    }
}

fn envelope_of(shared: &Shared, workflow: u64, node: u8, verdict: &Verdict) -> EventEnvelope {
    let event = ClusterRelayOutcomeEvent {
        workflow_correlation_id: workflow,
        node,
        outcome: verdict.outcome,
        status: verdict.status,
        error: fixed_text_32(&verdict.error),
        message: fixed_text_32(&verdict.message),
    };
    event_envelope(SOURCE_ID_UNSPECIFIED, workflow, shared.ports.bus_id.0, Some(Origin::Cluster), event)
}

fn publish(shared: &Shared, workflow: u64, node: u8, verdict: &Verdict) {
    count(&shared.ports.counters, verdict.outcome);
    let envelope = envelope_of(shared, workflow, node, verdict);
    let outcome = publish_required(
        &shared.ports.publisher,
        BusChannel::Events,
        BusFrame::event(envelope),
        &REQUIRED_PUBLISH_BACKOFF_MS,
        RELAY_PUBLISH_BUDGET_MS,
        "cluster-relay",
    );
    if !outcome.queued {
        log::warn!("cluster relay outcome for node {node} was not delivered");
    }
}

fn count(counters: &crate::runtime::ClusterCounters, outcome: ClusterRelayOutcome) {
    let counter: Option<&AtomicU32> = match outcome {
        ClusterRelayOutcome::Sent => Some(&counters.relays_sent_total),
        ClusterRelayOutcome::Refused => Some(&counters.relays_refused_total),
        ClusterRelayOutcome::Unreachable => Some(&counters.relays_unreachable_total),
        _ => None,
    };
    if let Some(counter) = counter {
        counter.fetch_add(1, Relaxed);
    }
}

fn open_count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}
