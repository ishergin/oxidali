use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_bus::{publish_or_drop, BusChannel, BusFrame, BusId, BusPublisher};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    fixed_text_32, BusCommandPayload, ButtonFirmwarePackageCommand, ButtonFirmwareUpdateCommand, ButtonPackageAction,
    OperationKey, OperationType, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::OperationReadPort;
use dali2rust_views::http::button_firmware_state::{ButtonFirmwareHttpState, ButtonUpdateOrder, ChosenButton, UploadRefusal};
use dali2rust_views::http::hex_id::HexId;
use dali2rust_views::http::types::HttpResponse;
use serde::Deserialize;

use crate::http::dispatcher::CorrelationIdAllocator;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{
    accepted_operation_response, json_err, json_err_with_message, json_stream_dto, parse_strict_body, reject_if_bus_job_active,
    require_get, MAX_SHORT_ADDRESS,
};
use crate::http::handlers::operation_dispatch::publish_begin_then_semantic_command_pair;
use crate::http::handlers::resource_surface::declare_handler_shell;

type PathParams = HashMap<String, String>;

const UPDATE_IN_PROGRESS: &str = "update_in_progress";
const NO_PACKAGE: &str = "no_package";
const PACKAGE_CHANGED: &str = "package_changed";
const BUTTON_REPLACED: &str = "button_replaced";

fn conflict(cause: &str) -> HttpResponse {
    json_err_with_message(409, "conflict", cause)
}

fn refused_upload(refusal: UploadRefusal) -> HttpResponse {
    match refusal {
        UploadRefusal::Unfinished(cause) => conflict(cause),
        UploadRefusal::Damaged(cause) => json_err(422, cause),
    }
}

fn reject_while_updating(state: &dyn ButtonFirmwareHttpState) -> Result<(), HttpResponse> {
    if state.is_updating() { Err(conflict(UPDATE_IN_PROGRESS)) } else { Ok(()) }
}

declare_handler_shell! {
    ButtonFirmwareGetHandler {
        state: Arc<dyn ButtonFirmwareHttpState>,
    }
}

impl ApiHandler for ButtonFirmwareGetHandler {
    fn handle_request(&self, method: &str, _path: &str, _body: &[u8], _params: &PathParams) -> HttpResponse {
        require_get(method).map_or_else(|error| error, |()| json_stream_dto(self.state.button_firmware()))
    }
}

declare_handler_shell! {
    ButtonFirmwareButtonsHandler {
        state: Arc<dyn ButtonFirmwareHttpState>,
    }
}

impl ApiHandler for ButtonFirmwareButtonsHandler {
    fn handle_request(&self, method: &str, _path: &str, _body: &[u8], _params: &PathParams) -> HttpResponse {
        require_get(method).map_or_else(|error| error, |()| json_stream_dto(self.state.candidates()))
    }
}

declare_handler_shell! {
    ButtonPackagePartHandler {
        publisher: BusPublisher,
        correlation: Arc<CorrelationIdAllocator>,
        bus_id: BusId,
        state: Arc<dyn ButtonFirmwareHttpState>,
    }
}

impl ButtonPackagePartHandler {
    fn take(&self, body: &[u8], params: &PathParams) -> Result<HttpResponse, HttpResponse> {
        let part = params.get("part").and_then(|part| part.parse().ok()).ok_or_else(|| json_err(400, "invalid_resource_id"))?;
        reject_while_updating(self.state.as_ref())?;
        self.state.put_part(part, body).map_err(refused_upload)?;
        self.start_the_patience();
        Ok(HttpResponse::no_content())
    }

    fn start_the_patience(&self) {
        let command = ButtonFirmwarePackageCommand { action: ButtonPackageAction::AwaitUpload };
        let correlation_id = self.correlation.next_id();
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(Origin::Api), command);
        publish_or_drop(&self.publisher, BusChannel::Commands, BusFrame::command(envelope), "button-package-part");
    }
}

impl ApiHandler for ButtonPackagePartHandler {
    fn handle_request(&self, method: &str, _path: &str, body: &[u8], params: &PathParams) -> HttpResponse {
        if method != "PUT" {
            return HttpResponse::method_not_allowed();
        }
        self.take(body, params).unwrap_or_else(|refusal| refusal)
    }
}

declare_handler_shell! {
    ButtonPackageHandler {
        publisher: BusPublisher,
        correlation: Arc<CorrelationIdAllocator>,
        bus_id: BusId,
        state: Arc<dyn ButtonFirmwareHttpState>,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadedPackage {
    size_bytes: usize,
    crc32: u32,
}

impl ButtonPackageHandler {
    fn store(&self, body: &[u8]) -> Result<HttpResponse, HttpResponse> {
        reject_while_updating(self.state.as_ref())?;
        let UploadedPackage { size_bytes, crc32 } = parse_strict_body(body)?;
        self.state.check_upload(size_bytes, crc32).map_err(refused_upload)?;
        self.order(ButtonPackageAction::Store)
    }

    fn delete(&self) -> Result<HttpResponse, HttpResponse> {
        reject_while_updating(self.state.as_ref())?;
        if self.state.button_firmware().package.is_none() {
            return Err(json_err(404, "not_found"));
        }
        self.order(ButtonPackageAction::Delete)
    }

    fn order(&self, action: ButtonPackageAction) -> Result<HttpResponse, HttpResponse> {
        let workflow = self.correlation.next_id();
        let key = OperationKey::of("btn-package", workflow);
        let command = ButtonFirmwarePackageCommand { action };
        publish(&self.publisher, self.bus_id, workflow, (&key, OperationType::ConfigWrite), command)
    }
}

fn publish(
    publisher: &BusPublisher,
    bus_id: BusId,
    workflow: u64,
    (key, operation): (&OperationKey, OperationType),
    command: impl Into<BusCommandPayload>,
) -> Result<HttpResponse, HttpResponse> {
    let envelope =
        command_envelope(SOURCE_ID_UNSPECIFIED, workflow, bus_id.0, Some(Origin::Api), command);
    publish_begin_then_semantic_command_pair(publisher, bus_id, workflow, key, operation, envelope)?;
    Ok(accepted_operation_response(key.as_str().to_owned(), operation))
}

impl ApiHandler for ButtonPackageHandler {
    fn handle_request(&self, method: &str, _path: &str, body: &[u8], _params: &PathParams) -> HttpResponse {
        let answer = match method {
            "POST" => self.store(body),
            "DELETE" => self.delete(),
            _ => Err(HttpResponse::method_not_allowed()),
        };
        answer.unwrap_or_else(|refusal| refusal)
    }
}

declare_handler_shell! {
    ButtonUpdateHandler {
        publisher: BusPublisher,
        correlation: Arc<CorrelationIdAllocator>,
        bus_id: BusId,
        state: Arc<dyn ButtonFirmwareHttpState>,
        operations: Arc<dyn OperationReadPort>,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateRequest {
    adapter_id: u8,
    package: HexId,
    buttons: Vec<ChosenButton>,
}

impl ButtonUpdateHandler {
    fn begin(&self, body: &[u8]) -> Result<HttpResponse, HttpResponse> {
        let request: UpdateRequest = parse_strict_body(body)?;
        reject_unless_each_place_is_named_once(&request.buttons)?;
        reject_while_updating(self.state.as_ref())?;
        reject_if_bus_job_active(self.operations.as_ref(), request.adapter_id)?;
        self.is_the_package_seen(request.package)?;
        self.each_fits(&request)?;
        self.order(request)
    }

    fn is_the_package_seen(&self, seen: HexId) -> Result<(), HttpResponse> {
        let package = self.state.button_firmware().package.ok_or_else(|| conflict(NO_PACKAGE))?;
        if package.id == seen { Ok(()) } else { Err(conflict(PACKAGE_CHANGED)) }
    }

    fn each_fits(&self, request: &UpdateRequest) -> Result<(), HttpResponse> {
        let known = self.state.candidates();
        for &ChosenButton { short_address, serial } in &request.buttons {
            let button = known.iter().find(|button| (button.adapter_id, button.short_address) == (request.adapter_id, short_address));
            let button = button.ok_or_else(|| json_err(404, "button_not_found"))?;
            if button.serial != serial {
                return Err(conflict(BUTTON_REPLACED));
            }
            if let Some(obstacle) = button.obstacle {
                return Err(json_err_with_message(422, obstacle, &format!("button {short_address}")));
            }
        }
        Ok(())
    }

    fn order(&self, UpdateRequest { adapter_id, package, buttons }: UpdateRequest) -> Result<HttpResponse, HttpResponse> {
        let workflow = self.correlation.next_id();
        let key = OperationKey::of(&format!("btn-fw-{adapter_id}"), workflow);
        self.state.place_order(ButtonUpdateOrder { operation_id: key.as_str().to_owned(), package, buttons });
        let command =
            ButtonFirmwareUpdateCommand { registry_adapter_id: adapter_id, operation_key: fixed_text_32(key.as_str()) };
        publish(&self.publisher, self.bus_id, workflow, (&key, OperationType::ButtonFirmwareUpdate), command)
    }
}

fn reject_unless_each_place_is_named_once(buttons: &[ChosenButton]) -> Result<(), HttpResponse> {
    let mut named = [false; MAX_SHORT_ADDRESS as usize + 1];
    let is_new = |button: &ChosenButton| {
        named.get_mut(usize::from(button.short_address)).is_some_and(|named| !core::mem::replace(named, true))
    };
    if !buttons.is_empty() && buttons.iter().all(is_new) { Ok(()) } else { Err(json_err(422, "invalid_value")) }
}

impl ApiHandler for ButtonUpdateHandler {
    fn handle_request(&self, method: &str, _path: &str, body: &[u8], _params: &PathParams) -> HttpResponse {
        if method != "POST" {
            return HttpResponse::method_not_allowed();
        }
        self.begin(body).unwrap_or_else(|refusal| refusal)
    }
}
