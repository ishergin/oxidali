use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

pub const CORES: usize = 2;

const PERMILLE: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CpuLoad {
    pub load_permille: [u16; CORES],
    pub peak_permille: [u16; CORES],
}

pub trait CpuLoadPort: Send + Sync {
    fn snapshot(&self) -> Option<CpuLoad>;
}

#[derive(Debug, Default)]
struct CoreLoad {
    idle_us: AtomicU32,
    load: AtomicU32,
    peak: AtomicU32,
}

#[derive(Debug, Default)]
pub struct CpuLoadMeter {
    sampled_at_us: AtomicU32,
    started: AtomicBool,
    measured: AtomicBool,
    cores: [CoreLoad; CORES],
}

impl CoreLoad {
    const fn new() -> Self {
        Self { idle_us: AtomicU32::new(0), load: AtomicU32::new(0), peak: AtomicU32::new(0) }
    }
}

impl CpuLoadMeter {
    pub const fn new() -> Self {
        Self {
            sampled_at_us: AtomicU32::new(0),
            started: AtomicBool::new(false),
            measured: AtomicBool::new(false),
            cores: [const { CoreLoad::new() }; CORES],
        }
    }

    pub fn sample(&self, now_us: u32, idle_us: [u32; CORES]) {
        let elapsed_us = now_us.wrapping_sub(self.sampled_at_us.swap(now_us, Relaxed));
        let idled = core::array::from_fn(|core| idle_us[core].wrapping_sub(self.cores[core].idle_us.swap(idle_us[core], Relaxed)));
        if !self.started.swap(true, Relaxed) || elapsed_us == 0 {
            return;
        }
        for (core, idled_us) in self.cores.iter().zip::<[u32; CORES]>(idled) {
            let load = busy_permille(elapsed_us, idled_us);
            core.peak.fetch_max(load, Relaxed);
            core.load.store(load, Relaxed);
        }
        self.measured.store(true, Relaxed);
    }

    pub fn snapshot(&self) -> Option<CpuLoad> {
        self.measured.load(Relaxed).then(|| CpuLoad {
            load_permille: core::array::from_fn(|core| self.cores[core].load.load(Relaxed) as u16),
            peak_permille: core::array::from_fn(|core| self.cores[core].peak.load(Relaxed) as u16),
        })
    }
}

fn busy_permille(elapsed_us: u32, idled_us: u32) -> u32 {
    let idle = u64::from(idled_us) * PERMILLE / u64::from(elapsed_us);
    PERMILLE.saturating_sub(idle) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND_US: u32 = 1_000_000;

    #[test]
    fn a_core_is_busy_for_what_its_idle_task_did_not_run() {
        let meter = CpuLoadMeter::new();
        meter.sample(SECOND_US, [900_000, 100_000]);
        assert_eq!(meter.snapshot(), None, "one reading measures nothing");
        meter.sample(2 * SECOND_US, [900_000 + 750_000, 100_000 + 250_000]);
        let load = CpuLoad { load_permille: [250, 750], peak_permille: [250, 750] };
        assert_eq!(meter.snapshot(), Some(load));
    }

    #[test]
    fn the_peak_stays_when_the_load_falls() {
        let meter = CpuLoadMeter::new();
        meter.sample(0, [0, 0]);
        meter.sample(SECOND_US, [200_000, SECOND_US]);
        meter.sample(3 * SECOND_US, [200_000 + SECOND_US, 2 * SECOND_US]);
        let load = CpuLoad { load_permille: [500, 500], peak_permille: [800, 500] };
        assert_eq!(meter.snapshot(), Some(load));
    }

    #[test]
    fn both_clocks_wrap_between_two_readings() {
        let meter = CpuLoadMeter::new();
        meter.sample(u32::MAX - 499_999, [u32::MAX - 99_999, 0]);
        meter.sample(500_000, [300_000, SECOND_US]);
        assert_eq!(meter.snapshot().map(|load| load.load_permille), Some([600, 0]));
    }

    #[test]
    fn idle_time_accounted_late_never_reads_below_zero_and_a_second_reading_at_once_changes_nothing() {
        let meter = CpuLoadMeter::new();
        meter.sample(0, [0, 0]);
        meter.sample(SECOND_US, [1_200_000, 600_000]);
        meter.sample(SECOND_US, [1_200_000, 600_000]);
        assert_eq!(meter.snapshot().map(|load| load.load_permille), Some([0, 400]));
    }
}
