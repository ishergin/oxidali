use core::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use dali2rust_domain::registry::ControllersGroupReadPort;
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_views::http::redundancy_state as rs;

use crate::runtime::workers::RuntimeCounterHandles;
use super::config_transfer::refused_copies;

pub(crate) struct RoleBridge {
    dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
    redundancy: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
}

impl RoleBridge {
    pub(crate) fn new(
        dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        redundancy: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
    ) -> Self {
        Self { dali, redundancy }
    }
}

impl dali2rust_views::http::role::ControllerRolePort for RoleBridge {
    fn is_active(&self) -> bool {
        self.dali.dali_settings_view().application_active
    }

    fn quiescent_remaining_ms(&self) -> Option<u32> {
        self.dali.quiescent_remaining_ms()
    }

    fn takes_configuration_from_its_peer(&self) -> bool {
        let settings = self.redundancy.redundancy_settings_view();
        dali2rust_domain::registry::should_pull(settings.enabled, self.is_active(), &settings.peer_url)
    }
}

pub(crate) struct RedundancyBridge {
    store: Arc<RegistryStore>,
    settings: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
    dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
    counters: RuntimeCounterHandles,
    transitions: dali2rust_redundancy_runtime::SharedTransitionLog,
    persisted: Arc<dali2rust_redundancy_runtime::PersistedConfigMark>,
}

fn arbitration_dto(
    supervisor: &dali2rust_redundancy_runtime::ArbitrationSupervisorCounters,
    answers: dali2rust_platform::arbitration::ArbitrationAnswerCounters,
    worker: &dali2rust_dali_runtime::DaliWorkerCounters,
) -> dali2rust_views::http::redundancy_state::RedundancyArbitrationDto {
    dali2rust_views::http::redundancy_state::RedundancyArbitrationDto {
        defended: supervisor.defended.load(Relaxed),
        worker_stale: supervisor.stood_down_worker_stale.load(Relaxed),
        answered: answers.answered,
        suppressed: answers.suppressed_lease,
        cell_busy: answers.cell_busy,
        aborted: answers.aborted,
        window_closed: answers.window_closed,
        late: answers.out_of_window,
        probe_failed: worker.arbitration_probe_failed.load(Relaxed),
        handover_incomplete: worker.handover_stand_down_failed.load(Relaxed),
    }
}

fn role_name(standby: bool) -> &'static str {
    if standby {
        dali2rust_views::http::redundancy_settings_state::ROLE_STANDBY
    } else {
        dali2rust_views::http::redundancy_settings_state::ROLE_PRIMARY
    }
}

impl RedundancyBridge {
    pub(crate) fn new(
        store: Arc<RegistryStore>,
        settings: Arc<dyn dali2rust_domain::registry::RedundancySettingsReadPort>,
        dali: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
        counters: RuntimeCounterHandles,
        transitions: dali2rust_redundancy_runtime::SharedTransitionLog,
        persisted: Arc<dali2rust_redundancy_runtime::PersistedConfigMark>,
    ) -> Self {
        Self {
            store,
            settings,
            dali,
            counters,
            transitions,
            persisted,
        }
    }

    fn arbitration_row(&self) -> dali2rust_views::http::redundancy_state::RedundancyArbitrationDto {
        arbitration_dto(
            &self.counters.arbitration_supervisor,
            self.counters.answer_inputs.counters(),
            &self.counters.dali_worker,
        )
    }

    fn probe_row(&self) -> dali2rust_views::http::redundancy_state::RedundancyProbeDto {
        let worker = &self.counters.arbitration_worker;
        dali2rust_views::http::redundancy_state::RedundancyProbeDto {
            published: worker.probes_published.load(Relaxed),
            ingress_rejected: worker.probes_ingress_rejected.load(Relaxed),
            owned: worker.probes_owned.load(Relaxed),
            unowned: worker.probes_unowned.load(Relaxed),
        }
    }

    fn replication_row(
        &self,
        view: &dali2rust_domain::registry::RedundancySettingsView,
        active: bool,
    ) -> dali2rust_views::http::redundancy_state::RedundancyReplicationDto {
        let c = &self.counters.replication;
        let edits = &self.persisted.edits;
        let (conflicts, conflict_slices) = edits.conflicts();
        dali2rust_views::http::redundancy_state::RedundancyReplicationDto {
            passes: c.passes.load(Relaxed),
            peer_unreachable: c.peer_unreachable.load(Relaxed),
            pulled: c.slices_pulled.load(Relaxed),
            rejected: c.slices_rejected.load(Relaxed),
            reload_publish_failed: c.reload_publish_failed.load(Relaxed),
            wakes_sent: c.wakes_sent.load(Relaxed),
            wakes_failed: c.wakes_failed.load(Relaxed),
            wakes_received: c.wakes_received.load(Relaxed),
            pending: edits.pending(),
            not_taken: edits.not_taken(view, active),
            conflicts,
            conflict_slices,
            refused: refused_copies(&self.store),
        }
    }
}

impl dali2rust_views::http::redundancy_state::RedundancyHttpState for RedundancyBridge {
    fn redundancy_state_dto(&self) -> dali2rust_views::http::redundancy_state::RedundancyStateDto {
        let view = self.settings.redundancy_settings_view();
        let active = self.dali.dali_settings_view().application_active;
        let now = dali2rust_platform::liveness::monotonic_ms();
        let inputs = &self.counters.answer_inputs;
        let worker = &self.counters.arbitration_worker;
        let outside = worker.answered_outside_the_group.load(Relaxed);
        let controllers = self.store.controllers_group(crate::runtime::workers::SNIFFER_REGISTRY_ADAPTER_ID);
        rs::RedundancyStateDto {
            now_ms: now,
            controllers_group: controllers.number,
            controllers_group_confirmed: controllers.confirmed,
            armed_buttons: controllers.armed().collect(),
            takeover_blocked_by: controllers.takeover_blocked_by(view.enabled && view.standby_role, outside),
            answering: inputs.is_answering(now),
            lease_remaining_ms: inputs.lease_remaining_ms(now),
            quiescent_remaining_ms: self.dali.quiescent_remaining_ms(),
            enabled: view.enabled,
            peer_url_set: !view.peer_url.is_empty(),
            role: role_name(view.standby_role),
            active,
            arbitration: self.arbitration_row(),
            probes: self.probe_row(),
            takeovers: worker.takeovers.load(Relaxed),
            stand_downs: worker.stand_downs.load(Relaxed),
            role_publish_failed: worker.role_publish_failed.load(Relaxed),
            ignored_events: worker.ignored_events.load(Relaxed),
            replication: self.replication_row(&view, active),
            peer_version: self.counters.replication.peer_version.get(),
            transitions: self.transition_rows(),
        }
    }
}

impl RedundancyBridge {
    fn transition_rows(
        &self,
    ) -> Vec<dali2rust_views::http::redundancy_state::RedundancyTransitionDto> {
        let Ok(rows) = self.transitions.lock() else {
            return Vec::new();
        };
        rows.iter()
            .rev()
            .map(|r| rs::RedundancyTransitionDto {
                now_active: r.now_active,
                reason: rs::transition_reason_name(r.reason),
                detected_at_ms: r.detected_at_ms,
                completed_at_ms: r.completed_at_ms,
                took_ms: r.took_ms(),
                last_peer_answer_ms: r.last_peer_answer_ms,
                missed_probes: r.missed_probes,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::Ordering::Relaxed;

    use dali2rust_platform::arbitration::ArbitrationAnswerCounters;

    use super::arbitration_dto;

    #[test]
    fn every_arbitration_field_reads_its_own_producer() {
        let supervisor = dali2rust_redundancy_runtime::ArbitrationSupervisorCounters::default();
        supervisor.defended.store(1, Relaxed);
        supervisor.stood_down_worker_stale.store(2, Relaxed);
        let answers = ArbitrationAnswerCounters {
            answered: 3,
            suppressed_lease: 4,
            cell_busy: 5,
            aborted: 6,
            window_closed: 7,
            out_of_window: 8,
        };
        let worker = dali2rust_dali_runtime::DaliWorkerCounters::default();
        worker.arbitration_probe_failed.store(9, Relaxed);
        worker.handover_stand_down_failed.store(10, Relaxed);

        let row = arbitration_dto(&supervisor, answers, &worker);
        let got = [
            row.defended,
            row.worker_stale,
            row.answered,
            row.suppressed,
            row.cell_busy,
            row.aborted,
            row.window_closed,
            row.late,
            row.probe_failed,
            row.handover_incomplete,
        ];
        assert_eq!(got, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    }
}
