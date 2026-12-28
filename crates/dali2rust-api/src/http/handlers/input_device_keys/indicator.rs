use dali2rust_contracts::msg::{KeyAddress, KeyIndicatorCommitCommand, KeyIndicatorShows};
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::save::KeyPlan;
use dali2rust_domain::key_actions::{KeyAction, KeyGesture};
use dali2rust_views::http::input_device_state::{InputDeviceDto, InstanceDto};
use dali2rust_views::http::key_indicators::{
    parse_key_indicator, KeyIndicatorSave, KEY_INDICATOR_READ_ONLY, KEY_INDICATOR_WRITABLE,
};

use super::{invalid, no_place, publish_series_and_wait_for_success, Answer, HttpResponse, InputDeviceKeysHandler, PathParams};
use crate::http::handlers::common::{json_err, json_err_with_message, json_stream_dto, parse_body_object};

impl InputDeviceKeysHandler {
    #[inline(never)]
    pub(super) fn put_indicator(&self, device: &InputDeviceDto, params: &PathParams, body: &[u8]) -> Answer {
        let instance = push_button_of(device, params)?;
        let body = parse_body_object(body, &KEY_INDICATOR_WRITABLE, &KEY_INDICATOR_READ_ONLY)?;
        let save = parse_key_indicator(&body).map_err(invalid)?;
        if device.redundancy_peer {
            return Err(json_err_with_message(409, "conflict", "redundancy_peer"));
        }
        let key = KeyAddress {
            registry_adapter_id: device.summary.adapter_id,
            short_address: device.summary.short_address,
            instance_number: instance.instance_number,
            gesture: save.gesture.code(),
        };
        let plan = save.shows.map(|shows| self.plan_to_show(device, instance, (&key, save.gesture), shows)).transpose()?;
        self.save_indicator(key, save, &plan.unwrap_or_default())
    }

    fn save_indicator(&self, key: KeyAddress, save: KeyIndicatorSave, plan: &KeyPlan) -> Answer {
        let corr = self.bus.correlation.next_id();
        let commit = KeyIndicatorCommitCommand { key, shows: save.shows, awaits_the_button: plan.needs_the_button() };
        let frames = vec![self.frame(corr, commit)];
        publish_series_and_wait_for_success(&self.bus.publisher, &self.bus.slots, self.bus.timeout_ms, corr, frames)
            .and_then(|()| self.written_or(corr, key, plan, || Ok(json_stream_dto(self.keys.indicator(&KeyPlace::from(&key))))))
            .inspect_err(|_| self.release(corr, &key))
    }

    fn plan_to_show(
        &self,
        device: &InputDeviceDto,
        instance: &InstanceDto,
        (key, gesture): (&KeyAddress, KeyGesture),
        shows: KeyIndicatorShows,
    ) -> Result<KeyPlan, HttpResponse> {
        if instance.feedback.probed && instance.feedback.opcode_map.is_none() {
            return Err(json_err(422, "feedback_not_supported"));
        }
        let now = self.keys.now(key, gesture);
        if now.button.is_none() && device.summary.product.is_some() {
            return Err(json_err_with_message(409, "conflict", "settings_not_read"));
        }
        if shows == KeyIndicatorShows::Light && !now.action.as_ref().is_some_and(KeyAction::drives_a_light) {
            return Err(json_err(422, "no_lamps_to_follow"));
        }
        let indicator = KeyIndicator::of(gesture, shows).ok_or_else(|| invalid("channel"))?;
        now.plan_to_show(&indicator).map_err(no_place)
    }
}

fn push_button_of<'a>(device: &'a InputDeviceDto, params: &PathParams) -> Result<&'a InstanceDto, HttpResponse> {
    let number = params.get("instance_number").and_then(|text| text.parse::<u8>().ok());
    let number = number.ok_or_else(|| json_err(400, "invalid_resource_id"))?;
    let instance = device.instances.iter().find(|instance| instance.instance_number == number);
    let instance = instance.ok_or_else(|| json_err(404, "instance_not_found"))?;
    if instance.instance_type != Some(instance_type::PUSH_BUTTON) {
        return Err(json_err(404, "not_a_key"));
    }
    Ok(instance)
}
