use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::ses::TransactionPriority;

use crate::rig::*;

const ROUNDS: u32 = 24;
const EVENT: Meant = (0x82_8002, 24);
const COMMAND: Meant = (0x0355, 16);
const RUDE: [Meant; 4] = [(0x0354, 16), (0xFFFF, 16), (0x0000, 16), (0x83_AA55, 24)];
const STARTED_TOGETHER_US: i64 = 150;
const COMMAND_OFFSETS: std::ops::Range<i64> = -1_200..13_700;
const EVENT_OFFSETS: std::ops::Range<i64> = -1_200..20_400;
const OFFSET_STEP: usize = 37;
// IEC 62386-101 Table 25
const RECOVER_US: std::ops::RangeInclusive<u64> = 4_000..=4_600;
const SHORTEST_SETTLE_US: u64 = 13_400;
const ARBITRATION_PROBE: Meant = (0xFF_FE3D, 24);
const HALF_BIT_ON_THE_WIRE_US: u64 = 416;
const PULSE_US: u64 = 83;
const PULSE_AFTER_EDGE_US: std::ops::Range<u64> = 80..300;
const ANY_PULSE_AFTER_EDGE_US: std::ops::Range<u64> = 80..280;
const PULSE_STEP: usize = 5;
const PULSE_LENGTHS_US: [u64; 5] = [5, 20, 60, 150, 300];
const GROUP_PROBE: Meant = (0x8B_FE3D, 24);
const TWO_RECESSIVE_HALVES_OF_THE_GROUP_PROBE: u64 = 3;
const PEERS_APART_US: std::ops::RangeInclusive<i64> = -60..=60;
const RECESSIVE_HALVES_OF_THE_FIRST_BYTE: std::ops::RangeInclusive<u64> = 1..=17;
const BROKEN_OFF_WITHIN_US: u64 = 2_000;

fn assert_nothing_merged(rig: &Rig, what: &str) {
    assert!(rig.bus.merged.is_empty(), "{what}: a frame nobody sent: {:?}\n{}", rig.bus.merged, rig.trace(0));
}

fn assert_starts_were_settled(rig: &Rig, speaker: Speaker, what: &str) {
    for heard in rig.by(speaker) {
        let settled = RECOVER_US.contains(&heard.idle_before) || heard.idle_before >= SHORTEST_SETTLE_US;
        assert!(settled, "{what}: started after {} us\n{}", heard.idle_before, rig.trace(0));
    }
}

// IEC 62386-101 §9.1.4
fn assert_restarts_follow_a_break(rig: &Rig, seed: u32) {
    let broken = rig.bus.heard.windows(2).filter(|two| two[0].frame.is_none() && two[0].speakers.len() == 2);
    let waits: Vec<u64> = broken.map(|two| two[1].idle_before).collect();
    assert!(!waits.is_empty(), "seed {seed}: the two never met");
    assert!(waits.iter().all(|wait| RECOVER_US.contains(wait)), "seed {seed}: {waits:?}");
}

fn collide(rig: &mut Rig, start: u64, offset: i64, frame: Meant) {
    let at = start.checked_add_signed(offset).expect("the run is long past its start");
    let (data, bits) = frame;
    rig.bus.source(Speaker::Controller).frame(at, data, bits);
}

fn controller_told_to_send() -> (Rig, usize) {
    let mut rig = Rig::default();
    let master = rig.add_master(11);
    rig.bus.run_for(100 * MILLISECOND);
    rig.give(master, order(TransactionPriority::UserAction, &[COMMAND]));
    (rig, master)
}

#[test]
fn a_controller_hit_anywhere_in_its_frame_sends_it_again_whole() {
    let start = controller_told_to_send().0.wait_for(COMMAND, SECOND).start;
    for frame in RUDE {
        for offset in COMMAND_OFFSETS.step_by(OFFSET_STEP) {
            let (mut rig, master) = controller_told_to_send();
            collide(&mut rig, start, offset, frame);
            rig.finish(SECOND);
            let what = format!("{frame:x?} at {offset} us");
            assert_nothing_merged(&rig, &what);
            assert_starts_were_settled(&rig, Speaker::Master(master), &what);
            assert_eq!(rig.told()[0].fault, None, "{what}");
            let heard = rig.forward().iter().any(|heard| {
                heard.frame == Some(COMMAND) && heard.speakers.contains(&Speaker::Master(master))
            });
            assert!(heard, "{what}: told as sent, never heard\n{}", rig.trace(0));
        }
    }
}

fn controller_told_to_ask(frame: Meant) -> (Rig, usize) {
    let mut rig = Rig::default();
    let master = rig.add_master(11);
    rig.bus.run_for(100 * MILLISECOND);
    rig.give(master, order(TransactionPriority::Automatic, &[frame]));
    (rig, master)
}

fn assert_a_pulse_breaks_the_frame_off(frame: Meant, start: u64, after: u64, length: u64) {
    let (mut rig, _) = controller_told_to_ask(frame);
    let at = start + after;
    rig.bus.source(Speaker::Controller).change(at, true);
    rig.bus.source(Speaker::Controller).change(at + length, false);
    rig.finish(SECOND);
    let what = format!("{length} us, {after} us into {frame:x?}\n{}", rig.trace(0));
    let heard = &rig.bus.heard;
    assert!(heard[0].end <= at + BROKEN_OFF_WITHIN_US, "the tail went out: {what}");
    assert!(RECOVER_US.contains(&heard[1].idle_before), "{what}");
    assert_eq!(heard[1].frame, Some(frame), "{what}");
    assert_eq!(rig.told()[0].fault, None, "{what}");
}

#[test]
fn a_pulse_shorter_than_a_tick_breaks_the_frame_off_before_its_tail() {
    let start = controller_told_to_ask(ARBITRATION_PROBE).0.wait_for(ARBITRATION_PROBE, SECOND).start;
    for half in RECESSIVE_HALVES_OF_THE_FIRST_BYTE.step_by(2) {
        for after_edge in PULSE_AFTER_EDGE_US.step_by(PULSE_STEP) {
            let after = half * HALF_BIT_ON_THE_WIRE_US + after_edge;
            assert_a_pulse_breaks_the_frame_off(ARBITRATION_PROBE, start, after, PULSE_US);
        }
    }
}

#[test]
fn a_pulse_of_any_length_in_two_recessive_halves_breaks_the_frame_off() {
    let start = controller_told_to_ask(GROUP_PROBE).0.wait_for(GROUP_PROBE, SECOND).start;
    let edge = TWO_RECESSIVE_HALVES_OF_THE_GROUP_PROBE * HALF_BIT_ON_THE_WIRE_US;
    for length in PULSE_LENGTHS_US {
        for after_edge in (ANY_PULSE_AFTER_EDGE_US.start..HALF_BIT_ON_THE_WIRE_US + ANY_PULSE_AFTER_EDGE_US.end).step_by(PULSE_STEP) {
            assert_a_pulse_breaks_the_frame_off(GROUP_PROBE, start, edge + after_edge, length);
        }
    }
}

#[test]
fn a_peer_with_the_same_question_a_little_apart_breaks_nothing() {
    let start = controller_told_to_ask(ARBITRATION_PROBE).0.wait_for(ARBITRATION_PROBE, SECOND).start;
    for apart in PEERS_APART_US {
        let (mut rig, master) = controller_told_to_ask(ARBITRATION_PROBE);
        collide(&mut rig, start, apart, ARBITRATION_PROBE);
        rig.finish(SECOND);
        let restarts = rig.bus.masters[master].isr().collision_restarts();
        assert_eq!((restarts, rig.bus.heard.len()), (0, 1), "{apart} us\n{}", rig.trace(0));
    }
}

fn button_about_to_tell() -> (Rig, usize) {
    let mut rig = Rig::default();
    let button = rig.add_button(Some(9), &[]);
    rig.press(button, true);
    rig.bus.run_for(200 * MILLISECOND);
    rig.press(button, false);
    (rig, button)
}

#[test]
fn a_button_hit_anywhere_in_its_event_sends_it_again_whole() {
    let start = button_about_to_tell().0.wait_for(EVENT, SECOND).start;
    for frame in RUDE {
        for offset in EVENT_OFFSETS.step_by(OFFSET_STEP) {
            let (mut rig, button) = button_about_to_tell();
            collide(&mut rig, start, offset, frame);
            rig.bus.run_for(SECOND);
            let what = format!("{frame:x?} at {offset} us");
            if offset <= STARTED_TOGETHER_US {
                assert_nothing_merged(&rig, &what);
            }
            assert_starts_were_settled(&rig, Speaker::Button(button), &what);
            let told = rig.by(Speaker::Button(button)).iter().any(|heard| heard.frame == Some(EVENT));
            assert!(told, "{what}\n{}", rig.trace(0));
        }
    }
}

#[test]
fn two_controllers_that_always_want_the_line_together_both_get_it() {
    const LOST_AT_MOST: usize = 20;
    let (mut lost, mut orders) = (0, 0);
    for seed in 1..=20 {
        let mut rig = Rig::default();
        let masters = [rig.add_master(seed), rig.add_master(seed + 1_000)];
        for round in 0..ROUNDS {
            for (master, own) in masters.into_iter().zip([0x0200, 0x0400]) {
                rig.give(master, order(TransactionPriority::UserAction, &[(own | round, 16)]));
            }
        }
        rig.finish(10 * SECOND);
        assert_restarts_follow_a_break(&rig, seed);
        for told in rig.told() {
            orders += 1;
            match told.fault.as_deref() {
                None => assert!(rig.find(Speaker::Master(told.master), &told.order.frames, told.asked, told.finished)),
                Some("Collision") => lost += 1,
                Some(other) => panic!("seed {seed}: {other}"),
            }
        }
    }
    assert!(lost * LOST_AT_MOST <= orders, "{lost} of {orders} commands lost every one of their attempts");
}
