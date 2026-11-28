mod queue;
mod verdict;
mod worker;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusId, BusPublisher};
use dali2rust_contracts::msg::OPERATION_TTL_MS;
use dali2rust_domain::cluster_relay::RelayExpect;
use dali2rust_platform::http_fetch::{FetchBounds, HttpFetch, TcpHttpFetch, CONNECT_TIMEOUT};

use crate::info::{ClusterInfo, HeldNode, InfoSet};
use crate::runtime::{ClusterCounters, ClusterPresenceReadPort, NodeView};

pub use queue::ClusterRelay;
pub use verdict::{classify, Verdict};

pub const CLUSTER_RELAY_REQUIRED_EVENTS: &[&str] = &["ClusterRelayOutcomeEvent"];

const RELAY_DEADLINE: Duration = Duration::from_secs(4);

const PRODUCTION_SETTLE_MS: u32 = 3_200;

const PRODUCTION_JUDGE_EVERY_MS: u32 = 1_000;

const PRODUCTION_QUEUE_DEPTH: usize = 8;

const PRODUCTION_OPEN_CAPACITY: usize = 16;

const HTTP_PORT: u16 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayTiming {
    pub bounds: FetchBounds,
    pub settle_ms: u32,
    pub judge_every_ms: u32,
    pub queue_depth: usize,
    pub open_capacity: usize,
    pub unknown_ttl_ms: u32,
}

impl RelayTiming {
    pub const PRODUCTION: Self = Self {
        bounds: FetchBounds { connect: CONNECT_TIMEOUT, deadline: RELAY_DEADLINE },
        settle_ms: PRODUCTION_SETTLE_MS,
        judge_every_ms: PRODUCTION_JUDGE_EVERY_MS,
        queue_depth: PRODUCTION_QUEUE_DEPTH,
        open_capacity: PRODUCTION_OPEN_CAPACITY,
        unknown_ttl_ms: OPERATION_TTL_MS,
    };
}

pub trait NeighbourAddress: Send + Sync {
    fn base_url(&self, view: &NodeView) -> Option<String>;
}

#[derive(Debug, Default)]
pub struct HeardAddress;

impl NeighbourAddress for HeardAddress {
    fn base_url(&self, view: &NodeView) -> Option<String> {
        let [a, b, c, d] = view.source;
        (view.source != [0; 4]).then(|| format!("http://{a}.{b}.{c}.{d}:{HTTP_PORT}"))
    }
}

#[derive(Clone)]
pub struct RelayComposition {
    pub address: Arc<dyn NeighbourAddress>,
    pub fetch: Arc<dyn HttpFetch>,
    pub timing: RelayTiming,
}

impl Default for RelayComposition {
    fn default() -> Self {
        Self { address: Arc::new(HeardAddress), fetch: Arc::new(TcpHttpFetch), timing: RelayTiming::PRODUCTION }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownJudgement {
    pub holds: bool,
    pub opened_age_ms: u32,
}

pub trait ShownSets: Send + Sync {
    fn judge_shown(&self, node: u8, expect: &RelayExpect, now_ms: u32) -> Option<ShownJudgement>;
}

impl ShownSets for ClusterInfo {
    fn judge_shown(&self, node: u8, expect: &RelayExpect, now_ms: u32) -> Option<ShownJudgement> {
        self.with_shown(node, now_ms, |set: &InfoSet, held: HeldNode| ShownJudgement {
            holds: verdict::holds(set, expect),
            opened_age_ms: held.opened_age_ms,
        })
    }
}

#[derive(Clone)]
pub struct RelayPorts {
    pub publisher: BusPublisher,
    pub bus_id: BusId,
    pub presence: Arc<dyn ClusterPresenceReadPort>,
    pub shown: Arc<dyn ShownSets>,
    pub composition: RelayComposition,
    pub counters: Arc<ClusterCounters>,
}
