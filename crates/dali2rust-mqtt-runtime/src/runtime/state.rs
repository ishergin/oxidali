use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use dali2rust_contracts::msg::{DaliInputEventObservedEvent, IdSet, InputEventKind, KeyIndicatorChangedEvent, LightSetpoint};
use dali2rust_domain::registry::{HaGroupView, HaPublishReadPort, HaSceneView, RuntimeStateGroup};
use dali2rust_domain::rooms::masters::number_of_a_master;
use dali2rust_views::ha::{
    group_state_json, input_event_state_payload, input_reading_state_payload, light_state_json, scene_select_state,
    switch_state, HaTopics,
};

use crate::runtime::discovery::{
    announce, entities_of_the_house, input_entities, input_view, of_a_master, shows_a_switch, Announced, Entity, EntityKey, Gate, NIGHT,
};
use crate::runtime::face::wake_face;
use crate::runtime::ha_out::HaOut;
use crate::runtime::moves::shown;
use crate::runtime::session::{Heard, PAYLOAD_OFFLINE, PAYLOAD_ONLINE};

#[inline(never)]
pub(super) fn publish_lamp_states(out: &mut HaOut<'_>, adapter_id: u8, short_addresses: IdSet) -> IdSet {
    wake_face(out);
    let mut refused = IdSet::EMPTY;
    for group in out.ports.read_port.runtime_states(adapter_id, short_addresses) {
        let is_refused = |lamp_id: &u8| !publish_lamp(out, adapter_id, *lamp_id, &group);
        if group.virtual_lamps.iter().filter(is_refused).count() > 0 {
            refused = refused.union(group.short_addresses);
        }
    }
    refused
}

fn publish_lamp(out: &mut HaOut<'_>, adapter_id: u8, lamp_id: u8, group: &RuntimeStateGroup) -> bool {
    let key = (adapter_id, Entity::Lamp(lamp_id));
    if !out.session.is_announced(key) {
        announce(out, adapter_id, Entity::Lamp(lamp_id), Gate::IfAnnounced);
        if !shown(out.session, key) {
            return true;
        }
    }
    let is_told = !out.session.is_announced(key)
        || publish_lamp_availability_if_changed(out, adapter_id, lamp_id, group.observation.reports_absence());
    is_told & publish_lamp_state(out, adapter_id, lamp_id, &group.setpoint, StateGate::IfMoved)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StateGate {
    IfMoved,
    Always,
}

pub(super) fn state_topic(topics: &HaTopics, (adapter_id, entity): EntityKey) -> String {
    match entity {
        Entity::Lamp(lamp_id) => topics.lamp_state_topic(adapter_id, lamp_id),
        Entity::Group(group_id) => topics.group_state_topic(adapter_id, group_id),
        Entity::SceneSelect => topics.scene_select_state_topic(adapter_id),
        Entity::Night => topics.night_state_topic(),
        Entity::MasterSwitch(number) => topics.master_switch_state_topic(number),
        Entity::Input(short_address, instance_number) => {
            topics.input_state_topic(adapter_id, short_address, instance_number)
        }
        Entity::KeySwitch(short_address, instance_number) => {
            topics.key_switch_state_topic(adapter_id, short_address, instance_number)
        }
    }
}

pub(in crate::runtime) fn state_digest(payload: &str, retain: bool) -> u64 {
    let mut hasher = DefaultHasher::new();
    payload.hash(&mut hasher);
    retain.hash(&mut hasher);
    hasher.finish()
}

fn publish_state(out: &mut HaOut<'_>, key: EntityKey, payload: &str, gate: StateGate) -> bool {
    let retain = out.settings.retain_state;
    let digest = state_digest(payload, retain);
    if retain && gate == StateGate::IfMoved && out.session.stated.get(&key) == Some(&digest) {
        return true;
    }
    let published = out.publish(&state_topic(out.topics, key), payload, retain);
    if published {
        out.session.note_stated(key, digest);
    } else {
        out.session.stated.remove(&key);
    }
    published
}

fn publish_lamp_state(out: &mut HaOut<'_>, adapter_id: u8, lamp_id: u8, setpoint: &LightSetpoint, gate: StateGate) -> bool {
    !setpoint.states_a_value() || publish_state(out, (adapter_id, Entity::Lamp(lamp_id)), &light_state_json(setpoint), gate)
}

fn publish_group_state(out: &mut HaOut<'_>, adapter_id: u8, group: &HaGroupView, gate: StateGate) -> bool {
    publish_state(out, (adapter_id, Entity::Group(group.group_id)), &group_state_json(&group.state), gate)
}

fn publish_select_state(out: &mut HaOut<'_>, adapter_id: u8, scenes: &[HaSceneView], gate: StateGate) -> bool {
    let active = out.ports.read_port.ha_active_scene(adapter_id);
    publish_state(out, (adapter_id, Entity::SceneSelect), &scene_select_state(active, scenes), gate)
}

#[inline(never)]
pub(super) fn republish_state(out: &mut HaOut<'_>, adapter_id: u8, entity: Entity, gate: StateGate) {
    if !shown(out.session, (adapter_id, entity)) {
        return;
    }
    match entity {
        Entity::Lamp(lamp_id) => republish_lamp_state(out, adapter_id, lamp_id, gate),
        Entity::Group(group_id) => republish_group_state(out, adapter_id, group_id, gate),
        Entity::SceneSelect => republish_select_state(out, adapter_id, gate),
        Entity::Night => owe_the_refused(out, |out| publish_night_state(out, gate)),
        Entity::MasterSwitch(number) => owe_the_refused(out, |out| publish_master_states(out, gate, |told| told == number)),
        Entity::Input(short_address, instance_number) => {
            republish_input_state(out, adapter_id, (short_address, instance_number), gate);
        }
        Entity::KeySwitch(short_address, instance_number) => {
            republish_key_switch(out, (adapter_id, short_address, instance_number), gate);
        }
    }
}

fn publish_night_state(out: &mut HaOut<'_>, gate: StateGate) -> bool {
    let report = out.ports.night.night();
    publish_state(out, NIGHT, switch_state(report.is_known.then_some(report.view.is_everywhere)), gate)
}

#[inline(never)]
fn publish_master_states(out: &mut HaOut<'_>, gate: StateGate, is_asked: impl Fn(u8) -> bool) -> bool {
    let mut are_told = true;
    for (id, is_lit) in out.ports.masters.lit_masters() {
        let number = number_of_a_master(id);
        if is_asked(number) && shown(out.session, of_a_master(number)) {
            are_told &= publish_state(out, of_a_master(number), switch_state(is_lit), gate);
        }
    }
    are_told
}

fn owe_the_refused(out: &mut HaOut<'_>, tell: impl FnOnce(&mut HaOut<'_>) -> bool) {
    if !tell(out) {
        out.session.switches.house.later();
    }
}

pub(super) fn follow_the_masters(out: &mut HaOut<'_>) {
    owe_the_refused(out, |out| publish_master_states(out, StateGate::IfMoved, |_| true));
}

#[inline(never)]
pub(super) fn follow_the_house(out: &mut HaOut<'_>) -> bool {
    let refused = entities_of_the_house().filter(|(house, entity)| announce(out, *house, *entity, Gate::IfChanged) == Announced::Refused).count();
    let is_the_night_told = !shown(out.session, NIGHT) || publish_night_state(out, StateGate::IfMoved);
    refused == 0 && is_the_night_told & publish_master_states(out, StateGate::IfMoved, |_| true)
}

fn republish_lamp_state(out: &mut HaOut<'_>, adapter_id: u8, lamp_id: u8, gate: StateGate) {
    if let Some(setpoint) = out.ports.read_port.ha_lamp_state(adapter_id, lamp_id) {
        publish_lamp_state(out, adapter_id, lamp_id, &setpoint, gate);
    }
}

fn republish_group_state(out: &mut HaOut<'_>, adapter_id: u8, group_id: u8, gate: StateGate) {
    if let Some(group) = out.ports.read_port.ha_group_view(adapter_id, group_id) {
        publish_group_state(out, adapter_id, &group, gate);
    }
}

fn republish_input_state(out: &mut HaOut<'_>, adapter_id: u8, (short_address, instance_number): (u8, u8), gate: StateGate) {
    let key = (adapter_id, Entity::Input(short_address, instance_number));
    let Some(payload) = input_reading(out, key) else {
        return;
    };
    publish_state(out, key, &payload, gate);
}

fn republish_key_switch(out: &mut HaOut<'_>, (adapter_id, short_address, instance_number): (u8, u8, u8), gate: StateGate) {
    let view = out.ports.read_port.ha_input_view(adapter_id, short_address);
    if view.and_then(|view| shows_a_switch(out.settings, &view, instance_number)) != Some(true) {
        return;
    }
    let Some(lit) = out.ports.key_lights.key_is_lit(adapter_id, short_address, instance_number) else {
        return;
    };
    let key = (adapter_id, Entity::KeySwitch(short_address, instance_number));
    if !publish_state(out, key, switch_state(Some(lit)), gate) {
        out.session.switches.owe(key);
    }
}

fn announce_or_owe(out: &mut HaOut<'_>, key @ (adapter_id, entity): EntityKey) {
    if announce(out, adapter_id, entity, Gate::IfChanged) == Announced::Refused {
        out.session.switches.owe(key);
    }
}

#[inline(never)]
pub(super) fn tell_the_keys_owed(out: &mut HaOut<'_>) {
    for (adapter_id, entity) in out.session.switches.keys.due() {
        announce_or_owe(out, (adapter_id, entity));
        republish_state(out, adapter_id, entity, StateGate::IfMoved);
    }
    out.session.switches.keys.go_on();
}

#[inline(never)]
pub(super) fn publish_key_switch(out: &mut HaOut<'_>, body: &KeyIndicatorChangedEvent) {
    let (adapter_id, entity) = (body.registry_adapter_id, Entity::KeySwitch(body.short_address, body.instance_number));
    if !shown(out.session, (adapter_id, entity)) {
        announce_or_owe(out, (adapter_id, entity));
    }
    republish_state(out, adapter_id, entity, StateGate::IfMoved);
}

#[inline(never)]
pub(super) fn follow_the_keys(out: &mut HaOut<'_>, adapter_id: u8, short_address: u8) {
    republish_input_configs(out, adapter_id, short_address);
    let view = out.ports.read_port.ha_input_view(adapter_id, short_address);
    let switches = view.iter().flat_map(input_entities).filter(|entity| matches!(entity, Entity::KeySwitch(..)));
    for entity in switches.collect::<Vec<_>>() {
        republish_state(out, adapter_id, entity, StateGate::IfMoved);
    }
}

fn input_reading(out: &HaOut<'_>, key: EntityKey) -> Option<String> {
    let (adapter_id, Entity::Input(short_address, instance_number)) = key else {
        return None;
    };
    let port: &dyn HaPublishReadPort = out.ports.read_port.as_ref();
    let view = port.ha_input_view(adapter_id, short_address)?;
    let instance_type = view.instances.iter().find(|i| i.instance_number == instance_number)?.instance_type?;
    let stored = port.ha_input_state(adapter_id, short_address, instance_number);
    let heard = out.session.heard.newer_than(key, stored);
    let value = heard.or(stored.map(|reading| reading.value))?;
    input_reading_state_payload(instance_type, value)
}

fn republish_select_state(out: &mut HaOut<'_>, adapter_id: u8, gate: StateGate) {
    let scenes = out.ports.read_port.ha_scene_views(adapter_id);
    if !scenes.is_empty() {
        publish_select_state(out, adapter_id, &scenes, gate);
    }
}

pub(super) fn publish_lamp_availability(out: &mut HaOut<'_>, adapter_id: u8, lamp_id: u8, unreachable: bool) -> bool {
    let topic = out.topics.lamp_availability_topic(adapter_id, lamp_id);
    let payload = if unreachable { PAYLOAD_OFFLINE } else { PAYLOAD_ONLINE };
    let published = out.publish(&topic, payload, true);
    if published {
        out.session.lamp_availability.insert((adapter_id, lamp_id), unreachable);
    } else {
        out.session.lamp_availability.remove(&(adapter_id, lamp_id));
    }
    published
}

fn publish_lamp_availability_if_changed(out: &mut HaOut<'_>, adapter_id: u8, lamp_id: u8, unreachable: bool) -> bool {
    let is_told = out.session.lamp_availability.get(&(adapter_id, lamp_id)) == Some(&unreachable);
    is_told || publish_lamp_availability(out, adapter_id, lamp_id, unreachable)
}

pub(super) fn clear_state(out: &mut HaOut<'_>, key: EntityKey) -> bool {
    out.session.stated.remove(&key);
    let topic = state_topic(out.topics, key);
    out.publish(&topic, "", true)
}

pub(super) fn clear_lamp_retained(out: &mut HaOut<'_>, adapter_id: u8, lamp_id: u8) -> bool {
    out.session.lamp_availability.remove(&(adapter_id, lamp_id));
    let availability_topic = out.topics.lamp_availability_topic(adapter_id, lamp_id);
    let availability = out.publish(&availability_topic, "", true);
    let state = clear_state(out, (adapter_id, Entity::Lamp(lamp_id)));
    availability && state
}

#[inline(never)]
pub(super) fn publish_adapter_tiles(out: &mut HaOut<'_>, adapter_id: u8) -> bool {
    let are_groups_told = publish_groups(out, adapter_id);
    let scenes = out.ports.read_port.ha_scene_views(adapter_id);
    let is_select_told = scenes.is_empty() || publish_scene_select(out, adapter_id, &scenes);
    are_groups_told && is_select_told
}

fn publish_groups(out: &mut HaOut<'_>, adapter_id: u8) -> bool {
    let mut are_told = true;
    let recheck = out.session.groups_dirty.remove(&adapter_id);
    for group in out.ports.read_port.ha_group_views(adapter_id) {
        let entity = Entity::Group(group.group_id);
        if recheck || !out.session.is_announced((adapter_id, entity)) {
            announce(out, adapter_id, entity, Gate::IfChanged);
        }
        are_told &= publish_group_state(out, adapter_id, &group, StateGate::IfMoved);
    }
    are_told
}

fn publish_scene_select(out: &mut HaOut<'_>, adapter_id: u8, scenes: &[HaSceneView]) -> bool {
    if !out.session.is_announced((adapter_id, Entity::SceneSelect)) {
        announce(out, adapter_id, Entity::SceneSelect, Gate::IfChanged);
    }
    publish_select_state(out, adapter_id, scenes, StateGate::IfMoved)
}

#[inline(never)]
pub(super) fn republish_scene_select(out: &mut HaOut<'_>, adapter_id: u8) {
    out.session.forget((adapter_id, Entity::SceneSelect));
    let scenes = out.ports.read_port.ha_scene_views(adapter_id);
    if scenes.is_empty() {
        announce(out, adapter_id, Entity::SceneSelect, Gate::IfChanged);
    } else {
        publish_scene_select(out, adapter_id, &scenes);
    }
}

#[inline(never)]
pub(super) fn publish_input_event(out: &mut HaOut<'_>, body: &DaliInputEventObservedEvent) {
    note_heard(out, body);
    let Some((short_address, instance_number, payload)) = exposed_input_event(out, body) else {
        return;
    };
    let key = (body.registry_adapter_id, Entity::Input(short_address, instance_number));
    if !out.session.is_announced(key) {
        republish_input_configs(out, key.0, short_address);
    }
    if !shown(out.session, key) {
        return;
    }
    if body.typed == InputEventKind::Button {
        let topic = out.topics.input_state_topic(key.0, short_address, instance_number);
        out.publish(&topic, &payload, false);
    } else {
        publish_state(out, key, &payload, StateGate::Always);
    }
}

fn note_heard(out: &mut HaOut<'_>, body: &DaliInputEventObservedEvent) {
    let (Some(short_address), Some(instance_number)) = (body.short_address, body.instance_number) else {
        return;
    };
    if !body.typed.is_reading() {
        return;
    }
    let key = (body.registry_adapter_id, Entity::Input(short_address, instance_number));
    let heard = Heard { value: body.typed_value, at_mono_ms: body.observed_at_mono_ms };
    out.session.heard.note(key, heard);
}

#[inline(never)]
fn exposed_input_event(
    out: &HaOut<'_>,
    body: &DaliInputEventObservedEvent,
) -> Option<(u8, u8, String)> {
    if !out.settings.expose_input_devices {
        return None;
    }
    let (Some(short_address), Some(instance_number)) = (body.short_address, body.instance_number)
    else {
        return None;
    };
    let view = out.ports.read_port.ha_input_view(body.registry_adapter_id, short_address)?;
    if !view.ha_expose {
        return None;
    }
    let payload = input_event_state_payload(body.typed, body.typed_value)?;
    Some((short_address, instance_number, payload))
}

#[inline(never)]
pub(super) fn republish_input_configs(out: &mut HaOut<'_>, adapter_id: u8, short_address: u8) {
    let Some(view) = input_view(out.ports.read_port.as_ref(), adapter_id, short_address) else {
        return;
    };
    for entity in input_entities(&view) {
        announce_or_owe(out, (adapter_id, entity));
    }
}

#[cfg(test)]
mod tests {
    use super::state_digest;

    const STATED: &str = r#"{"brightness":50,"state":"ON"}"#;
    const MOVED: &str = r#"{"brightness":51,"state":"ON"}"#;

    #[test]
    fn the_same_payload_under_another_retain_flag_is_another_state() {
        assert_eq!(state_digest(STATED, true), state_digest(STATED, true));
        assert_ne!(state_digest(STATED, true), state_digest(STATED, false), "a flipped retain is news to the broker");
        assert_ne!(state_digest(STATED, true), state_digest(MOVED, true));
    }
}
