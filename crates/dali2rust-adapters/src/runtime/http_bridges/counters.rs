use core::sync::atomic::Ordering::Relaxed;

use dali2rust_cluster_runtime::ClusterCounters;
use dali2rust_mqtt_runtime::MqttCounters;
use dali2rust_operations_runtime::{ApplyOrchestratorCounters, OperationTrackerCounters};
use dali2rust_registry_runtime::PersistenceCounters;
use dali2rust_views::http::diagnostics_state::{
    ApplyOrchestratorDto, DaliWireDto, DaliWorkerDto, HclSchedulerDto, MqttBridgeDto, OperationTrackerDto,
    PersistenceDto, PhySnifferDto, PollerDto, ProjectorDto, RulesWorkerDto, SnifferTranslatorDto, WebSocketDto,
};
use dali2rust_views::http::stats_causes_state::{
    StatsBusBusyCausesDto, StatsCrossedCommandCausesDto, StatsIgnoredEventCausesDto, StatsMqttCommandCausesDto,
    StatsOperationFailureCausesDto, StatsProbeEndingCausesDto, StatsRunAbortCausesDto,
};
use dali2rust_views::http::stats_state::{
    StatsClusterDto, StatsDaliBackwardDto, StatsDaliReadbackDto, StatsHclDto, StatsMqttDto, StatsWebSocketDto,
};
use dali2rust_ws_runtime::WsCounters;

macro_rules! declare_counter_mapping {
    (
        $(
            $(#[$meta:meta])*
            $name:ident ( $c:ident : $src:ty ) -> $dto:ident {
                $( $field:ident $( <- $from:ident )? $( = $expr:expr )? ),* $(,)?
            }
        )*
    ) => {
        $(
            $(#[$meta])*
            pub(super) fn $name($c: &$src) -> $dto {
                $dto { $( $field: declare_counter_mapping!(@v $c $field $(<- $from)? $(= $expr)?), )* }
            }
        )*
    };
    (@v $c:ident $field:ident = $expr:expr) => { $expr };
    (@v $c:ident $field:ident <- $from:ident) => { $c.$from.load(Relaxed) };
    (@v $c:ident $field:ident) => { $c.$field.load(Relaxed) };
}

declare_counter_mapping! {
    stats_mqtt_dto(c: MqttCounters) -> StatsMqttDto {
        connected = c.is_connected(), publishes_total, publish_failures_total, rule_messages_total,
        rule_messages_coalesced_total, rule_messages_lost_total, subscriptions_refused_total,
        own_topics_refused_total, cluster_commands_refused_total,
    }

    stats_hcl_dto(c: dali2rust_hcl_runtime::HclSchedulerCounters) -> StatsHclDto {
        ticks_cut_total <- ticks_cut,
    }

    stats_websocket_dto(c: WsCounters) -> StatsWebSocketDto {
        clients, events_sent_total, events_dropped_total, send_failures_total,
    }

    stats_backward_dto(c: dali2rust_platform::dali::PhySnifferCounters) -> StatsDaliBackwardDto {
        backward_undecodable_total <- backward_undecodable,
        backward_frame_size_total <- backward_frame_size,
        backward_incomplete_total <- backward_incomplete,
        backward_early_rejected_total <- backward_early_rejected,
        backward_late_rejected_total <- backward_late_rejected,
        backward_multi_answer_total <- backward_multi_answer,
        backward_resolved_late_total <- backward_resolved_late,
    }

    stats_readback_dto(c: dali2rust_platform::dali::DaliWireCounters) -> StatsDaliReadbackDto {
        readback_groups_corrected_total <- readback_groups_corrected,
        readback_colour_features_corrected_total <- readback_colour_features_corrected,
        readback_extended_fade_corrected_total <- readback_extended_fade_corrected,
        program_repairs_total <- program_repairs,
    }

    stats_cluster_dto(c: ClusterCounters) -> StatsClusterDto {
        datagrams_sent_total, send_failures_total, bind_failures_total, datagrams_received_total,
        receive_failures_total, own_frames_dropped_total, other_cluster_frames_total,
        unknown_version_frames_total, rejected_frames_total, duplicates_total, stale_link_frames_total,
        sequence_gaps_total, withheld_standby_total, boards_evicted_total, info_sets_sent_total,
        info_sets_taken_total, info_sets_abandoned_total, info_pages_ignored_total, info_pages_stale_total,
        info_elements_skipped_total, commands_sent_total, commands_delayed_total, commands_superseded_total,
        relative_verbs_dropped_total, commands_received_total, commands_executed_total, commands_rejected_total,
        commands_dropped_not_member_total, commands_dropped_duplicate_total, commands_dropped_not_running_total,
        commands_dropped_unsupported_total, commands_dropped_no_part_total, commands_dropped_accept_off_total,
        commands_dropped_not_wire_owner_total, commands_dropped_executed_on_wire_total, commands_forwarded_total,
        forwards_skipped_cluster_origin_total, forwards_skipped_source_off_total, forwards_skipped_not_sent_total,
        forwards_skipped_wire_total, foreign_forwarded_total, foreign_held_total, foreign_cancelled_total,
        foreign_hold_full_total, wire_notes_sent_total, wire_notes_taken_total,
        copies_stored_total = 0, records_taken_back_total = 0, input_events_sent_total, input_events_received_total,
        input_events_unaddressed_total, input_events_unsent_total, input_events_dropped_total,
        lamp_commands_dropped_not_shared_total, lamp_commands_refused_total, relays_sent_total,
        relays_refused_total, relays_unreachable_total, relays_unknown_open,
    }
    dali_worker_dto(c: dali2rust_dali_runtime::DaliWorkerCounters) -> DaliWorkerDto {
        invalid_command, execution_failed, confirmation_publish_failed,
        event_publish_failed, evidence_publish_failed, event_publish_retried,
        event_publish_backoff_ms, target_state_superseded, read_attributes_contended_aborts,
        read_attributes_transport_aborts, read_attributes_preempted,
        write_attributes_preempted, read_attributes_device_absent,
        read_attributes_sequence_incomplete, discovery_device_type_degraded,
        bus_health_probe_failed, memory_bank_short_reads,
        input_scans_completed, input_devices_addressed, input_config_rejected,
        tx_suppressed_passive, ignored_commands,
    }

    sniffer_translator_dto(c: dali2rust_fanout_runtime::SnifferTranslatorCounters) -> SnifferTranslatorDto {
        observed_published, unknown_seen, special_tracked, dt8_staged, backward_ignored,
        publish_failed, input_events_typed, input_events_generic,
        input_events_ambiguous_scheme, input_lifecycle, fact_publish_retried,
        bus_unit_reports,
    }

    rules_worker_dto(c: dali2rust_rules_runtime::RulesWorkerCounters) -> RulesWorkerDto {
        commits_applied, commits_rejected, enable_toggles, hydrate_failed,
        persist_failed, ignored_commands, effects_published, effects_ingress_rejected,
        effects_skipped_dark, log_lines, activations_published,
    }

    projector_dto(c: dali2rust_fanout_runtime::ProjectorCounters) -> ProjectorDto {
        runtime_updates_published, runtime_updates_retried,
        group_expansions, scene_expansions, broadcast_expansions,
        coalesced_observed, skipped_unknown_observed, skipped_unbound, publish_failed,
        ignored_events,
    }

    apply_orchestrator_dto(c: ApplyOrchestratorCounters) -> ApplyOrchestratorDto {
        runs_started, cells_published, skips_published, cell_retries, outcome_timeouts,
        ingress_backoffs, runs_aborted, terminal_signal_publish_failed, ignored_commands,
    }

    operations_dto(c: OperationTrackerCounters) -> OperationTrackerDto {
        pending_outcomes_expired, ignored_commands, ignored_events,
    }

    persistence_dto(c: PersistenceCounters) -> PersistenceDto {
        flush_success_total, flush_error_total, no_space_total, hydrate_loaded_total,
        hydrate_default_total, hydrate_error_total, unread_slices,
    }

    hcl_scheduler_dto(c: dali2rust_hcl_runtime::HclSchedulerCounters) -> HclSchedulerDto {
        ticks, ticks_time_unsynced, commands_published, commands_dropped_cap,
        command_timeouts, command_failures, ingress_rejections,
        overrides_started, overrides_cleared, overrides_reset, ignored_commands,
        ignored_events,
    }

    poller_dto(c: dali2rust_poller_runtime::PollerCounters) -> PollerDto {
        cycles_total, reads_published, reads_completed, reads_failed, reads_preempted,
        reads_absent, outstanding_expired, skipped_inbox_full, duty_deferred,
        interactive_deferred, targets_excluded, window_deferred, device_cooldowns,
        health_probes_published, health_probes_invalid, health_probes_clear,
        health_probes_one_failure, health_probes_several_failures, health_probes_expired,
        health_probes_power_failure, sweeps, sweep_reads,
        ignored_events,
    }

    phy_sniffer_dto(c: dali2rust_platform::dali::PhySnifferCounters) -> PhySnifferDto {
        frames, backward8, forward16, forward24, forward32, decode_failed, unsupported_len, dropped,
        answer_table_torn, answer_decode_overrun,
    }

    dali_wire_dto(c: dali2rust_platform::dali::DaliWireCounters) -> DaliWireDto {
        transactions_started, transactions_completed,
        transactions_by_class = load_array(&c.transactions_by_class), transaction_reopened,
        transaction_should_exceedances, transaction_budget_exceeded, transaction_leaks,
        frames_sent_by_priority = load_array(&c.frames_sent_by_priority), p1_window_late,
        bus_releases, bus_acquire_timeout, collisions, foreign_in_window,
        corrupted_in_window, exchange_retries, retry_exhausted,
        send_twice_over_transmitter_max, send_twice_split, bus_power_down_active,
        bus_power_down_entries, system_failure_active, system_failure_entries,
        wire_ticks_total, wire_ticks_active, wire_ticks_tx, load_permille,
        load_own_permille,
    }

    websocket_dto(c: WsCounters) -> WebSocketDto {
        clients, events_sent_total, events_dropped_total, events_coalesced_total,
        state_pause_ms, state_oldest_peak_ms, inbox_overflow_total, upgrades_rejected_total, sniffer_records_total,
        sniffer_dropped_total, logs_lines_total, logs_dropped_total,
    }

    stats_bus_busy_causes_dto(c: dali2rust_platform::dali::DaliWireCounters) -> StatsBusBusyCausesDto {
        rejected_total <- bus_busy_rejected,
        voided_total <- bus_busy_voided,
        acquire_deadline_total <- bus_busy_acquire_deadline,
        power_down_total <- bus_busy_power_down,
    }

    stats_run_abort_causes_dto(c: ApplyOrchestratorCounters) -> StatsRunAbortCausesDto {
        ended_total <- runs_aborted_ended,
        deadline_total <- runs_aborted_deadline,
        closed_total <- runs_aborted_closed,
    }

    stats_operation_failure_causes_dto(c: OperationTrackerCounters) -> StatsOperationFailureCausesDto {
        undelivered_total <- failed_undelivered,
        reported_total <- failed_reported,
    }

    stats_probe_ending_causes_dto(c: dali2rust_poller_runtime::PollerCounters) -> StatsProbeEndingCausesDto {
        refused_total <- health_probes_refused,
        no_verdict_total <- health_probes_no_verdict,
    }

    stats_ignored_event_causes_dto(c: dali2rust_fanout_runtime::ProjectorCounters) -> StatsIgnoredEventCausesDto {
        nothing_to_project_total <- ignored_nothing_to_project,
        unresolved_total <- ignored_unresolved,
    }

    stats_crossed_command_causes_dto(c: ClusterCounters) -> StatsCrossedCommandCausesDto {
        overtaken_total <- commands_overtaken_total,
        run_again_total <- commands_run_again_total,
    }

    stats_mqtt_command_causes_dto(c: dali2rust_mqtt_runtime::MqttCounters) -> StatsMqttCommandCausesDto {
        retained_total <- commands_retained_total,
    }

    mqtt_dto(c: dali2rust_mqtt_runtime::MqttCounters) -> MqttBridgeDto {
        connected = c.is_connected(), connects_total,
        publish_failures_total, commands_received_total, commands_dropped_total,
        commands_unroutable_total, commands_ingress_rejected_total,
        discovery_published_total, discovery_failed_total,
        terminal_event_publish_failed_total, terminal_event_publish_retried_total,
        bus_discarded_total, bus_coalesced_total, bus_backlog_peak,
        state_pause_ms, state_oldest_peak_ms, rule_publishes_dropped_total,
    }
}

fn load_array<const N: usize>(counters: &[core::sync::atomic::AtomicU32; N]) -> [u32; N] {
    core::array::from_fn(|index| counters[index].load(Relaxed))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dali2rust_contracts::msg::GroupMembershipAction;
    use dali2rust_dali_runtime::StdClock;
    use dali2rust_dali_runtime::runtime::controller::DaliController;
    use dali2rust_dali_runtime::runtime::executor::program_group_membership;
    use dali2rust_domain::dali::commands::{DaliCommand, StandardCommand};
    use dali2rust_domain::dali::types::DaliAddress;
    use dali2rust_platform::dali::DaliWireCounters;

    use crate::dali::transport::mock::MockDaliTransport;
    use super::stats_readback_dto;

    const SHORT: u8 = 4;
    const GROUP: u8 = 3;

    fn frame(command: StandardCommand) -> u16 {
        let address = DaliAddress::short(SHORT).expect("short address");
        DaliCommand::Standard { address, command }.to_forward_frame().raw()
    }

    fn script_group_add(mock: &MockDaliTransport, readback: u8) {
        let add = frame(StandardCommand::AddToGroup { group: GROUP });
        mock.expect_forward_frame(add);
        mock.expect_forward_frame(add);
        mock.expect_forward_frame_with_backward(frame(StandardCommand::QueryGroups0To7), Some(readback));
        mock.expect_forward_frame_with_backward(frame(StandardCommand::QueryGroups8To15), Some(0));
    }

    #[test]
    fn a_repair_the_group_programme_spends_reaches_program_repairs_total_and_no_other_field() {
        let mock = MockDaliTransport::new();
        script_group_add(&mock, 0);
        script_group_add(&mock, 1 << GROUP);
        let transport = Arc::new(Mutex::new(mock));
        let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
        let wire = Arc::new(DaliWireCounters::default());
        controller.set_wire_counters(Arc::clone(&wire));

        program_group_membership(&mut controller, SHORT, GROUP, GroupMembershipAction::Add)
            .expect("the second drive converges");

        let row = stats_readback_dto(&wire);
        let got = [
            row.readback_groups_corrected_total,
            row.readback_colour_features_corrected_total,
            row.readback_extended_fade_corrected_total,
            row.program_repairs_total,
        ];
        assert_eq!(got, [0, 0, 0, 1]);
        assert_eq!(transport.lock().expect("mock lock").scripted_exchanges_remaining(), 0);
    }
}
