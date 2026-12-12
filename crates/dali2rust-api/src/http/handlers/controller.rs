use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_domain::registry::ClusterFace;
use dali2rust_platform::clock::Uptime;
use dali2rust_platform::net::{ipv4_text, mac_text, node_name};
use serde::Serialize;

use dali2rust_views::http::cluster_status_state::ClusterFaceDto;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::json_stream_dto;
use dali2rust_views::http::types::HttpResponse;
use crate::http::handlers::common::{require_get};

#[derive(Serialize)]
struct ControllerSummaryBody {
    controller_id: String,
    node_id: Option<String>,
    firmware_version: &'static str,
    #[serde(rename = "target_mcu")]
    target_mcu: &'static str,
    uptime_ms: u64,
    network: ControllerNetworkBody,
    home_assistant: ControllerHaBody,
    cluster: ControllerClusterBody,
    adapter_count: u8,
    hydrated: bool,
}

#[derive(Serialize)]
struct ControllerNetworkBody {
    hostname: Option<String>,
    ip: Option<String>,
    mac: Option<String>,
}

#[derive(Serialize)]
struct ControllerHaBody {
    enabled: bool,
    connected: bool,
    broker_url: String,
    own_topics_refused: Vec<String>,
    cluster_face: ClusterFaceDto,
}

pub struct ControllerFacts {
    pub installation_id: String,
    pub ha_enabled: bool,
    pub ha_connected: bool,
    pub ha_own_topics_refused: Vec<String>,
    pub ha_cluster_face: ClusterFace,
    pub cluster_enabled: bool,
    pub broker_url: String,
    pub mac: Option<[u8; 6]>,
    pub hostname: Option<String>,
    pub ipv4: Option<[u8; 4]>,
}

pub trait ControllerSummarySource: Send + Sync {
    fn facts(&self) -> ControllerFacts;
}

#[derive(Serialize)]
struct ControllerClusterBody {
    enabled: bool,
}

const TARGET_MCU: &str = if cfg!(target_arch = "riscv32") {
    "esp32p4"
} else {
    "host"
};

pub struct ControllerSummaryHandler {
    firmware_version: &'static str,
    adapter_count: u8,
    uptime: Uptime,
    source: Arc<dyn ControllerSummarySource>,
}

impl ControllerSummaryHandler {
    pub fn new(
        firmware_version: &'static str,
        adapter_count: u8,
        uptime: Uptime,
        source: Arc<dyn ControllerSummarySource>,
    ) -> Self {
        Self {
            firmware_version,
            adapter_count,
            uptime,
            source,
        }
    }

    fn summary_body(&self) -> ControllerSummaryBody {
        let facts = self.source.facts();
        ControllerSummaryBody {
            node_id: facts.mac.map(node_name),
            network: network_body(facts.hostname, facts.ipv4, facts.mac),
            home_assistant: ControllerHaBody {
                enabled: facts.ha_enabled,
                connected: facts.ha_connected,
                broker_url: facts.broker_url,
                own_topics_refused: facts.ha_own_topics_refused,
                cluster_face: facts.ha_cluster_face.into(),
            },
            controller_id: facts.installation_id,
            firmware_version: self.firmware_version,
            target_mcu: TARGET_MCU,
            uptime_ms: self.uptime.elapsed_ms(),
            cluster: ControllerClusterBody { enabled: facts.cluster_enabled },
            adapter_count: self.adapter_count,
            hydrated: true,
        }
    }
}

fn network_body(
    hostname: Option<String>,
    ipv4: Option<[u8; 4]>,
    mac: Option<[u8; 6]>,
) -> ControllerNetworkBody {
    ControllerNetworkBody {
        hostname,
        ip: ipv4.map(ipv4_text),
        mac: mac.map(mac_text),
    }
}

impl ApiHandler for ControllerSummaryHandler {
    fn handle_request(
        &self,
        method: &str,
        _path: &str,
        _body: &[u8],
        _params: &HashMap<String, String>,
    ) -> HttpResponse {
        if let Err(error) = require_get(method) {
            return error;
        }
        json_stream_dto(self.summary_body())
    }
}
