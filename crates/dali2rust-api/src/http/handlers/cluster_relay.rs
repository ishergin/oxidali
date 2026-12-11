use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_bus::{BusChannel, BusFrame, BusId, BusPublisher, PublishResult};
use dali2rust_contracts::msg::{OperationBeginCommand, OperationKey, OperationType, Origin};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::cluster_relay::{
    relay_key, relay_operation_key, ClusterRelayPort, RelayAdmission, RelayBytes, RelayExpect, RelayJob, RelayMethod,
    RelayRefusal, RELAYED_PARAM, RELAYED_QUERY,
};
use dali2rust_domain::registry::OperationReadPort;

use crate::http::dispatcher::CorrelationIdAllocator;
use crate::http::types::HttpResponse;

use super::common::{gate_refusal, json_err, serialize_or_log};

const ACCEPTED: u16 = 202;
const TOO_LARGE: u16 = 413;
const BUSY: u16 = 503;
const CONTROLLER_PASSIVE: &str = "controller_passive";
const ACCEPTED_STATUS: &str = "accepted";

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ErrorAnswer {
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub message: String,
}

#[must_use]
pub fn parse_error_answer(body: &[u8]) -> ErrorAnswer {
    serde_json::from_slice(body).unwrap_or_default()
}

pub struct ClusterRelayDeps {
    pub publisher: BusPublisher,
    pub bus_id: BusId,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub relay: Arc<dyn ClusterRelayPort>,
    pub operations: Arc<dyn OperationReadPort>,
}

pub struct RelayRequest<'a> {
    pub node: u8,
    pub method: RelayMethod,
    pub path: &'a str,
    pub body: &'a [u8],
    pub key: u64,
    pub expect: RelayExpect,
    pub nonce: Option<u32>,
}

#[must_use]
pub fn relayed(params: &HashMap<String, String>) -> bool {
    params.contains_key(RELAYED_PARAM)
}

#[must_use]
pub fn wire_path(own_path: &str) -> String {
    format!("{own_path}?{RELAYED_QUERY}")
}

#[must_use]
pub fn request_key(node: u8, method: RelayMethod, path: &str, body: &[u8]) -> u64 {
    relay_key(node, method, path.as_bytes(), body)
}

impl ClusterRelayDeps {
    pub fn relay(&self, request: &RelayRequest<'_>) -> HttpResponse {
        let operation = relay_operation_key(request.key);
        let Some(job) = self.job(request) else {
            return json_err(TOO_LARGE, "payload_too_large");
        };
        let workflow = job.workflow;
        let mut begin = || self.begin(workflow, &operation);
        match self.relay.admit(job, &mut begin) {
            Ok(RelayAdmission::Queued) => accepted(&operation, request, ACCEPTED_STATUS),
            Ok(RelayAdmission::AlreadyOpen) => accepted(&operation, request, &self.status_of(&operation)),
            Err(refusal) => refused(refusal, request.node),
        }
    }

    fn status_of(&self, operation: &str) -> String {
        self.operations.operation_view(operation).map_or_else(|| ACCEPTED_STATUS.to_owned(), |view| view.status.into_owned())
    }

    fn job(&self, request: &RelayRequest<'_>) -> Option<RelayJob> {
        Some(RelayJob {
            workflow: self.correlation.next_id(),
            key: request.key,
            node: request.node,
            method: request.method,
            path: RelayBytes::copied(request.path.as_bytes())?,
            body: RelayBytes::copied(request.body)?,
            expect: request.expect.clone(),
        })
    }

    fn begin(&self, workflow: u64, operation: &str) -> bool {
        let begin = OperationBeginCommand::with_defaults(&OperationKey::whole(operation.to_owned()), OperationType::ClusterRelay);
        let envelope = dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            workflow,
            self.bus_id.0,
            Some(Origin::Internal),
            begin,
        );
        self.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)) == PublishResult::Queued
    }
}

fn accepted(operation: &str, request: &RelayRequest<'_>, status: &str) -> HttpResponse {
    let mut body = serde_json::json!({
        "operation_id": operation,
        "type": OperationType::ClusterRelay.rest_name(),
        "status": status,
        "node": request.node,
    });
    if let Some(nonce) = request.nonce {
        body["nonce"] = nonce.into();
    }
    HttpResponse::json(ACCEPTED, serialize_or_log(&body))
}

fn refused(refusal: RelayRefusal, node: u8) -> HttpResponse {
    match refusal {
        RelayRefusal::Standby => gate_refusal(CONTROLLER_PASSIVE),
        RelayRefusal::Silent => {
            let body = serde_json::json!({ "error": "conflict", "message": refusal.cause(), "node": node });
            HttpResponse::json(409, serialize_or_log(&body))
        }
        RelayRefusal::Pending { key } => {
            let body = serde_json::json!({
                "error": "conflict",
                "message": refusal.cause(),
                "node": node,
                "operation_id": relay_operation_key(key),
            });
            HttpResponse::json(409, serialize_or_log(&body))
        }
        RelayRefusal::Busy | RelayRefusal::IngressFull | RelayRefusal::Unstarted => json_err(BUSY, refusal.cause()),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_error_answer, ErrorAnswer};

    #[test]
    fn an_error_answer_keeps_its_error_and_message_and_anything_else_reads_as_empty() {
        let answer = parse_error_answer(br#"{"error":"conflict","message":"cluster_nonce_taken","extra":1}"#);
        assert_eq!((answer.error.as_str(), answer.message.as_str()), ("conflict", "cluster_nonce_taken"));
        assert_eq!(parse_error_answer(br#"{"error":"not_found"}"#).message, "");
        assert_eq!(parse_error_answer(b"<html>busy</html>"), ErrorAnswer::default());
    }
}
