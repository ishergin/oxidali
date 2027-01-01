use std::sync::atomic::Ordering;
use std::sync::Arc;

use dali2rust_contracts::msg::{ColorMode, ColorValue, HclLevelMode, LightSetpoint, PowerState, RuntimeSource};
use dali2rust_domain::rooms::{LampSet, LampsInRoomsReadPort};

use crate::{
    colour_only_registry, group_target, point, schedule, spawn_harness_with, wait_for_overrides_started, Harness, HarnessOptions,
    StubClock, StubRegistry,
};

const OF_A_ROOM: u8 = 1;
const OUTSIDE: u8 = 2;
const THE_GROUP: u8 = 3;

struct Rooms;

impl LampsInRoomsReadPort for Rooms {
    fn lamps_in_rooms(&self) -> LampSet {
        LampSet::of_adapter(0, 1 << OF_A_ROOM)
    }
}

fn led(level: Option<u8>, kelvin: Option<u16>) -> StubRegistry {
    let level_mode = if level.is_some() { HclLevelMode::Absolute } else { HclLevelMode::None };
    StubRegistry {
        schedules: vec![schedule("evening", vec![group_target(0, &[THE_GROUP])], vec![point(0, level_mode, level, kelvin)])],
        membership: vec![(OF_A_ROOM, 1 << THE_GROUP), (OUTSIDE, 1 << THE_GROUP)],
    }
}

fn running(registry: StubRegistry) -> Harness {
    let options = HarnessOptions { rooms: Arc::new(Rooms), ..HarnessOptions::default() };
    let harness = spawn_harness_with(Arc::new(registry), Arc::new(StubClock::at(600)), options);
    harness.wait_for_commands(1);
    harness
}

fn warm() -> Option<ColorValue> {
    Some(ColorValue { mode: ColorMode::Cct, color_temperature_kelvin: 3_000, ..ColorValue::default() })
}

fn told(harness: &Harness, lamp: u8, level: Option<u8>, color: Option<ColorValue>) {
    let power = if level.is_some() { PowerState::On } else { PowerState::Unknown };
    harness.publish_setpoint_commit_on_lamp(lamp, RuntimeSource::Api, LightSetpoint { power, level, color });
}

fn leaves_it_running(harness: &Harness) {
    harness.wait_for_ticks(2);
    assert_eq!(harness.counters.overrides_started.load(Ordering::Relaxed), 0);
    assert!(!harness.override_view("evening").suspended);
}

#[test]
fn a_hand_on_the_brightness_of_a_lamp_of_a_room_leaves_the_schedule_running() {
    let harness = running(led(Some(80), Some(4_000)));
    told(&harness, OF_A_ROOM, Some(200), None);
    leaves_it_running(&harness);
}

#[test]
fn a_hand_on_the_brightness_of_a_lamp_outside_the_rooms_stands_its_group_down() {
    let harness = running(led(Some(80), Some(4_000)));
    told(&harness, OUTSIDE, Some(200), None);
    wait_for_overrides_started(&harness, 1);
    assert!(harness.override_view("evening").suspended);
}

#[test]
fn a_hand_on_the_colour_of_a_lamp_of_a_room_stands_a_schedule_with_colour_down() {
    let harness = running(led(Some(80), Some(4_000)));
    told(&harness, OF_A_ROOM, None, warm());
    wait_for_overrides_started(&harness, 1);
    assert!(harness.override_view("evening").suspended);
}

#[test]
fn a_hand_on_both_leaves_a_schedule_of_brightness_alone_running() {
    let harness = running(led(Some(80), None));
    told(&harness, OF_A_ROOM, Some(200), warm());
    leaves_it_running(&harness);
}

#[test]
fn a_hand_on_both_stands_a_schedule_of_colour_down() {
    let harness = running(colour_only_registry());
    told(&harness, OF_A_ROOM, Some(200), warm());
    wait_for_overrides_started(&harness, 1);
    assert!(harness.override_view("colour-only").suspended);
}
