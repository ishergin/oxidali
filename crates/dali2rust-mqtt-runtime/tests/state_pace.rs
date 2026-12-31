mod support;

use std::ops::RangeInclusive;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{IdSet, LightSetpoint};
use dali2rust_domain::registry::{CapabilityFlagsView, HaGroupStateView, HaGroupView, HomeAssistantSettingsView};
use dali2rust_mqtt_runtime::PublishedMessage;
use dali2rust_test_support::{remains_false_for, wait_until};
use support::{button_press_frame, enabled_settings, spawn_bridge, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(8);
const BROKER_LATENCY: Duration = Duration::from_millis(40);
const PAUSE_AFTER_ONE_STATE_MS: u32 = 160;
const THREE_SENDINGS_AND_TWO_PAUSES: Duration = Duration::from_millis(440);
const SLIDER_WAY: [(u8, u8); 3] = [(1, 20), (21, 40), (41, 60)];
const SUPERSEDED: u32 = 57;
const LONGEST_PAUSE_MS: u32 = 1_000;
const LAMP: u8 = 1;
const LAMP_STATE: &str = "dali/ctl1/a0/vl/1/state";
const GROUP: u8 = 3;
const LINE_END: u8 = 64;
const GROUP_STATE: &str = "dali/ctl1/a0/group/3/state";
const SILENCE: Duration = Duration::from_millis(300);
const PANEL: u8 = 9;
const PANEL_CONFIG: &str = "homeassistant/event/ctl1/a0_in9_0/config";
const PRESS: &str = "dali/ctl1/a0/in/9/0/state";
const PRESSES_LONGER_THAN_THE_LONGEST_PAUSE: usize = 60;

fn connected_bridge() -> Harness {
    let port = StubHaReadPort::with_lamp(LAMP);
    port.set_button_device(PANEL, 1);
    let settings = HomeAssistantSettingsView { expose_input_devices: true, ..enabled_settings() };
    let h = spawn_bridge(StubSettings::new(settings), port);
    wait_until(|| h.mock.published_on(PANEL_CONFIG).iter().any(|m| !m.payload.is_empty()), WAIT);
    wait_until(|| falls_silent(&h), WAIT);
    h.settle();
    h
}

fn falls_silent(h: &Harness) -> bool {
    let said = h.mock.published().len();
    remains_false_for(|| h.mock.published().len() != said, SILENCE)
}

fn brightness_of(message: &PublishedMessage) -> Option<u64> {
    serde_json::from_slice::<serde_json::Value>(&message.payload).ok()?.get("brightness")?.as_u64()
}

fn levels(h: &Harness) -> Vec<u64> {
    h.mock.published_on(LAMP_STATE).iter().filter_map(brightness_of).collect()
}

fn move_the_slider(h: &Harness, levels: RangeInclusive<u8>) {
    let parked = h.settings.park_worker();
    let steps = levels.len();
    levels.for_each(|level| h.send(h.port.runtime_frame(LAMP, level)));
    h.carried(steps);
    drop(parked);
}

#[test]
fn a_slider_reaches_the_broker_at_the_pace_the_broker_takes_and_ends_on_its_last_level() {
    let h = connected_bridge();
    h.mock.slow_publishes(BROKER_LATENCY);
    let started = Instant::now();
    for (from, to) in SLIDER_WAY {
        move_the_slider(&h, from..=to);
        wait_until(|| levels(&h).last() == Some(&u64::from(to)), WAIT);
    }

    assert_eq!(levels(&h), SLIDER_WAY.map(|(_, to)| u64::from(to)), "the lamp's way is shown while it moves");
    assert!(started.elapsed() >= THREE_SENDINGS_AND_TWO_PAUSES, "a fifth of the time is spent on sending");
    assert!(h.counters.state_pause_ms.load(Ordering::Relaxed) >= PAUSE_AFTER_ONE_STATE_MS);
    assert_eq!(h.counters.bus_coalesced_total.load(Ordering::Relaxed), SUPERSEDED);
}

#[test]
fn a_press_that_came_after_a_change_of_many_lamps_is_told_before_them() {
    let h = connected_bridge();
    let before = h.mock.published().len();
    let parked = h.settings.park_worker();
    h.send(h.port.runtime_frame(LAMP, 40));
    h.send(button_press_frame(PANEL, 0));
    h.carried(2);
    drop(parked);
    wait_until(|| h.mock.published_on(LAMP_STATE).len() == 1, WAIT);
    let topics: Vec<String> = h.mock.published()[before..].iter().map(|m| m.topic.clone()).collect();
    assert_eq!(topics, [PRESS, LAMP_STATE], "an event never waits for a state");
}

#[test]
fn a_flood_of_presses_holds_a_state_back_no_longer_than_the_longest_pause() {
    let h = connected_bridge();
    let parked = h.settings.park_worker();
    h.send(h.port.runtime_frame(LAMP, 40));
    for _ in 0..PRESSES_LONGER_THAN_THE_LONGEST_PAUSE {
        h.send(button_press_frame(PANEL, 0));
    }
    h.carried(PRESSES_LONGER_THAN_THE_LONGEST_PAUSE + 1);
    h.mock.slow_publishes(BROKER_LATENCY);
    drop(parked);
    wait_until(|| h.mock.published_on(PRESS).len() == PRESSES_LONGER_THAN_THE_LONGEST_PAUSE, WAIT);
    let topics: Vec<String> = h.mock.published().iter().map(|m| m.topic.clone()).collect();
    let state = topics.iter().position(|topic| topic == LAMP_STATE).expect("the state was told during the flood");
    let last_press = topics.iter().rposition(|topic| topic == PRESS).expect("a press");
    assert!(state < last_press, "the flood did not starve the state");
}

#[test]
fn a_state_the_broker_refused_is_sent_again_without_a_new_change() {
    let h = connected_bridge();
    h.mock.fail_next_publish_on(LAMP_STATE);
    h.send(h.port.runtime_frame(LAMP, 40));
    wait_until(|| h.counters.publish_failures_total.load(Ordering::Relaxed) == 1, WAIT);
    wait_until(|| levels(&h) == [40], WAIT);
    assert!(h.counters.state_oldest_peak_ms.load(Ordering::Relaxed) >= LONGEST_PAUSE_MS, "it waited since it was refused");
}

fn lit_group(level: u8) -> HaGroupView {
    HaGroupView {
        group_id: GROUP,
        name: "Hall".to_string(),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
        state: HaGroupStateView { commanded: true, any_on: true, brightness: Some(level), ..Default::default() },
    }
}

fn state_of(h: &Harness, lamp: u8) -> Option<u64> {
    h.mock.published_on(&format!("dali/ctl1/a0/vl/{lamp}/state")).last().and_then(brightness_of)
}

fn announce_lamps(h: &Harness, lamps: &[u8]) {
    for lamp in lamps {
        h.port.set_lamp(support::dimmable_lamp(*lamp));
        h.publish(dali2rust_contracts::msg::VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: *lamp });
    }
    let config = |lamp: &u8| h.mock.published_on(&format!("homeassistant/light/ctl1/a0_vl_{lamp}/config"));
    wait_until(|| lamps.iter().all(|lamp| !config(lamp).is_empty()), WAIT);
    wait_until(|| falls_silent(h), WAIT);
}

fn light_a_line(h: &Harness, lamps: &[u8], level: u8) {
    lamps.iter().for_each(|lamp| h.port.set_lamp_state(0, *lamp, LightSetpoint::from_level(level, None)));
    h.send(h.port.commit_of(0, lamps.iter().copied().collect::<IdSet>()));
}

#[test]
fn a_commit_of_many_lamps_is_told_on_the_topic_of_each() {
    let h = connected_bridge();
    let lamps: Vec<u8> = (10..20).collect();
    announce_lamps(&h, &lamps);
    light_a_line(&h, &lamps, 70);
    wait_until(|| lamps.iter().all(|lamp| state_of(&h, *lamp) == Some(70)), WAIT);
}

#[test]
fn a_press_does_not_wait_for_the_end_of_a_long_line_of_states() {
    let h = connected_bridge();
    let lamps: Vec<u8> = (10..LINE_END).collect();
    announce_lamps(&h, &lamps);
    h.mock.slow_publishes(BROKER_LATENCY);
    light_a_line(&h, &lamps, 70);
    wait_until(|| lamps.iter().any(|lamp| state_of(&h, *lamp) == Some(70)), WAIT);
    h.send(button_press_frame(PANEL, 0));
    wait_until(|| lamps.iter().all(|lamp| state_of(&h, *lamp) == Some(70)), WAIT);
    let topics: Vec<String> = h.mock.published().into_iter().map(|message| message.topic).collect();
    let last_of = |found: &dyn Fn(&str) -> bool| topics.iter().rposition(|topic| found(topic));
    let press = last_of(&|topic| topic == PRESS).expect("the press");
    assert!(Some(press) < last_of(&|topic| topic.contains("/vl/")), "the press went between two portions of the line");
}

#[test]
fn a_group_tile_the_broker_refused_is_told_again_without_a_new_change() {
    let h = connected_bridge();
    h.port.set_group(lit_group(10));
    h.publish(dali2rust_contracts::msg::GroupChangedEvent { adapter_id: 0, group_id: GROUP });
    h.send(h.port.runtime_frame(LAMP, 10));
    wait_until(|| h.mock.published_on(GROUP_STATE).last().and_then(brightness_of) == Some(10), WAIT);
    h.port.set_group(lit_group(40));
    h.mock.fail_next_publish_on(GROUP_STATE);
    h.send(h.port.runtime_frame(LAMP, 40));
    wait_until(|| h.counters.publish_failures_total.load(Ordering::Relaxed) == 1, WAIT);
    wait_until(|| h.mock.published_on(GROUP_STATE).last().and_then(brightness_of) == Some(40), WAIT);
}
