use std::sync::{Arc, Mutex};

use dali2rust_bus::{BusChannel, BusFrame, BusId, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{HclLevelMode, HclOverrideHoldCommand, HclOverrideTarget, HclTargetRow, Origin};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::HclScheduleView;
use dali2rust_domain::rooms::{LampSet, ScheduleSays, SchedulesSayReadPort};
use dali2rust_hcl_runtime::{OverrideLedger, SchedulesSay};

use crate::{broadcast_target, group_target, point, schedule, spawn_harness, Harness, StubClock, StubRegistry, WEDNESDAY};

const MORNING: u16 = 6 * 60;
const EVENING: u16 = 20 * 60;
const MIDDAY: u16 = 12 * 60;
const HALL: u8 = 3;
const SHELF: u8 = 5;

fn of_the_day(id: &str, target: HclTargetRow) -> HclScheduleView {
    let at = |minutes, level| point(i16::try_from(minutes).expect("a minute of a day"), HclLevelMode::Absolute, Some(level), None);
    schedule(id, vec![target], vec![at(MORNING, 200), at(EVENING, 60)])
}

fn registry(schedules: Vec<HclScheduleView>) -> StubRegistry {
    StubRegistry { schedules, membership: vec![(1, 1 << HALL), (2, 1 << HALL | 1 << SHELF), (4, 1 << SHELF)] }
}

fn said_by(schedules: Vec<HclScheduleView>, clock: StubClock, minutes_ago: u16) -> Vec<ScheduleSays> {
    let ledger = Arc::new(Mutex::new(OverrideLedger::new()));
    SchedulesSay::new(Arc::new(registry(schedules)), ledger, Arc::new(clock)).schedules_say(minutes_ago)
}

fn level_of(one: HclScheduleView, clock: StubClock, minutes_ago: u16) -> Option<u8> {
    let said = said_by(vec![one], clock, minutes_ago);
    assert_eq!(said.len(), 1, "a silent schedule is still named");
    said[0].level
}

fn lamps(ids: &[u8]) -> LampSet {
    LampSet::of_adapter(0, ids.iter().fold(0, |all, id| all | 1 << id))
}

#[test]
fn every_schedule_of_brightness_names_its_lamps_and_its_number_in_the_order_of_the_names() {
    let off = HclScheduleView { enabled: false, ..of_the_day("off", group_target(0, &[HALL])) };
    let colour = schedule("colour", vec![group_target(0, &[HALL])], vec![point(0, HclLevelMode::None, None, Some(4_000))]);
    let said = said_by(vec![of_the_day("shelf", group_target(0, &[SHELF])), colour, off, of_the_day("hall", group_target(0, &[HALL]))], StubClock::at(MIDDAY), 0);
    let told: Vec<_> = said.iter().map(|one| (one.schedule_id.as_str(), one.is_enabled, one.lamps, one.level)).collect();
    let (hall, shelf) = (lamps(&[1, 2]), lamps(&[2, 4]));
    assert_eq!(told, [("hall", true, hall, Some(200)), ("off", false, hall, None), ("shelf", true, shelf, Some(200))]);
}

#[test]
fn a_schedule_of_several_groups_and_one_of_the_whole_line_name_all_their_lamps() {
    let said = said_by(vec![of_the_day("both", group_target(0, &[HALL, SHELF])), of_the_day("line", broadcast_target(1))], StubClock::at(MIDDAY), 0);
    assert_eq!(said[0].lamps, lamps(&[1, 2, 4]));
    assert_eq!(said[1].lamps, LampSet::of_adapter(1, u64::MAX));
}

#[test]
fn the_number_is_the_one_of_so_many_minutes_ago() {
    let at_the_evening = || (of_the_day("hall", group_target(0, &[HALL])), StubClock::at(EVENING));
    let ago = |minutes| {
        let (one, clock) = at_the_evening();
        level_of(one, clock, minutes)
    };
    assert_eq!([ago(0), ago(1)], [Some(60), Some(200)]);
}

#[test]
fn two_minutes_before_one_past_midnight_is_the_evening_of_the_day_before() {
    let of_tuesdays = HclScheduleView { active_days_mask: 1 << (WEDNESDAY - 1), ..of_the_day("hall", group_target(0, &[HALL])) };
    assert_eq!(level_of(of_tuesdays.clone(), StubClock::at(1), 2), Some(60));
    assert_eq!(level_of(of_tuesdays.clone(), StubClock::at(1), 1), None);
    let of_sundays = HclScheduleView { active_days_mask: 1 << 6, ..of_tuesdays };
    assert_eq!(level_of(of_sundays, StubClock::at_weekday(0, 0), 1), Some(60));
}

#[test]
fn a_schedule_is_silent_before_its_first_point_on_a_day_off_and_without_a_clock() {
    let hall = || of_the_day("hall", group_target(0, &[HALL]));
    assert_eq!(level_of(hall(), StubClock::at(MORNING - 1), 0), None);
    let another_day = HclScheduleView { active_days_mask: !(1 << WEDNESDAY), ..hall() };
    assert_eq!(level_of(another_day, StubClock::at(MIDDAY), 0), None);
    assert_eq!(level_of(hall(), StubClock::unanchored(), 0), None);
}

#[test]
fn off_the_last_level_and_a_point_without_brightness_are_no_numbers() {
    let ends_with = |last| schedule("hall", vec![group_target(0, &[HALL])], vec![point(0, HclLevelMode::Absolute, Some(200), None), last]);
    let last = i16::try_from(MORNING).expect("a minute of a day");
    let level = |last| level_of(ends_with(last), StubClock::at(MIDDAY), 0);
    assert_eq!(level(point(last, HclLevelMode::Absolute, Some(0), None)), None);
    assert_eq!(level(point(last, HclLevelMode::LastActive, None, None)), None);
    assert_eq!(level(point(last, HclLevelMode::LastActive, Some(90), None)), None);
    assert_eq!(level(point(last, HclLevelMode::None, None, Some(3_000))), None);
}

fn held_now(harness: &Harness) -> LampSet {
    let port = SchedulesSay::new(Arc::new(running()), Arc::clone(&harness.overrides), Arc::new(StubClock::at(MIDDAY)));
    port.schedules_say(0)[0].held
}

fn running() -> StubRegistry {
    registry(vec![of_the_day("hall", group_target(0, &[HALL]))])
}

#[test]
fn a_word_about_a_lamp_holds_it_and_a_word_about_its_group_holds_them_all() {
    let harness = spawn_harness(running(), Arc::new(StubClock::at(MIDDAY)));
    harness.hold(71, HclOverrideTarget::VirtualLamp { virtual_lamp_id: 2 });
    harness.confirmation_for(71);
    assert_eq!(held_now(&harness), lamps(&[2]));
    harness.hold(72, HclOverrideTarget::Group { group_id: HALL });
    harness.confirmation_for(72);
    assert_eq!(held_now(&harness), lamps(&[1, 2]));
    harness.resume(73, HclOverrideTarget::Broadcast);
    harness.confirmation_for(73);
    assert_eq!(held_now(&harness), LampSet::default());
    harness.hold(74, HclOverrideTarget::Broadcast);
    harness.confirmation_for(74);
    assert_eq!(held_now(&harness), LampSet::of_adapter(0, u64::MAX));
}

#[test]
fn a_word_taken_back_leaves_the_hand_that_stood_the_schedule_down() {
    let harness = spawn_harness(running(), Arc::new(StubClock::at(MIDDAY)));
    harness.wait_for_commands(1);
    harness.publish_manual_commit_on_lamp(1);
    crate::wait_for_overrides_started(&harness, 1);
    harness.hold(71, HclOverrideTarget::VirtualLamp { virtual_lamp_id: 2 });
    harness.confirmation_for(71);
    harness.resume(72, HclOverrideTarget::VirtualLamp { virtual_lamp_id: 2 });
    harness.confirmation_for(72);
    assert!(harness.override_view("hall").suspended);
    assert_eq!(held_now(&harness), LampSet::default());
}

#[test]
fn a_hand_that_stood_the_schedule_down_holds_no_lamp() {
    let harness = spawn_harness(running(), Arc::new(StubClock::at(MIDDAY)));
    harness.wait_for_commands(1);
    harness.publish_manual_commit_on_lamp(1);
    crate::wait_for_overrides_started(&harness, 1);
    assert_eq!(held_now(&harness), LampSet::default());
    harness.hold(71, HclOverrideTarget::VirtualLamp { virtual_lamp_id: 2 });
    harness.confirmation_for(71);
    assert_eq!(held_now(&harness), lamps(&[2]));
}

#[test]
fn what_the_other_controller_held_is_no_word() {
    let harness = spawn_harness(running(), Arc::new(StubClock::at(MIDDAY)));
    let imported = HclOverrideHoldCommand { registry_adapter_id: 0, target: HclOverrideTarget::Group { group_id: HALL } };
    let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, 74, BusId::default().0, Some(Origin::Poller), imported);
    assert_eq!(harness.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)), PublishResult::Queued);
    harness.confirmation_for(74);
    assert!(harness.override_view("hall").suspended);
    assert_eq!(held_now(&harness), LampSet::default());
}
