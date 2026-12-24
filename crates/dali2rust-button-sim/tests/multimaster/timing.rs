use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use dali2rust_button_record::{Step, Target};
use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_button_sim::master::{MasterSetup, Poll};
use dali2rust_domain::dali::ses::TransactionPriority;

use crate::rig::*;

const LAMP: u8 = 20;
const NOISE: Meant = (0xA3FF, 16);
const FIRST_OF_TWO: Meant = (0xA310, 16);
const SECOND_OF_TWO: Meant = (0x2920, 16);
const ROUNDS: u32 = 24;
const DISTINCT_DRAWS: usize = 6;

// IEC 62386-101 Table 22
const fn window(priority: u8) -> RangeInclusive<u64> {
    match priority {
        1 => 13_500..=14_700,
        2 => 14_900..=16_100,
        3 => 16_300..=17_700,
        4 => 17_900..=19_300,
        _ => 19_500..=21_100,
    }
}

fn settles(rig: &Rig, speaker: Speaker, frame: Meant) -> Vec<u64> {
    rig.by(speaker).iter().filter(|heard| heard.frame == Some(frame)).map(|heard| heard.idle_before).collect()
}

fn assert_drawn_within(settles: &[u64], priority: u8) {
    assert!(settles.len() >= ROUNDS as usize / 2, "only {} frames to judge", settles.len());
    let outside: Vec<_> = settles.iter().filter(|settle| !window(priority).contains(settle)).collect();
    assert!(outside.is_empty(), "priority {priority}: {outside:?} outside {:?}", window(priority));
    let drawn: BTreeSet<_> = settles.iter().map(|settle| settle / 100).collect();
    assert!(drawn.len() >= DISTINCT_DRAWS, "Table 22 footnote c: {drawn:?} is no random spread");
}

#[test]
fn the_controller_opens_in_the_window_of_its_priority_and_goes_on_at_priority_1() {
    for priority in 2..=5 {
        let class = TransactionPriority::from_priority(priority).expect("a priority");
        let mut rig = Rig::default();
        let (master, foreign) = (rig.add_master(u32::from(priority)), rig.bus.add_foreign(77));
        for _ in 0..ROUNDS {
            rig.ask(foreign, 2, &[NOISE]);
            rig.bus.run_for(10 * MILLISECOND);
            rig.give(master, order(class, &[FIRST_OF_TWO, SECOND_OF_TWO]));
            rig.finish(SECOND);
        }
        let speaker = Speaker::Master(master);
        assert_drawn_within(&settles(&rig, speaker, FIRST_OF_TWO), priority);
        assert_drawn_within(&settles(&rig, speaker, SECOND_OF_TWO), 1);
    }
}

fn settles_after_an_unanswered_question(poll: Poll) -> Vec<u64> {
    const NOBODY: Meant = (0x5190, 16);
    const NEXT: Meant = (0x5191, 16);
    const PHASE_US: u64 = 137;
    let mut rig = Rig::default();
    let master = rig.bus.add_master(MasterSetup { seed: 5, poll, ..MasterSetup::default() });
    for _ in 0..4 * ROUNDS {
        rig.bus.run_for(PHASE_US);
        rig.give(master, Order { asks: true, ..order(TransactionPriority::PeriodicQuery, &[NOBODY, NEXT]) });
        rig.finish(SECOND);
    }
    settles(&rig, Speaker::Master(master), NEXT)
}

#[test]
fn the_frame_after_a_question_nobody_answered_still_goes_at_priority_1() {
    assert_drawn_within(&settles_after_an_unanswered_question(Poll::ParksToNextTick), 1);
}

#[test]
fn a_poll_that_sleeps_a_full_tick_instead_of_parking_to_the_next_one_misses_priority_1() {
    let settles = settles_after_an_unanswered_question(Poll::SleepsAFullTick);
    let late = settles.iter().filter(|settle| *settle > window(1).end()).count();
    assert!(late > 0, "the simulation no longer tells the two sleeps apart: {settles:?}");
}

#[test]
fn a_button_opens_at_priority_2_and_goes_on_at_priority_1() {
    const TEMPERATURE: Meant = (0xA372, 16);
    const TEMPERATURE_HIGH: Meant = (0xC301, 16);
    let mut rig = Rig::default();
    rig.bus.add_lamps(&[LAMP]);
    let button = rig.add_button(None, &[Step::Temperature(Target::Short(LAMP), 0x0172)]);
    let foreign = rig.bus.add_foreign(78);
    for _ in 0..ROUNDS {
        rig.press(button, true);
        rig.bus.run_for(200 * MILLISECOND);
        rig.ask(foreign, 2, &[NOISE]);
        rig.bus.run_for(8 * MILLISECOND);
        rig.press(button, false);
        rig.bus.run_for(SECOND);
    }
    let speaker = Speaker::Button(button);
    assert_drawn_within(&settles(&rig, speaker, TEMPERATURE), 2);
    assert_drawn_within(&settles(&rig, speaker, TEMPERATURE_HIGH), 1);
}

#[test]
fn of_two_waiting_masters_the_higher_priority_goes_first() {
    for (urgent, patient) in [(2, 3), (2, 4), (2, 5), (3, 4), (3, 5), (4, 5)] {
        for seed in 1..=8 {
            let mut rig = Rig::default();
            let masters = [rig.add_master(seed), rig.add_master(seed + 100)];
            let foreign = rig.bus.add_foreign(seed + 200);
            rig.bus.run_for(100 * MILLISECOND);
            rig.ask(foreign, 2, &[NOISE]);
            rig.bus.run_for(10 * MILLISECOND);
            for (master, priority, frame) in [(masters[0], patient, (0x0201, 16)), (masters[1], urgent, (0x0202, 16))] {
                let class = TransactionPriority::from_priority(priority).expect("a priority");
                rig.give(master, order(class, &[frame]));
            }
            rig.finish(SECOND);
            let frames: Vec<_> = rig.forward().iter().map(|heard| heard.frame).collect();
            let expected = [Some(NOISE), Some((0x0202, 16)), Some((0x0201, 16))];
            assert_eq!(frames, expected, "{urgent} before {patient}, seed {seed}\n{}", rig.trace(0));
        }
    }
}
