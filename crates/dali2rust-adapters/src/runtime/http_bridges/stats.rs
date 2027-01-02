use core::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use dali2rust_api::confirmation_bridge::PendingConfirmationSlots;
use dali2rust_bus::BusPublisher;
use dali2rust_cluster_runtime::ClusterCounters;
use dali2rust_operations_runtime::OperationTrackerCounters;
use dali2rust_platform::clock::Uptime;
use dali2rust_platform::cpu_load::{CpuLoad, CpuLoadPort};
use dali2rust_platform::heap::{HeapStats, HeapStatsPort};
use dali2rust_platform::net::{LinkStats, NetworkLink};
use dali2rust_views::http::stats_causes_state::{StatsCausesDto, StatsCausesHttpState};
use dali2rust_views::http::stats_state::{
    StatsBusDto, StatsControllerDto, StatsCpuDto, StatsDaliConsoleDto, StatsDaliDto, StatsDaliTaskTimingDto,
    StatsHttpState, StatsInputDto, StatsNetworkDto, StatsOperationsDto, StatsReportDto, StatsRuleCountDto,
    StatsRulesDto,
};

use crate::runtime::workers::RuntimeCounterHandles;
use super::counters::{
    stats_backward_dto, stats_bus_busy_causes_dto, stats_cluster_dto, stats_crossed_command_causes_dto, stats_hcl_dto,
    stats_ignored_event_causes_dto, stats_mqtt_command_causes_dto, stats_mqtt_dto, stats_operation_failure_causes_dto,
    stats_probe_ending_causes_dto, stats_readback_dto, stats_run_abort_causes_dto, stats_websocket_dto,
};

fn stats_rules_dto(counters: &RuntimeCounterHandles) -> StatsRulesDto {
    let c = &counters.rules_engine;
    StatsRulesDto {
        activations_total: c.activations_total.load(Relaxed),
        activations_dry: c.activations_dry.load(Relaxed),
        suppressed_cooldown: c.suppressed_cooldown.load(Relaxed),
        suppressed_disabled: c.suppressed_disabled.load(Relaxed),
        conditions_rejected: c.conditions_rejected.load(Relaxed),
        partial_outcomes: c.partial_outcomes.load(Relaxed),
        chain_depth_exceeded: c.chain_depth_exceeded.load(Relaxed),
        effects_emitted: c.effects_emitted.load(Relaxed),
        actions_failed: c.actions_failed.load(Relaxed),
        effects_unbound: counters.rules.effects_unbound.load(Relaxed),
        cluster_commands_published: counters.rules.cluster_commands_published.load(Relaxed),
        hcl_switches_coalesced: counters.registry.command.hcl_switches_coalesced.load(Relaxed),
        continuations_scheduled: c.continuations_scheduled.load(Relaxed),
        continuations_fired: c.continuations_fired.load(Relaxed),
        continuations_dropped: c.continuations_dropped.load(Relaxed),
        continuations_pending: c.continuations_pending.load(Relaxed),
        timers_active: c.timers_active.load(Relaxed),
        ticks_time_unsynced: c.ticks_time_unsynced.load(Relaxed),
        rules_loaded: c.rules_loaded.load(Relaxed),
        vars_in_use: c.vars_in_use.load(Relaxed),
        latency_p50_ms: c.latency_p50_ms.load(Relaxed),
        latency_p95_ms: c.latency_p95_ms.load(Relaxed),
        latency_max_ms: c.latency_max_ms.load(Relaxed),
        stats: rule_stat_rows(c),
    }
}

fn rule_stat_rows(cells: &dali2rust_rules_runtime::RulesEngineCells) -> Vec<StatsRuleCountDto> {
    let rows = cells.stat_counts().into_iter();
    rows.map(|row| StatsRuleCountDto { name: row.name, count: row.count }).collect()
}

fn stats_input_dto(counters: &RuntimeCounterHandles) -> StatsInputDto {
    let load = |c: &std::sync::atomic::AtomicU32| c.load(std::sync::atomic::Ordering::Relaxed);
    let translator = &counters.sniffer_translator;
    let worker = &counters.dali_worker;
    let registry = &counters.registry;
    StatsInputDto {
        frames24_rx: load(&counters.phy_sniffer.forward24),
        events_typed: load(&translator.input_events_typed),
        events_generic: load(&translator.input_events_generic),
        events_typed_from_registry: load(&translator.input_events_typed_from_registry),
        events_ambiguous_scheme: load(&translator.input_events_ambiguous_scheme),
        events_unattributed: load(&registry.events.input_events_unattributed),
        lifecycle_events: load(&translator.input_lifecycle),
        scans_completed: load(&worker.input_scans_completed),
        devices_addressed: load(&worker.input_devices_addressed),
        config_rejected: load(&worker.input_config_rejected),
        addresses_contended: load(&worker.input_addresses_contended),
        presence_reprobed: load(&worker.input_presence_reprobed),
        readbacks_applied: load(&registry.events.input_instance_readbacks_applied),
    }
}

pub(crate) struct StatsBridge {
    uptime: Uptime,
    publisher: BusPublisher,
    slots: Arc<PendingConfirmationSlots>,
    counters: RuntimeCounterHandles,
    cluster: Arc<ClusterCounters>,
    heap: Option<Arc<dyn HeapStatsPort>>,
    cpu: Option<Arc<dyn CpuLoadPort>>,
    link: Option<Arc<dyn NetworkLink>>,
}

impl StatsBridge {
    pub(crate) fn new(
        uptime: Uptime,
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        (counters, cluster): (RuntimeCounterHandles, Arc<ClusterCounters>),
        platform: PlatformGauges,
    ) -> Self {
        Self {
            uptime,
            publisher,
            slots,
            counters,
            cluster,
            heap: platform.heap,
            cpu: platform.cpu,
            link: platform.link,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct PlatformGauges {
    pub(crate) heap: Option<Arc<dyn HeapStatsPort>>,
    pub(crate) cpu: Option<Arc<dyn CpuLoadPort>>,
    pub(crate) link: Option<Arc<dyn NetworkLink>>,
}

fn stats_network_dto(s: LinkStats) -> StatsNetworkDto {
    StatsNetworkDto {
        rx_packets_total: s.rx_packets,
        tx_packets_total: s.tx_packets,
        rx_dropped_total: s.rx_dropped,
        tx_dropped_total: s.tx_dropped,
        rx_ring_overruns_total: s.rx_ring_overruns,
        rx_fifo_overflows_total: s.rx_fifo_overflows,
        link_up_events_total: s.link_up_events,
    }
}

fn stats_controller_dto(uptime_ms: u64, heap: Option<HeapStats>, cpu: Option<CpuLoad>) -> StatsControllerDto {
    StatsControllerDto {
        uptime_ms,
        free_heap_bytes: heap.map(|h| h.free_bytes),
        internal_free_bytes: heap.map(|h| h.internal_free_bytes),
        internal_largest_block_bytes: heap.map(|h| h.internal_largest_block_bytes),
        internal_min_free_bytes: heap.map(|h| h.internal_min_free_bytes),
        internal_total_bytes: heap.map(|h| h.internal_total_bytes),
        internal_allocated_blocks: heap.map(|h| h.internal_allocated_blocks),
        rust_internal_live_bytes: heap.map(|h| h.rust_internal_live_bytes),
        rust_internal_peak_bytes: heap.map(|h| h.rust_internal_peak_bytes),
        rust_psram_live_bytes: heap.map(|h| h.rust_psram_live_bytes),
        rust_psram_peak_bytes: heap.map(|h| h.rust_psram_peak_bytes),
        cpu: cpu.map(stats_cpu_dto),
    }
}

fn stats_cpu_dto(load: CpuLoad) -> StatsCpuDto {
    let ([core0_permille, core1_permille], [core0_peak_permille, core1_peak_permille]) =
        (load.load_permille, load.peak_permille);
    StatsCpuDto { core0_permille, core1_permille, core0_peak_permille, core1_peak_permille }
}

fn stats_bus_dto(c: &dali2rust_bus::BusCounters, confirmation_timeouts: u32) -> StatsBusDto {
    StatsBusDto {
        commands_published_total: c.commands.publish_attempted,
        events_published_total: c.events.publish_attempted,
        commands_ingress_overflow_total: c.commands.ingress_overflow,
        confirmation_timeouts_total: confirmation_timeouts,
    }
}

fn stats_dali_dto(h: &RuntimeCounterHandles) -> StatsDaliDto {
    let c = &h.dali_worker;
    StatsDaliDto {
        commands_executed_total: c.commands_handled.load(Relaxed),
        errors_total: c.errors_total(),
        target_state_superseded_total: c.target_state_superseded.load(Relaxed),
        wire_load_permille: h.dali_wire.load_permille.load(Relaxed),
        wire_load_own_permille: h.dali_wire.load_own_permille.load(Relaxed),
        collision_restarts_total: h.dali_wire.collision_restarts.load(Relaxed),
        foreign_frames_total: h.phy_sniffer.foreign_frames_total(),
        foreign_verbs_projected_total: h.projector.transitions_expanded.load(Relaxed),
        foreign_dimming_unprojected_total: h.sniffer_translator.dimming_unprojectable.load(Relaxed),
        foreign_scene_writes_total: h.sniffer_translator.scene_writes_observed.load(Relaxed),
        foreign_unaddressed_ignored_total: h.sniffer_translator.unaddressed_ignored.load(Relaxed),
        backward: stats_backward_dto(&h.phy_sniffer),
        console: stats_console_dto(),
        isr_ticks_deficit_raw_total: h.phy_sniffer.isr_ticks_deficit_raw.load(Relaxed),
        isr_ticks_surplus_raw_total: h.phy_sniffer.isr_ticks_surplus_raw.load(Relaxed),
        isr_ticks_lost_total: h.phy_sniffer.isr_ticks_lost.load(Relaxed),
        isr_ticks_extra_total: h.phy_sniffer.isr_ticks_extra.load(Relaxed),
        isr_late_ticks_total: h.phy_sniffer.isr_late_ticks.load(Relaxed),
        isr_max_gap_us: h.phy_sniffer.isr_max_gap_us.load(Relaxed),
        task_timing: stats_task_timing_dto(h),
        readback: stats_readback_dto(&h.dali_wire),
    }
}

fn stats_console_dto() -> StatsDaliConsoleDto {
    let console = crate::log::console_counters();
    StatsDaliConsoleDto {
        console_log_dropped_total: console.dropped.load(Relaxed),
        console_log_busy_total: console.busy.load(Relaxed),
        console_log_truncated_total: console.truncated.load(Relaxed),
        console_log_unavailable_total: console.unavailable.load(Relaxed),
        console_uart_errors_total: console.uart_errors.load(Relaxed),
    }
}

fn stats_task_timing_dto(h: &RuntimeCounterHandles) -> StatsDaliTaskTimingDto {
    let s = &h.phy_sniffer;
    let flush = dali2rust_platform::dali::persist_flush_stats();
    let gate = dali2rust_platform::dali::persist_gate_stats();
    StatsDaliTaskTimingDto {
        answer_staged_total: s.answer_staged.load(Relaxed),
        answer_over_backward_total: s.answer_over_backward.load(Relaxed),
        answer_table_behind_total: s.answer_table_behind.load(Relaxed),
        answer_table_publish_max_ticks: s.answer_table_publish_max_ticks.load(Relaxed),
        sniff_poll_late_total: s.sniff_poll_late.load(Relaxed),
        sniff_poll_gap_max_us: s.sniff_poll_gap_max_us.load(Relaxed),
        persist_flush_total: flush.flushes,
        persist_flush_slow_total: flush.slow,
        persist_flush_ms_total: flush.ms_total,
        persist_flush_max_ms: flush.max_ms,
        persist_gate_waits_total: gate.waits,
        persist_gate_timeouts_total: gate.timeouts,
    }
}

fn stats_operations_dto(c: &OperationTrackerCounters) -> StatsOperationsDto {
    let totals = c.totals();
    StatsOperationsDto {
        running: totals.in_flight(),
        succeeded_total: totals.succeeded,
        failed_total: totals.failed,
        timed_out_total: totals.timed_out,
        cancelled_total: totals.cancelled,
    }
}

impl StatsHttpState for StatsBridge {
    fn stats_dto(&self) -> StatsReportDto {
        let mut dto = StatsReportDto::default();
        self.stats_dto_into(&mut dto);
        dto
    }

    fn stats_dto_into(&self, out: &mut StatsReportDto) {
        let uptime_ms = self.uptime.elapsed_ms();
        let (heap, cpu) = (self.heap.as_ref().map(|h| h.snapshot()), self.cpu.as_ref().and_then(|c| c.snapshot()));
        out.controller = stats_controller_dto(uptime_ms, heap, cpu);
        out.bus = stats_bus_dto(
            &self.publisher.counters_snapshot(),
            self.slots.confirmation_timeouts_load(),
        );
        out.dali = stats_dali_dto(&self.counters);
        out.operations = stats_operations_dto(&self.counters.operation_tracker);
        out.websocket = stats_websocket_dto(&self.counters.websocket);
        out.mqtt = stats_mqtt_dto(&self.counters.mqtt);
        out.input = stats_input_dto(&self.counters);
        out.hcl = stats_hcl_dto(&self.counters.hcl_scheduler);
        out.rules = stats_rules_dto(&self.counters);
        out.cluster = stats_cluster_dto(&self.cluster);
        let registry = &self.counters.registry.command;
        out.cluster.copies_stored_total = registry.cluster_copies_stored.load(Relaxed);
        out.cluster.records_taken_back_total = registry.cluster_records_taken_back.load(Relaxed);
        out.network = self.link.as_ref().map(|l| stats_network_dto(l.stats()));
    }
}

pub(crate) struct StatsCausesBridge {
    counters: RuntimeCounterHandles,
    cluster: Arc<ClusterCounters>,
}

impl StatsCausesBridge {
    pub(crate) fn new(counters: RuntimeCounterHandles, cluster: Arc<ClusterCounters>) -> Self {
        Self { counters, cluster }
    }
}

impl StatsCausesHttpState for StatsCausesBridge {
    fn stats_causes_dto(&self) -> StatsCausesDto {
        let c = &self.counters;
        StatsCausesDto {
            dali_bus_busy: stats_bus_busy_causes_dto(&c.dali_wire),
            apply_runs_aborted: stats_run_abort_causes_dto(&c.apply_orchestrator),
            operations_failed: stats_operation_failure_causes_dto(&c.operation_tracker),
            health_probes: stats_probe_ending_causes_dto(&c.poller),
            projector_ignored: stats_ignored_event_causes_dto(&c.projector),
            cluster_commands_crossed: stats_crossed_command_causes_dto(&self.cluster),
            mqtt_commands: stats_mqtt_command_causes_dto(&c.mqtt),
        }
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::Ordering::Relaxed;
    use std::sync::Arc;

    use super::{ClusterCounters, RuntimeCounterHandles, StatsCausesBridge};

    #[test]
    fn every_stats_cause_reads_its_own_part() {
        let handles = RuntimeCounterHandles::default();
        let cluster = Arc::new(ClusterCounters::default());
        let parts = [
            &handles.dali_wire.bus_busy_rejected,
            &handles.dali_wire.bus_busy_voided,
            &handles.dali_wire.bus_busy_acquire_deadline,
            &handles.dali_wire.bus_busy_power_down,
            &handles.apply_orchestrator.runs_aborted_ended,
            &handles.apply_orchestrator.runs_aborted_deadline,
            &handles.apply_orchestrator.runs_aborted_closed,
            &handles.operation_tracker.failed_undelivered,
            &handles.operation_tracker.failed_reported,
            &handles.poller.health_probes_refused,
            &handles.poller.health_probes_no_verdict,
            &handles.projector.ignored_nothing_to_project,
            &handles.projector.ignored_unresolved,
            &cluster.commands_overtaken_total,
            &cluster.commands_run_again_total,
            &handles.mqtt.commands_retained_total,
        ];
        for (value, part) in (1..).zip(parts) {
            part.store(value, Relaxed);
        }
        let dto = dali2rust_views::http::stats_causes_state::StatsCausesHttpState::stats_causes_dto(
            &StatsCausesBridge::new(handles, Arc::clone(&cluster)),
        );
        let (busy, aborted, failed) = (dto.dali_bus_busy, dto.apply_runs_aborted, dto.operations_failed);
        let read = [
            busy.rejected_total,
            busy.voided_total,
            busy.acquire_deadline_total,
            busy.power_down_total,
            aborted.ended_total,
            aborted.deadline_total,
            aborted.closed_total,
            failed.undelivered_total,
            failed.reported_total,
            dto.health_probes.refused_total,
            dto.health_probes.no_verdict_total,
            dto.projector_ignored.nothing_to_project_total,
            dto.projector_ignored.unresolved_total,
            dto.cluster_commands_crossed.overtaken_total,
            dto.cluster_commands_crossed.run_again_total,
            dto.mqtt_commands.retained_total,
        ];
        assert_eq!(read, core::array::from_fn(|index| index as u32 + 1));
    }
}
