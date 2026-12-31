use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use dali2rust_bsp::wall_clock::SystemWallClock;
use dali2rust_platform::clock::Clock;
use dali2rust_test_support::SkippingClock;

use crate::steps::hcl_steps::SCENARIO_MIDNIGHT_UNIX_MS;
use crate::DaliWorld;

const NOBODY_KNOWS: u64 = 0;
const NOON_MS: u64 = 12 * 60 * 60 * 1_000;

#[derive(Debug)]
pub struct NetworkTime {
    at_the_start_ms: AtomicU64,
}

impl Default for NetworkTime {
    fn default() -> Self {
        Self { at_the_start_ms: AtomicU64::new(SCENARIO_MIDNIGHT_UNIX_MS + NOON_MS) }
    }
}

impl NetworkTime {
    fn at(&self, monotonic_ms: u64) -> u64 {
        match self.at_the_start_ms.load(Ordering::SeqCst) {
            NOBODY_KNOWS => NOBODY_KNOWS,
            start => start + monotonic_ms,
        }
    }

    pub(crate) fn read_by(self: &Arc<Self>, clock: &Arc<SkippingClock>) -> Arc<SystemWallClock> {
        let (network, monotonic) = (Arc::clone(self), Arc::clone(clock));
        Arc::new(SystemWallClock::over(Arc::clone(clock) as _, Box::new(move || network.at(monotonic.monotonic_ms()))))
    }
}

impl DaliWorld {
    pub(crate) fn clocks(&self) -> (Arc<SkippingClock>, Arc<NetworkTime>) {
        (Arc::clone(&self.clock), Arc::clone(&self.network_time))
    }

    pub(crate) fn network_says(&self, unix_ms: u64) {
        self.network_time.at_the_start_ms.store(unix_ms - self.clock.monotonic_ms(), Ordering::SeqCst);
    }

    pub(crate) fn network_says_nothing(&self) {
        self.network_time.at_the_start_ms.store(NOBODY_KNOWS, Ordering::SeqCst);
    }

    pub(crate) fn network_time_ms(&self) -> u64 {
        self.network_time.at(self.clock.monotonic_ms())
    }
}
