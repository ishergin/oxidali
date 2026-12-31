mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_contracts::msg::{BusCommandPayload, BusEventPayload, NightScope, NightTurnCommand};
use dali2rust_domain::registry::{ClusterFace, HomeAssistantSettingsView};
use dali2rust_domain::rooms::night::{NightCause, NightReadPort};
use dali2rust_domain::rooms::RoomsTrouble;
use dali2rust_test_support::night::ELEVEN_IN_THE_EVENING;
use dali2rust_test_support::{recv_command_matching, recv_event_matching, wait_until, HeldNight};
use support::cluster::{shared_world, FakeCluster};
use support::{enabled_settings, spawn_bridge_at_night, spawn_bridge_at_night_in_cluster, Harness, StubHaReadPort, StubSettings};

const WAIT: Duration = Duration::from_secs(8);
const CONFIG: &str = "homeassistant/switch/ctl1/night/config";
const STATE: &str = "dali/ctl1/house/night/state";
const COMMAND: &str = "dali/ctl1/house/night/set";
const ROOMS: [&str; 2] = ["Hall", "Bedroom"];

fn bridge(night: HeldNight) -> Harness {
    spawn_bridge_at_night(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(1), night)
}

fn told_on(harness: &Harness, topic: &str) -> Vec<String> {
    let published = harness.mock.published_on(topic);
    published.into_iter().map(|message| String::from_utf8_lossy(&message.payload).into_owned()).collect()
}

fn wait_for(harness: &Harness, topic: &str, wanted: impl Fn(&str) -> bool) {
    wait_until(|| told_on(harness, topic).last().is_some_and(|last| wanted(last)), WAIT);
}

fn tell(harness: &Harness) {
    harness.publish(harness.night.night().news());
}

fn turns(harness: &Harness, begins: bool, scope: NightScope) {
    harness.night.turned(begins, scope, NightCause::Screen);
    tell(harness);
}

fn refused(harness: &Harness, count: u32) {
    let counters = Arc::clone(&harness.counters);
    wait_until(move || counters.commands_unroutable_total.load(Ordering::Relaxed) == count, WAIT);
}

#[test]
fn the_switch_is_on_only_while_every_room_is_at_night() {
    let harness = bridge(HeldNight::in_the_evening(&ROOMS));
    wait_for(&harness, CONFIG, |last| last.contains("\"unique_id\":\"ctl1_night\""));
    wait_for(&harness, STATE, |last| last == "OFF");
    turns(&harness, true, NightScope::RoomAndItsOwn(1));
    turns(&harness, true, NightScope::House);
    wait_for(&harness, STATE, |last| last == "ON");
    turns(&harness, false, NightScope::RoomAndItsOwn(2));
    wait_for(&harness, STATE, |last| last == "OFF");
    assert_eq!(told_on(&harness, STATE), ["OFF", "ON", "OFF"], "one room at night says nothing new");
    assert_eq!(told_on(&harness, CONFIG).len(), 1);
}

#[test]
fn the_switch_turns_the_night_of_the_house_and_an_unknown_word_turns_nothing() {
    let harness = bridge(HeldNight::in_the_evening(&ROOMS));
    wait_for(&harness, STATE, |last| last == "OFF");
    harness.mock.deliver(COMMAND, b"dusk");
    harness.mock.deliver(COMMAND, b"on");
    refused(&harness, 2);
    for (word, begins) in [("ON", true), ("OFF", false)] {
        harness.mock.deliver(COMMAND, word.as_bytes());
        let asked = recv_command_matching(&harness.cmd_rx, WAIT, |payload| matches!(payload, BusCommandPayload::NightTurnCommand(_)));
        assert_eq!(asked.payload, NightTurnCommand { begins, scope: NightScope::House }.into(), "{word}: the refused words asked nothing");
    }
}

#[test]
fn a_house_without_rooms_has_no_switch_until_the_first_room() {
    let harness = bridge(HeldNight::in_the_evening(&[]));
    wait_for(&harness, CONFIG, str::is_empty);
    harness.mock.deliver(COMMAND, b"ON");
    refused(&harness, 1);
    harness.night.rooms_are(&ROOMS);
    tell(&harness);
    wait_for(&harness, CONFIG, |last| !last.is_empty());
    wait_for(&harness, STATE, |last| last == "OFF");
    harness.night.rooms_are(&[]);
    tell(&harness);
    wait_for(&harness, CONFIG, str::is_empty);
    wait_for(&harness, STATE, str::is_empty);
}

#[test]
fn rooms_that_could_not_be_read_take_no_switch_away() {
    let night = HeldNight::in_the_evening(&ROOMS);
    night.rooms_are_lost(RoomsTrouble::Unreadable);
    let harness = bridge(night);
    harness.request_republish(1);
    recv_event_matching(&harness.ev_obs_rx, WAIT, |payload| matches!(payload, BusEventPayload::HomeAssistantDiscoveryPublishedEvent(_)));
    harness.mock.deliver(COMMAND, b"ON");
    refused(&harness, 1);
    harness.night.rooms_are(&ROOMS);
    tell(&harness);
    wait_for(&harness, STATE, |last| last == "OFF");
    assert_eq!(told_on(&harness, CONFIG).iter().filter(|config| config.is_empty()).count(), 0);
}

#[test]
fn a_damaged_or_newer_table_is_a_house_without_rooms() {
    for trouble in [RoomsTrouble::Damaged, RoomsTrouble::NewerVersion] {
        let night = HeldNight::in_the_evening(&ROOMS);
        night.rooms_are_lost(trouble);
        let harness = bridge(night);
        wait_for(&harness, CONFIG, str::is_empty);
        wait_for(&harness, STATE, str::is_empty);
    }
}

#[test]
fn the_switch_is_never_under_the_device_of_the_cluster() {
    let cluster = FakeCluster::new(0, &shared_world(), ClusterFace::Publishing);
    let settings = StubSettings::new(enabled_settings());
    let harness = spawn_bridge_at_night_in_cluster(settings, StubHaReadPort::with_lamp(1), (cluster.ports(), HeldNight::in_the_evening(&ROOMS)));
    wait_for(&harness, CONFIG, |last| last.contains("\"identifiers\":[\"ctl1\"]"));
}

#[test]
fn a_new_announcement_names_the_switch_and_the_night_again() {
    let harness = bridge(HeldNight::in_the_evening(&ROOMS));
    wait_for(&harness, STATE, |last| last == "OFF");
    harness.request_republish(1);
    wait_until(|| told_on(&harness, STATE) == ["OFF", "OFF"], WAIT);
    assert_eq!(told_on(&harness, CONFIG).len(), 2);
}

#[test]
fn a_night_refused_while_the_session_opened_is_told_after_a_pause() {
    for topic in [CONFIG, STATE] {
        let settings = StubSettings::new(HomeAssistantSettingsView { enabled: false, ..enabled_settings() });
        let harness = spawn_bridge_at_night(Arc::clone(&settings), StubHaReadPort::with_lamp(1), HeldNight::in_the_evening(&ROOMS));
        harness.mock.fail_next_publish_on(topic);
        settings.set(enabled_settings());
        wait_for(&harness, STATE, |last| last == "OFF");
        assert!(!told_on(&harness, CONFIG).is_empty(), "{topic}");
    }
}

#[test]
fn a_night_not_known_yet_is_told_as_unknown_and_named_once_the_clock_is_set() {
    let harness = bridge(HeldNight::just_started(&ROOMS));
    wait_for(&harness, STATE, |last| last == "None");
    harness.night.clock_says(ELEVEN_IN_THE_EVENING);
    tell(&harness);
    wait_for(&harness, STATE, |last| last == "OFF");
}

#[test]
fn a_night_the_broker_did_not_take_is_told_again() {
    let harness = bridge(HeldNight::in_the_evening(&ROOMS));
    wait_for(&harness, STATE, |last| last == "OFF");
    harness.mock.fail_next_publish_on(STATE);
    turns(&harness, true, NightScope::House);
    wait_for(&harness, STATE, |last| last == "ON");
    harness.mock.fail_next_publish_on(CONFIG);
    harness.night.rooms_are(&[]);
    tell(&harness);
    wait_for(&harness, CONFIG, str::is_empty);
}
