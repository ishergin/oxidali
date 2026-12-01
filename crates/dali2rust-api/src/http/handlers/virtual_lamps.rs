use std::collections::HashMap;
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    fixed_text_64, BusCommandPayload, ClusterPlacementEntity, ClusterPlacementSetting, ClusterPlacementUpdateCommand,
    VirtualLampConfigUpdateCommand,
};
use std::io::Write;
use std::sync::Arc;

use dali2rust_bus::{BusFrame, BusId, BusPublisher};

use crate::bus_codec::SOURCE_ID_UNSPECIFIED;
use crate::confirmation_bridge::PendingConfirmationSlots;
use crate::http::dispatcher::{publish_batch_and_wait_for_success, CorrelationIdAllocator};
use crate::http::ha_device::{ha_device_placement, parse_ha_device};
use crate::http::handlers::resource_surface::{declare_handler_shell, declare_read_handler};
use crate::http::types::HttpResponse;
use crate::http::virtual_lamp_state::{
    VirtualLampBindingApplyWatch, VirtualLampHttpState, VirtualLampPatchWatch,
};

use super::common::{
    check_body_keys, json_err, json_stream_dto, parse_adapter_id, parse_json_body, parse_resource_id_param,
    parse_typed_body, wait_apply_counter, APPLY_WATCH_BUDGET_MS, vl_cap_supports_color_mode, publish_and_await_apply, write_json_array_items,
    MAX_SHORT_ADDRESS,
    parse_metadata_name,
};
use crate::http::target_state_request::{TargetRequest, TargetStateBody};

const MAX_LAMP_ID: u16 = 63;
const ONE_APPLY: u32 = 1;

fn parse_lamp_id(params: &HashMap<String, String>) -> Result<u8, HttpResponse> {
    parse_resource_id_param(params, "lamp_id", MAX_LAMP_ID)
}

fn parse_adapter_and_lamp(
    adapter_count: u8,
    params: &HashMap<String, String>,
) -> Result<(u8, u8), HttpResponse> {
    let adapter_id = parse_adapter_id(adapter_count, params)?;
    let lamp_id = parse_lamp_id(params)?;
    Ok((adapter_id, lamp_id))
}

declare_read_handler! {
    VirtualLampsListHandler,
    state: VirtualLampHttpState,
    respond: |state: &Arc<dyn VirtualLampHttpState>, aid| {
        let state = Arc::clone(state);
        HttpResponse::json_stream(
            200,
            Box::new(move |w: &mut dyn Write| {
                write!(w, "{{\"adapter_id\":{},\"virtual_lamps\":[", aid)?;
                let ids = state.list_virtual_lamp_ids(aid);
                write_json_array_items(
                    w,
                    ids.into_iter().map(|lamp_id| state.virtual_lamp_dto(aid, lamp_id)),
                )?;
                w.write_all(b"]}")?;
                Ok(())
            }),
        )
    },
}

declare_read_handler! {
    VirtualLampGetHandler,
    state: VirtualLampHttpState,
    id: parse_lamp_id,
    respond: |state: &Arc<dyn VirtualLampHttpState>, aid, lid| {
        json_stream_dto(state.virtual_lamp_dto(aid, lid))
    },
}

declare_handler_shell! {
    VirtualLampPatchHandler {
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        correlation: Arc<CorrelationIdAllocator>,
        state: Arc<dyn VirtualLampHttpState>,
        apply_watch: Arc<dyn VirtualLampPatchWatch>,
        bus_id: BusId,
        timeout_ms: u64,
    }
}

impl VirtualLampPatchHandler {
    fn frame(&self, payload: impl Into<BusCommandPayload>) -> (u64, BusFrame) {
        let correlation_id = self.correlation.next_id();
        let cmd = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, None, payload);
        (correlation_id, BusFrame::command(cmd))
    }

    fn build_batch(&self, adapter_id: u8, lamp_id: u8, data: &VlPatchData) -> Vec<(u64, BusFrame)> {
        let metadata = (data.patch_mask != 0).then(|| VirtualLampConfigUpdateCommand {
            adapter_id,
            virtual_lamp_id: lamp_id,
            patch_mask: data.patch_mask,
            name: fixed_text_64(data.name.as_deref().unwrap_or("")),
            ha_entity_enabled: data.ha_flag.unwrap_or(false),
        });
        let placement = data.cluster_lamp.map(|on| ClusterPlacementUpdateCommand {
            adapter_id,
            entity: ClusterPlacementEntity::Lamp(lamp_id),
            setting: ClusterPlacementSetting::ClusterLamp,
            on,
        });
        let ha_device = data.ha_device.map(|on| ha_device_placement(adapter_id, ClusterPlacementEntity::Lamp(lamp_id), on));
        metadata
            .map(BusCommandPayload::from)
            .into_iter()
            .chain(placement.map(BusCommandPayload::from))
            .chain(ha_device.map(BusCommandPayload::from))
            .map(|payload| self.frame(payload))
            .collect()
    }
}

impl crate::http::handlers::common::MutatingHandler for VirtualLampPatchHandler {
    type Validated = (u8, u8, VlPatchData);
    type Executed = (u8, u8);

    fn expected_method(&self) -> &'static str {
        "PATCH"
    }

    fn validate(&self, params: &HashMap<String, String>, body: &[u8]) -> Result<(u8, u8, VlPatchData), HttpResponse> {
        let (aid, lid) = parse_adapter_and_lamp(self.state.adapter_count(), params)?;
        let value = parse_json_body(body)?;
        let object = value.as_object().ok_or_else(|| json_err(400, "invalid_json"))?;
        let data = parse_vl_patch_data(object)?;
        if data.patch_mask == 0 && data.cluster_lamp.is_none() && data.ha_device.is_none() {
            return Err(json_err(400, "empty_patch"));
        }
        Ok((aid, lid, data))
    }

    fn execute(&self, (aid, lid, data): (u8, u8, VlPatchData)) -> Result<(u8, u8), HttpResponse> {
        let before = self.apply_watch.virtual_lamp_metadata_applied_load();
        let batch = self.build_batch(aid, lid, &data);
        publish_batch_and_wait_for_success(&self.publisher, &self.slots, self.timeout_ms, batch)?;
        if data.patch_mask != 0 {
            let watch = Arc::clone(&self.apply_watch);
            let budget_ms = APPLY_WATCH_BUDGET_MS.min(self.timeout_ms);
            wait_apply_counter(move || watch.virtual_lamp_metadata_applied_load(), before, ONE_APPLY, budget_ms)?;
        }
        Ok((aid, lid))
    }

    fn respond(&self, (aid, lid): (u8, u8)) -> HttpResponse {
        json_stream_dto(self.state.virtual_lamp_dto(aid, lid))
    }
}

declare_handler_shell! {
    VirtualLampBindingPutHandler {
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        correlation: Arc<CorrelationIdAllocator>,
        state: Arc<dyn VirtualLampHttpState>,
        binding_watch: Arc<dyn VirtualLampBindingApplyWatch>,
        bus_id: BusId,
        timeout_ms: u64,
    }
}

impl crate::http::handlers::common::MutatingHandler for VirtualLampBindingPutHandler {
    type Validated = (u8, u8, u8);
    type Executed = (u8, u8, u8);

    fn expected_method(&self) -> &'static str {
        "PUT"
    }

    fn validate(
        &self,
        params: &HashMap<String, String>,
        body: &[u8],
    ) -> Result<(u8, u8, u8), HttpResponse> {
        let (aid, lid) = parse_adapter_and_lamp(self.state.adapter_count(), params)?;
        let v: serde_json::Value =
            serde_json::from_slice(body).map_err(|_| json_err(400, "invalid_json"))?;
        let obj = v.as_object().ok_or_else(|| json_err(400, "invalid_json"))?;

        let Some(sa_val) = obj.get("physical_short_address").filter(|_| obj.len() == 1) else {
            return Err(json_err(400, "unknown_field"));
        };
        let sa_u = sa_val
            .as_u64()
            .ok_or_else(|| json_err(422, "invalid_value"))?;

        if sa_u > u64::from(MAX_SHORT_ADDRESS) {
            return Err(json_err(422, "invalid_value"));
        }
        let short = sa_u as u8;

        if self.state.physical_short_on_other_adapter(aid, short) {
            return Err(json_err(409, "conflict"));
        }

        Ok((aid, lid, short))
    }

    fn execute(&self, args: (u8, u8, u8)) -> Result<(u8, u8, u8), HttpResponse> {
        let (aid, lid, short) = args;
        let prior = self.state.virtual_lamp_dto(aid, lid);
        let correlation_id = self.correlation.next_id();

        let cmd = if prior.binding.is_some() {
            dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::VirtualLampRebindCommand { adapter_id: aid, virtual_lamp_id: lid, physical_short_address: short })
        } else {
            dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::VirtualLampBindCommand { adapter_id: aid, virtual_lamp_id: lid, physical_short_address: short })
        };

        let frame = BusFrame::command(cmd);

        let watch = Arc::clone(&self.binding_watch);
        publish_and_await_apply(
            &self.publisher,
            &self.slots,
            correlation_id,
            self.timeout_ms,
            frame,
            move || watch.virtual_lamp_binding_applied_load(),
        )?;
        Ok((aid, lid, short))
    }

    fn respond(&self, args: (u8, u8, u8)) -> HttpResponse {
        let (aid, lid, short) = args;
        let dto = self.state.virtual_lamp_dto(aid, lid);
        if dto.binding.as_ref().map(|b| b.physical_short_address) != Some(short) {
            return json_err(422, "invalid_value");
        }
        json_stream_dto(dto)
    }
}

declare_handler_shell! {
    VirtualLampBindingDeleteHandler {
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        correlation: Arc<CorrelationIdAllocator>,
        state: Arc<dyn VirtualLampHttpState>,
        binding_watch: Arc<dyn VirtualLampBindingApplyWatch>,
        bus_id: BusId,
        timeout_ms: u64,
    }
}

impl crate::http::handlers::common::MutatingHandler for VirtualLampBindingDeleteHandler {
    type Validated = (u8, u8);
    type Executed = (u8, u8);

    fn expected_method(&self) -> &'static str {
        "DELETE"
    }

    fn validate(
        &self,
        params: &HashMap<String, String>,
        _body: &[u8],
    ) -> Result<(u8, u8), HttpResponse> {
        parse_adapter_and_lamp(self.state.adapter_count(), params)
    }

    fn execute(&self, args: (u8, u8)) -> Result<(u8, u8), HttpResponse> {
        let (aid, lid) = args;
        let correlation_id = self.correlation.next_id();
        let cmd = dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(dali2rust_contracts::msg::Origin::Api), dali2rust_contracts::msg::VirtualLampUnbindCommand { adapter_id: aid, virtual_lamp_id: lid });
        let frame = BusFrame::command(cmd);

        let watch = Arc::clone(&self.binding_watch);
        publish_and_await_apply(
            &self.publisher,
            &self.slots,
            correlation_id,
            self.timeout_ms,
            frame,
            move || watch.virtual_lamp_binding_applied_load(),
        )?;
        Ok((aid, lid))
    }

    fn respond(&self, args: (u8, u8)) -> HttpResponse {
        let (aid, lid) = args;
        let dto = self.state.virtual_lamp_dto(aid, lid);
        json_stream_dto(dto)
    }
}

declare_handler_shell! {
    VirtualLampDeleteHandler {
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        correlation: Arc<CorrelationIdAllocator>,
        state: Arc<dyn VirtualLampHttpState>,
        patch_watch: Arc<dyn VirtualLampPatchWatch>,
        bus_id: BusId,
        timeout_ms: u64,
    }
}

impl crate::http::handlers::common::MutatingHandler for VirtualLampDeleteHandler {
    type Validated = (u8, u8);
    type Executed = ();

    fn expected_method(&self) -> &'static str {
        "DELETE"
    }

    fn validate(
        &self,
        params: &HashMap<String, String>,
        _body: &[u8],
    ) -> Result<(u8, u8), HttpResponse> {
        parse_adapter_and_lamp(self.state.adapter_count(), params)
    }

    fn execute(&self, args: (u8, u8)) -> Result<(), HttpResponse> {
        let (aid, lid) = args;
        let correlation_id = self.correlation.next_id();
        let cmd = dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            correlation_id,
            self.bus_id.0,
            Some(dali2rust_contracts::msg::Origin::Api),
            dali2rust_contracts::msg::VirtualLampDeleteCommand {
                adapter_id: aid,
                virtual_lamp_id: lid,
            },
        );
        let watch = Arc::clone(&self.patch_watch);
        publish_and_await_apply(
            &self.publisher,
            &self.slots,
            correlation_id,
            self.timeout_ms,
            BusFrame::command(cmd),
            move || watch.virtual_lamp_metadata_applied_load(),
        )?;
        Ok(())
    }

    fn respond(&self, _args: ()) -> HttpResponse {
        HttpResponse::no_content()
    }
}

declare_handler_shell! {
    VirtualLampTargetStateHandler {
        publisher: BusPublisher,
        slots: Arc<PendingConfirmationSlots>,
        correlation: Arc<CorrelationIdAllocator>,
        state: Arc<dyn VirtualLampHttpState>,
        bus_id: BusId,
        timeout_ms: u64,
    }
}

impl crate::http::handlers::common::MutatingHandler for VirtualLampTargetStateHandler {
    type Validated = (u8, u8, TargetRequest);
    type Executed = (u8, u8);

    fn expected_method(&self) -> &'static str {
        "PUT"
    }

    fn validate(
        &self,
        params: &HashMap<String, String>,
        body: &[u8],
    ) -> Result<(u8, u8, TargetRequest), HttpResponse> {
        let (aid, lid) = parse_adapter_and_lamp(self.state.adapter_count(), params)?;
        let vl = self.state.virtual_lamp_dto(aid, lid);

        let request = parse_typed_body::<TargetStateBody>(body)?;
        let target = crate::http::target_state_request::parse_target_request(&request, |cm| {
            vl_cap_supports_color_mode(&vl, cm)
        })?;

        if vl.binding.is_none() {
            return Err(HttpResponse::json(
                200,
                serde_json::to_vec(&vl).unwrap_or_else(|_| b"{}".to_vec()),
            ));
        }
        Ok((aid, lid, target))
    }

    fn execute(&self, args: (u8, u8, TargetRequest)) -> Result<(u8, u8), HttpResponse> {
        let (aid, lid, target) = args;
        let correlation_id = self.correlation.next_id();
        let cmd = dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(dali2rust_contracts::msg::Origin::Api), target.for_virtual_lamp(aid, lid));
        let frame = BusFrame::command(cmd);

        crate::http::dispatcher::dispatch_and_wait_for_success(
            &self.publisher,
            &self.slots,
            correlation_id,
            self.timeout_ms,
            frame,
        )?;
        Ok((aid, lid))
    }

    fn respond(&self, args: (u8, u8)) -> HttpResponse {
        let (aid, lid) = args;
        let dto = self.state.virtual_lamp_dto(aid, lid);
        json_stream_dto(dto)
    }
}

fn validate_vl_patch_keys(obj: &serde_json::Map<String, serde_json::Value>) -> Result<(), HttpResponse> {
    const RO: &[&str] = &[
        "adapter_id",
        "virtual_lamp_id",
        "state",
        "capabilities",
        "device_type_effective",
        "device_type_source",
        "color_mode_effective",
        "color_mode_source",
        "binding",
        "color_temperature_range",
    ];
    check_body_keys(obj, &["name", "ha_entity_enabled", "cluster_lamp", "ha_device"], RO)
}

fn parse_vl_patch_data(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Result<VlPatchData, HttpResponse> {
    validate_vl_patch_keys(obj)?;
    let mut data = VlPatchData {
        patch_mask: 0,
        name: None,
        ha_flag: None,
        cluster_lamp: None,
        ha_device: None,
    };

    if let Some(val) = obj.get("name") {
        data.name = Some(parse_metadata_name(val)?);
        data.patch_mask |= VirtualLampConfigUpdateCommand::PATCH_NAME;
    }
    if let Some(val) = obj.get("ha_entity_enabled") {
        data.patch_mask |= VirtualLampConfigUpdateCommand::PATCH_HA_ENTITY_ENABLED;
        data.ha_flag = Some(
            val.as_bool()
                .ok_or_else(|| json_err(422, "invalid_value"))?,
        );
    }
    if let Some(val) = obj.get("cluster_lamp") {
        data.cluster_lamp = Some(val.as_bool().ok_or_else(|| json_err(422, "invalid_value"))?);
    }
    if let Some(val) = obj.get("ha_device") {
        data.ha_device = Some(parse_ha_device(val)?);
    }
    Ok(data)
}

pub struct VlPatchData {
    patch_mask: u8,
    name: Option<String>,
    ha_flag: Option<bool>,
    cluster_lamp: Option<bool>,
    ha_device: Option<bool>,
}

