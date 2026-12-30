use std::sync::Arc;
use std::time::Duration;

use cucumber::{given, then};
use dali2rust_platform::cpu_load::{CpuLoad, CpuLoadMeter, CpuLoadPort};
use dali2rust_test_support::{try_wait_until, wait_until};
use serde_json::{json, Value};

use crate::steps::last_json;
use crate::DaliWorld;

const STATS_TIMEOUT: Duration = Duration::from_secs(2);

fn stats_snapshot(world: &mut DaliWorld) -> Value {
    super::get_json(world, "/api/v1/stats")
}

fn pointer_u64(json: &Value, pointer: &str) -> u64 {
    json.pointer(pointer)
        .and_then(Value::as_u64)
        .unwrap_or_else(|| panic!("{pointer} missing or not a number in {json}"))
}

fn bus_publish_totals(world: &mut DaliWorld) -> (u64, u64) {
    let json = super::get_json(world, "/api/v1/diagnostics");
    (
        pointer_u64(&json, "/bus/commands/publish_attempted"),
        pointer_u64(&json, "/bus/events/publish_attempted"),
    )
}

// STATS-001
#[then("the JSON response should have the stats blocks")]
async fn stats_blocks_present(world: &mut DaliWorld) {
    let json = last_json(world);
    for block in ["controller", "bus", "dali", "operations"] {
        assert!(json.get(block).is_some(), "missing stats block {block}");
    }
    for field in [
        "/bus/commands_published_total",
        "/bus/events_published_total",
        "/bus/commands_ingress_overflow_total",
        "/bus/confirmation_timeouts_total",
        "/dali/commands_executed_total",
        "/dali/errors_total",
        "/dali/target_state_superseded_total",
        "/dali/backward_early_rejected_total",
        "/dali/backward_multi_answer_total",
        "/dali/backward_resolved_late_total",
        "/dali/console_log_dropped_total",
        "/dali/console_log_busy_total",
        "/dali/console_log_truncated_total",
        "/dali/console_log_unavailable_total",
        "/dali/console_uart_errors_total",
        "/dali/readback_groups_corrected_total",
        "/dali/readback_colour_features_corrected_total",
        "/dali/readback_extended_fade_corrected_total",
        "/dali/program_repairs_total",
        "/operations/running",
        "/operations/succeeded_total",
        "/operations/failed_total",
        "/operations/timed_out_total",
        "/operations/cancelled_total",
    ] {
        assert!(
            json.pointer(field).map(Value::is_u64).unwrap_or(false),
            "stats field {field} must be a number: {json}"
        );
    }
}

// STATS-001
#[then("the stats heap fields should be null on the host build")]
async fn stats_heap_null_on_host(world: &mut DaliWorld) {
    let json = last_json(world);
    for field in [
        "/controller/free_heap_bytes",
        "/controller/internal_free_bytes",
        "/controller/internal_largest_block_bytes",
        "/controller/internal_min_free_bytes",
        "/controller/internal_total_bytes",
        "/controller/internal_allocated_blocks",
        "/controller/rust_internal_live_bytes",
        "/controller/rust_internal_peak_bytes",
        "/controller/rust_psram_live_bytes",
        "/controller/rust_psram_peak_bytes",
        "/controller/cpu",
    ] {
        assert_eq!(
            json.pointer(field),
            Some(&Value::Null),
            "heap field {field} must be null without a platform port: {json}"
        );
    }
}

// STATS-001
#[then("the stats network block should be null on the host build")]
async fn stats_network_null_on_host(world: &mut DaliWorld) {
    let json = last_json(world);
    assert_eq!(
        json.get("network"),
        Some(&Value::Null),
        "the network block must be present and null without a link: {json}"
    );
}

const LIGHT_IDLE_US: [u32; 2] = [900_000, 950_000];
const BUSY_IDLE_US: [u32; 2] = [250_000, 600_000];
const SECOND_US: u32 = 1_000_000;

#[derive(Debug)]
pub struct MeteredProcessor(CpuLoadMeter);

impl CpuLoadPort for MeteredProcessor {
    fn snapshot(&self) -> Option<CpuLoad> {
        self.0.snapshot()
    }
}

// STATS-014
#[given("the controller runs on a processor whose cores were idle for 25 and 60 percent of one second and for 90 and 95 of the next")]
async fn host_stack_on_metered_processor(world: &mut DaliWorld) {
    let meter = CpuLoadMeter::new();
    meter.sample(0, [0, 0]);
    meter.sample(SECOND_US, BUSY_IDLE_US);
    let idle_since_boot = core::array::from_fn(|core| BUSY_IDLE_US[core] + LIGHT_IDLE_US[core]);
    meter.sample(2 * SECOND_US, idle_since_boot);
    world.run_on_processor(Arc::new(MeteredProcessor(meter)));
}

// STATS-003
#[given("I remember the stats DALI commands executed total")]
async fn remember_dali_executed(world: &mut DaliWorld) {
    let json = stats_snapshot(world);
    world.remembered_u64 = Some(pointer_u64(&json, "/dali/commands_executed_total"));
}

// STATS-003
#[then("the stats DALI commands executed total should have increased")]
async fn dali_executed_increased(world: &mut DaliWorld) {
    let before = world.remembered_u64.expect("remembered executed total");
    let json = stats_snapshot(world);
    let now = pointer_u64(&json, "/dali/commands_executed_total");
    assert!(
        now > before,
        "expected dali.commands_executed_total to grow: before={before} now={now}"
    );
}

// RULE-030 RULE-039 RULE-070
#[given(regex = r#"^I remember the stats pointer "([^"]+)"$"#)]
async fn remember_stats_pointer(world: &mut DaliWorld, pointer: String) {
    let json = stats_snapshot(world);
    world.remembered_u64 = Some(pointer_u64(&json, &pointer));
}

// RULE-030 RULE-039
#[then(regex = r#"^the stats pointer "([^"]+)" should have grown by (\d+)$"#)]
async fn stats_pointer_grew_by(world: &mut DaliWorld, pointer: String, delta: u64) {
    let before = world.remembered_u64.expect("remembered stats pointer");
    let json = stats_snapshot(world);
    assert_eq!(pointer_u64(&json, &pointer), before + delta, "stats{pointer}: {json}");
}

// STATS-006
#[then("the stats DALI block should carry the wire load figures")]
async fn stats_dali_wire_load_present(world: &mut DaliWorld) {
    let json = last_json(world);
    let load = pointer_u64(&json, "/dali/wire_load_permille");
    let own = pointer_u64(&json, "/dali/wire_load_own_permille");
    let _foreign = pointer_u64(&json, "/dali/foreign_frames_total");
    assert!(load <= 1000, "wire_load_permille out of range: {load}");
    assert!(own <= load, "own share {own} exceeds total load {load}");
}

// STATS-004
#[then("the stats uptime should eventually be above zero")]
async fn stats_uptime_above_zero(world: &mut DaliWorld) {
    wait_until(
        || {
            let json = stats_snapshot(world);
            pointer_u64(&json, "/controller/uptime_ms") > 0
        },
        STATS_TIMEOUT,
    );
}

// STATS-004
#[then("the controller summary uptime should be above zero")]
async fn controller_uptime_above_zero(world: &mut DaliWorld) {
    world.send_http_request("GET", "/api/v1/controller", None, "");
    let resp = world.last_response().expect("controller response");
    assert_eq!(resp.status, 200, "GET /api/v1/controller");
    let json: Value = serde_json::from_slice(&resp.body).expect("controller body should be JSON");
    assert!(
        pointer_u64(&json, "/uptime_ms") > 0,
        "controller uptime_ms must come from the Clock port: {json}"
    );
}

// STATS-005
#[then(regex = r"^the stats operations succeeded total should be at least (\d+)$")]
async fn stats_operations_succeeded_at_least(world: &mut DaliWorld, expected: u64) {
    let json = last_json(world);
    let succeeded = pointer_u64(&json, "/operations/succeeded_total");
    assert!(
        succeeded >= expected,
        "operations.succeeded_total: expected >= {expected}, got {succeeded}"
    );
}

// STATS-005
#[then(regex = r"^the stats operations running gauge should be (\d+)$")]
async fn stats_operations_running_is(world: &mut DaliWorld, expected: u64) {
    let json = last_json(world);
    let running = pointer_u64(&json, "/operations/running");
    assert_eq!(
        running, expected,
        "the gauge counts the accepted operations that have not reached a terminal \
         status: {json}"
    );
}

// STATS-010 STATS-011
#[given("I remember the diagnostics bus publish totals")]
async fn remember_bus_publish_totals(world: &mut DaliWorld) {
    world.remembered_pair = Some(bus_publish_totals(world));
}

// STATS-010 STATS-011
#[then("the diagnostics bus publish totals should be unchanged")]
async fn bus_publish_totals_unchanged(world: &mut DaliWorld) {
    let before = world.remembered_pair.expect("remembered publish totals");
    let now = bus_publish_totals(world);
    assert_eq!(
        now, before,
        "reading /api/v1/stats published on the bus: commands/events attempted \
         went from {before:?} to {now:?}"
    );
}

// SYS-251 SYS-252 SYS-253
#[then(regex = r"^the stats dali ([a-z_]+) should eventually be (\d+)$")]
async fn then_stats_dali_counter(world: &mut DaliWorld, field: String, expected: u64) {
    let pointer = format!("/dali/{field}");
    let port = world.server_port();
    wait_until(
        || {
            crate::steps::polling::fetch_json(port, "/api/v1/stats")
                .and_then(|json| json.pointer(&pointer).and_then(Value::as_u64))
                == Some(expected)
        },
        STATS_TIMEOUT,
    );
    let json = stats_snapshot(world);
    assert_eq!(pointer_u64(&json, &pointer), expected, "{json}");
}

const READBACK_COUNTERS: [&str; 4] = [
    "/dali/readback_groups_corrected_total",
    "/dali/readback_colour_features_corrected_total",
    "/dali/readback_extended_fade_corrected_total",
    "/dali/program_repairs_total",
];

const U32_WRAP: u64 = 0xFFFF_FFFF;

fn readback_counters(json: &Value) -> [u64; 4] {
    READBACK_COUNTERS.map(|pointer| pointer_u64(json, pointer))
}

// PD-159 PD-272 PD-273 PD-309
#[given("I remember the stats dali read-back counters")]
async fn remember_readback_counters(world: &mut DaliWorld) {
    let json = stats_snapshot(world);
    world.remembered_json = Some(json!(readback_counters(&json)));
}

// PD-159 PD-272 PD-273 PD-309
#[then(
    regex = r"^the stats dali read-back counters should eventually have grown by groups (\d+), colour features (\d+), extended fade (\d+) and program repairs (\d+)$"
)]
async fn readback_counters_grew(world: &mut DaliWorld, groups: u64, features: u64, fade: u64, repairs: u64) {
    let remembered = world.remembered_json.clone().expect("remembered read-back counters");
    let before: [u64; 4] = serde_json::from_value(remembered).expect("four remembered counters");
    let port = world.server_port();
    let grown = || {
        crate::steps::polling::fetch_json(port, "/api/v1/stats").map(|json| {
            let now = readback_counters(&json);
            [0, 1, 2, 3].map(|i| now[i].wrapping_sub(before[i]) & U32_WRAP)
        })
    };
    let want = [groups, features, fade, repairs];
    try_wait_until(|| grown() == Some(want), STATS_TIMEOUT);
    assert_eq!(
        grown(),
        Some(want),
        "each read-back counter grows by what its own workaround did, in its own field: {READBACK_COUNTERS:?}"
    );
}

const STATS_CAUSES: &str = "/api/v1/stats/causes";

const STATS_CAUSE_FIELDS: [&str; 15] = [
    "/dali_bus_busy/rejected_total",
    "/dali_bus_busy/voided_total",
    "/dali_bus_busy/acquire_deadline_total",
    "/dali_bus_busy/power_down_total",
    "/apply_runs_aborted/ended_total",
    "/apply_runs_aborted/deadline_total",
    "/apply_runs_aborted/closed_total",
    "/operations_failed/undelivered_total",
    "/operations_failed/reported_total",
    "/health_probes/refused_total",
    "/health_probes/no_verdict_total",
    "/projector_ignored/nothing_to_project_total",
    "/projector_ignored/unresolved_total",
    "/cluster_commands_crossed/overtaken_total",
    "/cluster_commands_crossed/run_again_total",
];

const NOTHING_TO_PROJECT: &str = "/projector_ignored/nothing_to_project_total";
const UNRESOLVED: &str = "/projector_ignored/unresolved_total";

fn projector_ignored(json: &Value) -> (u64, u64) {
    (pointer_u64(json, NOTHING_TO_PROJECT), pointer_u64(json, UNRESOLVED))
}

// STATS-011
#[then("the JSON response should have every stats cause block")]
async fn stats_cause_blocks_present(world: &mut DaliWorld) {
    let json = last_json(world);
    for field in STATS_CAUSE_FIELDS {
        assert!(
            json.pointer(field).map(Value::is_u64).unwrap_or(false),
            "stats cause {field} must be a number: {json}"
        );
    }
}

// STATS-012
#[given("I remember the projector's ignored causes")]
async fn remember_projector_ignored(world: &mut DaliWorld) {
    let json = super::get_json(world, STATS_CAUSES);
    world.remembered_pair = Some(projector_ignored(&json));
}

// STATS-012
#[then("the projector's ignored events should have grown as nothing to project and not as unresolved")]
async fn projector_ignored_as_nothing_to_project(world: &mut DaliWorld) {
    let (nothing_before, unresolved_before) = world.remembered_pair.expect("remembered ignored causes");
    let port = world.server_port();
    let read = || crate::steps::polling::fetch_json(port, STATS_CAUSES).map(|json| projector_ignored(&json));
    try_wait_until(|| read().is_some_and(|(nothing, _)| nothing > nothing_before), STATS_TIMEOUT);
    let (nothing, unresolved) = read().expect("stats causes");
    assert!(nothing > nothing_before, "an attribute read with nothing absent has nothing to project: {nothing_before} -> {nothing}");
    assert_eq!(unresolved, unresolved_before, "the golden gear answered every section; nothing may count as unresolved");
}
