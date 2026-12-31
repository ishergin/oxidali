mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterStateChangedEvent, ClusterSubject, GroupMatrixChangedEvent, PhysicalDeviceChangedEvent,
    RoomLightCommand, RoomVerb, VirtualLampChangedEvent,
};
use dali2rust_domain::registry::HomeAssistantSettingsView;
use dali2rust_domain::rooms::masters::FIRST_MASTER_ID;
use dali2rust_domain::rooms::RoomsTrouble;
use dali2rust_test_support::{recv_command_matching, recv_event_matching, remains_false_for, wait_until, HeldNight};
use support::{enabled_settings, spawn_bridge_at_night, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(8);
const LAMP: u8 = 1;
const LAMP_STATE: &str = "dali/ctl1/a0/vl/1/state";
const LEVELS: [u8; 6] = [20, 40, 60, 80, 100, 120];
const LIGHTS_SETTLE_MS: u128 = 500;
const LONGER_THAN_IT_SETTLES: Duration = Duration::from_millis(1_500);
const FLOOR: (&str, Option<bool>) = ("Floor", Some(false));
const HOUSE: (&str, Option<bool>) = ("House", Some(true));

fn bridge(told: &[(&str, Option<bool>)]) -> Harness {
    let night = HeldNight::default();
    night.masters_are(told);
    spawn_bridge_at_night(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(1), night)
}

fn config(number: u8) -> String {
    format!("homeassistant/switch/ctl1/master_{number}/config")
}

fn state(number: u8) -> String {
    format!("dali/ctl1/house/master_{number}/state")
}

fn command(number: u8) -> String {
    format!("dali/ctl1/house/master_{number}/set")
}

fn told_on(harness: &Harness, topic: &str) -> Vec<String> {
    let published = harness.mock.published_on(topic);
    published.into_iter().map(|message| String::from_utf8_lossy(&message.payload).into_owned()).collect()
}

fn wait_for(harness: &Harness, topic: &str, wanted: impl Fn(&str) -> bool) {
    wait_until(|| told_on(harness, topic).last().is_some_and(|last| wanted(last)), WAIT);
}

fn a_lamp_moved(harness: &Harness) {
    harness.publish(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: 1 });
}

fn refused(harness: &Harness, count: u32) {
    let counters = Arc::clone(&harness.counters);
    wait_until(move || counters.commands_unroutable_total.load(Ordering::Relaxed) == count, WAIT);
}

#[test]
fn every_master_switch_is_a_switch_that_follows_its_light() {
    let harness = bridge(&[FLOOR, HOUSE, ("Attic", None)]);
    for (number, name, word) in [(1, "Floor", "OFF"), (2, "House", "ON"), (3, "Attic", "None")] {
        wait_for(&harness, &config(number), |last| last.contains(&format!("\"name\":\"{name}\"")));
        wait_for(&harness, &state(number), |last| last == word);
    }
    wait_for(&harness, &config(4), str::is_empty);
    harness.night.masters_are_lit(&[Some(true), Some(true), Some(false)]);
    a_lamp_moved(&harness);
    wait_for(&harness, &state(1), |last| last == "ON");
    wait_for(&harness, &state(3), |last| last == "OFF");
    assert_eq!(told_on(&harness, &state(2)), ["ON"], "what has not changed is not said again");
}

#[test]
fn a_switch_turns_its_master_and_an_unknown_word_or_number_turns_nothing() {
    let harness = bridge(&[FLOOR, HOUSE]);
    wait_for(&harness, &state(2), |last| last == "ON");
    let unknown = [(command(1), "dusk"), (command(1), "on"), (command(3), "ON"), (command(9), "ON"), (command(0), "OFF")];
    for (topic, word) in &unknown {
        harness.mock.deliver(topic, word.as_bytes());
    }
    refused(&harness, unknown.len() as u32);
    for (number, word, verb) in [(1, "ON", RoomVerb::On), (2, "OFF", RoomVerb::Off)] {
        harness.mock.deliver(&command(number), word.as_bytes());
        let asked = recv_command_matching(&harness.cmd_rx, WAIT, |payload| matches!(payload, BusCommandPayload::RoomLightCommand(_)));
        let expected = RoomLightCommand { room_id: FIRST_MASTER_ID + number - 1, verb };
        assert_eq!(asked.payload, expected.into(), "{word}: the refused words asked nothing");
    }
}

#[test]
fn a_new_name_a_new_master_and_a_deleted_one_reach_home_assistant_by_themselves() {
    let harness = bridge(&[FLOOR]);
    wait_for(&harness, &state(1), |last| last == "OFF");
    harness.night.masters_are(&[("Ground", Some(false)), HOUSE]);
    wait_for(&harness, &config(1), |last| last.contains("\"name\":\"Ground\""));
    wait_for(&harness, &state(2), |last| last == "ON");
    harness.night.masters_are(&[]);
    for topic in [config(1), state(1), config(2), state(2)] {
        wait_for(&harness, &topic, str::is_empty);
    }
    harness.mock.deliver(&command(1), b"ON");
    refused(&harness, 1);
}

#[test]
fn rooms_that_could_not_be_read_take_no_switch_away() {
    let night = HeldNight::default();
    night.rooms_are_lost(RoomsTrouble::Unreadable);
    let harness = spawn_bridge_at_night(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(1), night);
    harness.request_republish(1);
    recv_event_matching(&harness.ev_obs_rx, WAIT, |payload| matches!(payload, BusEventPayload::HomeAssistantDiscoveryPublishedEvent(_)));
    harness.night.masters_are(&[FLOOR]);
    wait_for(&harness, &state(1), |last| last == "OFF");
    assert!(told_on(&harness, &config(1)).iter().all(|config| !config.is_empty()));
}

#[test]
fn anything_that_may_change_which_lamps_burn_asks_for_the_light_of_the_masters() {
    let news: [BusEventPayload; 3] = [
        VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: LAMP }.into(),
        PhysicalDeviceChangedEvent { adapter_id: 0, short_address: LAMP }.into(),
        GroupMatrixChangedEvent { adapter_id: 0 }.into(),
    ];
    let harness = bridge(&[FLOOR]);
    wait_for(&harness, &state(1), |last| last == "OFF");
    for (changed, is_lit) in news.into_iter().zip([true, false, true]) {
        harness.night.masters_are_lit(&[Some(is_lit)]);
        harness.publish(changed);
        wait_for(&harness, &state(1), |last| last == if is_lit { "ON" } else { "OFF" });
    }
}

#[test]
fn a_switch_the_broker_did_not_take_is_told_again() {
    let harness = bridge(&[FLOOR, HOUSE]);
    wait_for(&harness, &state(2), |last| last == "ON");
    harness.mock.fail_next_publish_on(&state(1));
    harness.night.masters_are_lit(&[Some(true), Some(false)]);
    a_lamp_moved(&harness);
    wait_for(&harness, &state(1), |last| last == "ON");
    harness.mock.fail_next_publish_on(&config(1));
    harness.night.masters_are(&[("Ground", Some(true))]);
    wait_for(&harness, &config(1), |last| last.contains("\"name\":\"Ground\""));
}

fn said_of(harness: &Harness, number: u8) -> Vec<String> {
    let of_it = [config(number), state(number)];
    let said = harness.mock.published().into_iter().filter(|said| !said.payload.is_empty());
    said.map(|said| said.topic).filter(|topic| of_it.contains(topic)).collect()
}

#[test]
fn a_switch_home_assistant_was_not_told_of_yet_says_no_state() {
    let harness = bridge(&[FLOOR]);
    wait_for(&harness, &state(1), |last| last == "OFF");
    harness.mock.fail_next_publish_on(&config(2));
    harness.night.masters_are(&[FLOOR, HOUSE]);
    a_lamp_moved(&harness);
    wait_for(&harness, &state(2), |last| last == "ON");
    assert_eq!(said_of(&harness, 2), [config(2), state(2)]);
}

#[test]
fn a_switch_refused_while_the_session_opened_is_told_after_a_pause() {
    for topic in [config(1), state(1)] {
        let settings = StubSettings::new(HomeAssistantSettingsView { enabled: false, ..enabled_settings() });
        let night = HeldNight::default();
        night.masters_are(&[FLOOR]);
        let harness = spawn_bridge_at_night(Arc::clone(&settings), StubHaReadPort::with_lamp(1), night);
        harness.mock.fail_next_publish_on(&topic);
        settings.set(enabled_settings());
        wait_for(&harness, &state(1), |last| last == "OFF");
        assert_eq!(said_of(&harness, 1), [config(1), state(1)], "{topic}");
    }
}

#[test]
fn a_new_announcement_names_the_switches_and_their_light_again_and_takes_nothing_away_twice() {
    let harness = bridge(&[FLOOR, HOUSE]);
    wait_for(&harness, &state(2), |last| last == "ON");
    harness.request_republish(1);
    wait_until(|| told_on(&harness, &state(2)).len() > 1, WAIT);
    recv_event_matching(&harness.ev_obs_rx, WAIT, |payload| matches!(payload, BusEventPayload::HomeAssistantDiscoveryPublishedEvent(_)));
    assert_eq!([state(1), state(2)].map(|topic| told_on(&harness, &topic)), [["OFF", "OFF"], ["ON", "ON"]]);
    assert_eq!([1, 2, 3].map(|number| told_on(&harness, &config(number)).len()), [2, 2, 1]);
}

#[test]
fn lamps_that_change_one_after_another_ask_for_the_light_of_the_masters_no_oftener_than_twice_a_second() {
    let harness = bridge(&[FLOOR]);
    wait_for(&harness, &state(1), |last| last == "OFF");
    let asked = harness.night.light_was_asked();
    let started = Instant::now();
    harness.night.masters_are_lit(&[Some(true)]);
    for level in LEVELS {
        harness.send(harness.port.runtime_frame(LAMP, level));
        wait_for(&harness, LAMP_STATE, |last| last.contains(&format!("\"brightness\":{level}")));
    }
    let sums = harness.night.light_was_asked() - asked;
    let settled = u32::try_from(started.elapsed().as_millis() / LIGHTS_SETTLE_MS).expect("a short test");
    assert!(sums <= settled, "{sums} sums, and the lights settled {settled} times");
    wait_for(&harness, &state(1), |last| last == "ON");
}

#[test]
fn news_of_the_cluster_ask_for_the_light_of_the_masters_only_when_a_channel_may_differ() {
    for (channel, subject, expected) in [
        (None, ClusterSubject::Lamps, false),
        (Some(3), ClusterSubject::Inputs, false),
        (Some(3), ClusterSubject::Lamps, true),
        (Some(3), ClusterSubject::Status, true),
        (Some(3), ClusterSubject::Info, true),
    ] {
        let night = HeldNight::default();
        match channel {
            Some(number) => night.master_leads_a_channel(number),
            None => night.masters_are(&[FLOOR]),
        }
        let harness = spawn_bridge_at_night(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(LAMP), night);
        wait_for(&harness, &state(1), |last| last == "OFF");
        harness.night.masters_are_lit(&[Some(true)]);
        harness.publish(ClusterStateChangedEvent { subject });
        let is_told = || told_on(&harness, &state(1)).last().is_some_and(|last| last == "ON");
        if expected {
            wait_until(is_told, WAIT);
        } else {
            assert!(remains_false_for(is_told, LONGER_THAN_IT_SETTLES), "{subject:?}");
        }
    }
}
