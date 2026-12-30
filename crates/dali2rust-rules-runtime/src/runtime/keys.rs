use dali2rust_contracts::msg::KeyAddress;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::{KeyAction, KeyGesture};
use dali2rust_rules_model::{key_rules, reserved_name, InputRef, KeyOrigin, Rule, RuleSet};

use super::engine::{hears, EngineInput, IndicatorPlan, InputEventKind, KnobAction};
use super::funnel::button_kind;

pub(crate) fn rules_of<'a>(
    actions: impl Iterator<Item = &'a (KeyAddress, KeyAction)>,
    adapters: &[u8],
    clock_is_set: bool,
) -> Vec<Rule> {
    actions.flat_map(|(key, action)| rules_of_a_key(key, action, adapters, clock_is_set)).collect()
}

pub(crate) fn indicators_of(
    indicators: &[(KeyPlace, KeyIndicator)],
    actions: &[(KeyAddress, KeyAction)],
    adapters: &[u8],
) -> Vec<IndicatorPlan> {
    let action_at = |place: &KeyPlace, gesture: u8| {
        let mut actions = actions.iter().filter(|(key, _)| KeyPlace::from(key) == *place && key.gesture == gesture);
        actions.next().map(|(_, action)| action)
    };
    let plan = |(place, held): &(KeyPlace, KeyIndicator)| IndicatorPlan::of(place, held, action_at(place, held.gesture.code()), adapters);
    indicators.iter().filter_map(plan).collect()
}

pub(crate) fn knobs_of(actions: &[(KeyAddress, KeyAction)]) -> Vec<KnobAction> {
    actions.iter().filter_map(|(address, action)| KnobAction::of(address, action)).collect()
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeySource {
    pub key: InputRef,
    pub instance_groups: [Option<u8>; 3],
    pub own_node: Option<u8>,
}

#[must_use]
pub fn rules_started_by(set: &RuleSet, source: &KeySource, gesture: KeyGesture) -> Vec<String> {
    let kind = match gesture.button() {
        Some(event) => button_kind(event.code()),
        None => Some(InputEventKind::PositionChanged),
    };
    let Some(kind) = kind else { return Vec::new() };
    let input = EngineInput::InputEvent {
        adapter_id: source.key.adapter_id,
        short_address: Some(source.key.device_short_address),
        instance_number: Some(source.key.instance_number),
        instance_type: Some(gesture.instance_type()),
        instance_groups: source.instance_groups,
        kind,
        value: u16::from(gesture.code()),
    };
    let starts = |rule: &&Rule| rule.enabled && rule.triggers.iter().any(|trigger| hears(trigger, &input, source.own_node));
    set.rules.iter().filter(starts).map(|rule| rule.name.clone()).collect()
}
