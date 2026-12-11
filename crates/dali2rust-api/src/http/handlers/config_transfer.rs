use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_bus::{BusId, BusPublisher};
use dali2rust_contracts::msg::{OperationType, Origin, RegistrySliceReloadCommand};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;

use crate::http::dispatcher::CorrelationIdAllocator;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{
    accepted_operation_response, json_err, json_stream_dto, require_get,
};
use crate::http::handlers::operation_dispatch::publish_begin_then_semantic_command_pair;
use crate::http::handlers::resource_surface::declare_handler_shell;
use crate::http::types::{HttpBody, HttpResponse};

pub trait ConfigTransferPort: Send + Sync {
    fn slice_manifest(&self) -> Vec<SliceManifestEntry>;
    fn export_slice(&self, name: &str) -> Option<Vec<u8>>;
    fn stage_import(&self, workflow: u64, name: &str, bytes: &[u8]) -> Result<(), ImportRefusal>;
    fn discard_import(&self, workflow: u64);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportRefusal {
    UnknownSlice,
    PersistenceDisabled,
    ImportBusy,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SliceManifestEntry {
    pub name: String,
    pub bytes: Option<usize>,
    pub crc32: u32,
}

#[must_use]
pub fn parse_slice_manifest(body: &[u8]) -> Option<Vec<SliceManifestEntry>> {
    let rows: Vec<serde_json::Value> = serde_json::from_slice(body).ok()?;
    Some(
        rows.into_iter()
            .filter_map(|row| serde_json::from_value(row).ok())
            .collect(),
    )
}

declare_handler_shell! {
    ConfigManifestHandler {
        transfer: Arc<dyn ConfigTransferPort>,
    }
}

impl ApiHandler for ConfigManifestHandler {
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
        json_stream_dto(self.transfer.slice_manifest())
    }
}

declare_handler_shell! {
    ConfigSliceHandler {
        transfer: Arc<dyn ConfigTransferPort>,
        publisher: BusPublisher,
        correlation: Arc<CorrelationIdAllocator>,
        bus_id: BusId,
    }
}

impl ConfigSliceHandler {
    fn export(&self, name: &str) -> HttpResponse {
        match self.transfer.export_slice(name) {
            Some(bytes) => HttpResponse {
                status: 200,
                content_type: "application/octet-stream",
                extra_headers: crate::http::types::NO_EXTRA_HEADERS,
                body: HttpBody::Buffered(bytes),
            },
            None => json_err(404, "not_found"),
        }
    }

    fn import(&self, name: &str, body: &[u8]) -> HttpResponse {
        if body.is_empty() {
            return json_err(422, "empty_slice");
        }
        let op_key = format!("slice-import-{}", self.correlation.next_id());
        let workflow = self.correlation.next_id();
        if let Err(refusal) = self.transfer.stage_import(workflow, name, body) {
            return match refusal {
                ImportRefusal::UnknownSlice => json_err(404, "not_found"),
                ImportRefusal::PersistenceDisabled => json_err(409, "persistence_disabled"),
                ImportRefusal::ImportBusy => json_err(503, "import_busy"),
            };
        }
        if let Err(error) = self.publish_commit(workflow, &op_key, name) {
            self.transfer.discard_import(workflow);
            return error;
        }
        accepted_operation_response(op_key, OperationType::ConfigWrite)
    }

    fn publish_commit(&self, workflow: u64, op_key: &str, name: &str) -> Result<(), HttpResponse> {
        let commit = dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            workflow,
            self.bus_id.0,
            Some(Origin::Api),
            RegistrySliceReloadCommand {
                slice_name: dali2rust_contracts::msg::fixed_text_32(name),
            },
        );
        publish_begin_then_semantic_command_pair(
            &self.publisher,
            self.bus_id,
            workflow,
            &dali2rust_contracts::msg::OperationKey::whole(op_key.to_owned()),
            OperationType::ConfigWrite,
            commit,
        )
    }
}

impl ApiHandler for ConfigSliceHandler {
    fn handle_request(
        &self,
        method: &str,
        _path: &str,
        body: &[u8],
        params: &HashMap<String, String>,
    ) -> HttpResponse {
        let Some(name) = params.get("slice") else {
            return json_err(400, "invalid_resource_id");
        };
        match method {
            "GET" => self.export(name),
            "PUT" => self.import(name, body),
            _ => json_err(405, "method_not_allowed"),
        }
    }
}

#[cfg(test)]
mod manifest_tests {
    use super::*;

    struct TwoSlices;

    impl ConfigTransferPort for TwoSlices {
        fn slice_manifest(&self) -> Vec<SliceManifestEntry> {
            vec![
                SliceManifestEntry {
                    name: "a0/physical_devices".to_string(),
                    bytes: Some(4096),
                    crc32: u32::MAX,
                },
                SliceManifestEntry {
                    name: "a0/groups".to_string(),
                    bytes: None,
                    crc32: 0,
                },
            ]
        }

        fn export_slice(&self, _name: &str) -> Option<Vec<u8>> {
            None
        }

        fn stage_import(&self, _workflow: u64, _name: &str, _bytes: &[u8]) -> Result<(), ImportRefusal> {
            Err(ImportRefusal::UnknownSlice)
        }

        fn discard_import(&self, _workflow: u64) {}
    }

    #[test]
    fn the_manifest_the_handler_serves_parses_back_row_for_row() {
        let handler = ConfigManifestHandler::new(Arc::new(TwoSlices));
        let response =
            handler.handle_request("GET", "/api/v1/config/slices", b"", &HashMap::new());
        let mut body = Vec::new();
        response.body.write_to(&mut body).expect("manifest body");
        assert_eq!(parse_slice_manifest(&body), Some(TwoSlices.slice_manifest()));
    }

    #[test]
    fn a_row_this_build_does_not_understand_is_skipped_and_a_non_array_is_refused() {
        let body = br#"[{"name":"future_slice"},{"name":"groups_a0","bytes":null,"crc32":7}]"#;
        let rows = parse_slice_manifest(body).expect("an array is a manifest");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].name.as_str(), rows[0].bytes, rows[0].crc32),
            ("groups_a0", None, 7)
        );
        assert_eq!(parse_slice_manifest(br#"{"name":"groups_a0"}"#), None);
    }
}
