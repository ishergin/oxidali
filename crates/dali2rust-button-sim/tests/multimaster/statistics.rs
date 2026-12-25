use dali2rust_button_record::statistics::{Counter, COUNTERS, COUNTERS_AT, COUNTER_BYTES, STATISTICS_BANK};
use dali2rust_button_record::{Step, Target};
use dali2rust_button_sim::controller::Answer;
use dali2rust_button_sim::line::{Heard, Meant, Speaker};

use crate::rig::*;
use Counter::*;

const GROUP: u8 = 9;
const ANY: u8 = 0x7F;
const EVENT: Meant = (0x82_8002, 24);
const QUESTION: Meant = (0x93_FE3D, 24);
const LAMP: Target = Target::Short(5);
const OFF: Meant = (0x0B00, 16);
const LAMP_COMMAND: Meant = (0x0B05, 16);
const LOW_MV: u16 = 5_500;
const DEAD_MV: u16 = 4_000;
const NORMAL_MV: u16 = 9_000;
const HELD: u64 = 200 * MILLISECOND;
const QUIET: u64 = 400 * MILLISECOND;

type Counts = [u32; COUNTERS];

fn read(rig: &mut Rig) -> Counts {
    let bytes = rig.bus.read_bank(ANY, STATISTICS_BANK, COUNTERS_AT, COUNTERS * usize::from(COUNTER_BYTES));
    let byte = |answer: &Answer| match answer {
        Answer::Byte(byte) => *byte,
        other => panic!("memory bank 3 answers {other:?}"),
    };
    let word = |four: &[Answer]| four.iter().fold(0, |word, answer| word << 8 | u32::from(byte(answer)));
    core::array::from_fn(|index| word(&bytes[4 * index..][..4]))
}

fn between(before: &Counts, after: &Counts) -> Counts {
    core::array::from_fn(|index| after[index].wrapping_sub(before[index]))
}

fn moved_by(rig: &mut Rig, stimulus: impl FnOnce(&mut Rig)) -> Vec<(Counter, u32)> {
    let (first, second) = (read(rig), read(rig));
    stimulus(rig);
    rig.bus.run_for(QUIET);
    let third = read(rig);
    let moved = between(&between(&first, &second), &between(&second, &third));
    Counter::ALL.into_iter().zip(moved).filter(|&(counter, moved)| counter != Seconds && moved != 0).collect()
}

fn click(rig: &mut Rig) {
    rig.press(0, true);
    rig.bus.run_for(HELD);
    rig.press(0, false);
    rig.bus.run_for(HELD);
}

fn supply(rig: &mut Rig, millivolts: u16) {
    rig.bus.buttons[0].supply_mv = millivolts;
    rig.bus.run_for(50 * MILLISECOND);
}

fn button(group: Option<u8>, steps: &[Step]) -> Rig {
    let mut rig = Rig::default();
    rig.add_button(group, steps);
    rig.bus.run_for(QUIET);
    rig
}

fn event_start(mut rig: Rig) -> u64 {
    read(&mut rig);
    read(&mut rig);
    rig.press(0, true);
    rig.bus.run_for(HELD);
    rig.press(0, false);
    rig.wait_for(EVENT, SECOND).start
}

fn hit_the_event(offset: i64, frame: Meant) -> (Rig, Vec<(Counter, u32)>) {
    let start = event_start(button(Some(GROUP), &[]));
    let mut rig = button(Some(GROUP), &[]);
    let moved = moved_by(&mut rig, |rig| {
        rig.press(0, true);
        rig.bus.run_for(HELD);
        rig.press(0, false);
        let at = start.checked_add_signed(offset).expect("the run is long past its start");
        rig.bus.source(Speaker::Controller).frame(at, frame.0, frame.1);
        rig.bus.run_for(QUIET);
    });
    (rig, moved)
}

#[test]
fn a_reading_counts_itself_and_moves_nothing_else() {
    let mut rig = button(Some(GROUP), &[]);
    let (first, second) = (read(&mut rig), read(&mut rig));
    let mut moved = between(&first, &second);
    let reads = (COUNTERS * usize::from(COUNTER_BYTES)) as u32;
    assert!((1..10).contains(&moved[Seconds as usize]), "{moved:?}");
    moved[Seconds as usize] = 0;
    let mut expected = [0; COUNTERS];
    expected[FramesReceived as usize] = reads + 2;
    expected[CommandsReceived as usize] = 2;
    expected[QueriesReceived as usize] = reads;
    expected[AnswersSent as usize] = reads;
    assert_eq!(moved, expected);
    assert_eq!(moved_by(&mut rig, |_| {}), []);
}

#[test]
fn a_frame_for_the_button_and_one_for_somebody_else_are_told_apart() {
    let mut rig = button(Some(GROUP), &[]);
    let of_others = [LAMP_COMMAND, (0x0B_FE30, 24), (0x02_8002, 24), (0x87_FE17, 24)];
    let moved = moved_by(&mut rig, |rig| of_others.iter().for_each(|&(data, bits)| drop(rig.bus.send(data, bits))));
    assert_eq!(moved, [(FramesReceived, 4)]);
    let moved = moved_by(&mut rig, |rig| {
        rig.bus.command([0xC1, 0x30, 0]);
        rig.bus.command_twice([0xFF, 0xFE, 0x01]);
        rig.bus.command([0xFF, 0x00, 0x62]);
    });
    assert_eq!(moved, [(FramesReceived, 4), (CommandsReceived, 4)]);
    let moved = moved_by(&mut rig, |rig| {
        rig.bus.device_query(ANY, 0x30);
        rig.bus.device_query(ANY, 0x40);
        rig.bus.command([0xFF, 0x00, 0x80]);
        rig.bus.command([0xC1, 0x09, 0x05]);
    });
    assert_eq!(moved, [(FramesReceived, 4), (QueriesReceived, 4), (AnswersSent, 2)]);
}

#[test]
fn a_live_controller_costs_one_question_and_no_action() {
    let mut rig = button(Some(GROUP), &[Step::Off(LAMP)]);
    rig.bus.controllers = vec![GROUP];
    let moved = moved_by(&mut rig, click);
    assert_eq!(moved, [(FramesReceived, 1), (EventsSent, 1), (QueriesSent, 1), (ControllerAnswers, 1)]);
}

#[test]
fn a_silent_controller_costs_two_questions_and_the_button_acts_once() {
    let mut rig = button(Some(GROUP), &[Step::Off(LAMP), Step::Off(Target::Short(6))]);
    let moved = moved_by(&mut rig, click);
    assert_eq!(moved, [(EventsSent, 1), (CommandsSent, 2), (QueriesSent, 2), (ControllerSilences, 2), (ActionsExecuted, 1)]);
}

#[test]
fn one_lost_answer_is_a_silence_without_an_action() {
    let mut rig = button(Some(GROUP), &[Step::Off(LAMP)]);
    let moved = moved_by(&mut rig, |rig| {
        rig.press(0, true);
        rig.bus.run_for(HELD);
        rig.press(0, false);
        rig.wait_for(QUESTION, SECOND);
        rig.bus.controllers = vec![GROUP];
        rig.bus.run_for(QUIET);
    });
    let expected = [
        (FramesReceived, 1), (EventsSent, 1), (QueriesSent, 2), (ControllerAnswers, 1), (ControllerSilences, 1),
    ];
    assert_eq!(moved, expected);
}

#[test]
fn a_button_that_acts_alone_shows_its_actions_and_no_event_or_question() {
    let mut rig = button(None, &[Step::Off(LAMP)]);
    let moved = moved_by(&mut rig, |rig| (0..3).for_each(|_| click(rig)));
    assert_eq!(moved, [(CommandsSent, 3), (ActionsExecuted, 3)]);
}

#[test]
fn a_button_without_an_action_of_its_own_only_tells() {
    let mut rig = button(Some(GROUP), &[]);
    assert_eq!(moved_by(&mut rig, click), [(EventsSent, 1)]);
}

const RUDE: Meant = (0xFFFF, 16);

#[test]
fn a_frame_broken_by_another_master_is_lost_once_and_repeated_once() {
    let (rig, moved) = hit_the_event(5_130, RUDE);
    assert!(rig.bus.heard.iter().any(|heard| heard.frame.is_none() && heard.speakers.len() == 2), "{}", rig.trace(0));
    assert_eq!(moved, [(EventsSent, 1), (Lost, 1), (Repeated, 1), (Collisions, 1)]);
}

#[test]
fn a_frame_given_up_to_another_master_is_counted_as_yielded_and_the_other_frame_as_received() {
    let (rig, moved) = hit_the_event(66, RUDE);
    let survived = |heard: &Heard| heard.frame == Some(RUDE) && heard.speakers.len() == 2;
    assert!(rig.bus.heard.iter().any(survived), "{}", rig.trace(0));
    let expected = [(FramesReceived, 1), (EventsSent, 1), (Lost, 1), (Repeated, 1), (Collisions, 1), (Yielded, 1)];
    assert_eq!(moved, expected);
}

#[test]
fn wherever_the_event_is_hit_it_is_lost_and_repeated_as_often_as_it_collided() {
    for offset in (-1_200..20_000).step_by(211) {
        let (rig, moved) = hit_the_event(offset, RUDE);
        let of = |wanted| moved.iter().find(|&&(counter, _)| counter == wanted).map_or(0, |&(_, count)| count);
        let met = rig.bus.heard.iter().filter(|heard| heard.speakers.len() == 2).count() as u32;
        assert_eq!([EventsSent, Collisions, Lost, Repeated].map(of), [1, met, met, met], "{offset}: {moved:?}");
        assert!(of(Yielded) <= met && met <= 1, "{offset}: {moved:?}");
    }
}

#[test]
fn waiting_for_a_busy_line_is_neither_a_collision_nor_a_loss() {
    let (rig, moved) = hit_the_event(-8_000, LAMP_COMMAND);
    assert!(rig.bus.heard.iter().any(|heard| heard.frame == Some(LAMP_COMMAND)), "{}", rig.trace(0));
    assert_eq!(moved, [(FramesReceived, 1), (EventsSent, 1)]);
}

#[test]
fn a_question_whose_window_a_foreign_frame_took_is_lost_and_is_no_silence() {
    let mut rig = button(Some(GROUP), &[Step::Off(LAMP)]);
    let moved = moved_by(&mut rig, |rig| {
        rig.press(0, true);
        rig.bus.run_for(HELD);
        rig.press(0, false);
        rig.cut_in_after(QUESTION, 5 * MILLISECOND, LAMP_COMMAND);
        rig.bus.controllers = vec![GROUP];
        rig.bus.run_for(QUIET);
    });
    let expected = [
        (FramesReceived, 2), (EventsSent, 1), (QueriesSent, 2), (Lost, 1), (Repeated, 1), (ControllerAnswers, 1),
    ];
    assert_eq!(moved, expected, "{}", rig.trace(0));
}

#[test]
fn a_transmission_cut_by_a_falling_supply_is_lost_once() {
    let mut rig = button(Some(GROUP), &[]);
    let moved = moved_by(&mut rig, |rig| {
        let sent = rig.bus.buttons[0].wire_counts();
        rig.press(0, true);
        rig.bus.run_for(HELD);
        rig.press(0, false);
        while !rig.bus.buttons[0].is_driving() {
            rig.bus.run_for(100);
        }
        supply(rig, DEAD_MV);
        assert_eq!(rig.bus.buttons[0].wire_counts().sent, sent.sent, "the event was cut");
        supply(rig, NORMAL_MV);
        rig.bus.run_for(QUIET);
    });
    assert_eq!(moved, [(EventsSent, 1), (Lost, 1), (Repeated, 1)], "{}", rig.trace(0));
}

#[test]
fn events_beyond_a_full_queue_are_counted_as_discarded() {
    for (clicks, discarded) in [(8, 0), (11, 3)] {
        let mut rig = button(Some(GROUP), &[]);
        let moved = moved_by(&mut rig, |rig| {
            supply(rig, LOW_MV);
            (0..clicks).for_each(|_| click(rig));
            supply(rig, NORMAL_MV);
            rig.bus.run_for(SECOND);
        });
        let expected = [(EventsSent, 8), (EventsDiscarded, discarded)];
        assert_eq!(moved, expected[..if discarded == 0 { 1 } else { 2 }], "{clicks} clicks");
    }
}

#[test]
fn actions_beyond_the_room_for_them_are_counted_as_discarded() {
    for (clicks, discarded) in [(6, 0), (9, 3)] {
        let mut rig = button(None, &[Step::Off(LAMP)]);
        let moved = moved_by(&mut rig, |rig| {
            supply(rig, LOW_MV);
            (0..clicks).for_each(|_| click(rig));
            supply(rig, NORMAL_MV);
            rig.bus.run_for(SECOND);
        });
        let expected = [(CommandsSent, 6), (ActionsDiscarded, discarded), (ActionsExecuted, 6)];
        let expected: Vec<_> = expected.into_iter().filter(|&(_, count)| count != 0).collect();
        assert_eq!(moved, expected, "{clicks} clicks");
        assert_eq!(rig.frames().iter().filter(|&&frame| frame == OFF).count(), 6);
    }
}

fn power_out(rig: &mut Rig, duration: u64) {
    rig.bus.set_power(false);
    rig.bus.run_for(duration);
    rig.bus.set_power(true);
    rig.bus.run_for(5 * SECOND);
}

#[test]
fn an_event_still_waiting_when_the_bus_falls_is_discarded_and_the_count_goes_on() {
    let mut rig = button(Some(GROUP), &[]);
    let moved = moved_by(&mut rig, |rig| {
        supply(rig, LOW_MV);
        click(rig);
        rig.bus.buttons[0].supply_mv = NORMAL_MV;
        power_out(rig, 600 * MILLISECOND);
    });
    assert_eq!(moved, [(EventsDiscarded, 1)]);
}

#[test]
fn a_button_that_lost_its_power_counts_anew_and_says_since_when() {
    let mut rig = button(Some(GROUP), &[]);
    click(&mut rig);
    rig.bus.run_for(60 * SECOND);
    let before = read(&mut rig);
    assert!(before[Seconds as usize] > 60);
    assert_eq!(before[EventsSent as usize], 1);
    power_out(&mut rig, 2 * SECOND);
    let after = read(&mut rig);
    assert!((3..=6).contains(&after[Seconds as usize]), "{after:?}");
    assert_eq!(after[EventsSent as usize], 0);
}

#[test]
fn a_dropped_action_may_belong_to_a_press_the_controller_took() {
    let mut rig = button(Some(GROUP), &[Step::Off(LAMP)]);
    rig.bus.controllers = vec![GROUP];
    let moved = moved_by(&mut rig, |rig| {
        supply(rig, LOW_MV);
        (0..9).for_each(|_| click(rig));
        supply(rig, NORMAL_MV);
        rig.bus.run_for(SECOND);
    });
    let expected = [
        (FramesReceived, 6), (EventsSent, 8), (QueriesSent, 6), (EventsDiscarded, 1), (ActionsDiscarded, 3), (ControllerAnswers, 6),
    ];
    assert_eq!(moved, expected, "nine presses: eight were told, so at least two of the three dropped actions were");
}

#[test]
fn an_action_cut_in_its_pause_is_both_done_and_dropped() {
    let mut rig = button(None, &[Step::Off(LAMP), Step::Pause(3_000), Step::Off(LAMP)]);
    let moved = moved_by(&mut rig, |rig| {
        click(rig);
        power_out(rig, 600 * MILLISECOND);
    });
    assert_eq!(moved, [(CommandsSent, 1), (ActionsDiscarded, 1), (ActionsExecuted, 1)]);
}

fn with_a_past(group: Option<u8>) -> Rig {
    let mut rig = button(group, &[Step::Off(LAMP)]);
    click(&mut rig);
    rig.bus.controllers = vec![GROUP];
    click(&mut rig);
    supply(&mut rig, LOW_MV);
    (0..9).for_each(|_| click(&mut rig));
    supply(&mut rig, NORMAL_MV);
    rig.bus.run_for(20 * SECOND);
    rig
}

#[test]
fn a_survived_power_cut_keeps_every_count_and_adds_all_that_waited() {
    let of_the_button = [Seconds, CommandsSent, ActionsDiscarded, ActionsExecuted];
    let of_the_spare = [EventsSent, QueriesSent, EventsDiscarded, ControllerAnswers, ControllerSilences];
    let spare = ([&of_the_button[..], &of_the_spare].concat(), vec![(EventsDiscarded, 2), (ActionsDiscarded, 2)]);
    let autonomous = (of_the_button.to_vec(), vec![(ActionsDiscarded, 2)]);
    for (group, (moved_before, dropped)) in [(Some(GROUP), spare), (None, autonomous)] {
        let mut rig = with_a_past(group);
        let before = read(&mut rig);
        assert!(moved_before.iter().all(|&counter| before[counter as usize] > 0), "{before:?}");
        let moved = moved_by(&mut rig, |rig| {
            supply(rig, LOW_MV);
            (0..2).for_each(|_| click(rig));
            rig.bus.buttons[0].supply_mv = NORMAL_MV;
            power_out(rig, 600 * MILLISECOND);
        });
        assert_eq!(moved, dropped, "{group:?}");
        assert!(read(&mut rig)[Seconds as usize] >= before[Seconds as usize] + 5, "{group:?}");
    }
}
