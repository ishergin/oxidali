mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterPlacementEntity, DaliInputEventObservedEvent, InputDeviceChangedEvent,
    InputEventKind, LightSetpoint, OperationWorkerSignal, VirtualLampChangedEvent,
};
use dali2rust_domain::dali::dev103::instance_type::{LIGHT_SENSOR, OCCUPANCY, PUSH_BUTTON};
use dali2rust_domain::registry::{
    CapabilityFlagsView, HaGroupStateView, HaGroupView, HaInputInstanceView, HaInputReading, HaInputView, HaLampView,
    HaSceneView,
    HomeAssistantSettingsView,
};
use dali2rust_mqtt_runtime::{MqttCounters, PublishedMessage};
use dali2rust_test_support::{recv_command_matching, recv_event_matching, remains_false_for, wait_until};
use support::{commit_frame, enabled_settings, event_stamp, registry_event, spawn_bridge, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(8);
const RECOVERY_WAIT: Duration = Duration::from_secs(20);
const QUIET: Duration = Duration::from_secs(1);
const LAMP: u8 = 1;
const NEIGHBOUR: u8 = 2;
const UNKNOWN: u8 = 3;
const GROUP: u8 = 4;
const SCENE: u8 = 1;
const LEVEL: u8 = 50;
const MOVED_LEVEL: u8 = 90;
const REPUBLISH_RUN: u64 = 93;
const LAMP_STATE: &str = "dali/ctl1/a0/vl/1/state";
const NEIGHBOUR_STATE: &str = "dali/ctl1/a0/vl/2/state";
const UNKNOWN_STATE: &str = "dali/ctl1/a0/vl/3/state";
const LAMP_AVAILABILITY: &str = "dali/ctl1/a0/vl/1/availability";
const GROUP_STATE: &str = "dali/ctl1/a0/group/4/state";
const SELECT_STATE: &str = "dali/ctl1/a0/scene_select/state";
const SENSOR: u8 = 5;
const HIDDEN_SENSOR: u8 = 4;
const OCCUPIED: u16 = 0x002;
const LUX: u16 = 300;
const OCCUPANCY_STATE: &str = "dali/ctl1/a0/in/5/0/state";
const BUTTON_STATE: &str = "dali/ctl1/a0/in/5/1/state";
const LIGHT_STATE: &str = "dali/ctl1/a0/in/5/2/state";
const HIDDEN_STATE: &str = "dali/ctl1/a0/in/4/0/state";

fn lamp(virtual_lamp_id: u8) -> HaLampView {
    HaLampView {
        virtual_lamp_id,
        name: format!("Lamp {virtual_lamp_id}"),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
        color_temperature_range: None,
        unreachable: false,
    }
}

fn lit_group(group_id: u8) -> HaGroupView {
    HaGroupView {
        group_id,
        name: "Hall".to_string(),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
        state: HaGroupStateView { commanded: true, any_on: true, brightness: Some(LEVEL), ..Default::default() },
    }
}

fn level(level: u8) -> LightSetpoint {
    LightSetpoint::from_level(level, None)
}

fn stated_lamp() -> Arc<StubHaReadPort> {
    let port = StubHaReadPort::with_lamp(LAMP);
    port.set_lamp_state(0, LAMP, level(LEVEL));
    port.set_group(lit_group(GROUP));
    port
}

fn brightness(message: &PublishedMessage) -> Option<u64> {
    let payload: serde_json::Value = serde_json::from_slice(&message.payload).ok()?;
    payload["brightness"].as_u64()
}

fn levels_on(h: &Harness, topic: &str) -> Vec<Option<u64>> {
    h.mock.published_on(topic).iter().map(brightness).collect()
}

fn wait_for_publish(h: &Harness, topic: &'static str, count: usize, within: Duration) {
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.published_on(topic).len() >= count, within);
}

fn publish_event(h: &Harness, frame: BusFrame) {
    assert_eq!(h.publisher.try_publish(BusChannel::Events, frame), PublishResult::Queued);
}

fn commit(h: &Harness, port: &StubHaReadPort, lamp_id: u8, at: u8) {
    port.set_lamp_state(0, lamp_id, level(at));
    publish_event(h, commit_frame(0, lamp_id, level(at)));
}

fn bridge(port: &Arc<StubHaReadPort>) -> Harness {
    spawn_bridge(StubSettings::new(enabled_settings()), Arc::clone(port))
}

#[test]
fn a_fresh_session_states_every_shown_entity_from_the_registry_after_every_config() {
    let port = stated_lamp();
    port.set_scenes(vec![HaSceneView { scene_id: SCENE, name: "Evening".to_string(), ha_select_enabled: true }]);
    port.set_active_scene(Some(SCENE));
    let h = bridge(&port);
    wait_for_publish(&h, SELECT_STATE, 1, WAIT);
    let published = h.mock.published();
    let last_config = published.iter().rposition(|m| m.topic.ends_with("/config")).expect("the session announced");
    let is_state = |m: &&PublishedMessage| m.topic.ends_with("/state") && !m.payload.is_empty();
    let first_state = published.iter().position(|m| is_state(&m)).expect("the session stated");
    assert!(first_state > last_config, "every state follows every config");
    let stated: Vec<_> = published.iter().filter(is_state).map(|m| m.topic.as_str()).collect();
    assert_eq!(stated, [LAMP_STATE, GROUP_STATE, SELECT_STATE], "lamps, then groups, then the select");
    assert_eq!(levels_on(&h, LAMP_STATE), [Some(u64::from(LEVEL))], "the lamp says what the registry holds");
    assert!(h.mock.published_on(LAMP_STATE)[0].retain, "a state is retained as retain_state says");
    let configs = published.iter().filter(|m| m.topic.ends_with("/config")).count();
    let counted = h.counters.discovery_published_total.load(Ordering::Relaxed) as usize;
    assert_eq!(counted, configs, "a state is not a discovery entity");
}

#[test]
fn a_held_lamp_and_a_lamp_of_unknown_state_say_nothing_while_their_neighbour_does() {
    let port = stated_lamp();
    port.set_lamp(lamp(NEIGHBOUR));
    port.set_lamp(lamp(UNKNOWN));
    port.set_lamp_state(0, NEIGHBOUR, level(LEVEL));
    port.set_lamp_state(0, UNKNOWN, LightSetpoint::default());
    port.hold_entity(0, ClusterPlacementEntity::Lamp(LAMP));
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    assert_eq!(levels_on(&h, NEIGHBOUR_STATE), [Some(u64::from(LEVEL))], "the neighbour proves the states ran");
    assert!(h.mock.published_on(LAMP_STATE).is_empty(), "a held lamp was never announced, so it is not stated");
    assert!(h.mock.published_on(UNKNOWN_STATE).is_empty(), "an unknown state is not published as a value");
}

#[test]
fn a_reconnect_states_what_the_lamp_reached_while_the_broker_was_away() {
    let port = stated_lamp();
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    h.mock.fail_next_connects(u32::MAX);
    h.mock.set_connected(false);
    let lost = |c: &MqttCounters| c.bus_discarded_total.load(Ordering::Relaxed) + c.publish_failures_total.load(Ordering::Relaxed);
    let before = lost(&h.counters);
    commit(&h, &port, LAMP, MOVED_LEVEL);
    let counters = Arc::clone(&h.counters);
    wait_until(move || lost(&counters) > before, WAIT);
    h.mock.fail_next_connects(0);
    wait_for_publish(&h, GROUP_STATE, 2, RECOVERY_WAIT);
    let expected = [Some(u64::from(LEVEL)), Some(u64::from(MOVED_LEVEL))];
    assert_eq!(levels_on(&h, LAMP_STATE), expected, "the commit lost in the outage is stated once by the next session");
}

#[test]
fn a_commit_the_session_already_stated_is_not_published_again() {
    let port = stated_lamp();
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    commit(&h, &port, LAMP, LEVEL);
    commit(&h, &port, LAMP, MOVED_LEVEL);
    wait_for_publish(&h, LAMP_STATE, 2, WAIT);
    let expected = [Some(u64::from(LEVEL)), Some(u64::from(MOVED_LEVEL))];
    assert_eq!(levels_on(&h, LAMP_STATE), expected, "only a state that moved reaches the broker");
}

#[test]
fn an_unretained_state_is_published_again_even_unmoved() {
    let port = stated_lamp();
    let settings = HomeAssistantSettingsView { retain_state: false, ..enabled_settings() };
    let h = spawn_bridge(StubSettings::new(settings), Arc::clone(&port));
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    commit(&h, &port, LAMP, LEVEL);
    wait_for_publish(&h, LAMP_STATE, 2, WAIT);
    assert_eq!(levels_on(&h, LAMP_STATE), [Some(u64::from(LEVEL)); 2], "the broker holds no unretained state, so an unmoved one is said again");
    assert!(h.mock.published_on(LAMP_STATE).iter().all(|m| !m.retain), "a state is unretained as retain_state says");
}

#[test]
fn a_commit_during_the_announcements_leaves_the_session_nothing_to_restate() {
    let port = stated_lamp();
    port.set_lamp(lamp(NEIGHBOUR));
    port.set_lamp_state(0, NEIGHBOUR, level(LEVEL));
    let h = bridge(&port);
    wait_for_publish(&h, LAMP_AVAILABILITY, 1, WAIT);
    commit(&h, &port, LAMP, MOVED_LEVEL);
    wait_for_publish(&h, NEIGHBOUR_STATE, 1, WAIT);
    let mock = Arc::clone(&h.mock);
    assert!(remains_false_for(move || mock.published_on(LAMP_STATE).len() > 1, QUIET));
    assert_eq!(levels_on(&h, LAMP_STATE), [Some(u64::from(MOVED_LEVEL))], "the commit stated it; the session's state item found nothing new");
}

fn is_terminal(payload: &BusEventPayload, workflow: u64) -> bool {
    matches!(payload, BusEventPayload::OperationWorkerSignalEvent(signal)
        if signal.workflow_correlation_id == workflow && signal.signal != OperationWorkerSignal::WorkerStarted)
}

fn entities_published(payload: &BusEventPayload) -> Option<u16> {
    match payload {
        BusEventPayload::HomeAssistantDiscoveryPublishedEvent(published) => Some(published.entities_published),
        _ => None,
    }
}

#[test]
fn a_manual_republish_states_everything_again_without_counting_it() {
    let port = stated_lamp();
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    let configs_before = h.mock.published().iter().filter(|m| m.topic.ends_with("/config")).count();
    h.request_republish(REPUBLISH_RUN);
    let outcome = recv_event_matching(&h.ev_obs_rx, WAIT, |payload| entities_published(payload).is_some());
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(levels_on(&h, LAMP_STATE), [Some(u64::from(LEVEL)); 2], "a manual republish restates an unmoved lamp");
    assert_eq!(h.mock.published_on(GROUP_STATE).len(), 2, "and an unmoved group");
    let configs = h.mock.published().iter().filter(|m| m.topic.ends_with("/config")).count() - configs_before;
    assert_eq!(entities_published(&outcome.payload), u16::try_from(configs).ok(), "states are not entities");
}

#[test]
fn a_refused_state_is_no_state_the_broker_holds() {
    let port = stated_lamp();
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    refuse_a_commit(&h, &port, MOVED_LEVEL, 1);
    commit(&h, &port, LAMP, LEVEL);
    wait_for_publish(&h, LAMP_STATE, 2, WAIT);
    refuse_a_commit(&h, &port, MOVED_LEVEL, 2);
    commit(&h, &port, LAMP, MOVED_LEVEL);
    wait_for_publish(&h, LAMP_STATE, 3, WAIT);
    let expected = [LEVEL, LEVEL, MOVED_LEVEL].map(|at| Some(u64::from(at)));
    assert_eq!(levels_on(&h, LAMP_STATE), expected, "after a refusal, neither the old nor the refused state counts as said");
}

fn refuse_a_commit(h: &Harness, port: &StubHaReadPort, at: u8, refusals: u32) {
    h.mock.fail_next_publish_on(LAMP_STATE);
    commit(h, port, LAMP, at);
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.publish_failures_total.load(Ordering::Relaxed) >= refusals, WAIT);
}

#[test]
fn a_lamp_retracted_and_created_again_states_even_its_old_value() {
    let port = stated_lamp();
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    let changed = || registry_event(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: LAMP });
    port.remove_lamp(LAMP);
    publish_event(&h, changed());
    wait_for_publish(&h, LAMP_STATE, 2, WAIT);
    port.set_lamp(lamp(LAMP));
    publish_event(&h, changed());
    wait_for_publish(&h, LAMP_AVAILABILITY, 3, WAIT);
    commit(&h, &port, LAMP, LEVEL);
    wait_for_publish(&h, LAMP_STATE, 3, WAIT);
    let expected = [Some(u64::from(LEVEL)), None, Some(u64::from(LEVEL))];
    assert_eq!(levels_on(&h, LAMP_STATE), expected, "the retraction emptied the topic, so the old value is news again");
}

fn sensor_device(short_address: u8, ha_expose: bool) -> HaInputView {
    let instances = [OCCUPANCY, PUSH_BUTTON, LIGHT_SENSOR].into_iter().zip(0..);
    HaInputView {
        short_address,
        name: Some(format!("Sensor {short_address}")),
        ha_expose,
        instances: instances
            .map(|(kind, instance_number)| HaInputInstanceView { instance_number, instance_type: Some(kind), own_switch: false })
            .collect(),
    }
}

fn sensed_lamp() -> Arc<StubHaReadPort> {
    let port = stated_lamp();
    for (short_address, ha_expose) in [(HIDDEN_SENSOR, false), (SENSOR, true)] {
        port.set_input_device(sensor_device(short_address, ha_expose));
        port.set_input_reading(short_address, 0, OCCUPIED);
        port.set_input_reading(short_address, 1, OCCUPIED);
        port.set_input_reading(short_address, 2, LUX);
    }
    port
}

fn exposing(settings: HomeAssistantSettingsView) -> Arc<StubSettings> {
    StubSettings::new(HomeAssistantSettingsView { expose_input_devices: true, ..settings })
}

fn assert_no_older_after_newer(texts: &[String]) {
    let first_off = texts.iter().position(|text| text == "OFF").expect("the vacancy was published");
    assert_eq!(texts[0], "ON", "{texts:?}");
    assert!(texts[first_off..].iter().all(|text| text == "OFF"), "an older reading followed the vacancy: {texts:?}");
}

fn texts_on(h: &Harness, topic: &str) -> Vec<String> {
    h.mock.published_on(topic).iter().map(|m| String::from_utf8_lossy(&m.payload).into_owned()).collect()
}

#[test]
fn a_fresh_session_states_a_sensor_s_last_reading_and_never_replays_a_button() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON"], "the occupancy sensor says what the registry last heard");
    assert_eq!(texts_on(&h, LIGHT_STATE), [LUX.to_string()], "and so does the light sensor");
    let sensed = [OCCUPANCY_STATE, LIGHT_STATE].iter().flat_map(|topic| h.mock.published_on(topic)).collect::<Vec<_>>();
    assert!(sensed.iter().all(|m| m.retain), "a reading is retained as retain_state says");
    assert!(h.mock.published_on(BUTTON_STATE).is_empty(), "a press is an event: replaying it would press the button again");
    let hidden = h.mock.published_on(HIDDEN_STATE);
    assert!(hidden.iter().all(|m| m.payload.is_empty()), "a device hidden from Home Assistant has its topic cleared, never stated");
    let published = h.mock.published();
    let last_config = published.iter().rposition(|m| m.topic.ends_with("/config")).expect("the session announced");
    let first_reading = published.iter().position(|m| m.topic == OCCUPANCY_STATE).expect("the reading was stated");
    assert!(first_reading > last_config, "a reading follows every config");
}

#[test]
fn an_unretained_reading_is_stated_unretained() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(HomeAssistantSettingsView { retain_state: false, ..enabled_settings() }), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let sensed = [OCCUPANCY_STATE, LIGHT_STATE].iter().flat_map(|topic| h.mock.published_on(topic)).collect::<Vec<_>>();
    assert_eq!(sensed.len(), 2);
    assert!(sensed.iter().all(|m| !m.retain), "a reading is unretained as retain_state says");
}

fn occupancy_frame(value: u16) -> BusFrame {
    registry_event(occupancy_event(value))
}

fn occupancy_event(value: u16) -> DaliInputEventObservedEvent {
    DaliInputEventObservedEvent {
        registry_adapter_id: 0,
        scheme: 2,
        short_address: Some(SENSOR),
        device_group: None,
        instance_group: None,
        instance_number: Some(0),
        instance_type: Some(OCCUPANCY),
        event_info: value,
        typed: InputEventKind::Occupancy,
        typed_value: value,
        observed_at_ms: 1,
        observed_at_mono_ms: event_stamp(),
        heard_passive: false,
    }
}

#[test]
fn a_reading_observed_during_the_announcements_leaves_the_session_nothing_to_restate() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LAMP_AVAILABILITY, 1, WAIT);
    publish_event(&h, occupancy_frame(OCCUPIED));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let mock = Arc::clone(&h.mock);
    assert!(remains_false_for(move || mock.published_on(OCCUPANCY_STATE).len() > 1, QUIET));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON"], "the event stated it; the session's state item found nothing new");
}

const VACANT: u16 = 0;
const RESERVED_BITS_INFO: u16 = 0x0F0;

fn configs_published(h: &Harness) -> usize {
    h.mock.published().iter().filter(|m| m.topic.ends_with("/config")).count()
}

#[test]
fn a_vacancy_heard_during_the_announcements_outlives_the_older_reading_the_plan_reads() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LAMP_AVAILABILITY, 1, WAIT);
    publish_event(&h, occupancy_frame(VACANT));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let mock = Arc::clone(&h.mock);
    assert!(remains_false_for(move || mock.published_on(OCCUPANCY_STATE).len() > 1, QUIET));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["OFF"], "the event is fresher than the registry the plan read");
    port.set_input_reading(SENSOR, 0, VACANT);
    h.request_republish(REPUBLISH_RUN);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["OFF", "OFF"], "a plan begun after the event states the reading again");
}

#[test]
fn a_manual_republish_never_says_an_older_reading_after_an_event_heard_while_it_runs() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let before = configs_published(&h);
    h.request_republish(REPUBLISH_RUN);
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.published().iter().filter(|m| m.topic.ends_with("/config")).count() > before, WAIT);
    publish_event(&h, occupancy_frame(VACANT));
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_no_older_after_newer(&texts_on(&h, OCCUPANCY_STATE));
    assert_eq!(texts_on(&h, LIGHT_STATE), [LUX.to_string(), LUX.to_string()], "and restated the rest");
}

#[test]
fn a_retain_flip_restates_every_state_once_under_the_new_flag_without_a_commit() {
    let port = stated_lamp();
    port.set_scenes(vec![HaSceneView { scene_id: SCENE, name: "Evening".to_string(), ha_select_enabled: true }]);
    let h = bridge(&port);
    wait_for_publish(&h, SELECT_STATE, 1, WAIT);
    h.settings.set(HomeAssistantSettingsView { retain_state: false, ..enabled_settings() });
    wait_for_publish(&h, SELECT_STATE, 2, WAIT);
    let mock = Arc::clone(&h.mock);
    assert!(remains_false_for(move || mock.published_on(SELECT_STATE).len() > 2, QUIET));
    for topic in [LAMP_STATE, GROUP_STATE, SELECT_STATE] {
        let said: Vec<bool> = h.mock.published_on(topic).iter().map(|m| m.retain).collect();
        assert_eq!(said, [true, false], "{topic} is said once more, unretained");
    }
}

fn is_vacancy(payload: &BusEventPayload) -> bool {
    matches!(payload, BusEventPayload::DaliInputEventObservedEvent(event) if event.typed_value == VACANT)
}

fn is_republish(payload: &BusCommandPayload) -> bool {
    matches!(payload, BusCommandPayload::HomeAssistantDiscoveryPublishCommand(_))
}

#[test]
fn a_vacancy_drained_with_a_retain_flip_outlives_the_older_reading_the_restate_reads() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let mut parked = h.settings.park_worker();
    parked.retain_state = false;
    publish_event(&h, occupancy_frame(VACANT));
    recv_event_matching(&h.ev_obs_rx, WAIT, is_vacancy);
    drop(parked);
    wait_for_publish(&h, LIGHT_STATE, 2, WAIT);
    wait_for_publish(&h, OCCUPANCY_STATE, 3, WAIT);
    let mock = Arc::clone(&h.mock);
    assert!(remains_false_for(move || mock.published_on(OCCUPANCY_STATE).len() > 3, QUIET));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "OFF", "OFF"], "the restate said what the event drained with the flip said");
    let last = h.mock.published_on(OCCUPANCY_STATE).last().cloned().expect("restated");
    assert!(!last.retain, "the restate says the sensor under the new flag");
    assert_eq!(texts_on(&h, LIGHT_STATE), [LUX.to_string(), LUX.to_string()], "and restated the rest");
}

#[test]
fn a_vacancy_drained_ahead_of_a_manual_republish_outlives_the_older_reading_it_reads() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let parked = h.settings.park_worker();
    publish_event(&h, occupancy_frame(VACANT));
    recv_event_matching(&h.ev_obs_rx, WAIT, is_vacancy);
    h.request_republish(REPUBLISH_RUN);
    recv_command_matching(&h.cmd_rx, WAIT, is_republish);
    drop(parked);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "OFF", "OFF"], "the republish said what the event drained just before it said");
    assert_eq!(texts_on(&h, LIGHT_STATE), [LUX.to_string(), LUX.to_string()], "and restated the rest");
}

#[test]
fn a_vacancy_the_registry_has_not_applied_outlives_a_republish_begun_turns_later() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    publish_event(&h, occupancy_frame(VACANT));
    wait_for_publish(&h, OCCUPANCY_STATE, 2, WAIT);
    h.request_republish(REPUBLISH_RUN);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "OFF", "OFF"], "the republish said what the event said, not the registry's older reading");
}

#[test]
fn a_republish_says_the_registry_reading_when_it_applied_an_event_the_bridge_never_heard() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    publish_event(&h, occupancy_frame(VACANT));
    wait_for_publish(&h, OCCUPANCY_STATE, 2, WAIT);
    port.set_input_reading_at(SENSOR, 0, HaInputReading { value: OCCUPIED, at_mono_ms: event_stamp() });
    h.request_republish(REPUBLISH_RUN);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "OFF", "ON"], "the registry's later event outranks the older one heard");
}

#[test]
fn an_event_that_is_not_a_reading_never_stands_in_for_one() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let parked = h.settings.park_worker();
    publish_event(&h, registry_event(DaliInputEventObservedEvent {
        typed: InputEventKind::Generic,
        typed_value: VACANT,
        ..occupancy_event(RESERVED_BITS_INFO)
    }));
    recv_event_matching(&h.ev_obs_rx, WAIT, is_vacancy);
    h.request_republish(REPUBLISH_RUN);
    recv_command_matching(&h.cmd_rx, WAIT, is_republish);
    drop(parked);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "ON"], "the republish said the registry's reading");
}

#[test]
fn a_reading_heard_longer_ago_than_the_registry_can_lag_is_forgotten() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    let heard_at = event_stamp().wrapping_sub(BEYOND_ANY_LAG_MS);
    port.set_input_reading_at(SENSOR, 0, HaInputReading { value: OCCUPIED, at_mono_ms: heard_at.wrapping_sub(1) });
    publish_event(&h, registry_event(DaliInputEventObservedEvent { observed_at_mono_ms: heard_at, ..occupancy_event(VACANT) }));
    wait_for_publish(&h, OCCUPANCY_STATE, 2, WAIT);
    h.request_republish(REPUBLISH_RUN);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "OFF", "ON"], "a reading that old no longer stands in for the registry's");
}

const BEYOND_ANY_LAG_MS: u32 = 120_000;

#[test]
fn a_fresh_session_starts_with_nothing_heard() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    publish_event(&h, occupancy_frame(VACANT));
    wait_for_publish(&h, OCCUPANCY_STATE, 2, WAIT);
    h.mock.set_connected(false);
    wait_for_publish(&h, OCCUPANCY_STATE, 3, RECOVERY_WAIT);
    assert_eq!(texts_on(&h, OCCUPANCY_STATE)[..3], ["ON", "OFF", "ON"], "the fresh session said the registry's reading");
}

#[test]
fn a_reading_heard_from_a_replaced_device_is_forgotten() {
    let port = sensed_lamp();
    let h = spawn_bridge(exposing(enabled_settings()), Arc::clone(&port));
    wait_for_publish(&h, LIGHT_STATE, 1, WAIT);
    publish_event(&h, occupancy_frame(VACANT));
    wait_for_publish(&h, OCCUPANCY_STATE, 2, WAIT);
    let parked = h.settings.park_worker();
    publish_event(&h, registry_event(InputDeviceChangedEvent { adapter_id: 0, short_address: SENSOR }));
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| matches!(payload, BusEventPayload::InputDeviceChangedEvent(_)));
    h.request_republish(REPUBLISH_RUN);
    recv_command_matching(&h.cmd_rx, WAIT, is_republish);
    drop(parked);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    assert_eq!(texts_on(&h, OCCUPANCY_STATE), ["ON", "OFF", "ON"], "the replaced device's reading is the registry's");
}

const MANY_LAMPS: core::ops::Range<u8> = 10..40;

#[test]
fn a_retain_flip_during_a_manual_republish_restates_after_the_republish_ends() {
    let port = stated_lamp();
    for lamp_id in MANY_LAMPS {
        port.set_lamp(lamp(lamp_id));
        port.set_lamp_state(0, lamp_id, level(LEVEL));
    }
    let h = bridge(&port);
    wait_for_publish(&h, GROUP_STATE, 1, WAIT);
    let before = configs_published(&h);
    h.request_republish(REPUBLISH_RUN);
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.published().iter().filter(|m| m.topic.ends_with("/config")).count() > before, WAIT);
    let mut parked = h.settings.park_worker();
    parked.retain_state = false;
    drop(parked);
    recv_event_matching(&h.ev_obs_rx, WAIT, |payload| is_terminal(payload, REPUBLISH_RUN));
    let republished = h.mock.published_on(LAMP_STATE).len();
    wait_for_publish(&h, LAMP_STATE, republished + 1, WAIT);
    let last = h.mock.published_on(LAMP_STATE).pop().expect("the restate stated the lamp");
    assert!(!last.retain, "the restate after the republish says the lamp under the new flag");
}
