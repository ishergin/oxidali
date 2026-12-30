use dali2rust_platform::cpu_load::{CpuLoad, CpuLoadMeter, CpuLoadPort};
use esp_idf_svc::sys::{esp_timer_get_time, ulTaskGetIdleRunTimeCounterForCore};

static METER: CpuLoadMeter = CpuLoadMeter::new();

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EspCpuLoad;

impl EspCpuLoad {
    pub fn sample(&self) {
        let idle_us = core::array::from_fn(|core| {
            // SAFETY: O(1) read of one core's idle task counter, callable from any task once the scheduler runs.
            unsafe { ulTaskGetIdleRunTimeCounterForCore(core as i32) }
        });
        // SAFETY: monotonic µs clock, callable from any task.
        let now_us = unsafe { esp_timer_get_time() } as u32;
        METER.sample(now_us, idle_us);
    }
}

impl CpuLoadPort for EspCpuLoad {
    fn snapshot(&self) -> Option<CpuLoad> {
        METER.snapshot()
    }
}
