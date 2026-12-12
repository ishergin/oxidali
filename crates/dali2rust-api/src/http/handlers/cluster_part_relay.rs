use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_domain::cluster_relay::{RelayExpect, RelayMethod};
use dali2rust_domain::registry::CLUSTER_NODE_COUNT;

use dali2rust_views::http::cluster_info_state::ClusterInfoHttpState;
use crate::http::handler::ApiHandler;
use dali2rust_views::http::types::HttpResponse;

use super::cluster_parts::{part_path_key, part_write, path_segment, ClusterPartRoute, PUT_KEYS, PUT_READ_ONLY};
use super::cluster_relay::{request_key, wire_path, ClusterRelayDeps, RelayRequest};
use super::common::{parse_body_object, parse_resource_id_param};

const NODE_PARAM: &str = "node";

pub struct ClusterNodePartWriteHandler {
    relay: Arc<ClusterRelayDeps>,
    cluster: Arc<dyn ClusterInfoHttpState>,
    own: Box<dyn ApiHandler>,
    kind: ClusterRecordKind,
    route: ClusterPartRoute,
}

impl ClusterNodePartWriteHandler {
    pub fn new(
        relay: Arc<ClusterRelayDeps>,
        cluster: Arc<dyn ClusterInfoHttpState>,
        own: Box<dyn ApiHandler>,
        (kind, route): (ClusterRecordKind, ClusterPartRoute),
    ) -> Self {
        Self { relay, cluster, own, kind, route }
    }

    fn relayed_write(&self, node: u8, body: &[u8], params: &HashMap<String, String>) -> Result<HttpResponse, HttpResponse> {
        let (adapter, local) = part_path_key(self.kind, params)?;
        let (method, link) = match self.route {
            ClusterPartRoute::Delete => (RelayMethod::Delete, None),
            _ => (RelayMethod::Put, Some(part_write(&parse_body_object(body, PUT_KEYS, PUT_READ_ONLY)?)?.link)),
        };
        let path = wire_path(&format!("/api/v1/cluster/{}/{adapter}/{local}", path_segment(self.kind)));
        let expect = RelayExpect::Part { kind: self.kind, adapter, local, link };
        let key = request_key(node, method, &path, body);
        Ok(self.relay.relay(&RelayRequest { node, method, path: &path, body, key, expect, nonce: None }))
    }
}

impl ApiHandler for ClusterNodePartWriteHandler {
    fn handle_request(&self, method: &str, path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        if method != self.route.method() {
            return HttpResponse::method_not_allowed();
        }
        let node = match parse_resource_id_param(params, NODE_PARAM, u16::from(CLUSTER_NODE_COUNT) - 1) {
            Ok(node) => node,
            Err(refusal) => return refusal,
        };
        if node == self.cluster.own_number() {
            return self.own.handle_request(method, path, body, params);
        }
        self.relayed_write(node, body, params).unwrap_or_else(|refusal| refusal)
    }
}
