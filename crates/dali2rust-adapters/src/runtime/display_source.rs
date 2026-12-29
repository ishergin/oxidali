use std::sync::atomic::Ordering;
use std::sync::Arc;

use dali2rust_cluster_runtime::presence::OwnMode;
use dali2rust_cluster_runtime::ClusterPresenceReadPort;
use dali2rust_display_runtime::source::{ClusterGlance, ClusterMode, DisplaySample, DisplaySource};
use dali2rust_platform::dali::{DaliWireCounters, PhySnifferCounters, WIRE_LOAD_FULL_PERMILLE};
use dali2rust_platform::wall_clock::{TimeSource, WallClock};
use dali2rust_registry_runtime::{DisplaySampleParts, RegistryStore};

pub(crate) struct ControllerDisplaySource {
    pub registry: Arc<RegistryStore>,
    pub wire: Arc<DaliWireCounters>,
    pub phy_sniffer: Arc<PhySnifferCounters>,
    pub poller: Arc<dali2rust_poller_runtime::PollerCounters>,
    pub hcl_overrides: dali2rust_hcl_runtime::SharedOverrideLedger,
    pub mqtt: Arc<dali2rust_mqtt_runtime::MqttCounters>,
    pub ws: Arc<dali2rust_ws_runtime::WsCounters>,
    pub clock: Arc<dyn WallClock>,
    pub cluster: Arc<dyn ClusterPresenceReadPort>,
    pub adapter_id: u8,
}

impl DisplaySource for ControllerDisplaySource {
    fn sample(&self) -> DisplaySample {
        self.with_registry_parts(self.registry.display_sample_parts(self.adapter_id))
    }
}

impl ControllerDisplaySource {
    #[inline(never)]
    fn with_registry_parts(&self, parts: DisplaySampleParts) -> DisplaySample {
        let counts = parts.counts;
        DisplaySample {
            adapter_id: self.adapter_id,
            gear_known: counts.gear_known,
            gear_unreachable: counts.gear_unreachable,
            gear_faulted: counts.gear_faulted,
            input_known: counts.input_known,
            input_present: counts.input_present,
            adapter_enabled: parts.adapter_enabled,
            redundancy_enabled: parts.redundancy_enabled,
            controller_active: parts.controller_active,
            controller_quiescent: parts.controller_quiescent,
            controller_identifying: parts.controller_identifying,
            time_synced: self.clock.source() != TimeSource::Unset,
            frames_sent_total: self.frames_sent(),
            foreign_frames_total: self.phy_sniffer.frames.load(Ordering::Relaxed),
            wire_load_permille: self.wire_load_permille(),
            poller_enabled: parts.poller_enabled,
            poller_interval_ms: parts.poller_interval_ms,
            poller_reads_failed: self.poller.reads_failed.load(Ordering::Relaxed),
            poller_reads_absent: self.poller.reads_absent.load(Ordering::Relaxed),
            hcl_overrides_active: self.overrides_active(),
            mqtt_connected: self.mqtt.connected.load(Ordering::Relaxed) != 0,
            ws_clients: self.ws.clients.load(Ordering::Relaxed),
            persistence_failed: self.persistence_failed(),
            display: parts.display,
            cluster: cluster_glance(&*self.cluster),
        }
    }

    fn wire_load_permille(&self) -> u16 {
        let permille = self.wire.load_permille.load(Ordering::Relaxed);
        u16::try_from(permille.min(WIRE_LOAD_FULL_PERMILLE)).unwrap_or(u16::MAX)
    }

    fn frames_sent(&self) -> u32 {
        self.wire
            .frames_sent_by_priority
            .iter()
            .fold(0u32, |acc, c| acc.saturating_add(c.load(Ordering::Relaxed)))
    }

    fn overrides_active(&self) -> u32 {
        u32::try_from(
            self.hcl_overrides
                .lock()
                .map(|l| l.len())
                .unwrap_or_default(),
        )
        .unwrap_or(u32::MAX)
    }

    fn persistence_failed(&self) -> u32 {
        let c = self.registry.persistence_counters();
        c.flush_error_total
            .load(Ordering::Relaxed)
            .saturating_add(c.no_space_total.load(Ordering::Relaxed))
            .saturating_add(c.hydrate_error_total.load(Ordering::Relaxed))
    }
}

pub(crate) fn cluster_glance(presence: &dyn ClusterPresenceReadPort) -> ClusterGlance {
    let glance = presence.glance();
    let mode = cluster_mode(glance.mode);
    if mode == ClusterMode::Off {
        return ClusterGlance::default();
    }
    let (heard, known) = if mode == ClusterMode::Running { (glance.heard, glance.known) } else { (0, 0) };
    ClusterGlance { mode, node: glance.node, heard, known, pair_split: glance.split_pair }
}

const fn cluster_mode(mode: OwnMode) -> ClusterMode {
    match mode {
        OwnMode::Off => ClusterMode::Off,
        OwnMode::NoAddress => ClusterMode::NoAddress,
        OwnMode::BindFailed => ClusterMode::BindFailed,
        OwnMode::Standby => ClusterMode::Standby,
        OwnMode::Listening => ClusterMode::Listening,
        OwnMode::Waiting => ClusterMode::Waiting,
        OwnMode::Running => ClusterMode::Running,
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_cluster_runtime::{IgnoredView, NodeView, OwnStatus, PresenceGlance};

    use super::*;

    const OWN_NODE: u8 = 2;

    struct FakePresence(PresenceGlance);

    fn seen(mode: OwnMode) -> FakePresence {
        FakePresence(PresenceGlance { mode, node: OWN_NODE, heard: 2, known: 3, split_pair: true })
    }

    impl ClusterPresenceReadPort for FakePresence {
        fn own_status(&self) -> OwnStatus {
            unreachable!("the display reads the glance, never the whole status")
        }

        fn glance(&self) -> PresenceGlance {
            self.0
        }

        fn heard_node(&self, _node: u8) -> Option<NodeView> {
            unreachable!("the display reads the glance, never a node view")
        }

        fn ignored_board(&self, _index: usize) -> Option<IgnoredView> {
            None
        }

        fn neighbour_names_wire(&self, _node: u8, _wire: u8) -> bool {
            false
        }
    }

    #[test]
    fn a_cluster_that_is_off_says_so_and_nothing_else() {
        assert_eq!(cluster_glance(&seen(OwnMode::Off)), ClusterGlance::default());
    }

    #[test]
    fn a_running_node_shows_the_other_nodes_it_hears_out_of_those_it_knows() {
        let glance = cluster_glance(&seen(OwnMode::Running));
        assert_eq!(glance, ClusterGlance { mode: ClusterMode::Running, node: OWN_NODE, heard: 2, known: 3, pair_split: true });
    }

    #[test]
    fn a_node_that_is_not_running_keeps_its_mode_and_counts_no_other_node() {
        for (mode, shown) in [
            (OwnMode::NoAddress, ClusterMode::NoAddress),
            (OwnMode::BindFailed, ClusterMode::BindFailed),
            (OwnMode::Standby, ClusterMode::Standby),
            (OwnMode::Listening, ClusterMode::Listening),
            (OwnMode::Waiting, ClusterMode::Waiting),
        ] {
            let glance = cluster_glance(&seen(mode));
            assert_eq!(glance, ClusterGlance { mode: shown, node: OWN_NODE, pair_split: true, ..ClusterGlance::default() }, "{mode:?}");
        }
    }
}
