use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use dali2rust_bsp::esp_thread::StackHome;
use dali2rust_bsp::stack_runner::RunnerPool;
use dali2rust_bsp::std_thread_stack::EVENT_WORKER_STACK;
use dali2rust_domain::cluster_relay::{ClusterRelayPort, RelayAdmission, RelayExpect, RelayJob, RelayRefusal, RelayTarget};

use crate::presence::OwnMode;

use super::worker::serve;
use super::RelayPorts;

const RELAY_RUNNERS: usize = 1;

pub(super) struct Unknown {
    pub(super) workflow: u64,
    pub(super) key: u64,
    pub(super) node: u8,
    pub(super) expect: RelayExpect,
    pub(super) sent_ms: u32,
    pub(super) ended_ms: u32,
    pub(super) cause: String,
    pub(super) status: u16,
}

#[derive(Clone, Copy)]
pub(super) struct Open {
    key: u64,
    node: u8,
    target: RelayTarget,
}

#[derive(Default)]
pub(super) struct Queue {
    pub(super) jobs: VecDeque<Box<RelayJob>>,
    pub(super) open: Vec<Open>,
    pub(super) unknown: Vec<Unknown>,
    pub(super) in_flight: Option<u64>,
    pub(super) started: bool,
    pub(super) closed: bool,
}

impl Queue {
    pub(super) fn release(&mut self, key: u64) {
        self.open.retain(|open| open.key != key);
    }
}

pub(super) struct Shared {
    pub(super) ports: RelayPorts,
    pub(super) queue: Mutex<Queue>,
    pub(super) arrived: Condvar,
}

impl Shared {
    pub(super) fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn standby(&self) -> bool {
        self.ports.presence.own_status().mode == OwnMode::Standby
    }

    pub(super) fn live(&self, node: u8) -> bool {
        self.ports.presence.heard_node(node).is_some_and(|view| view.live)
    }
}

pub struct ClusterRelay {
    shared: Arc<Shared>,
    pool: RunnerPool,
}

impl ClusterRelay {
    pub fn new(ports: RelayPorts) -> Self {
        let capacity = ports.composition.timing.queue_depth;
        let queue = Queue { jobs: VecDeque::with_capacity(capacity), ..Queue::default() };
        let shared = Arc::new(Shared { ports, queue: Mutex::new(queue), arrived: Condvar::new() });
        let pool = RunnerPool::new(c"cluster_relay", EVENT_WORKER_STACK, StackHome::ExternalOnXip, RELAY_RUNNERS);
        Self { shared, pool }
    }

    fn started(&self, queue: &mut Queue) -> Result<(), RelayRefusal> {
        if queue.started {
            return Ok(());
        }
        let shared = Arc::clone(&self.shared);
        self.pool.start(move || serve(&shared)).map_err(|_| RelayRefusal::Unstarted)?;
        queue.started = true;
        Ok(())
    }

    fn room(&self, queue: &Queue) -> bool {
        let timing = self.shared.ports.composition.timing;
        queue.jobs.len() < timing.queue_depth && queue.open.len() < timing.open_capacity
    }
}

impl ClusterRelayPort for ClusterRelay {
    fn admit(&self, job: RelayJob, begin: &mut dyn FnMut() -> bool) -> Result<RelayAdmission, RelayRefusal> {
        if self.shared.standby() {
            return Err(RelayRefusal::Standby);
        }
        if !self.shared.live(job.node) {
            return Err(RelayRefusal::Silent);
        }
        let mut queue = self.shared.lock();
        self.started(&mut queue)?;
        let target = job.expect.target();
        if let Some(open) = queue.open.iter().find(|open| open.node == job.node && open.target == target) {
            return if open.key == job.key { Ok(RelayAdmission::AlreadyOpen) } else { Err(RelayRefusal::Pending { key: open.key }) };
        }
        if !self.room(&queue) {
            return Err(RelayRefusal::Busy);
        }
        if !begin() {
            return Err(RelayRefusal::IngressFull);
        }
        queue.open.push(Open { key: job.key, node: job.node, target });
        queue.jobs.push_back(Box::new(job));
        self.shared.arrived.notify_one();
        Ok(RelayAdmission::Queued)
    }
}

impl Drop for ClusterRelay {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.arrived.notify_all();
    }
}
