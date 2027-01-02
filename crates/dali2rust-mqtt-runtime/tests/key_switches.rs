mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_contracts::msg::{BusCommandPayload, BusEventPayload, ClusterPlacementEntity, KeyActionsChangedEvent, KeyIndicatorChangedEvent, KeyOwnStateSetCommand};
use dali2rust_domain::dali::dev103::instance_type::PUSH_BUTTON;
use dali2rust_domain::registry::{HaInputInstanceView, HaInputView, HomeAssistantSettingsView};
use dali2rust_mqtt_runtime::MockMqttClient;
use dali2rust_test_support::{recv_command_matching, recv_event_matching, try_wait_until, wait_until};
use support::{enabled_settings, spawn_bridge, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(8);
const BUTTON: u8 = 5;
const HIDDEN: u8 = 6;
const OWN_KEY: u8 = 2;
const CONFIG: &str = "homeassistant/switch/ctl1/a0_in5_2_switch/config";
const HIDDEN_CONFIG: &str = "homeassistant/switch/ctl1/a0_in6_2_switch/config";
const PLAIN_CONFIG: &str = "homeassistant/switch/ctl1/a0_in5_0_switch/config";
const EVENT_CONFIG: &str = "homeassistant/event/ctl1/a0_in5_2/config";
const STATE: &str = "dali/ctl1/a0/in/5/2/switch/state";
const COMMAND: &str = "dali/ctl1/a0/in/5/2/switch/set";
const HIDDEN_COMMAND: &str = "dali/ctl1/a0/in/6/2/switch/set";

fn button(short_address: u8, ha_expose: bool, own: Option<u8>) -> HaInputView {
    let instance = |instance_number| HaInputInstanceView {
        instance_number,
        instance_type: Some(PUSH_BUTTON),
        own_switch: own == Some(instance_number),
    };
    HaInputView { short_address, name: Some("Hall".to_owned()), ha_expose, instances: [0, OWN_KEY].map(instance).to_vec() }
}

fn bridge() -> (Harness, Arc<StubHaReadPort>) {
    let (harness, port, _) = bridge_with_settings();
    (harness, port)
}

fn bridge_with_settings() -> (Harness, Arc<StubHaReadPort>, Arc<StubSettings>) {
    let port = StubHaReadPort::with_lamp(1);
    port.set_input_device(button(BUTTON, true, Some(OWN_KEY)));
    port.set_input_device(button(HIDDEN, false, Some(OWN_KEY)));
    let settings = StubSettings::new(HomeAssistantSettingsView { expose_input_devices: true, ..enabled_settings() });
    let harness = spawn_bridge(Arc::clone(&settings), Arc::clone(&port));
    wait_for(&harness.mock, CONFIG, |last| !last.is_empty());
    (harness, port, settings)
}

fn last_on(mock: &MockMqttClient, topic: &str) -> Option<String> {
    mock.published_on(topic).pop().map(|message| String::from_utf8_lossy(&message.payload).into_owned())
}

fn wait_for(mock: &Arc<MockMqttClient>, topic: &str, wanted: impl Fn(&str) -> bool) {
    wait_until(|| last_on(mock, topic).is_some_and(|last| wanted(&last)), WAIT);
}

fn lights_up(harness: &Harness, lit: bool) {
    harness.key_lights.light((0, BUTTON, OWN_KEY), lit);
    harness.publish(KeyIndicatorChangedEvent { registry_adapter_id: 0, short_address: BUTTON, instance_number: OWN_KEY, lit: Some(lit) });
}

#[test]
fn a_key_with_an_on_and_off_of_its_own_is_a_switch_that_home_assistant_turns() {
    let (harness, _) = bridge();
    lights_up(&harness, true);
    wait_for(&harness.mock, STATE, |last| last == "ON");
    assert!(harness.mock.published_on(STATE).iter().all(|message| message.retain), "the state is retained as retain_state says");
    for (config, why) in [(PLAIN_CONFIG, "a key without a state is no switch"), (HIDDEN_CONFIG, "nor is one of a hidden button")] {
        let retracted = try_wait_until(|| last_on(&harness.mock, config).is_some(), WAIT);
        assert_eq!((retracted, last_on(&harness.mock, config).as_deref()), (true, Some("")), "{why}");
    }
    harness.mock.deliver(HIDDEN_COMMAND, b"OFF");
    harness.mock.deliver(COMMAND, b"off");
    let unroutable = Arc::clone(&harness.counters);
    wait_until(move || unroutable.commands_unroutable_total.load(Ordering::Relaxed) == 2, WAIT);
    harness.mock.deliver(COMMAND, b"OFF");
    recv_command_matching(&harness.cmd_rx, WAIT, |payload| match payload {
        BusCommandPayload::KeyOwnStateSetCommand(asked) => {
            let wanted = KeyOwnStateSetCommand { registry_adapter_id: 0, short_address: BUTTON, instance_number: OWN_KEY, on: false };
            assert_eq!(*asked, wanted);
            true
        }
        _ => false,
    });
}

#[test]
fn a_key_that_gives_up_its_state_takes_its_switch_along_and_brings_it_back_with_the_state() {
    let (harness, port) = bridge();
    lights_up(&harness, true);
    wait_for(&harness.mock, STATE, |last| last == "ON");
    let changed = || KeyActionsChangedEvent { registry_adapter_id: 0, short_address: BUTTON };
    port.set_input_device(button(BUTTON, true, None));
    harness.publish(changed());
    wait_for(&harness.mock, CONFIG, str::is_empty);
    wait_for(&harness.mock, STATE, str::is_empty);
    port.set_input_device(button(BUTTON, true, Some(OWN_KEY)));
    harness.publish(changed());
    wait_for(&harness.mock, CONFIG, |last| !last.is_empty());
    wait_for(&harness.mock, STATE, |last| last == "ON");
}

#[test]
fn no_key_is_turned_from_home_assistant_while_the_buttons_are_not_shown_there() {
    let (harness, _, settings) = bridge_with_settings();
    settings.set(HomeAssistantSettingsView { expose_input_devices: false, ..enabled_settings() });
    harness.mock.deliver(COMMAND, b"ON");
    let counters = Arc::clone(&harness.counters);
    wait_until(move || counters.commands_unroutable_total.load(Ordering::Relaxed) == 1, WAIT);
}

fn gives_up_or_takes_a_state(harness: &Harness, port: &StubHaReadPort, own: Option<u8>) {
    port.set_input_device(button(BUTTON, true, own));
    harness.publish(KeyActionsChangedEvent { registry_adapter_id: 0, short_address: BUTTON });
}

fn everything_is_told(harness: &Harness) {
    harness.request_republish(1);
    recv_event_matching(&harness.ev_obs_rx, WAIT, |payload| matches!(payload, BusEventPayload::HomeAssistantDiscoveryPublishedEvent(_)));
}

fn is_refused(harness: &Harness, publishes: u32) {
    let counters = Arc::clone(&harness.counters);
    wait_until(move || counters.publish_failures_total.load(Ordering::Relaxed) == publishes, WAIT);
}

#[test]
fn a_state_of_a_key_the_client_refused_is_told_again_without_a_new_change() {
    let (harness, _) = bridge();
    lights_up(&harness, true);
    wait_for(&harness.mock, STATE, |last| last == "ON");
    everything_is_told(&harness);
    harness.mock.fail_next_publish_on(STATE);
    lights_up(&harness, false);
    is_refused(&harness, 1);
    wait_for(&harness.mock, STATE, |last| last == "OFF");
}

#[test]
fn a_switch_of_a_key_the_client_refused_to_show_or_to_take_away_is_sent_again() {
    let (harness, port) = bridge();
    lights_up(&harness, true);
    wait_for(&harness.mock, STATE, |last| last == "ON");
    everything_is_told(&harness);
    harness.mock.fail_next_publish_on(CONFIG);
    gives_up_or_takes_a_state(&harness, &port, None);
    is_refused(&harness, 1);
    wait_for(&harness.mock, CONFIG, str::is_empty);
    harness.mock.fail_next_publish_on(CONFIG);
    gives_up_or_takes_a_state(&harness, &port, Some(OWN_KEY));
    is_refused(&harness, 2);
    wait_for(&harness.mock, CONFIG, |last| !last.is_empty());
    wait_for(&harness.mock, STATE, |last| last == "ON");
}

#[test]
fn a_switch_refused_while_the_session_opened_is_sent_after_a_pause() {
    for topic in [CONFIG, STATE] {
        let port = StubHaReadPort::with_lamp(1);
        port.set_input_device(button(BUTTON, true, Some(OWN_KEY)));
        let settings = StubSettings::new(HomeAssistantSettingsView { enabled: false, ..enabled_settings() });
        let harness = spawn_bridge(Arc::clone(&settings), port);
        harness.key_lights.light((0, BUTTON, OWN_KEY), true);
        harness.mock.fail_next_publish_on(topic);
        settings.set(HomeAssistantSettingsView { expose_input_devices: true, ..enabled_settings() });
        is_refused(&harness, 1);
        wait_for(&harness.mock, CONFIG, |last| !last.is_empty());
        wait_for(&harness.mock, STATE, |last| last == "ON");
    }
}

#[test]
fn a_key_that_gave_up_its_state_without_a_session_leaves_no_state_on_the_broker() {
    let (harness, port) = bridge();
    lights_up(&harness, true);
    wait_for(&harness.mock, STATE, |last| last == "ON");
    everything_is_told(&harness);
    harness.mock.fail_next_connects(u32::MAX);
    harness.mock.set_connected(false);
    gives_up_or_takes_a_state(&harness, &port, None);
    harness.mock.fail_next_connects(0);
    wait_for(&harness.mock, CONFIG, str::is_empty);
    wait_for(&harness.mock, STATE, str::is_empty);
    assert!(harness.mock.published_on(STATE).last().is_some_and(|message| message.retain), "only a retained message clears the kept one");
}

fn bridge_whose_button_keeps_moving(own: Option<u8>) -> (Harness, Arc<StubHaReadPort>) {
    let port = StubHaReadPort::with_lamp(1);
    port.set_input_device(button(BUTTON, true, own));
    port.record_delivered(0, ClusterPlacementEntity::InputDevice(BUTTON), None);
    let settings = StubSettings::new(HomeAssistantSettingsView { enabled: false, ..enabled_settings() });
    let harness = spawn_bridge(Arc::clone(&settings), Arc::clone(&port));
    harness.mock.hold_subacks();
    settings.set(HomeAssistantSettingsView { expose_input_devices: true, ..enabled_settings() });
    (harness, port)
}

#[test]
fn a_state_the_rules_still_hold_is_not_told_of_a_key_that_gave_it_up_while_its_button_moves() {
    const LATER_STATE: &str = "dali/ctl1/a0/in/5/0/switch/state";
    let (harness, port) = bridge_whose_button_keeps_moving(Some(OWN_KEY));
    for key in [0, OWN_KEY] {
        harness.key_lights.light((0, BUTTON, key), true);
    }
    wait_for(&harness.mock, CONFIG, |last| !last.is_empty());
    wait_for(&harness.mock, STATE, |last| last == "ON");
    gives_up_or_takes_a_state(&harness, &port, None);
    wait_for(&harness.mock, CONFIG, str::is_empty);
    gives_up_or_takes_a_state(&harness, &port, Some(0));
    wait_for(&harness.mock, LATER_STATE, |last| last == "ON");
    assert_eq!(last_on(&harness.mock, STATE).as_deref(), Some(""), "the state went with its switch");
}

#[test]
fn a_state_told_before_its_switch_is_taken_away_with_it() {
    let (harness, port) = bridge_whose_button_keeps_moving(None);
    wait_for(&harness.mock, STATE, str::is_empty);
    wait_for(&harness.mock, EVENT_CONFIG, |last| !last.is_empty());
    port.set_input_device(button(BUTTON, true, Some(OWN_KEY)));
    lights_up(&harness, true);
    wait_for(&harness.mock, STATE, |last| last == "ON");
    gives_up_or_takes_a_state(&harness, &port, None);
    wait_for(&harness.mock, STATE, str::is_empty);
}
