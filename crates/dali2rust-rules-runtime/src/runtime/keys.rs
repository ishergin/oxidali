use dali2rust_contracts::msg::KeyAddress;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::KeyAction;
use dali2rust_rules_model::{key_rules, reserved_name, InputRef, KeyOrigin, Rule};

pub(crate) fn rules_of(actions: &[(KeyAddress, KeyAction)], adapters: &[u8], clock_is_set: bool) -> Vec<Rule> {
    actions.iter().flat_map(|(key, action)| rules_of_a_key(key, action, adapters, clock_is_set)).collect()
}

fn rules_of_a_key(address: &KeyAddress, action: &KeyAction, adapters: &[u8], clock_is_set: bool) -> Vec<Rule> {
    let Some(event) = ButtonEvent::from_info(u16::from(address.gesture)) else {
        return Vec::new();
    };
    let key = InputRef {
        adapter_id: address.registry_adapter_id,
        device_short_address: address.short_address,
        instance_number: address.instance_number,
    };
    key_rules(&KeyOrigin { key, event, name: &reserved_name(key, event), adapters, clock_is_set }, action)
}
