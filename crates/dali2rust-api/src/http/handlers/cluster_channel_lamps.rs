use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_bus::{BusFrame, BusId, BusPublisher};
use dali2rust_contracts::msg::{
    fixed_text_32, ClusterBirthMark, ClusterLampsExecuteCommand, ClusterLampsRequest, ClusterRecordKind,
    ClusterRecordRef, OperationBeginCommand, OperationKey, OperationType, Origin, LAMP_NOT_SHARED,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    ClusterLampsApplyReadPort, ClusterPartView, ClusterRecordConflict, OperationReadPort, CLUSTER_LAMPS_ENTRIES,
    CLUSTER_LAMP_ADAPTER, MAX_ADAPTERS, VIRTUAL_LAMP_COUNT,
};
use serde_json::Value;

use dali2rust_domain::cluster_relay::{RelayExpect, RelayLamps, RelayMethod, RELAY_LAMPS_CHANNELS};
use dali2rust_domain::registry::CLUSTER_NODE_COUNT;

use dali2rust_views::http::cluster_info_state::{record_ref, ClusterInfoHttpState};
use dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState;
use crate::http::dispatcher::CorrelationIdAllocator;
use crate::http::handler::ApiHandler;
use dali2rust_views::http::types::HttpResponse;

use super::cluster_relay::{relayed, request_key, wire_path, ClusterRelayDeps, RelayRequest};
use super::common::{
    accepted_operation_response, check_body_keys, json_err, parse_body_object, parse_resource_id_param, serialize_or_log,
};
use super::operation_dispatch::publish_begin_then_operation_series;

type JsonObject = serde_json::Map<String, Value>;
type Answer<T> = Result<T, HttpResponse>;

const BODY_KEYS: &[&str] = &["channels"];
const CHANNEL_KEYS: &[&str] = &["number", "birth_mark", "virtual_lamps"];
const MARK_KEYS: &[&str] = &["generation", "nonce"];
pub const CLUSTER_LAMPS_IN_PROGRESS: &str = "cluster_lamps_in_progress";
pub const GROUP_APPLY_IN_PROGRESS: &str = "group_apply_in_progress";
pub const CLUSTER_LAMPS_KEY_PREFIX: &str = "cl-lamps";
pub const CHANNEL_LAMPS_PATH: &str = "/api/v1/cluster/channel-lamps";
const NODE_PARAM: &str = "node";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelLamps {
    pub record: ClusterRecordRef,
    pub lamps: u64,
}

pub struct ClusterChannelLampsDeps {
    pub publisher: BusPublisher,
    pub bus_id: BusId,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub lamps: Arc<dyn ClusterLampsApplyReadPort>,
    pub operations: Arc<dyn OperationReadPort>,
    pub cluster_lamps: Arc<dyn ClusterLampsHttpState>,
    pub cluster: Arc<dyn ClusterInfoHttpState>,
}

fn invalid() -> HttpResponse {
    json_err(422, "invalid_value")
}

pub(crate) fn conflict(message: &str, subject: Value) -> HttpResponse {
    let mut body = serde_json::json!({ "error": "conflict", "message": message });
    if let (Value::Object(body), Value::Object(subject)) = (&mut body, subject) {
        body.extend(subject);
    }
    HttpResponse::json(409, serialize_or_log(&body))
}

#[must_use]
pub fn lamps_in_progress() -> HttpResponse {
    conflict(CLUSTER_LAMPS_IN_PROGRESS, Value::Null)
}

pub(crate) fn refuse_a_switch(cluster: &dyn ClusterInfoHttpState, record: ClusterRecordRef) -> Answer<()> {
    let is_switch = cluster.switch(record.number).is_some_and(|held| held.record == record);
    let refusal = || conflict(ClusterRecordConflict::ChannelIsASwitch.message(), serde_json::json!({ "channel": record.number }));
    if is_switch { Err(refusal()) } else { Ok(()) }
}

fn uint<T: TryFrom<u64>>(obj: &JsonObject, key: &str) -> Answer<T> {
    obj.get(key).and_then(Value::as_u64).and_then(|n| T::try_from(n).ok()).ok_or_else(invalid)
}

fn lamp_mask(value: Option<&Value>) -> Answer<u64> {
    let lamps = value.and_then(Value::as_array).ok_or_else(invalid)?;
    lamps.iter().try_fold(0_u64, |mask, lamp| {
        let lamp = lamp.as_u64().filter(|lamp| *lamp < u64::from(VIRTUAL_LAMP_COUNT)).ok_or_else(invalid)?;
        Ok(mask | 1 << lamp)
    })
}

fn channel(value: &Value) -> Answer<ChannelLamps> {
    let obj = value.as_object().ok_or_else(invalid)?;
    check_body_keys(obj, CHANNEL_KEYS, &[])?;
    let mark = obj.get("birth_mark").and_then(Value::as_object).ok_or_else(invalid)?;
    check_body_keys(mark, MARK_KEYS, &[])?;
    let mark = ClusterBirthMark { generation: uint(mark, "generation")?, nonce: uint(mark, "nonce")? };
    let record = ClusterRecordRef { number: uint(obj, "number")?, mark };
    Ok(ChannelLamps { record, lamps: lamp_mask(obj.get("virtual_lamps"))? })
}

pub fn parse_channel_lamps(body: &[u8]) -> Answer<Vec<ChannelLamps>> {
    let obj = parse_body_object(body, BODY_KEYS, &[])?;
    let channels = obj.get("channels").and_then(Value::as_array).ok_or_else(invalid)?;
    let parsed = channels.iter().map(channel).collect::<Answer<Vec<_>>>()?;
    let mut numbers = parsed.iter().map(|channel| channel.record.number).collect::<Vec<_>>();
    numbers.sort_unstable();
    numbers.dedup();
    if parsed.is_empty() || numbers.len() != parsed.len() {
        return Err(invalid());
    }
    Ok(parsed)
}

impl ClusterChannelLampsDeps {
    fn held(&self, adapter: u8, number: u8) -> Option<ClusterPartView> {
        let kind = ClusterRecordKind::Channel;
        let keys = self.lamps.cluster_part_keys(kind);
        let mut views = keys.iter().filter_map(|(at, local)| self.lamps.cluster_part(kind, at, local));
        views.find(|view| view.adapter == adapter && view.record.number == number)
    }

    fn request(&self, channel: &ChannelLamps) -> Answer<ClusterLampsRequest> {
        refuse_a_switch(&*self.cluster, channel.record)?;
        let (adapter, number) = (CLUSTER_LAMP_ADAPTER, channel.record.number);
        let request = ClusterLampsRequest { adapter, record: channel.record, lamps: channel.lamps, release: channel.lamps == 0 };
        match self.held(adapter, number) {
            Some(view) if view.record != channel.record => {
                Err(conflict(ClusterRecordConflict::RecordNotLive.message(), serde_json::json!({ "channel": number })))
            }
            Some(view) if !view.lamps.taken && channel.lamps == 0 => {
                let subject = serde_json::json!({ "channel": number, "adapter_id": adapter, "group_id": view.local });
                Err(conflict(ClusterRecordConflict::PartEmpty.message(), subject))
            }
            None if channel.lamps == 0 => {
                Err(conflict(ClusterRecordConflict::PartEmpty.message(), serde_json::json!({ "channel": number })))
            }
            _ => Ok(request),
        }
    }

    fn check_lamps(&self, requests: &[ClusterLampsRequest]) -> Answer<()> {
        let adapter = CLUSTER_LAMP_ADAPTER;
        let asked = requests.iter().fold(0_u64, |mask, request| mask | request.lamps);
        let unbound = asked & !self.lamps.bound_lamps(adapter);
        if unbound != 0 {
            let subject = serde_json::json!({ "adapter_id": adapter, "virtual_lamp_id": unbound.trailing_zeros() });
            return Err(conflict(ClusterRecordConflict::LampUnbound.message(), subject));
        }
        let channel_groups = self.lamps.group_occupancy(adapter).map_or(0, |map| map.parts);
        let pending = self.lamps.unapplied_groups(adapter) & !channel_groups;
        if pending != 0 && requests.iter().any(|request| !request.release) {
            let subject = serde_json::json!({ "adapter_id": adapter, "group_id": pending.trailing_zeros() });
            return Err(conflict(ClusterRecordConflict::EditsPending.message(), subject));
        }
        Ok(())
    }

    fn check_running(&self) -> Answer<()> {
        let active = |kind| (0..MAX_ADAPTERS).any(|adapter| self.operations.has_active_operation(kind, adapter));
        if active(OperationType::ClusterLamps) {
            return Err(lamps_in_progress());
        }
        if self.operations.has_active_operation(OperationType::GroupApply, CLUSTER_LAMP_ADAPTER) {
            return Err(conflict(GROUP_APPLY_IN_PROGRESS, Value::Null));
        }
        Ok(())
    }

    fn own_members(&self, record: ClusterRecordRef) -> u64 {
        let view = self.held(CLUSTER_LAMP_ADAPTER, record.number).filter(|view| view.record == record);
        view.map_or(0, |view| view.lamps.desired)
    }

    fn refuse_not_shared(&self, node: u8, channels: &[ChannelLamps], members: impl Fn(ClusterRecordRef) -> u64) -> Answer<()> {
        let added = channels.iter().fold(0_u64, |mask, channel| mask | channel.lamps & !members(channel.record));
        let named = (0..VIRTUAL_LAMP_COUNT).filter(|lamp| added & 1 << lamp != 0);
        let mut refused = named.filter(|lamp| self.cluster_lamps.lamp(node, *lamp).is_some_and(|dto| !dto.shared));
        refused.next().map_or(Ok(()), |lamp| Err(conflict(LAMP_NOT_SHARED, serde_json::json!({ "virtual_lamp_id": lamp }))))
    }

    pub fn apply(&self, channels: &[ChannelLamps]) -> HttpResponse {
        let launched = channels.iter().map(|channel| self.request(channel)).collect::<Answer<Vec<_>>>().and_then(|requests| {
            self.check_lamps(&requests)?;
            self.launch(&requests)
        });
        launched.unwrap_or_else(|refusal| refusal)
    }

    pub fn release(&self, view: &ClusterPartView) -> HttpResponse {
        let request = ClusterLampsRequest { adapter: view.adapter, record: view.record, lamps: 0, release: true };
        self.launch(&[request]).unwrap_or_else(|refusal| refusal)
    }

    fn launch(&self, requests: &[ClusterLampsRequest]) -> Answer<HttpResponse> {
        self.check_running()?;
        let entries = u8::try_from(requests.len()).ok().filter(|_| requests.len() <= CLUSTER_LAMPS_ENTRIES);
        let entries = entries.ok_or_else(|| json_err(413, "payload_too_large"))?;
        let workflow = self.correlation.next_id();
        let adapter = requests.first().map_or(CLUSTER_LAMP_ADAPTER, |request| request.adapter);
        let key = format!("{CLUSTER_LAMPS_KEY_PREFIX}-{adapter}-{workflow}");
        let frames = (0..entries).zip(requests).map(|(index, request)| {
            let command = ClusterLampsExecuteCommand { operation_key: fixed_text_32(&key), index, entries, request: *request };
            let envelope =
                dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, workflow, self.bus_id.0, Some(Origin::Api), command);
            BusFrame::command(envelope)
        });
        let begin = OperationBeginCommand::with_defaults(&OperationKey::whole(&key), OperationType::ClusterLamps);
        publish_begin_then_operation_series(&self.publisher, self.bus_id, workflow, begin, frames.collect())?;
        Ok(accepted_operation_response(key, OperationType::ClusterLamps))
    }
}

pub struct ClusterChannelLampsHandler {
    deps: Arc<ClusterChannelLampsDeps>,
}

impl ClusterChannelLampsHandler {
    pub const fn new(deps: Arc<ClusterChannelLampsDeps>) -> Self {
        Self { deps }
    }
}

impl ApiHandler for ClusterChannelLampsHandler {
    fn handle_request(&self, method: &str, _path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        if method != "PUT" {
            return HttpResponse::method_not_allowed();
        }
        let own = self.deps.cluster_lamps.own_node();
        let checked = parse_channel_lamps(body).and_then(|channels| {
            if relayed(params) {
                self.deps.refuse_not_shared(own, &channels, |record| self.deps.own_members(record))?;
            }
            Ok(channels)
        });
        match checked {
            Ok(channels) => self.deps.apply(&channels),
            Err(refusal) => refusal,
        }
    }
}

fn neighbour_members(cluster: &dyn ClusterInfoHttpState, node: u8, record: ClusterRecordRef) -> u64 {
    let kind = ClusterRecordKind::Channel;
    let parts = cluster.part_keys(node, kind).iter().filter_map(|(adapter, local)| cluster.part(node, kind, adapter, local));
    let held = parts.filter(|part| part.adapter == CLUSTER_LAMP_ADAPTER && record_ref(part.record) == record);
    held.fold(0, |mask, part| mask | part.lamps.0.desired)
}

pub struct ClusterNodeChannelLampsHandler {
    relay: Arc<ClusterRelayDeps>,
    cluster: Arc<dyn ClusterInfoHttpState>,
    own: ClusterChannelLampsHandler,
}

impl ClusterNodeChannelLampsHandler {
    pub fn new(relay: Arc<ClusterRelayDeps>, cluster: Arc<dyn ClusterInfoHttpState>, own: ClusterChannelLampsHandler) -> Self {
        Self { relay, cluster, own }
    }

    fn relayed(&self, node: u8, body: &[u8]) -> Answer<HttpResponse> {
        let channels = parse_channel_lamps(body)?;
        let mut expected = [None; RELAY_LAMPS_CHANNELS];
        if channels.len() > RELAY_LAMPS_CHANNELS {
            return Err(json_err(413, "payload_too_large"));
        }
        self.own.deps.refuse_not_shared(node, &channels, |record| neighbour_members(self.cluster.as_ref(), node, record))?;
        for (slot, channel) in expected.iter_mut().zip(&channels) {
            *slot = Some(RelayLamps { record: channel.record, lamps: channel.lamps });
        }
        let path = wire_path(CHANNEL_LAMPS_PATH);
        let (method, expect) = (RelayMethod::Put, RelayExpect::Lamps { channels: expected });
        let key = request_key(node, method, &path, body);
        Ok(self.relay.relay(&RelayRequest { node, method, path: &path, body, key, expect, nonce: None }))
    }
}

impl ApiHandler for ClusterNodeChannelLampsHandler {
    fn handle_request(&self, method: &str, path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        if method != "PUT" {
            return HttpResponse::method_not_allowed();
        }
        let node = match parse_resource_id_param(params, NODE_PARAM, u16::from(CLUSTER_NODE_COUNT) - 1) {
            Ok(node) => node,
            Err(refusal) => return refusal,
        };
        if node == self.cluster.own_number() {
            return self.own.handle_request(method, path, body, params);
        }
        self.relayed(node, body).unwrap_or_else(|refusal| refusal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(value: Value) -> Option<Vec<ChannelLamps>> {
        parse_channel_lamps(value.to_string().as_bytes()).ok()
    }

    fn body(channels: Value) -> Value {
        serde_json::json!({ "channels": channels })
    }

    #[test]
    fn a_channel_takes_its_record_and_lamp_set_from_its_own_keys() {
        let channel = serde_json::json!({ "number": 40, "birth_mark": { "generation": 3, "nonce": 7 }, "virtual_lamps": [1, 63] });
        let record = ClusterRecordRef { number: 40, mark: ClusterBirthMark { generation: 3, nonce: 7 } };
        assert_eq!(parsed(body(serde_json::json!([channel]))), Some(vec![ChannelLamps { record, lamps: 1 << 1 | 1 << 63 }]));
    }

    #[test]
    fn a_malformed_or_repeated_channel_refuses_the_batch() {
        let mark = serde_json::json!({ "generation": 3, "nonce": 7 });
        let one = serde_json::json!({ "number": 40, "birth_mark": mark, "virtual_lamps": [] });
        let refused = [
            body(serde_json::json!([])),
            body(serde_json::json!([one, one])),
            body(serde_json::json!([{ "number": 40, "birth_mark": mark, "virtual_lamps": [64] }])),
            body(serde_json::json!([{ "number": 40, "birth_mark": mark }])),
            body(serde_json::json!([{ "number": 40, "birth_mark": mark, "virtual_lamps": [], "group": 3 }])),
            body(serde_json::json!([{ "number": 256, "birth_mark": mark, "virtual_lamps": [] }])),
            body(serde_json::json!([{ "number": 40, "birth_mark": { "generation": 3 }, "virtual_lamps": [] }])),
            serde_json::json!({ "channels": [one], "adapter": 0 }),
        ];
        refused.into_iter().for_each(|value| assert_eq!(parsed(value.clone()), None, "{value}"));
    }
}
