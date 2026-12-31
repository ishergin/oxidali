use std::io::Write;
use std::sync::Arc;

use dali2rust_bus::{publish_required, BusChannel, BusFrame, HANDLER_PUBLISH_BACKOFF_MS, REQUIRED_PUBLISH_UNCAPPED};
use dali2rust_contracts::msg::{
    BusCommandPayload, CommandEnvelope, Dali103ButtonSettingsStageCommand, Dali103KeySaveCommand, ErrorCode,
    KeyActionCommitCommand, KeyActionReleaseCommand, KeyActionStageCommand, KeyAddress, KeyRoom, OperationBeginCommand, OperationKey, OperationType,
};
use dali2rust_domain::dali::db4b::record::RecordError;
use dali2rust_domain::dali::db4b::settings_chunks;
use dali2rust_domain::key_actions::save::{KeyPlan, NoPlan};
use dali2rust_domain::key_actions::standin::Standin;
use dali2rust_domain::key_actions::{action_bytes, action_chunks, KeyAction, KeyGesture};
use dali2rust_domain::rooms::does_nothing;
use dali2rust_domain::rooms::masters::is_a_master_id;
use dali2rust_views::http::input_device_state::{InputDeviceDto, InputDeviceHttpState};
use dali2rust_views::http::key_actions::{parse_key_save, write_keys, KeyActionsHttpState, KeySave, NoRoomAction, WithoutController};
use dali2rust_views::http::types::HttpResponse;
use serde_json::json;

use super::input_devices::{no_mode, InputDeviceBus};
use crate::http::dispatcher::publish_series_and_wait_for_success;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{
    accepted_operation_response, json_err, json_err_with_message, json_stream_dto, parse_adapter_id,
    parse_body_object, parse_resource_id_param, serialize_or_log, MAX_SHORT_ADDRESS,
};
use crate::http::handlers::operation_dispatch::publish_begin_then_operation_series;

mod indicator;

type PathParams = std::collections::HashMap<String, String>;
type Answer = Result<HttpResponse, HttpResponse>;

const WRITABLE: [&str; 6] = ["action", "room", "master", "replace", "node", "without_controller"];
const READ_ONLY: [&str; 5] = ["instance", "gesture", "events_ready", "rules", "rule_text"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputDeviceKeysRoute {
    List,
    Get,
    Put,
    Delete,
    PutIndicator,
}

pub struct InputDeviceKeysHandler {
    bus: InputDeviceBus,
    devices: Arc<dyn InputDeviceHttpState>,
    keys: Arc<dyn KeyActionsHttpState>,
    route: InputDeviceKeysRoute,
}

struct Planned {
    plan: KeyPlan,
    own_standin: bool,
    room: Option<KeyRoom>,
}

impl ApiHandler for InputDeviceKeysHandler {
    fn handle_request(&self, _method: &str, _path: &str, body: &[u8], params: &PathParams) -> HttpResponse {
        self.act(params, body).unwrap_or_else(|refusal| refusal)
    }
}

impl InputDeviceKeysHandler {
    pub fn new(
        bus: InputDeviceBus,
        devices: Arc<dyn InputDeviceHttpState>,
        keys: Arc<dyn KeyActionsHttpState>,
        route: InputDeviceKeysRoute,
    ) -> Self {
        Self { bus, devices, keys, route }
    }

    fn act(&self, params: &PathParams, body: &[u8]) -> Answer {
        let adapter_id = parse_adapter_id(self.devices.adapter_count(), params)?;
        let short_address = parse_resource_id_param(params, "short_address", u16::from(MAX_SHORT_ADDRESS))?;
        let device = self.devices.detail(adapter_id, short_address);
        let device = device.ok_or_else(|| json_err(404, "input_device_not_found"))?;
        if self.route == InputDeviceKeysRoute::List {
            let keys = Arc::clone(&self.keys);
            let write = move |out: &mut dyn Write| write_keys(keys.as_ref(), (adapter_id, short_address), out);
            return Ok(HttpResponse::json_stream(200, Box::new(write)));
        }
        if self.route == InputDeviceKeysRoute::PutIndicator {
            return self.put_indicator(&device, params, body);
        }
        let (key, gesture) = key_of(&device, params)?;
        match self.route {
            InputDeviceKeysRoute::Put => {
                let body = parse_body_object(body, &WRITABLE, &READ_ONLY)?;
                let save = parse_key_save(&body, gesture).map_err(|field| invalid(&field))?;
                let save = self.led_by_its_room(&key, gesture, save)?;
                self.save(&device, key, gesture, save)
            }
            InputDeviceKeysRoute::Delete => {
                self.save(&device, key, gesture, KeySave::NOTHING)
            }
            _ => self.shown(&key, gesture),
        }
    }

    fn shown(&self, key: &KeyAddress, gesture: KeyGesture) -> Answer {
        self.keys.key(key, gesture).map(json_stream_dto).ok_or_else(|| json_err(404, "instance_not_found"))
    }

    #[inline(never)]
    fn led_by_its_room(&self, key: &KeyAddress, gesture: KeyGesture, save: KeySave) -> Result<KeySave, HttpResponse> {
        if save.node.is_some_and(|node| node != self.keys.own_node()) {
            return Err(json_err_with_message(409, "conflict", "key_of_another_node"));
        }
        let Some(room) = save.room else { return Ok(save) };
        let now = self.keys.now(key, gesture);
        let kept = now.action.clone().filter(|_| now.acts_itself() && now.room == Some(room));
        let ordinary = || match self.keys.room_action(&room) {
            Err(NoRoomAction::NothingToDo) if now.room == Some(room) => Ok(does_nothing()),
            given => given.map_err(|none| no_action(none, room.room_id)),
        };
        let action = kept.map_or_else(ordinary, Ok)?;
        let told_back = |told: &KeyAction| *told == action || now.action.as_ref() == Some(told);
        if !save.action.as_ref().is_none_or(told_back) {
            return Err(invalid("action"));
        }
        if now.is_taken_from(&room) && !save.replace {
            return Err(self.taken(key, gesture));
        }
        Ok(KeySave { action: Some(action), ..save })
    }

    #[inline(never)]
    fn taken(&self, key: &KeyAddress, gesture: KeyGesture) -> HttpResponse {
        let held = self.keys.key(key, gesture);
        let body = json!({ "error": "conflict", "message": "key_taken", "key": held });
        HttpResponse::json(409, serialize_or_log(&body))
    }

    #[inline(never)]
    fn save(&self, device: &InputDeviceDto, key: KeyAddress, gesture: KeyGesture, save: KeySave) -> Answer {
        if device.redundancy_peer {
            return Err(json_err_with_message(409, "conflict", "redundancy_peer"));
        }
        let planned = self.plan(device, &key, gesture, &save)?;
        let corr = self.bus.correlation.next_id();
        self.carry_out(corr, key, gesture, save.action.as_ref(), &planned).inspect_err(|_| self.release(corr, &key))
    }

    fn carry_out(&self, corr: u64, key: KeyAddress, gesture: KeyGesture, action: Option<&KeyAction>, planned: &Planned) -> Answer {
        self.hold(corr, key, action, planned)?;
        self.written_or(corr, key, &planned.plan, || self.shown(&key, gesture))
    }

    fn written_or(&self, corr: u64, key: KeyAddress, plan: &KeyPlan, shown: impl FnOnce() -> Answer) -> Answer {
        if !plan.needs_the_button() {
            return shown();
        }
        let operation = format!("inp-key-{}-{}-{}", key.registry_adapter_id, key.short_address, key.instance_number);
        let operation = OperationKey::of(&operation, corr);
        let begin = OperationBeginCommand::wire_config_write(&operation);
        publish_begin_then_operation_series(&self.bus.publisher, self.bus.bus_id, corr, begin, self.write(corr, key, plan))?;
        Ok(accepted_operation_response(operation.as_str().to_owned(), OperationType::ConfigWrite))
    }

    #[inline(never)]
    fn plan(&self, device: &InputDeviceDto, key: &KeyAddress, gesture: KeyGesture, save: &KeySave) -> Result<Planned, HttpResponse> {
        let now = self.keys.now(key, gesture);
        if now.button.is_none() {
            if device.summary.product.is_some() {
                return Err(json_err_with_message(409, "conflict", "settings_not_read"));
            }
            if matches!(save.without_controller, WithoutController::Own(Some(_))) {
                return Err(invalid("without_controller"));
            }
        }
        let held = now.button.as_ref().and_then(|button| button.standin.clone());
        let stays_own = !now.standin_follows() || now.acts_itself();
        let follower = || save.action.as_ref().and_then(|action| self.keys.standin_of(key.registry_adapter_id, action));
        let standin: Option<Standin> = match &save.without_controller {
            WithoutController::Own(own) => own.clone(),
            WithoutController::AsItWas if stays_own => held,
            _ => follower(),
        };
        let standin = standin.filter(|_| now.button.is_some());
        let own_standin = now.button.is_some()
            && match save.without_controller {
                WithoutController::Own(_) => true,
                WithoutController::AsItWas => !now.standin_follows(),
                WithoutController::Same => false,
            };
        let plan = now.plan((key.instance_number, gesture), save.action.as_ref(), standin.as_ref()).map_err(no_place)?;
        Ok(Planned { plan, own_standin, room: save.room })
    }

    #[inline(never)]
    fn hold(&self, corr: u64, key: KeyAddress, action: Option<&KeyAction>, planned: &Planned) -> Result<(), HttpResponse> {
        let bytes = action.map(action_bytes).unwrap_or_default();
        let registry_adapter_id = key.registry_adapter_id;
        let stages = action_chunks(&bytes)
            .map(|(chunk_index, bytes)| self.frame(corr, KeyActionStageCommand { registry_adapter_id, chunk_index, bytes }));
        let total_len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
        let Planned { plan, own_standin, room } = *planned;
        let commit = KeyActionCommitCommand { key, total_len, awaits_the_button: plan.needs_the_button(), own_standin, room };
        let commit = self.frame(corr, commit);
        let frames = stages.chain(std::iter::once(commit)).collect();
        publish_series_and_wait_for_success(&self.bus.publisher, &self.bus.slots, self.bus.timeout_ms, corr, frames)
    }

    #[inline(never)]
    fn release(&self, corr: u64, key: &KeyAddress) {
        let release = KeyActionReleaseCommand { registry_adapter_id: key.registry_adapter_id };
        publish_required(
            &self.bus.publisher,
            BusChannel::Commands,
            self.frame(corr, release),
            &HANDLER_PUBLISH_BACKOFF_MS,
            REQUIRED_PUBLISH_UNCAPPED,
            "http-key-release",
        );
    }

    #[inline(never)]
    fn write(&self, corr: u64, key: KeyAddress, plan: &KeyPlan) -> Vec<BusFrame> {
        let registry_adapter_id = key.registry_adapter_id;
        let mut frames = Vec::new();
        if let Some(settings) = &plan.record {
            frames.extend(settings_chunks(settings).map(|(chunk_index, bytes)| {
                self.frame(corr, Dali103ButtonSettingsStageCommand { registry_adapter_id, chunk_index, bytes })
            }));
        }
        let save = Dali103KeySaveCommand {
            key,
            base_generation: plan.seen.map(|seen| seen.generation),
            application_controller: plan.seen.and_then(|seen| seen.application_controller),
            writes_the_record: plan.record.is_some(),
            opens: plan.opens,
        };
        frames.push(self.frame(corr, save));
        frames
    }

    fn frame<P>(&self, corr: u64, payload: P) -> BusFrame
    where
        BusCommandPayload: From<P>,
    {
        let origin = Some(dali2rust_contracts::msg::Origin::Api);
        let source = dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
        let envelope: CommandEnvelope =
            dali2rust_contracts::bus::command_envelope(source, corr, self.bus.bus_id.0, origin, payload);
        BusFrame::command(envelope)
    }
}

fn key_of(device: &InputDeviceDto, params: &PathParams) -> Result<(KeyAddress, KeyGesture), HttpResponse> {
    let invalid_path = || json_err(400, "invalid_resource_id");
    let instance_number = params.get("instance_number").and_then(|text| text.parse::<u8>().ok()).ok_or_else(invalid_path)?;
    let gesture = params.get("gesture").and_then(|name| KeyGesture::from_name(name)).ok_or_else(invalid_path)?;
    let mut instances = device.instances.iter();
    let instance = instances.find(|instance| instance.instance_number == instance_number);
    let instance = instance.ok_or_else(|| json_err(404, "instance_not_found"))?;
    if instance.instance_type != Some(gesture.instance_type()) {
        return Err(json_err(404, if gesture.is_a_turn() { "not_a_knob" } else { "not_a_key" }));
    }
    let (registry_adapter_id, short_address) = (device.summary.adapter_id, device.summary.short_address);
    Ok((KeyAddress { registry_adapter_id, short_address, instance_number, gesture: gesture.code() }, gesture))
}

fn no_action(none: NoRoomAction, led_by: u8) -> HttpResponse {
    match none {
        NoRoomAction::Unknown if is_a_master_id(led_by) => invalid("master.master_id"),
        NoRoomAction::Unknown => invalid("room.room_id"),
        NoRoomAction::NothingToDo => json_err(422, "room_has_no_light"),
        NoRoomAction::Unreadable => json_err(503, ErrorCode::StoreFailed.rest_name()),
    }
}

fn invalid(field: &str) -> HttpResponse {
    json_err_with_message(422, "invalid_value", field)
}

fn no_place(error: NoPlan) -> HttpResponse {
    match error {
        NoPlan::Mode(refused) => no_mode(refused),
        NoPlan::ButtonActsItself => json_err_with_message(409, "conflict", "button_acts_itself"),
        NoPlan::NoPush => json_err_with_message(409, "conflict", "knob_has_no_push"),
        NoPlan::Record(RecordError::Full) => json_err_with_message(422, "button_record_full", "without_controller"),
        _ => invalid("without_controller"),
    }
}
