use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{ColorMode, DeliveryStatus, DeviceType, ErrorCode, OperationType};
use dali2rust_domain::registry::OperationReadPort;

use dali2rust_views::bus_codec::delivery_error_name;
use crate::confirmation_bridge::Verdict;
use dali2rust_views::http::physical_device_state::CapabilityFlagsDto;
use dali2rust_views::http::types::HttpResponse;
use dali2rust_views::http::virtual_lamp_state::VirtualLampDto;

pub(crate) use dali2rust_views::http::json_util::{
    json_err, parse_color_mode, write_json_array_items,
};

pub fn config_write_commit_entry(
    correlation_id: u64,
    bus_id: dali2rust_bus::BusId,
    resource: dali2rust_contracts::msg::ConfigWriteResource,
    adapter_id: u8,
    scene_id: Option<u8>,
    chunks: u8,
) -> dali2rust_bus::BusFrame {
    let envelope = dali2rust_contracts::bus::command_envelope(
        dali2rust_views::bus_codec::SOURCE_ID_UNSPECIFIED,
        correlation_id,
        bus_id.0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::ConfigWriteCommitCommand {
            resource,
            adapter_id,
            scene_id,
            chunks,
        },
    );
    dali2rust_bus::BusFrame::command(envelope)
}

pub fn publish_matrix_series(
    publisher: &dali2rust_bus::BusPublisher,
    bus_id: dali2rust_bus::BusId,
    workflow: u64,
    resource: dali2rust_contracts::msg::ConfigWriteResource,
    adapter_id: u8,
    scene_id: Option<u8>,
    mut frames: Vec<dali2rust_bus::BusFrame>,
) -> Result<String, HttpResponse> {
    let chunks = u8::try_from(frames.len()).map_err(|_| json_err(422, "invalid_value"))?;
    frames.push(config_write_commit_entry(
        workflow, bus_id, resource, adapter_id, scene_id, chunks,
    ));
    let op_key = match scene_id {
        Some(scene) => format!("cfg-scn-{adapter_id}-{scene}-{workflow}"),
        None => format!("cfg-grp-{adapter_id}-{workflow}"),
    };
    crate::http::handlers::operation_dispatch::publish_begin_then_chunk_series(
        publisher, bus_id, workflow, &op_key, frames,
    )?;
    Ok(op_key)
}

pub const APPLY_WATCH_BUDGET_MS: u64 = 200;

const ONE_APPLY: u32 = 1;
const APPLY_WATCH_POLL: Duration = Duration::from_millis(10);

pub fn serialize_or_log(val: &impl serde::Serialize) -> Vec<u8> {
    serde_json::to_vec(val).unwrap_or_else(|e| {
        log::error!("serialize_or_log: failed to serialize response: {e}");
        b"{}".to_vec()
    })
}

pub fn json_stream_dto<T: serde::Serialize + Send + 'static>(dto: T) -> HttpResponse {
    HttpResponse::json_stream(
        200,
        Box::new(move |w: &mut dyn std::io::Write| {
            serde_json::to_writer(w, &dto)
                .map_err(|e| std::io::Error::other(format!("json serialization: {e}")))
        }),
    )
}

pub fn json_err_with_message(status: u16, code: &str, message: &str) -> HttpResponse {
    HttpResponse::json(
        status,
        serde_json::json!({ "error": code, "message": message })
            .to_string()
            .into_bytes(),
    )
}

pub fn accepted_operation_response(
    operation_id: String,
    operation_type: OperationType,
) -> HttpResponse {
    HttpResponse::json(
        202,
        serialize_or_log(&serde_json::json!({
            "operation_id": operation_id,
            "type": operation_type.rest_name(),
            "status": "accepted",
        })),
    )
}

pub fn accepted_config_write_response(operation_id: String, schedule_id: &str) -> HttpResponse {
    HttpResponse::json(
        202,
        serialize_or_log(&serde_json::json!({
            "operation_id": operation_id,
            "type": OperationType::ConfigWrite.rest_name(),
            "status": "accepted",
            "schedule_id": schedule_id,
        })),
    )
}

pub fn accepted_correlation_response(correlation_id: u64) -> HttpResponse {
    HttpResponse::json(
        202,
        serialize_or_log(&serde_json::json!({
            "correlation_id": correlation_id,
            "status": "accepted",
        })),
    )
}

pub fn parse_resource_id_param(
    params: &HashMap<String, String>,
    key: &str,
    max_valid: u16,
) -> Result<u8, HttpResponse> {
    let Some(raw) = params.get(key) else {
        return Err(json_err(400, "missing_resource_id"));
    };
    let Ok(id) = raw.parse::<u16>() else {
        return Err(json_err(400, "invalid_resource_id"));
    };
    if id > max_valid {
        return Err(json_err(400, "invalid_resource_id"));
    }
    Ok(id as u8)
}

pub fn ensure_confirmation_success(verdict: &Verdict) -> Result<(), HttpResponse> {
    if verdict.succeeded() {
        return Ok(());
    }
    Err(verdict
        .error_code()
        .and_then(|code| refusal_naming(code, verdict.message()))
        .unwrap_or_else(|| delivery_failure(verdict.status())))
}

fn refusal_naming(code: ErrorCode, message: &str) -> Option<HttpResponse> {
    Some(match code {
        ErrorCode::Superseded => json_err(409, code.rest_name()),
        ErrorCode::VlUnbound | ErrorCode::UnknownDevice | ErrorCode::InvalidValue => json_err(422, code.rest_name()),
        ErrorCode::ConfirmationTimeout => json_err(504, code.rest_name()),
        ErrorCode::Conflict => gate_refusal(message),
        ErrorCode::NotFound => json_err(404, code.rest_name()),
        ErrorCode::InvalidResourceId => json_err(400, code.rest_name()),
        ErrorCode::StoreFailed if message == FLASH_BUSY => json_err(503, FLASH_BUSY),
        ErrorCode::StoreFailed => json_err(503, code.rest_name()),
        _ => return None,
    })
}

fn delivery_failure(status: DeliveryStatus) -> HttpResponse {
    match status {
        DeliveryStatus::TimedOut => json_err(504, ErrorCode::ConfirmationTimeout.rest_name()),
        _ => json_err(503, delivery_error_name(status).unwrap_or(ErrorCode::ExecutionFailed.rest_name())),
    }
}

const CONTROLLER_PASSIVE: &str = "controller_passive";
const CONTROLLER_QUIESCENT: &str = "controller_quiescent";
const FLASH_BUSY: &str = "flash_busy";

pub fn refusal_before_the_wire(verdict: &Verdict) -> Option<HttpResponse> {
    if verdict.status() == DeliveryStatus::DeliveryRejected {
        return Some(delivery_failure(verdict.status()));
    }
    (verdict.error_code() == Some(ErrorCode::Conflict)).then(|| gate_refusal(verdict.message()))
}

pub(crate) fn gate_refusal(message: &str) -> HttpResponse {
    match message {
        CONTROLLER_PASSIVE => standby_refusal(),
        CONTROLLER_QUIESCENT => quiescent_refusal(),
        _ => conflict_naming_its_cause(message),
    }
}

fn quiescent_refusal() -> HttpResponse {
    let mut response = json_err(409, CONTROLLER_QUIESCENT);
    response.extra_headers = dali2rust_views::http::role::QUIESCENT_REFUSAL;
    response
}

fn conflict_naming_its_cause(message: &str) -> HttpResponse {
    if message.is_empty() {
        json_err(409, "conflict")
    } else {
        json_err_with_message(409, "conflict", message)
    }
}

const STANDBY_RETRY_AFTER: &[(&str, &str)] = &[
    ("Retry-After", "1"),
    (dali2rust_views::http::role::ROLE_HEADER, "standby"),
];

#[must_use]
pub fn standby_refusal_headers() -> &'static [(&'static str, &'static str)] {
    STANDBY_RETRY_AFTER
}

pub(crate) fn standby_refusal() -> HttpResponse {
    let mut response = json_err(409, "controller_standby");
    response.extra_headers = STANDBY_RETRY_AFTER;
    response
}

pub fn parse_device_type(s: &str) -> Option<DeviceType> {
    match s {
        "unknown" => Some(DeviceType::Unknown),
        "dt8_color" => Some(DeviceType::Dt8Color),
        "dt6_led" => Some(DeviceType::Dt6Led),
        _ => None,
    }
}

pub fn cap_supports_color_mode(cap: &CapabilityFlagsDto, cm: ColorMode) -> bool {
    dali2rust_domain::registry::capability_supports_color_mode(cap.into(), cm)
}

pub fn cap_accepts_color_mode(cap: &CapabilityFlagsDto, cm: ColorMode) -> bool {
    dali2rust_domain::registry::capability_accepts_color_mode(cap.into(), cm)
}

pub fn vl_cap_supports_color_mode(vl: &VirtualLampDto, cm: ColorMode) -> bool {
    cap_supports_color_mode(&vl.capabilities, cm)
}

pub fn pd_cap_supports_color_mode(caps: &CapabilityFlagsDto, cm: ColorMode) -> bool {
    cap_supports_color_mode(caps, cm)
}

pub fn parse_typed_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, HttpResponse> {
    let body_slice = if body.is_empty() {
        "{}".as_bytes()
    } else {
        body
    };
    serde_json::from_slice(body_slice).map_err(|_| json_err(400, "invalid_json"))
}

pub fn parse_json_body(body: &[u8]) -> Result<serde_json::Value, HttpResponse> {
    parse_typed_body(body)
}

pub const MAX_NAME_BYTES: usize = 64;

pub fn parse_metadata_name(value: &serde_json::Value) -> Result<String, HttpResponse> {
    if value.is_null() {
        return Ok(String::new());
    }
    let name = value.as_str().ok_or_else(|| json_err(422, "invalid_value"))?;
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err(json_err(422, "invalid_value"));
    }
    Ok(name.to_string())
}

pub fn refuse_unwritable_keys(
    obj: &serde_json::Map<String, serde_json::Value>,
    writable: &[&str],
    known: impl Fn(&str) -> Option<HttpResponse>,
) -> Result<(), HttpResponse> {
    let mut refusal = None;
    for key in obj.keys().map(String::as_str).filter(|key| !writable.contains(key)) {
        match known(key) {
            None => return Err(json_err(400, "unknown_field")),
            Some(response) => {
                refusal.get_or_insert(response);
            }
        }
    }
    refusal.map_or(Ok(()), Err)
}

pub fn check_body_keys(
    obj: &serde_json::Map<String, serde_json::Value>,
    writable: &[&str],
    read_only: &[&str],
) -> Result<(), HttpResponse> {
    refuse_unwritable_keys(obj, writable, |key| {
        read_only.contains(&key).then(|| json_err(422, "unsupported_field"))
    })
}

pub fn parse_body_object(
    body: &[u8],
    writable: &[&str],
    read_only: &[&str],
) -> Result<serde_json::Map<String, serde_json::Value>, HttpResponse> {
    let serde_json::Value::Object(obj) = parse_json_body(body)? else {
        return Err(json_err(400, "invalid_json"));
    };
    check_body_keys(&obj, writable, read_only)?;
    Ok(obj)
}

pub fn parse_required_enabled(body: &[u8], read_only: &[&str]) -> Result<bool, HttpResponse> {
    let json = parse_body_object(body, &["enabled"], read_only)?;
    match json.get("enabled") {
        None => Err(json_err(400, "missing_enabled")),
        Some(value) => value.as_bool().ok_or_else(|| json_err(422, "invalid_value")),
    }
}

pub fn body_parse_error(
    error: &serde_json::Error,
    fallback_status: u16,
    fallback_code: &str,
) -> HttpResponse {
    if error.to_string().starts_with("unknown field") {
        json_err(400, "unknown_field")
    } else {
        json_err(fallback_status, fallback_code)
    }
}

pub fn parse_strict_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, HttpResponse> {
    let body_slice = if body.is_empty() {
        "{}".as_bytes()
    } else {
        body
    };
    serde_json::from_slice(body_slice).map_err(|error| body_parse_error(&error, 400, "invalid_json"))
}

pub const MAX_SHORT_ADDRESS: u8 = 63;

pub fn parse_physical_short(params: &HashMap<String, String>) -> Result<u8, HttpResponse> {
    if !params.contains_key("short") {
        return Err(json_err(400, "missing_short_address"));
    }
    parse_resource_id_param(params, "short", u16::from(MAX_SHORT_ADDRESS))
}

pub fn parse_adapter_route_id(
    adapter_count: u8,
    params: &HashMap<String, String>,
) -> Result<u8, HttpResponse> {
    let Some(id_str) = params.get("id") else {
        return Err(json_err(400, "missing_adapter_id"));
    };
    let Ok(requested) = id_str.parse::<u16>() else {
        return Err(json_err(400, "invalid_resource_id"));
    };
    if requested >= u16::from(adapter_count) {
        return Err(json_err(404, "not_found"));
    }
    Ok(requested as u8)
}

pub fn publish_and_await_apply<F>(
    publisher: &dali2rust_bus::BusPublisher,
    slots: &Arc<crate::confirmation_bridge::PendingConfirmationSlots>,
    correlation_id: u64,
    timeout_ms: u64,
    frame: dali2rust_bus::BusFrame,
    load: F,
) -> Result<(), HttpResponse>
where
    F: Fn() -> u32,
{
    let before = load();
    crate::http::dispatcher::dispatch_and_wait_for_success(
        publisher,
        slots,
        correlation_id,
        timeout_ms,
        frame,
    )?;
    wait_apply_counter(load, before, ONE_APPLY, APPLY_WATCH_BUDGET_MS.min(timeout_ms))
}

pub fn publish_batch_and_await_apply<F>(
    publisher: &dali2rust_bus::BusPublisher,
    slots: &Arc<crate::confirmation_bridge::PendingConfirmationSlots>,
    timeout_ms: u64,
    batch: Vec<(u64, dali2rust_bus::BusFrame)>,
    applied: Option<F>,
) -> Result<(), HttpResponse>
where
    F: Fn() -> u32,
{
    let before = applied.as_ref().map(|load| load());
    crate::http::dispatcher::publish_batch_and_wait_for_success(publisher, slots, timeout_ms, batch)?;
    match (applied, before) {
        (Some(load), Some(before)) => wait_apply_counter(load, before, ONE_APPLY, APPLY_WATCH_BUDGET_MS.min(timeout_ms)),
        _ => Ok(()),
    }
}

pub fn wait_apply_counter<F>(
    mut load: F,
    before: u32,
    applies: u32,
    budget_ms: u64,
) -> Result<(), HttpResponse>
where
    F: FnMut() -> u32,
{
    let deadline = Instant::now() + Duration::from_millis(budget_ms);
    loop {
        if load().wrapping_sub(before) >= applies {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(json_err(504, "apply_watch_timeout"));
        }
        // sleep-ok: bounded apply-watch read-after-write poll (>= 10 ms step)
        std::thread::sleep(APPLY_WATCH_POLL);
    }
}

pub fn parse_adapter_id(
    adapter_count: u8,
    params: &HashMap<String, String>,
) -> Result<u8, HttpResponse> {
    let Some(id_str) = params.get("adapter_id") else {
        return Err(json_err(400, "missing_adapter_id"));
    };
    let Ok(aid) = id_str.parse::<u16>() else {
        return Err(json_err(400, "invalid_resource_id"));
    };
    if aid >= u16::from(adapter_count) {
        return Err(json_err(404, "not_found"));
    }
    Ok(aid as u8)
}

pub const COMMISSIONING_OPERATION_TYPES: [OperationType; 3] = [
    OperationType::CommissioningIdentify,
    OperationType::CommissioningAddressChange,
    OperationType::CommissioningReplaceDevice,
];

const COMMISSIONING_ACTIVE: &str = "commissioning_active";
const BUTTON_UPDATE_ACTIVE: &str = "button_update_active";
const DISCOVERY_ACTIVE: &str = "discovery_active";

pub fn reject_if_button_update_active(operations: &dyn OperationReadPort, adapter_id: u8) -> Result<(), HttpResponse> {
    if operations.has_active_operation(OperationType::ButtonFirmwareUpdate, adapter_id) {
        return Err(json_err_with_message(409, "conflict", BUTTON_UPDATE_ACTIVE));
    }
    Ok(())
}

pub fn reject_if_bus_job_active(operations: &dyn OperationReadPort, adapter_id: u8) -> Result<(), HttpResponse> {
    reject_if_commissioning_active(operations, adapter_id)?;
    if operations.has_active_operation(OperationType::Discovery, adapter_id) {
        return Err(json_err_with_message(409, "conflict", DISCOVERY_ACTIVE));
    }
    Ok(())
}

pub fn reject_if_commissioning_active(
    operations: &dyn OperationReadPort,
    adapter_id: u8,
) -> Result<(), HttpResponse> {
    if COMMISSIONING_OPERATION_TYPES
        .iter()
        .any(|op_type| operations.has_active_operation(*op_type, adapter_id))
    {
        return Err(json_err_with_message(409, "conflict", COMMISSIONING_ACTIVE));
    }
    reject_if_button_update_active(operations, adapter_id)
}

pub fn reject_if_apply_active(
    operations: &dyn OperationReadPort,
    operation_type: OperationType,
    adapter_id: u8,
) -> Result<(), HttpResponse> {
    if operations.has_active_operation(operation_type, adapter_id) {
        return Err(json_err(409, "conflict"));
    }
    Ok(())
}

pub fn publish_apply_execute(
    publisher: &dali2rust_bus::BusPublisher,
    bus_id: dali2rust_bus::BusId,
    operation_type: OperationType,
    operation_id: String,
    execute: dali2rust_contracts::msg::CommandEnvelope,
) -> Result<HttpResponse, HttpResponse> {
    let workflow = execute.meta.correlation_id;
    crate::http::handlers::operation_dispatch::publish_begin_then_semantic_command_pair(
        publisher,
        bus_id,
        workflow,
        &dali2rust_contracts::msg::OperationKey::whole(&operation_id),
        operation_type,
        execute,
    )?;
    Ok(accepted_operation_response(operation_id, operation_type))
}

#[derive(Clone, Copy)]
pub enum MatrixWriteMode {
    Patch,
    Replace,
}

impl MatrixWriteMode {
    pub fn full_replace(self) -> bool {
        matches!(self, Self::Replace)
    }

    pub fn expected_method(self) -> &'static str {
        match self {
            Self::Patch => "PATCH",
            Self::Replace => "PUT",
        }
    }
}

pub fn require_get(method: &str) -> Result<(), HttpResponse> {
    if method != "GET" {
        return Err(HttpResponse::method_not_allowed());
    }
    Ok(())
}

pub fn parse_bool_field(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<bool>, HttpResponse> {
    match obj.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| json_err(422, "invalid_value")),
    }
}

pub fn get_adapter_id(
    method: &str,
    adapter_count: u8,
    params: &HashMap<String, String>,
) -> Result<u8, HttpResponse> {
    require_get(method)?;
    parse_adapter_id(adapter_count, params)
}

pub trait MutatingHandler: Send + Sync {
    type Validated;
    type Executed;

    fn expected_method(&self) -> &'static str;
    fn validate(
        &self,
        params: &HashMap<String, String>,
        body: &[u8],
    ) -> Result<Self::Validated, HttpResponse>;
    fn execute(&self, validated: Self::Validated) -> Result<Self::Executed, HttpResponse>;
    fn respond(&self, executed: Self::Executed) -> HttpResponse;
}

impl<H: MutatingHandler> crate::http::handler::ApiHandler for H {
    fn handle_request(
        &self,
        method: &str,
        _path: &str,
        body: &[u8],
        params: &HashMap<String, String>,
    ) -> HttpResponse {
        if method != self.expected_method() {
            return HttpResponse::method_not_allowed();
        }
        let validated = match self.validate(params, body) {
            Ok(v) => v,
            Err(resp) => return resp,
        };
        let executed = match self.execute(validated) {
            Ok(e) => e,
            Err(resp) => return resp,
        };
        self.respond(executed)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_views::http::role::{role_headers, ROLE_HEADER};

    #[test]
    fn the_standby_refusal_states_its_role_despite_the_exemption() {
        let refusal = standby_refusal_headers();
        assert!(refusal
            .iter()
            .any(|(name, value)| *name == ROLE_HEADER && *value == "standby"));
        assert_eq!(role_headers(refusal, false), refusal);
    }

    fn status_and_error(response: HttpResponse) -> (u16, String) {
        let status = response.status;
        let json: serde_json::Value =
            serde_json::from_slice(&response.into_body_bytes()).expect("a JSON body");
        (status, json["error"].as_str().unwrap_or_default().to_string())
    }

    fn refusal(body: &str) -> (u16, String) {
        let Err(response) = parse_body_object(body.as_bytes(), &["name"], &["present"]) else {
            panic!("{body} must be refused");
        };
        status_and_error(response)
    }

    const NO_WAIT_MS: u64 = 0;

    fn apply_watch_status(reading: u32, before: u32, applies: u32) -> Result<(), u16> {
        wait_apply_counter(move || reading, before, applies, NO_WAIT_MS).map_err(|r| r.status)
    }

    fn name_refusal(value: serde_json::Value) -> Option<(u16, String)> {
        parse_metadata_name(&value).err().map(status_and_error)
    }

    fn failed(status: DeliveryStatus, code: Option<ErrorCode>, message: &str) -> (u16, String) {
        let error = code.map(|code| dali2rust_contracts::msg::ErrorPayload::new(code, message));
        let confirmation = dali2rust_contracts::msg::DaliConfirmationPayload {
            backward_frame: 0,
            backward_violation: false,
            error,
        };
        let verdict = Verdict::new(status, confirmation);
        status_and_error(ensure_confirmation_success(&verdict).expect_err("a failed confirmation"))
    }

    #[test]
    fn a_failed_confirmation_answers_by_its_typed_cause() {
        let executed = DeliveryStatus::ExecutionFailed;
        let cases = [
            (executed, Some(ErrorCode::Superseded), "", (409, "superseded")),
            (executed, Some(ErrorCode::VlUnbound), "", (422, "vl_unbound")),
            (executed, Some(ErrorCode::UnknownDevice), "", (422, "unknown_device")),
            (executed, Some(ErrorCode::StoreFailed), "", (503, "store_failed")),
            (executed, Some(ErrorCode::StoreFailed), "flash_busy", (503, "flash_busy")),
            (executed, Some(ErrorCode::InvalidValue), "", (422, "invalid_value")),
            (executed, Some(ErrorCode::ConfirmationTimeout), "", (504, "confirmation_timeout")),
            (executed, Some(ErrorCode::NotFound), "", (404, "not_found")),
            (executed, Some(ErrorCode::InvalidResourceId), "", (400, "invalid_resource_id")),
            (executed, Some(ErrorCode::Conflict), "adapter_disabled", (409, "conflict")),
            (executed, Some(ErrorCode::Conflict), "controller_passive", (409, "controller_standby")),
            (executed, Some(ErrorCode::Preempted), "preempted", (503, "execution_failed")),
            (DeliveryStatus::TimedOut, None, "", (504, "confirmation_timeout")),
            (DeliveryStatus::DeliveryRejected, None, "", (503, "delivery_rejected")),
        ];
        for (status, code, message, (http, word)) in cases {
            assert_eq!(failed(status, code, message), (http, word.to_string()), "{status:?} {code:?} {message}");
        }
    }

    #[test]
    fn a_null_metadata_name_clears_it_and_an_empty_string_stays_refused() {
        assert_eq!(parse_metadata_name(&serde_json::Value::Null).ok(), Some(String::new()));
        assert_eq!(parse_metadata_name(&serde_json::json!("Dinner")).ok(), Some("Dinner".into()));
        let longest = "x".repeat(MAX_NAME_BYTES);
        assert_eq!(parse_metadata_name(&serde_json::json!(longest)).ok(), Some(longest));
        let invalid = Some((422, "invalid_value".to_string()));
        for value in [
            serde_json::json!(""),
            serde_json::json!("x".repeat(MAX_NAME_BYTES + 1)),
            serde_json::json!(7),
            serde_json::json!({}),
        ] {
            assert_eq!(name_refusal(value.clone()), invalid, "{value}");
        }
    }

    #[test]
    fn an_apply_counter_that_wraps_from_u32_max_to_zero_has_moved() {
        assert_eq!(apply_watch_status(0, u32::MAX, 1), Ok(()));
    }

    #[test]
    fn a_batch_waits_for_every_apply_of_the_batch_across_the_wrap() {
        let before = u32::MAX - 1;
        assert_eq!(apply_watch_status(0, before, 3), Err(504), "two of three applies landed");
        assert_eq!(apply_watch_status(1, before, 3), Ok(()));
    }

    #[test]
    fn an_unknown_key_outranks_a_read_only_one_wherever_it_sorts() {
        for body in [r#"{"aaa":1,"present":false}"#, r#"{"present":false,"zzz":1}"#] {
            assert_eq!(refusal(body), (400, "unknown_field".to_string()), "{body}");
        }
        assert_eq!(refusal(r#"{"present":false}"#), (422, "unsupported_field".to_string()));
    }
}
