use std::sync::atomic::Ordering;

use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, DaliRecallLastActiveLevelCommand, DaliSetTargetStateCommand, DaliTargetScope, DeliveryStatus,
    HclTargetScope, LevelSource, LightSetpoint, Origin, PowerState, RuntimeSource,
};
use dali2rust_domain::rooms::{ReachedGear, TableLight, ToldAs};
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_test_support::recv_confirmation_for;

use crate::{
    arc, at, standard, to, to_the_group, warm, Bench, ACTIVATE, AUTOMATIC_ACTIVATION, DEADLINE, ENABLE_DT8, GO_TO_LAST_ACTIVE_LEVEL, GROUP, MORE_THAN_ANY_RETRY,
    OFF, ON, QUIET, SET_TEMPORARY_COLOUR_TEMPERATURE, TOLD,
};

const GROUP_LAST_ACTIVE: u16 = 0x870A;
const NOT_A_FRAME: [u16; 0] = [];
const LINE_AT_90: u16 = 0xFE5A;

type Applied = (DaliTargetScope, Option<u8>, LightSetpoint, LevelSource);

const fn gear(virtual_lamp: Option<u8>, short_address: u8) -> ReachedGear {
    ReachedGear { short_address, virtual_lamp, is_lit: Some(true) }
}

fn outside(gear: &[ReachedGear]) -> Bench {
    let bench = Bench::with(TableLight::AsTold);
    *bench.table.outside.lock().expect("outside lock") = Some(gear.to_vec());
    bench
}

fn in_warm(setpoint: LightSetpoint) -> LightSetpoint {
    LightSetpoint { color: warm(), ..setpoint }
}

fn only_warm() -> LightSetpoint {
    LightSetpoint { power: PowerState::Unknown, level: None, color: warm() }
}

fn answered(bench: &Bench, origin: Origin, command: impl Into<BusCommandPayload>) -> DeliveryStatus {
    bench.publish(TOLD, origin, command);
    recv_confirmation_for(&bench.confirmations, TOLD, DEADLINE).status
}

fn to_the_lamp(setpoint: LightSetpoint) -> DaliSetTargetStateCommand {
    DaliSetTargetStateCommand { virtual_lamp_id: 1, ..to(DaliTargetScope::VirtualLamp, setpoint) }
}

fn told(bench: &Bench, command: impl Into<BusCommandPayload>) {
    assert_eq!(answered(bench, Origin::Hcl, command), DeliveryStatus::Ok);
}

fn applied(bench: &Bench) -> Applied {
    applied_by(bench, RuntimeSource::Hcl)
}

fn applied_by(bench: &Bench, source: RuntimeSource) -> Applied {
    let BusEventPayload::DaliTargetStateAppliedEvent(applied) = bench.event().payload else { panic!("a fact of light") };
    assert_eq!(applied.source, source);
    let named = applied.virtual_lamp_id.or(applied.group_id).or(applied.short_address);
    (applied.scope, named, applied.setpoint, applied.level_source)
}

fn says_nothing(bench: &Bench) {
    assert!(bench.events.recv_timeout(QUIET).is_err(), "a fact of what was not sent");
}

fn after_the_colour(sent: &[u16]) -> &[u16] {
    let staged = sent.iter().position(|frame| *frame == 0x8700 | SET_TEMPORARY_COLOUR_TEMPERATURE).expect("the colour goes to the group");
    assert_eq!(sent[staged + 1..staged + 3], [ENABLE_DT8, 0x8700 | ACTIVATE]);
    &sent[staged + 3..]
}

#[test]
fn a_group_with_a_lamp_of_a_room_gets_the_colour_and_each_lamp_outside_its_level() {
    let bench = outside(&[gear(Some(2), 11), gear(None, 13)]);
    told(&bench, to_the_group(in_warm(at(90))));
    assert_eq!(after_the_colour(&bench.sent()), [arc(11, 90), arc(13, 90)]);
    let own = LevelSource::EachLampItsOwn;
    assert_eq!(applied(&bench), (DaliTargetScope::VirtualLamp, Some(2), at(90), own));
    assert_eq!(applied(&bench), (DaliTargetScope::Short, Some(13), at(90), own));
    assert_eq!(applied(&bench), (DaliTargetScope::Group, Some(GROUP), in_warm(at(90)), LevelSource::OutsideTheRooms));
    says_nothing(&bench);
}

#[test]
fn a_level_without_a_colour_goes_to_the_lamps_outside_and_to_nobody_as_a_group() {
    let bench = outside(&[gear(Some(2), 11)]);
    told(&bench, to_the_group(at(90)));
    assert_eq!(bench.sent(), [arc(11, 90)]);
    let own = LevelSource::EachLampItsOwn;
    assert_eq!(applied(&bench), (DaliTargetScope::VirtualLamp, Some(2), at(90), own));
    assert_eq!(applied(&bench), (DaliTargetScope::Group, Some(GROUP), at(90), LevelSource::OutsideTheRooms));
}

#[test]
fn an_off_of_the_schedule_puts_out_only_the_lamps_outside() {
    let bench = outside(&[gear(Some(2), 11)]);
    told(&bench, to_the_group(OFF));
    assert_eq!(bench.sent(), [arc(11, 0)]);
    assert_eq!(applied(&bench).2, OFF);
}

#[test]
fn a_group_of_the_rooms_alone_gets_the_colour_and_not_a_frame_of_brightness() {
    let bench = outside(&[]);
    told(&bench, to_the_group(in_warm(at(90))));
    assert_eq!(after_the_colour(&bench.sent()), NOT_A_FRAME);
    let whole = |setpoint| (DaliTargetScope::Group, Some(GROUP), setpoint, LevelSource::OutsideTheRooms);
    assert_eq!(applied(&bench), whole(in_warm(at(90))));
    let bench = outside(&[]);
    told(&bench, to_the_group(at(90)));
    assert_eq!(bench.sent(), NOT_A_FRAME);
    assert_eq!(applied(&bench), whole(at(90)), "a neighbour whose lamps are in no room lights them");
}

#[test]
fn the_whole_line_and_the_last_level_keep_to_the_same_rule() {
    let bench = outside(&[gear(Some(2), 11)]);
    told(&bench, to(DaliTargetScope::Broadcast, at(90)));
    assert_eq!(bench.sent(), [arc(11, 90)]);
    let last = |scope, group_id| DaliRecallLastActiveLevelCommand { registry_adapter_id: 0, scope, group_id };
    for command in [last(HclTargetScope::Broadcast, None), last(HclTargetScope::Group, Some(GROUP))] {
        let bench = outside(&[gear(Some(2), 11)]);
        told(&bench, command);
        assert_eq!(bench.sent(), [standard(11, GO_TO_LAST_ACTIVE_LEVEL)]);
        assert_eq!(applied(&bench).2, ON);
    }
}

#[test]
fn a_light_no_room_leads_is_told_as_the_schedule_said() {
    let bench = Bench::with(TableLight::AsTold);
    told(&bench, to(DaliTargetScope::Broadcast, at(90)));
    let last = DaliRecallLastActiveLevelCommand { registry_adapter_id: 0, scope: HclTargetScope::Group, group_id: Some(GROUP) };
    told(&bench, last);
    assert_eq!(bench.sent(), [LINE_AT_90, GROUP_LAST_ACTIVE]);
}

#[test]
fn a_colour_alone_and_a_hand_are_told_as_they_are() {
    let bench = outside(&[gear(Some(2), 11)]);
    told(&bench, to_the_group(only_warm()));
    assert_eq!(after_the_colour(&bench.sent()), NOT_A_FRAME);
    for hand in [Origin::Api, Origin::Mqtt, Origin::Rules, Origin::Rooms, Origin::Cluster] {
        let bench = outside(&[gear(Some(2), 11)]);
        assert_eq!(answered(&bench, hand, to_the_group(at(90))), DeliveryStatus::Ok);
        assert_eq!(bench.sent(), [0x865A], "{hand:?}");
    }
}

#[test]
fn a_schedule_of_a_neighbour_keeps_to_the_rooms_of_this_controller() {
    let to_a_lamp = to_the_lamp(in_warm(at(90)));
    let bench = outside(&[]);
    bench.wire.lock().expect("mock lock").set_persistent_response(AUTOMATIC_ACTIVATION);
    bench.publish(TOLD, Origin::ClusterHcl, to_a_lamp.clone());
    assert_eq!(applied_by(&bench, RuntimeSource::ClusterHcl), (DaliTargetScope::VirtualLamp, Some(1), only_warm(), LevelSource::Told));
    let sent = bench.sent();
    assert!(sent.contains(&standard(10, SET_TEMPORARY_COLOUR_TEMPERATURE)) && !sent.contains(&arc(10, 90)), "{sent:04X?}");
    let bench = outside(&[]);
    let only_a_level = DaliSetTargetStateCommand { setpoint: at(90), ..to_a_lamp };
    assert_eq!(answered(&bench, Origin::ClusterHcl, only_a_level), DeliveryStatus::Ok);
    assert_eq!(bench.sent(), NOT_A_FRAME);
}

#[test]
fn a_new_number_of_a_room_reaches_a_lamp_that_stands_at_the_old_one_and_no_other() {
    let number = DaliSetTargetStateCommand { hold_hcl: false, over_level: Some(80), ..to_the_lamp(at(90)) };
    let bench = outside(&[]);
    bench.table.stands_at.store(80, Ordering::Relaxed);
    bench.publish(TOLD, Origin::Hcl, number.clone());
    assert_eq!(applied(&bench), (DaliTargetScope::VirtualLamp, Some(1), at(90), LevelSource::Told));
    assert_eq!(bench.sent(), [arc(10, 90)]);
    let bench = outside(&[]);
    bench.table.stands_at.store(30, Ordering::Relaxed);
    told(&bench, number);
    assert_eq!(bench.sent(), NOT_A_FRAME, "a lamp a hand moved since stays where it was put");
    says_nothing(&bench);
}

#[test]
fn a_new_number_waiting_in_the_line_does_not_swallow_the_off_of_a_rule() {
    let number = DaliSetTargetStateCommand { hold_hcl: false, over_level: Some(80), ..to_the_lamp(at(90)) };
    let off = DaliSetTargetStateCommand { hold_hcl: false, ..to_the_lamp(OFF) };
    let bench = outside(&[]);
    bench.table.stands_at.store(80, Ordering::Relaxed);
    let wire = bench.wire.lock().expect("mock lock");
    bench.publish(TOLD, Origin::Api, to(DaliTargetScope::Group, at(50)));
    bench.publish(TOLD + 1, Origin::Rules, off);
    bench.publish(TOLD + 2, Origin::Hcl, number);
    drop(wire);
    assert_eq!(recv_confirmation_for(&bench.confirmations, TOLD + 2, DEADLINE).status, DeliveryStatus::Ok);
    assert_eq!(bench.sent(), [0x8632, arc(10, 0)], "the number finds the lamp just told");
}

#[test]
fn what_the_lamps_outside_were_told_is_told_to_the_table() {
    let lamps = [gear(Some(2), 11)];
    let short = DaliAddress::Short(11);
    let told_after = |setpoint| {
        let bench = outside(&lamps);
        told(&bench, to_the_group(setpoint));
        bench.told(to_the_group(ON));
        let (_, just_told) = bench.asked().pop().expect("the table is asked");
        just_told.iter().map(|told| (told.address, told.told)).collect::<Vec<_>>()
    };
    assert_eq!(told_after(at(90)), [(short, ToldAs::Lit)]);
    assert_eq!(told_after(OFF), [(short, ToldAs::Dark)]);
}

#[test]
fn a_lamp_the_wire_never_told_fails_the_command_and_the_group_is_not_called_lit() {
    let bench = outside(&[gear(Some(1), 10), gear(Some(2), 11)]);
    bench.wire.lock().expect("mock lock").expect_forward_frame(arc(10, 90));
    for _ in 0..MORE_THAN_ANY_RETRY {
        bench.wire.lock().expect("mock lock").expect_forward_frame_collision(arc(11, 90));
    }
    assert_eq!(answered(&bench, Origin::Hcl, to_the_group(at(90))), DeliveryStatus::ExecutionFailed);
    assert_eq!(applied(&bench).1, Some(1));
    assert_eq!(bench.failed(), (DaliTargetScope::Group, Some(GROUP)));
}
