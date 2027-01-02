use core::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use dali2rust_api::confirmation_bridge::PendingConfirmationSlots;
use dali2rust_bus::BusPublisher;
use dali2rust_platform::clock::Uptime;
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_views::http::diagnostics_state::{
    BusCountersDto, ConfirmationBridgeDto, DiagnosticsDto, DiagnosticsHttpState,
};

use crate::runtime::workers::RuntimeCounterHandles;
use super::counters::{
    apply_orchestrator_dto, dali_wire_dto, dali_worker_dto, hcl_scheduler_dto, mqtt_dto, operations_dto,
    persistence_dto, phy_sniffer_dto, poller_dto, projector_dto, rules_worker_dto, sniffer_translator_dto,
    websocket_dto,
};

pub(crate) struct DiagnosticsBridge {
    uptime: Uptime,
    publisher: BusPublisher,
    slots: Arc<PendingConfirmationSlots>,
    counters: RuntimeCounterHandles,
    store: Arc<RegistryStore>,
}

impl DiagnosticsBridge {
    pub(crate) fn new(
        uptime: Uptime,
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        counters: RuntimeCounterHandles,
        store: Arc<RegistryStore>,
    ) -> Self {
        Self {
            uptime,
            publisher,
            slots,
            counters,
            store,
        }
    }
}

impl DiagnosticsHttpState for DiagnosticsBridge {
    fn diagnostics_dto_into(&self, out: &mut DiagnosticsDto) {
        out.uptime_ms = self.uptime.elapsed_ms();
        out.bus = BusCountersDto::from(&self.publisher.counters_snapshot());
        out.confirmation_bridge = ConfirmationBridgeDto {
            unmatched: self.slots.unmatched_confirmations_load(),
        };
        out.dali_worker = dali_worker_dto(&self.counters.dali_worker);
        out.sniffer_translator = sniffer_translator_dto(&self.counters.sniffer_translator);
        out.projector = projector_dto(&self.counters.projector);
        out.rules = rules_worker_dto(&self.counters.rules);
        out.apply_orchestrator = apply_orchestrator_dto(&self.counters.apply_orchestrator);
        out.operations = operations_dto(&self.counters.operation_tracker);
        out.registry = dali2rust_views::http::diagnostics_state::RegistryDto {
            runtime_updates_superseded: self
                .counters
                .registry
                .command
                .runtime_updates_superseded
                .load(Relaxed),
            config_write_signal_publish_failed: self
                .counters
                .registry
                .command
                .config_write_signal_publish_failed
                .load(Relaxed),
            ignored_events: self.counters.registry.events.ignored_events.load(Relaxed),
        };
        out.persistence = persistence_dto(self.store.persistence_counters());
        out.phy_sniffer = phy_sniffer_dto(&self.counters.phy_sniffer);
        out.dali_wire = dali_wire_dto(&self.counters.dali_wire);
        out.hcl = hcl_scheduler_dto(&self.counters.hcl_scheduler);
        out.poller = poller_dto(&self.counters.poller);
        out.websocket = websocket_dto(&self.counters.websocket);
        out.mqtt = mqtt_dto(&self.counters.mqtt);
    }

    fn diagnostics_dto(&self) -> DiagnosticsDto {
        let mut dto = DiagnosticsDto::default();
        self.diagnostics_dto_into(&mut dto);
        dto
    }
}
