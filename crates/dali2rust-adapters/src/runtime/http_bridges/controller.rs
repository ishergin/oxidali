use std::sync::Arc;

use dali2rust_platform::net::NetworkLink;

pub(crate) struct ControllerSummaryBridge {
    settings: Arc<dyn dali2rust_domain::registry::HomeAssistantSettingsReadPort>,
    cluster: Arc<dyn dali2rust_domain::registry::ClusterSettingsReadPort>,
    face: Arc<dyn dali2rust_domain::registry::ClusterFaceReadPort>,
    counters: Arc<dali2rust_mqtt_runtime::MqttCounters>,
    link: Option<Arc<dyn NetworkLink>>,
}

type ClusterSummaryPorts =
    (Arc<dyn dali2rust_domain::registry::ClusterSettingsReadPort>, Arc<dyn dali2rust_domain::registry::ClusterFaceReadPort>);

impl ControllerSummaryBridge {
    pub(crate) fn new(
        settings: Arc<dyn dali2rust_domain::registry::HomeAssistantSettingsReadPort>,
        (cluster, face): ClusterSummaryPorts,
        counters: Arc<dali2rust_mqtt_runtime::MqttCounters>,
        link: Option<Arc<dyn NetworkLink>>,
    ) -> Self {
        Self { settings, cluster, face, counters, link }
    }
}

impl dali2rust_api::http::handlers::controller::ControllerSummarySource for ControllerSummaryBridge {
    fn facts(&self) -> dali2rust_api::http::handlers::controller::ControllerFacts {
        let view = self.settings.home_assistant_settings_view();
        let link = self.link.as_deref();
        dali2rust_api::http::handlers::controller::ControllerFacts {
            broker_url: view.broker_url_view(),
            ha_enabled: view.enabled,
            installation_id: view.controller_id,
            ha_connected: self.counters.is_connected(),
            ha_own_topics_refused: self.counters.own_topics_refused(),
            ha_cluster_face: self.face.cluster_face(),
            cluster_enabled: self.cluster.cluster_settings_view().enabled,
            mac: link.and_then(|l| l.hardware_address()),
            hostname: link.and_then(|l| l.hostname()),
            ipv4: link.and_then(|l| l.status().ipv4),
        }
    }
}
