use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_bus::{BusFrame, BusId, BusPublisher};
use dali2rust_contracts::msg::{fixed_text_32, OperationCancelCommand, OperationStatus, OperationType, Origin};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;

use crate::confirmation_bridge::PendingConfirmationSlots;
use crate::http::dispatcher::{dispatch_and_wait_for_success, CorrelationIdAllocator};
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::json_stream_dto;
use crate::http::handlers::resource_surface::declare_handler_shell;
use dali2rust_views::http::types::HttpResponse;
use dali2rust_domain::registry::OperationReadPort;
use crate::http::handlers::common::{accepted_operation_response, json_err_with_message, require_get};

declare_handler_shell! {
    OperationGetHandler {
        read: Arc<dyn OperationReadPort>,
    }
}

impl ApiHandler for OperationGetHandler {
    fn handle_request(
        &self,
        method: &str,
        _path: &str,
        _body: &[u8],
        params: &HashMap<String, String>,
    ) -> HttpResponse {
        if let Err(error) = require_get(method) {
            return error;
        }
        let Some(id) = params.get("id") else {
            return HttpResponse::not_found();
        };
        let Some(view) = self.read.operation_view(id) else {
            return HttpResponse::not_found();
        };
        json_stream_dto(view)
    }
}

declare_handler_shell! {
    OperationsListHandler {
        read: Arc<dyn OperationReadPort>,
    }
}

impl ApiHandler for OperationsListHandler {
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
        let keys = self.read.list_operation_keys();
        json_stream_dto(serde_json::json!({ "operations": keys }))
    }
}

declare_handler_shell! {
    OperationCancelHandler {
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        correlation: Arc<CorrelationIdAllocator>,
        read: Arc<dyn OperationReadPort>,
        bus_id: BusId,
        confirmation_timeout_ms: u64,
    }
}

const CANCELLABLE: OperationType = OperationType::ButtonFirmwareUpdate;

impl OperationCancelHandler {
    fn cancel(&self, id: &str) -> Result<HttpResponse, HttpResponse> {
        self.cancellable(id)?;
        let correlation_id = self.correlation.next_id();
        let command = OperationCancelCommand { operation_key: fixed_text_32(id) };
        let envelope =
            dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(Origin::Api), command);
        let frame = BusFrame::command(envelope);
        dispatch_and_wait_for_success(&self.publisher, &self.slots, correlation_id, self.confirmation_timeout_ms, frame)?;
        Ok(accepted_operation_response(id.to_owned(), CANCELLABLE))
    }

    fn cancellable(&self, id: &str) -> Result<(), HttpResponse> {
        let operation = self.read.operation_view(id).ok_or_else(HttpResponse::not_found)?;
        let refuse = |cause| Err(json_err_with_message(409, "conflict", cause));
        if operation.operation_type != CANCELLABLE.rest_name() {
            return refuse("not_cancellable");
        }
        let open = [OperationStatus::Accepted, OperationStatus::Running];
        if open.iter().all(|status| operation.status != status.rest_name()) {
            return refuse("already_finished");
        }
        Ok(())
    }
}

impl ApiHandler for OperationCancelHandler {
    fn handle_request(&self, method: &str, _path: &str, _body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        if method != "POST" {
            return HttpResponse::method_not_allowed();
        }
        params.get("id").ok_or_else(HttpResponse::not_found).and_then(|id| self.cancel(id)).unwrap_or_else(|refusal| refusal)
    }
}
