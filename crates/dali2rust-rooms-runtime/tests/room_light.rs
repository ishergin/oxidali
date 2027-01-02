use dali2rust_bus::{BusChannel, BusFrame};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, DaliTargetScope, fixed_text_32, PowerState, RegistrySliceReloadedEvent, RoomDeleteCommand, RoomKeyChoiceCommand,
    RoomLightCommand, RoomVerb, RuntimeSource, SetpointDimensions,
};
use dali2rust_contracts::{rules_chain_correlation, rules_chain_depth, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::rooms::{Room, RoomTarget};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_test_support::{publish_queued, recv_command_matching, write_slice};

use bench::sensing::{later, moves, SECOND};
use bench::{lamp, room_of, told, Bench, BATH, BRIGHTER, CHANNEL, DEADLINE, DIMMER, GROUP, HALL, ONLY_OFF, ONLY_ON, PAUSE, TOGGLE};

#[allow(dead_code, reason = "each test crate that includes this module drives a part of it")]
mod bench;
mod support;

#[test]
fn a_press_lights_the_room_lamp_after_lamp_and_the_next_one_puts_it_out_backwards() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.at(999);
    bench.sent_no_more();
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.at(2_000);
    bench.sent(&["3 on 200"]);
    bench.sees(&[1, 2, 3], &[]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    bench.at(4_000);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_press_on_the_way_turns_the_room_back() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3), lamp(4), lamp(5)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.at(2_000);
    bench.sent(&["1 off"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_press_on_the_way_down_lights_the_room_again() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.sees(&[1, 2], &[]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_rule_changes_the_room_in_one_step_and_every_command_carries_the_depth_of_its_chain() {
    const DEPTH: u8 = 3;
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), RoomTarget::Channel(CHANNEL)]);
    let chain = rules_chain_correlation(DEPTH, 9);
    let asks = |correlation_id, verb| {
        let asked = RoomLightCommand { room_id: HALL, verb };
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, None, asked);
        publish_queued(&bench.publisher, BusChannel::Commands, BusFrame::command(envelope));
    };
    asks(chain, RoomVerb::On);
    let first = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_eq!((told(&first.payload).as_str(), first.meta.correlation_id), ("1 on 200", chain));
    let second = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_eq!((told(&second.payload).as_str(), second.meta.correlation_id), ("2 on 200", chain));
    let far = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_ne!(far.meta.correlation_id, chain, "the answer of another node is awaited by its own number");
    assert!(matches!(far.payload, BusCommandPayload::ClusterCommandCommand(sent) if sent.chain_depth == DEPTH));
    bench.press(TOGGLE);
    let pressed = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_eq!(rules_chain_depth(pressed.meta.correlation_id), None, "a key begins no chain");
}

#[test]
fn five_quick_presses_leave_the_state_of_the_last() {
    let bench = Bench::hall(0, &[lamp(1)]);
    for press in 0..5 {
        bench.press(TOGGLE);
        bench.sent(&[if press % 2 == 0 { "1 on 200" } else { "1 off" }]);
    }
    bench.sent_no_more();
}

#[test]
fn a_lamp_still_fading_is_believed_by_the_command_until_somebody_else_moves_it() {
    let bench = Bench::hall(0, &[lamp(1)]);
    *bench.seen.fade_ms.lock().expect("fade lock") = 8_000;
    let level = SetpointDimensions { level: true, color: false };
    bench.sees(&[1], &[]);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    bench.changed(1, RuntimeSource::Rooms, level);
    bench.changed(1, RuntimeSource::Readback, level);
    bench.changed(1, RuntimeSource::Poller, level);
    bench.changed(1, RuntimeSource::Hcl, SetpointDimensions { level: false, color: true });
    bench.at(7_000);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.sees(&[], &[]);
    bench.changed(1, RuntimeSource::Sniffer, level);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.at(17_001);
    bench.sent_no_more();
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_lamp_somebody_turned_before_its_turn_came_is_left_to_them() {
    let hands = [RuntimeSource::Api, RuntimeSource::Mqtt, RuntimeSource::Rules, RuntimeSource::Cluster, RuntimeSource::Sniffer];
    let others = [RuntimeSource::Poller, RuntimeSource::Readback, RuntimeSource::Hcl];
    for source in hands.into_iter().chain(others) {
        let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
        bench.press(ONLY_ON);
        bench.sent(&["1 on 200"]);
        moves(&bench, 2, PowerState::Off, source);
        later(&bench, 2 * SECOND);
        if others.contains(&source) {
            bench.sent(&["2 on 200"]);
        }
        bench.sent(&["3 on 200"]);
        bench.sent_no_more();
    }
}

#[test]
fn a_lamp_somebody_lit_while_its_room_was_going_out_stays_lit() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.sees(&[1, 2, 3], &[]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    moves(&bench, 2, PowerState::On, RuntimeSource::Mqtt);
    later(&bench, 2 * SECOND);
    bench.sent(&["1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_lamp_turned_by_hand_leaves_the_rest_of_its_group_to_the_room() {
    let bench = Bench::hall(PAUSE, &[lamp(1), RoomTarget::Group { adapter_id: 0, id: GROUP }]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
    moves(&bench, 22, PowerState::Off, RuntimeSource::Api);
    later(&bench, SECOND);
    bench.sent(&["20 on 200", "21 on 200", "23 on 200"]);
    bench.sent_no_more();
}

#[test]
fn a_key_that_only_lights_begins_anew_once_a_lamp_was_taken_from_it() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
    moves(&bench, 2, PowerState::Off, RuntimeSource::Api);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
    later(&bench, SECOND);
    bench.sent(&["2 on 200"]);
}

#[test]
fn keys_that_only_light_and_only_put_out_do_not_turn_back() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
    bench.press(ONLY_ON);
    bench.sent_no_more();
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.press(ONLY_OFF);
    bench.sent(&["2 off"]);
    bench.press(ONLY_OFF);
    bench.sent_no_more();
    bench.at(2_000);
    bench.sent(&["1 off"]);
    bench.press(ONLY_OFF);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_key_that_only_puts_out_tells_the_lamps_believed_dark_even_when_the_room_is_going_out() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.sees(&[1, 2], &[]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.press(ONLY_OFF);
    bench.sent(&["1 off", "3 off", "2 off"]);
    bench.sent_no_more();
}

#[test]
fn an_unknown_lamp_is_dark_for_the_direction_and_goes_out_with_the_rest() {
    let bench = Bench::hall(0, &[lamp(1), lamp(2)]);
    bench.sees(&[], &[1, 2]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.press(TOGGLE);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn a_hold_in_the_dark_lights_first_and_then_dims_what_is_lit() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.sent_no_more();
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 up", "2 up"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 down", "2 down"]);
    bench.at(600);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 down", "2 down"]);
    bench.at(800);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 up", "2 up"]);
}

#[test]
fn a_hold_on_the_way_up_lights_the_rest_and_on_the_way_down_stops() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["2 on 200", "3 on 200"]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 up", "2 up", "3 up"]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 down", "2 down"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_key_that_brightens_lights_the_column_from_its_minimum_and_goes_up_each_time() {
    let mut hall = room_of("Hall", PAUSE, &[lamp(1), lamp(2), RoomTarget::Group { adapter_id: 0, id: GROUP }, RoomTarget::Channel(CHANNEL)]);
    hall.rows[1].usual = None;
    let bench = Bench::with(&[(HALL, hall)]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 at its minimum", "group 3 at its minimum", "channel 7 at its minimum"]);
    for (after_ms, made) in [(200, ButtonEvent::LongPressRepeat), (400, ButtonEvent::LongPressStart), (600, ButtonEvent::LongPressStart)] {
        bench.at(after_ms);
        bench.heard(BRIGHTER, made, false);
        bench.sent(&["1 up", "group 3 up", "channel 7 up"]);
    }
    bench.sent_no_more();
}

#[test]
fn a_key_that_dims_goes_down_each_time_and_says_nothing_to_a_dark_room() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.heard(DIMMER, ButtonEvent::LongPressRepeat, false);
    bench.sent_no_more();
    bench.sees(&[2], &[]);
    for after_ms in [200, 400] {
        bench.at(after_ms);
        bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
        bench.sent(&["2 down"]);
        bench.heard(DIMMER, ButtonEvent::LongPressStop, false);
    }
    bench.sent_no_more();
}

#[test]
fn a_key_of_one_way_held_on_the_way_up_lights_the_rest_and_on_the_way_down_stops() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.sent(&["2 on 200", "3 on 200"]);
    bench.at(200);
    bench.heard(DIMMER, ButtonEvent::LongPressRepeat, false);
    bench.sent(&["1 down", "2 down", "3 down"]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    bench.at(400);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up", "2 up"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_key_of_one_way_goes_with_a_room_on_the_same_way() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["2 on 200", "3 on 200"]);
    bench.at(200);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.sent(&["1 up", "2 up", "3 up"]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    bench.at(400);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 down", "2 down"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_big_room_goes_on_lighting_from_its_minimum_when_the_other_key_is_held_too() {
    let twelve: Vec<RoomTarget> = (1..=12).map(lamp).collect();
    let bench = Bench::hall(PAUSE, &twelve);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    let first: Vec<_> = std::iter::from_fn(|| bench.next()).collect();
    assert!(!first.is_empty() && first.len() < twelve.len(), "a part of the room waits for its turn: {first:?}");
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.at(200);
    let mut then = std::iter::from_fn(|| bench.next()).collect::<Vec<_>>();
    bench.at(400);
    then.extend(std::iter::from_fn(|| bench.next()));
    let lit: Vec<_> = first.iter().chain(&then).filter(|told| told.ends_with("at its minimum")).cloned().collect();
    assert_eq!(lit, (1..=12).map(|id| format!("{id} at its minimum")).collect::<Vec<_>>());
    assert!(then.contains(&"1 down".to_owned()), "{then:?}");
}

#[test]
fn a_key_that_switches_the_room_ends_a_hold_that_goes_on() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.sees(&[1, 2], &[]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up", "2 up"]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.at(200);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.sent_no_more();
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up"]);
}

#[test]
fn a_key_let_go_while_the_wire_was_not_ours_is_held_anew() {
    let bench = Bench::hall(PAUSE, &[lamp(1)]);
    bench.sees(&[1], &[]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up"]);
    bench.at(200);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 down"]);
    bench.holds_the_wire(false);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStop, false);
    bench.sent_no_more();
    bench.holds_the_wire(true);
    bench.at(400);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.sent(&["1 up"]);
}

#[test]
fn of_two_keys_held_at_once_the_later_one_acts() {
    let bench = Bench::hall(PAUSE, &[lamp(1)]);
    bench.sees(&[1], &[]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up"]);
    bench.at(200);
    bench.heard(DIMMER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 down"]);
    bench.at(400);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.heard(DIMMER, ButtonEvent::LongPressRepeat, false);
    bench.sent(&["1 down"]);
    bench.heard(DIMMER, ButtonEvent::LongPressStop, false);
    bench.at(600);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.sent_no_more();
    bench.heard(BRIGHTER, ButtonEvent::LongPressStop, false);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 up"]);
}

#[test]
fn a_lamp_that_never_took_the_first_command_of_a_hold_is_seen_dark() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.heard(BRIGHTER, ButtonEvent::LongPressStart, false);
    bench.sent(&["1 at its minimum", "2 at its minimum"]);
    bench.failed(DaliTargetScope::VirtualLamp, 1);
    bench.at(200);
    bench.heard(BRIGHTER, ButtonEvent::LongPressRepeat, false);
    bench.sent(&["2 up"]);
    bench.sent_no_more();
}

#[test]
fn a_hold_sends_no_more_than_the_line_carries() {
    let many: Vec<RoomTarget> = (1..=10).map(lamp).collect();
    let bench = Bench::hall(0, &many);
    bench.sees(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], &[]);
    bench.hold(ButtonEvent::LongPressStart);
    let dimmed: Vec<String> = (1..=10).map(|id| format!("{id} up")).collect();
    let dimmed: Vec<&str> = dimmed.iter().map(String::as_str).collect();
    bench.sent(&dimmed[..8]);
    bench.sent_no_more();
    bench.at(100);
    bench.sent(&dimmed[8..]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent_no_more();
    bench.at(400);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&dimmed[..8]);
    bench.press(ONLY_OFF);
    bench.at(500);
    bench.sent(&["10 off", "9 off", "8 off", "7 off", "6 off", "5 off", "4 off", "3 off"]);
    bench.at(600);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_hold_whose_beginning_was_lost_begins_with_its_first_repeat() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.hold(ButtonEvent::LongPressStop);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 down", "2 down"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 down", "2 down"]);
    bench.sees(&[1, 2], &[]);
    bench.at(4_000);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 up", "2 up"]);
}

#[test]
fn a_lamp_the_line_never_told_is_seen_as_it_is_and_the_next_press_tries_again() {
    let bench = Bench::hall(0, &[lamp(1)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.failed(DaliTargetScope::VirtualLamp, 1);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.failed(DaliTargetScope::VirtualLamp, 2);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
}

#[test]
fn a_group_the_line_never_told_is_tried_again_too() {
    let bench = Bench::hall(0, &[RoomTarget::Group { adapter_id: 0, id: GROUP }]);
    bench.press(TOGGLE);
    bench.sent(&["group 3 on 200"]);
    bench.failed(DaliTargetScope::Group, GROUP);
    bench.press(TOGGLE);
    bench.sent(&["group 3 on 200"]);
}

#[test]
fn a_controller_that_lost_the_wire_leaves_the_room_where_it_is() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.holds_the_wire(false);
    bench.at(500);
    bench.press(ONLY_ON);
    bench.hold(ButtonEvent::LongPressStart);
    bench.at(2_500);
    bench.sent_no_more();
    bench.holds_the_wire(true);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.at(60_000);
    bench.sent_no_more();
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_large_room_is_sent_in_turns() {
    let many: Vec<RoomTarget> = (1..=20).map(lamp).collect();
    let bench = Bench::hall(0, &many);
    let lit: Vec<String> = (1..=20).map(|id| format!("{id} on 200")).collect();
    let lit: Vec<&str> = lit.iter().map(String::as_str).collect();
    bench.press(TOGGLE);
    bench.sent(&lit[..8]);
    bench.sent_no_more();
    bench.at(100);
    bench.sent(&lit[8..16]);
    bench.sent_no_more();
    bench.at(200);
    bench.sent(&lit[16..]);
    bench.sent_no_more();
}

#[test]
fn a_group_and_a_channel_take_one_command_each() {
    let targets = [RoomTarget::Group { adapter_id: 0, id: GROUP }, RoomTarget::Channel(CHANNEL)];
    let bench = Bench::hall(0, &targets);
    bench.press(TOGGLE);
    bench.sent(&["group 3 on 200", "channel 7 on 200"]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["group 3 up", "channel 7 up"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["group 3 down", "channel 7 down"]);
    bench.press(TOGGLE);
    bench.sent(&["channel 7 off", "group 3 off"]);
}

#[test]
fn a_lamp_of_another_adapter_is_told_at_its_own() {
    let far = [RoomTarget::Lamp { adapter_id: 1, id: 1 }, RoomTarget::Group { adapter_id: 1, id: GROUP }];
    let bench = Bench::hall(0, &[lamp(1), far[0], far[1]]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "1 of adapter 1 on 200", "group 3 of adapter 1 on 200"]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 up", "1 of adapter 1 up", "group 3 of adapter 1 up"]);
}

#[test]
fn a_key_pressed_while_a_page_waits_for_it_does_nothing_until_the_wait_is_over() {
    let mut bench = Bench::hall(0, &[lamp(1)]);
    bench.send(RoomKeyChoiceCommand { seconds: 5 });
    bench.done();
    bench.press(TOGGLE);
    bench.at(4_999);
    bench.press(TOGGLE);
    bench.sent_no_more();
    bench.at(5_000);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_press_left_to_the_other_controller_does_nothing() {
    let bench = Bench::hall(0, &[lamp(1)]);
    bench.heard(TOGGLE, ButtonEvent::ShortPress, true);
    bench.heard(TOGGLE, ButtonEvent::DoublePress, false);
    bench.press(TOGGLE + 10);
    bench.sent_no_more();
}

#[test]
fn a_room_an_import_took_away_stops_where_it_is() {
    let mut bench = Bench::with(&[(BATH, room_of("Bath", 0, &[lamp(8)]))]);
    let imported = bench.slices.load(SliceKey::Rooms).expect("stored");
    bench.save(HALL, &room_of("Hall", PAUSE, &[lamp(1), lamp(2)]));
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    write_slice(bench.slices.as_ref(), SliceKey::Rooms, &imported);
    bench.event(RegistrySliceReloadedEvent { slice_name: fixed_text_32("rooms") });
    bench.at(1_000);
    bench.sent_no_more();
}

#[test]
fn a_table_saved_between_two_presses_is_the_one_that_acts() {
    let mut bench = Bench::hall(0, &[lamp(1)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    let mut dimmer = room_of("Hall", 0, &[lamp(1)]);
    dimmer.rows[0].usual = Some(40);
    bench.save(HALL, &dimmer);
    bench.press(TOGGLE);
    bench.sent(&["1 on 40"]);
}

#[test]
fn a_room_whose_light_is_edited_on_the_way_stops_there() {
    let (hall, bath) = (room_of("Hall", PAUSE, &[lamp(1), lamp(2), lamp(3)]), room_of("Bath", 0, &[lamp(8)]));
    let mut bench = Bench::with(&[(HALL, hall.clone()), (BATH, bath)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.save(HALL, &Room { name: "Corridor".into(), ..hall.clone() });
    bench.save(BATH, &room_of("Bath", 0, &[lamp(9)]));
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.save(HALL, &room_of("Hall", PAUSE, &[lamp(1), lamp(2)]));
    bench.at(2_000);
    bench.sent_no_more();
    bench.press(ONLY_ON);
    bench.sent(&["2 on 200", "1 on 200"]);
}

#[test]
fn the_steps_of_a_hold_wait_for_no_room_that_was_edited() {
    let many: Vec<RoomTarget> = (1..=10).map(lamp).collect();
    let mut bench = Bench::hall(0, &many);
    bench.sees(&(1..=10).collect::<Vec<u8>>(), &[]);
    bench.hold(ButtonEvent::LongPressStart);
    for id in 1..=8 {
        bench.sent(&[&format!("{id} up")]);
    }
    bench.save(HALL, &room_of("Hall", 0, &many[..9]));
    bench.at(500);
    bench.sent_no_more();
}

#[test]
fn a_room_deleted_on_the_way_stops_there_and_its_keys_do_nothing() {
    let rooms = [(HALL, room_of("Hall", PAUSE, &[lamp(1), lamp(2)])), (BATH, room_of("Bath", PAUSE, &[lamp(8), lamp(9)]))];
    let mut bench = Bench::with(&rooms);
    bench.bind(ONLY_ON, BATH, RoomVerb::On);
    bench.press(TOGGLE);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200", "8 on 200"]);
    let seen_revision = rooms[0].1.revision();
    bench.send(RoomDeleteCommand { room_id: HALL, seen_revision });
    bench.done();
    bench.at(1_000);
    bench.sent(&["9 on 200"]);
    bench.press(TOGGLE);
    bench.sent_no_more();
}
