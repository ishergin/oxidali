mod support;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, PublishResult};
use dali2rust_contracts::msg::{BusCommandPayload, LightSetpoint};
use dali2rust_domain::registry::{
    CapabilityFlagsView, HaGroupView, HaInputInstanceView, HaInputView, HaSceneView,
};
use dali2rust_mqtt_runtime::BRIDGE_COALESCE_FROM;
use dali2rust_test_support::{
    command_frame, recv_command_matching, remains_false_for, wait_until,
};
use support::{
    button_press_frame, enabled_settings, registry_event,
    spawn_bridge, spawn_bridge_with_config, StubHaReadPort, StubSettings,
};

const WAIT_S: Duration = Duration::from_secs(8);
const PANEL_BUTTON_CONFIG: &str = "homeassistant/event/ctl1/a0_in0_0/config";
const PANEL_OCCUPANCY_CONFIG: &str = "homeassistant/binary_sensor/ctl1/a0_in0_1/config";
const PANEL_CONFIGS: [&str; 2] = [PANEL_BUTTON_CONFIG, PANEL_OCCUPANCY_CONFIG];
const REPUBLISH_RUN: u64 = 78;
const CHANGES: u8 = 60;
const REGISTRY_LEVEL: u8 = 77;

#[test]
fn the_worker_ends_when_its_bus_stops_whether_the_bridge_is_enabled_or_not() {
    for enabled in [true, false] {
        let settings = StubSettings::new(dali2rust_domain::registry::HomeAssistantSettingsView { enabled, ..enabled_settings() });
        let h = spawn_bridge(settings, StubHaReadPort::with_lamp(1));
        if enabled {
            let mock = Arc::clone(&h.mock);
            wait_until(|| !mock.published().is_empty(), WAIT_S);
        }
        let (_broker_still_held, worker) = h.stop_bus();
        wait_until(|| worker.is_finished(), WAIT_S);
    }
}

#[test]
fn a_backlog_from_a_disabled_period_is_discarded_not_replayed() {
    let settings = StubSettings::new(dali2rust_domain::registry::HomeAssistantSettingsView {
        enabled: false,
        ..enabled_settings()
    });
    let read_port = StubHaReadPort::with_lamp(1);
    let h = spawn_bridge(Arc::clone(&settings) as Arc<StubSettings>, read_port);

    for level in 1..=10u8 {
        assert_eq!(
            h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, level)),
            PublishResult::Queued
        );
    }
    let counters = Arc::clone(&h.counters);
    wait_until(
        move || counters.bus_discarded_total.load(Ordering::Relaxed) >= 10,
        WAIT_S,
    );
    assert!(
        h.counters.bus_discarded_total.load(Ordering::Relaxed) >= 10,
        "a disabled bridge must discard, not accumulate"
    );
    h.port.set_lamp_state(0, 1, LightSetpoint::from_level(REGISTRY_LEVEL, None));

    settings.set(enabled_settings());
    let mock = Arc::clone(&h.mock);
    wait_until(move || !mock.published_on("dali/ctl1/a0/vl/1/state").is_empty(), WAIT_S);
    let mock = Arc::clone(&h.mock);
    assert!(
        remains_false_for(
            move || mock.published_on("dali/ctl1/a0/vl/1/state").len() > 1,
            Duration::from_secs(2),
        ),
        "the discarded backlog was replayed after enabling"
    );
    let stated = h.mock.published_on("dali/ctl1/a0/vl/1/state");
    assert!(
        String::from_utf8_lossy(&stated[0].payload).contains(&format!("\"brightness\":{REGISTRY_LEVEL}")),
        "the session states what the registry holds, not a backlog level: {:?}",
        String::from_utf8_lossy(&stated[0].payload)
    );

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, 42)),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || mock.published_on("dali/ctl1/a0/vl/1/state").len() > 1,
        WAIT_S,
    );
    let states = h.mock.published_on("dali/ctl1/a0/vl/1/state");
    assert_eq!(states.len(), 2, "the session's state and one commit — no backlog");
    assert!(
        states[1].payload.windows(2).any(|w| w == b"42"),
        "the second publish is the fresh commit: {:?}",
        String::from_utf8_lossy(&states[1].payload)
    );
}

#[test]
fn a_discovery_run_keeps_answering_commands_between_batches() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    let h = spawn_bridge(settings, read_port);
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    h.request_republish(77);
    let counters = Arc::clone(&h.counters);
    wait_until(
        move || counters.discovery_published_total.load(Ordering::Relaxed) >= 1,
        WAIT_S,
    );

    h.mock.deliver("dali/ctl1/a0/vl/1/set", br#"{"state":"ON","brightness":180}"#);
    let _command = recv_command_matching(&h.cmd_rx, WAIT_S, |payload| {
        matches!(
            payload,
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(_)
        )
    });

    let counters = Arc::clone(&h.counters);
    wait_until(
        move || counters.discovery_published_total.load(Ordering::Relaxed) >= 80,
        WAIT_S,
    );
    assert!(
        h.counters.discovery_published_total.load(Ordering::Relaxed) >= 80,
        "the run finished: {}",
        h.counters.discovery_published_total.load(Ordering::Relaxed)
    );
    assert_eq!(h.counters.discovery_failed_total.load(Ordering::Relaxed), 0);
}

#[test]
fn a_command_the_broker_kept_is_counted_and_only_a_live_one_reaches_the_bus() {
    const KEPT_LEVEL: u8 = 10;
    const LIVE_LEVEL: u8 = 180;
    let h = spawn_bridge(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(1));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);
    let asks = |level: u8| format!(r#"{{"state":"ON","brightness":{level}}}"#);
    h.mock.deliver_retained("dali/ctl1/a0/vl/1/set", asks(KEPT_LEVEL).as_bytes());
    h.mock.deliver_retained("dali/other/a0/vl/1/set", asks(KEPT_LEVEL).as_bytes());
    h.mock.deliver("dali/ctl1/a0/vl/1/set", asks(LIVE_LEVEL).as_bytes());
    recv_command_matching(&h.cmd_rx, WAIT_S, |payload| {
        let BusCommandPayload::DaliSetTargetStateCommand(command) = payload else { return false };
        assert_eq!(command.setpoint.level, Some(LIVE_LEVEL), "the kept command came first");
        true
    });
    let counted = [&h.counters.commands_received_total, &h.counters.commands_retained_total, &h.counters.commands_unroutable_total];
    assert_eq!(counted.map(|counter| counter.load(Ordering::Relaxed)), [3, 1, 1]);
}

#[test]
fn an_ingress_refused_light_command_is_counted_as_ingress_rejected_not_unroutable() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    let h = spawn_bridge_with_config(
        settings,
        read_port,
        BusConfig {
            commands_ingress: 1,
            ..BusConfig::default()
        },
    );
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flooder = {
        let publisher = h.publisher.clone();
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = publisher.try_publish(BusChannel::Commands, command_frame());
            }
        })
    };
    let counters = Arc::clone(&h.counters);
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || {
            mock.deliver("dali/ctl1/a0/vl/1/set", br#"{"state":"ON","brightness":10}"#);
            counters
                .commands_ingress_rejected_total
                .load(Ordering::Relaxed)
                >= 1
        },
        WAIT_S,
    );
    stop.store(true, Ordering::Relaxed);
    flooder.join().expect("flooder joins");

    assert!(
        h.counters
            .commands_ingress_rejected_total
            .load(Ordering::Relaxed)
            >= 1
    );
    assert_eq!(
        h.counters.commands_unroutable_total.load(Ordering::Relaxed),
        0,
        "an ingress refusal must not read as a topic that matched no entity"
    );
}

const HIDDEN_LAMP_CONFIG: &str = "homeassistant/light/ctl1/a0_vl_2/config";
const SHOWN_LAMP_STATE: &str = "dali/ctl1/a0/vl/1/state";

fn retractions_of_the_hidden_lamp(h: &support::Harness) -> usize {
    h.mock.published_on(HIDDEN_LAMP_CONFIG).iter().filter(|m| m.payload.is_empty()).count()
}

fn hidden_lamp_bridge() -> support::Harness {
    let h = spawn_bridge(StubSettings::new(enabled_settings()), StubHaReadPort::with_lamp(1));
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.published_on(HIDDEN_LAMP_CONFIG).iter().any(|m| m.payload.is_empty()), WAIT_S);
    h
}

fn touch_the_hidden_lamp_and_wait_for_the_shown_one(h: &support::Harness, level: u8) {
    let changed = dali2rust_contracts::msg::VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: 2 };
    assert_eq!(h.publisher.try_publish(BusChannel::Events, registry_event(changed)), PublishResult::Queued);
    assert_eq!(h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, level)), PublishResult::Queued);
    let mock = Arc::clone(&h.mock);
    let wanted = format!("\"brightness\":{level}");
    wait_until(move || mock.published_on(SHOWN_LAMP_STATE).iter().any(|m| String::from_utf8_lossy(&m.payload).contains(&wanted)), WAIT_S);
}

#[test]
fn a_hidden_lamp_is_retracted_once_a_session_however_often_its_record_changes() {
    let h = hidden_lamp_bridge();
    let at_start = retractions_of_the_hidden_lamp(&h);
    for level in [11, 12, 13] {
        touch_the_hidden_lamp_and_wait_for_the_shown_one(&h, level);
    }
    assert_eq!(retractions_of_the_hidden_lamp(&h), at_start, "a record change of a lamp already retracted publishes nothing");
}

#[test]
fn a_republish_retracts_a_hidden_lamp_again() {
    let h = hidden_lamp_bridge();
    touch_the_hidden_lamp_and_wait_for_the_shown_one(&h, 11);
    let before = retractions_of_the_hidden_lamp(&h);
    h.request_republish(REPUBLISH_RUN);
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.published_on(HIDDEN_LAMP_CONFIG).iter().filter(|m| m.payload.is_empty()).count() > before, WAIT_S);
}

#[test]
fn a_group_matrix_change_reannounces_the_groups_config() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_group(HaGroupView {
        group_id: 5,
        name: "Hall".to_string(),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView {
            brightness: true,
            ..Default::default()
        },
        state: Default::default(),
    });
    let h = spawn_bridge(settings, Arc::clone(&read_port));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    assert_eq!(
        h.publisher.try_publish(
            BusChannel::Events,
            registry_event(dali2rust_contracts::msg::GroupMatrixChangedEvent { adapter_id: 0 }),
        ),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || !mock.published_on("homeassistant/light/ctl1/a0_group_5/config").is_empty(),
        WAIT_S,
    );
}

#[test]
fn a_scene_change_refreshes_the_scene_select_options() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_scenes(vec![HaSceneView {
        scene_id: 3,
        name: "Evening".to_string(),
        ha_select_enabled: true,
    }]);
    let h = spawn_bridge(settings, Arc::clone(&read_port));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    let select_config = "homeassistant/select/ctl1/a0_scene_select/config";
    assert_eq!(
        h.publisher.try_publish(
            BusChannel::Events,
            registry_event(dali2rust_contracts::msg::SceneChangedEvent {
                adapter_id: 0,
                scene_id: 3,
            }),
        ),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || {
            mock.published_on(select_config)
                .last()
                .is_some_and(|m| String::from_utf8_lossy(&m.payload).contains("Evening"))
        },
        WAIT_S,
    );

    read_port.set_scenes(vec![HaSceneView {
        scene_id: 3,
        name: "Morning".to_string(),
        ha_select_enabled: true,
    }]);
    assert_eq!(
        h.publisher.try_publish(
            BusChannel::Events,
            registry_event(dali2rust_contracts::msg::SceneChangedEvent {
                adapter_id: 0,
                scene_id: 3,
            }),
        ),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || {
            mock.published_on(select_config)
                .last()
                .is_some_and(|m| String::from_utf8_lossy(&m.payload).contains("Morning"))
        },
        WAIT_S,
    );
}

#[test]
fn a_refused_select_announce_is_retried_rather_than_recorded_as_done() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_scenes(vec![HaSceneView {
        scene_id: 1,
        name: "Evening".to_string(),
        ha_select_enabled: true,
    }]);
    let h = spawn_bridge(settings, read_port);
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    h.mock.fail_next_publishes(3);
    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, 30)),
        PublishResult::Queued
    );
    let counters = Arc::clone(&h.counters);
    wait_until(
        move || counters.publish_failures_total.load(Ordering::Relaxed) >= 3,
        WAIT_S,
    );

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, 31)),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || {
            !mock
                .published_on("homeassistant/select/ctl1/a0_scene_select/config")
                .is_empty()
        },
        WAIT_S,
    );
}

#[test]
fn a_lamp_config_is_never_announced_without_its_availability_mqtt030() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    let h = spawn_bridge(settings, read_port);
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, 42)),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || !mock.published_on("homeassistant/light/ctl1/a0_vl_1/config").is_empty(),
        WAIT_S,
    );

    let avail = h.mock.published_on("dali/ctl1/a0/vl/1/availability");
    assert!(
        !avail.is_empty(),
        "a config that lists an availability topic must publish on it"
    );
    assert_eq!(avail[0].payload, b"online".to_vec());
    assert!(avail[0].retain, "availability must be retained");
}

#[test]
fn a_burst_of_changes_of_one_lamp_is_coalesced_before_the_bridge_works_it_off() {
    let settings = StubSettings::new(enabled_settings());
    let h = spawn_bridge(settings, StubHaReadPort::with_lamp(1));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    for _ in 0..CHANGES {
        h.publish(dali2rust_contracts::msg::VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: 1 });
    }

    let held_and_latest = BRIDGE_COALESCE_FROM + 1;
    let peak = || usize::try_from(h.counters.bus_backlog_peak.load(Ordering::Relaxed)).unwrap_or(usize::MAX);
    wait_until(|| h.counters.bus_coalesced_total.load(Ordering::Relaxed) > 0 && peak() >= held_and_latest, WAIT_S);
    assert_eq!(
        peak(),
        held_and_latest,
        "the bridge merges only behind {BRIDGE_COALESCE_FROM} held frames, so one lamp's burst \
         peaks at those plus its latest change"
    );
}

#[test]
fn an_absent_gear_takes_its_bound_lamp_offline() {
    let settings = StubSettings::new(enabled_settings());
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.bind_to_short(7);
    let h = spawn_bridge(settings, Arc::clone(&read_port));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, h.port.runtime_frame(1, 42)),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || !mock.published_on("dali/ctl1/a0/vl/1/availability").is_empty(),
        WAIT_S,
    );
    assert_eq!(
        h.mock.published_on("dali/ctl1/a0/vl/1/availability")[0].payload,
        b"online".to_vec()
    );

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, h.port.absence_frame(7)),
        PublishResult::Queued
    );
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || {
            mock.published_on("dali/ctl1/a0/vl/1/availability")
                .last()
                .is_some_and(|m| m.payload == b"offline".to_vec())
        },
        WAIT_S,
    );

    let avail = h.mock.published_on("dali/ctl1/a0/vl/1/availability");
    assert_eq!(
        avail.last().expect("an availability publish").payload,
        b"offline".to_vec(),
        "an absence commit must republish availability for the bound lamp"
    );
    assert!(
        avail.last().expect("an availability publish").retain,
        "offline must survive a Home Assistant restart"
    );

    let state = h.mock.published_on("dali/ctl1/a0/vl/1/state");
    assert_eq!(
        state.len(),
        1,
        "a read that reached nobody has no level to report"
    );
}

#[test]
fn a_press_announces_the_config_before_publishing_the_event_mqtt032() {
    let mut view = enabled_settings();
    view.expose_input_devices = true;
    let settings = StubSettings::new(view);
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_button_device(0, 4);
    let h = spawn_bridge(settings, Arc::clone(&read_port));
    let counters = Arc::clone(&h.counters);
    wait_until(move || counters.is_connected(), WAIT_S);

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, button_press_frame(0, 2)),
        PublishResult::Queued
    );

    let mock = Arc::clone(&h.mock);
    wait_until(
        move || !mock.published_on("dali/ctl1/a0/in/0/2/state").is_empty(),
        WAIT_S,
    );

    let config = h.mock.published_on("homeassistant/event/ctl1/a0_in0_2/config");
    assert!(
        !config.is_empty(),
        "a press must announce the entity it publishes for, or it lands nowhere"
    );
    let state = h.mock.published_on("dali/ctl1/a0/in/0/2/state");
    assert_eq!(state[0].payload, br#"{"event_type":"short_press"}"#.to_vec());
    assert!(!state[0].retain, "a button event must not be retained");
}

fn announced_panel() -> (support::Harness, Arc<StubHaReadPort>) {
    let mut view = enabled_settings();
    view.expose_input_devices = true;
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_input_device(HaInputView {
        short_address: 0,
        name: Some("Panel".to_string()),
        ha_expose: true,
        instances: [(0, 1), (1, 3)]
            .map(|(instance_number, instance_type)| HaInputInstanceView {
                instance_number,
                instance_type: Some(instance_type),
                own_switch: false,
            })
            .to_vec(),
    });
    let h = spawn_bridge(StubSettings::new(view), Arc::clone(&read_port));
    for topic in PANEL_CONFIGS {
        wait_for_last_config(&h, topic, |payload| !payload.is_empty());
    }
    (h, read_port)
}

fn wait_for_last_config(h: &support::Harness, topic: &'static str, wanted: fn(&[u8]) -> bool) {
    let mock = Arc::clone(&h.mock);
    wait_until(
        move || mock.published_on(topic).last().is_some_and(|m| m.retain && wanted(&m.payload)),
        WAIT_S,
    );
}

#[test]
fn a_deleted_input_device_retracts_the_config_of_every_instance_it_had() {
    let (h, read_port) = announced_panel();
    read_port.remove_input_device(0);
    let deleted = dali2rust_contracts::msg::InputDeviceChangedEvent { adapter_id: 0, short_address: 0 };
    assert_eq!(h.publisher.try_publish(BusChannel::Events, registry_event(deleted)), PublishResult::Queued);
    for topic in PANEL_CONFIGS {
        wait_for_last_config(&h, topic, <[u8]>::is_empty);
    }
}

#[test]
fn a_republish_retracts_an_input_device_whose_deletion_never_reached_the_bridge() {
    let (h, read_port) = announced_panel();
    read_port.remove_input_device(0);
    h.request_republish(REPUBLISH_RUN);
    for topic in PANEL_CONFIGS {
        wait_for_last_config(&h, topic, <[u8]>::is_empty);
    }
}

fn wait_for_cleared(h: &support::Harness, topic: &'static str) {
    let mock = Arc::clone(&h.mock);
    wait_until(move || mock.published_on(topic).last().is_some_and(|m| m.payload.is_empty() && m.retain), WAIT_S);
}

#[test]
fn a_deleted_group_takes_its_retained_state_with_it() {
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_group(HaGroupView {
        group_id: 5,
        name: "Hall".to_string(),
        ha_entity_enabled: true,
        capabilities: CapabilityFlagsView { brightness: true, ..Default::default() },
        state: Default::default(),
    });
    let h = spawn_bridge(StubSettings::new(enabled_settings()), Arc::clone(&read_port));
    let mock = Arc::clone(&h.mock);
    wait_until(move || !mock.published_on("homeassistant/light/ctl1/a0_group_5/config").is_empty(), WAIT_S);
    read_port.remove_group(5);
    let gone = registry_event(dali2rust_contracts::msg::GroupChangedEvent { adapter_id: 0, group_id: 5 });
    assert_eq!(h.publisher.try_publish(BusChannel::Events, gone), PublishResult::Queued);
    wait_for_cleared(&h, "homeassistant/light/ctl1/a0_group_5/config");
    wait_for_cleared(&h, "dali/ctl1/a0/group/5/state");
}

#[test]
fn a_scene_select_with_no_scene_left_takes_its_retained_state_with_it() {
    let read_port = StubHaReadPort::with_lamp(1);
    read_port.set_scenes(vec![HaSceneView { scene_id: 3, name: "Evening".to_string(), ha_select_enabled: true }]);
    let h = spawn_bridge(StubSettings::new(enabled_settings()), Arc::clone(&read_port));
    let mock = Arc::clone(&h.mock);
    wait_until(move || !mock.published_on("homeassistant/select/ctl1/a0_scene_select/config").is_empty(), WAIT_S);
    read_port.set_scenes(Vec::new());
    let gone = registry_event(dali2rust_contracts::msg::SceneChangedEvent { adapter_id: 0, scene_id: 3 });
    assert_eq!(h.publisher.try_publish(BusChannel::Events, gone), PublishResult::Queued);
    wait_for_cleared(&h, "homeassistant/select/ctl1/a0_scene_select/config");
    wait_for_cleared(&h, "dali/ctl1/a0/scene_select/state");
}
