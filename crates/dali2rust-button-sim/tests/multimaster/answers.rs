use dali2rust_button_record::{Step, Target};
use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::frame::ForwardFrame;
use dali2rust_domain::dali::pres::DaliResponse;
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;

use crate::rig::*;

const LAMP: u8 = 20;
const GROUP: u8 = 9;
const EVENT: Meant = (0x82_8002, 24);
const GROUP_QUESTION: Meant = (0x93_FE3D, 24);
const IS_A_CONTROLLER_ACTIVE: Meant = (0xFF_FE3D, 24);
const COMMAND: Meant = (0x2905, 16);
const ASK_LEVEL: u16 = 0x29A0;
const ASK_EVERY_LEVEL: u16 = 0xFFA0;
const OTHERS: Meant = (0xA3FF, 16);
const LEVEL: u8 = 0xFE;
// IEC 62386-101 Table 17
const ANSWER_SETTLE_US: std::ops::RangeInclusive<u64> = 5_500..=10_500;

fn asked(rig: &mut Rig, master: usize, frame: u16) -> Result<DaliResponse, String> {
    rig.run(master, SECOND, move |c| c.send_raw(ForwardFrame(frame), true).map_err(|fault| format!("{fault:?}")))
}

fn lit_lamps(lamps: &[u8]) -> (Rig, usize) {
    let mut rig = Rig::default();
    rig.bus.add_lamps(lamps);
    let master = rig.add_master(6);
    rig.bus.run_for(100 * MILLISECOND);
    (rig, master)
}

#[test]
fn silence_an_answer_and_two_answers_at_once_are_three_different_things() {
    let (mut rig, master) = lit_lamps(&[LAMP, 21]);
    rig.bus.gear_spread_us = MILLISECOND + 200;
    rig.give(master, order(TransactionPriority::UserAction, &[(0x28FE, 16)]));
    rig.finish(SECOND);
    rig.bus.run_for(100 * MILLISECOND);
    assert_eq!(asked(&mut rig, master, ASK_LEVEL), Ok(DaliResponse::Answer(LEVEL)));
    assert_eq!(asked(&mut rig, master, 0x11A0), Ok(DaliResponse::NoAnswer));
    let before = rig.frames().len();
    assert_eq!(asked(&mut rig, master, ASK_EVERY_LEVEL), Ok(DaliResponse::Violation));
    assert_eq!(rig.frames().len(), before + 1, "an overlap of answers is an answer, never asked again");
}

#[test]
fn a_question_whose_window_another_master_took_is_asked_again() {
    for delay in [3_000, 5_000, 6_800, 9_000, 11_000] {
        let (mut rig, master) = lit_lamps(&[LAMP]);
        rig.give(master, question(TransactionPriority::UserAction, (u32::from(ASK_LEVEL), 16)));
        rig.cut_in_after((u32::from(ASK_LEVEL), 16), delay, OTHERS);
        rig.finish(SECOND);
        let asked = rig.frames().iter().filter(|&&frame| frame == (u32::from(ASK_LEVEL), 16)).count();
        assert_eq!(rig.told()[0].fault, None, "{delay} us");
        assert!((1..=2).contains(&asked), "{delay} us\n{}", rig.trace(0));
        let last = rig.bus.heard.last().expect("an answer");
        assert_eq!(last.frame.map(|(_, bits)| bits), Some(BACKWARD_BITS), "{delay} us\n{}", rig.trace(0));
    }
}

fn spare_button(controllers: u32) -> (Rig, usize) {
    let mut rig = Rig::default();
    rig.bus.add_lamps(&[LAMP]);
    let button = rig.add_button(Some(GROUP), &[Step::Max(Target::Short(LAMP))]);
    for seed in 1..=controllers {
        rig.add_bus_unit(seed, Some(GROUP));
    }
    rig.bus.run_for(100 * MILLISECOND);
    rig.bus.heard.clear();
    for down in [true, false] {
        rig.press(button, down);
        rig.bus.run_for(200 * MILLISECOND);
    }
    rig.bus.run_for(SECOND);
    (rig, button)
}

#[test]
fn a_spare_button_yields_to_one_controller_and_to_two_that_answer_at_once() {
    for controllers in [1, 2] {
        let (rig, _) = spare_button(controllers);
        assert_eq!(rig.frames(), [EVENT, GROUP_QUESTION], "{controllers} controllers\n{}", rig.trace(0));
        let answer = rig.bus.heard.last().expect("an answer");
        assert!(ANSWER_SETTLE_US.contains(&answer.idle_before), "{} us", answer.idle_before);
        assert_eq!(answer.speakers.len(), controllers as usize);
    }
    assert_eq!(spare_button(0).0.frames().last(), Some(&COMMAND));
}

#[test]
fn our_answers_keep_their_window_while_other_masters_fill_the_line() {
    let mut rig = Rig::default();
    let unit = rig.add_bus_unit(2, Some(GROUP));
    let (busy, foreign) = (rig.add_master(8), rig.bus.add_foreign(9));
    for round in 0..60 {
        rig.ask(foreign, 2 + round % 4, &[IS_A_CONTROLLER_ACTIVE]);
        rig.give(busy, order(TransactionPriority::UserAction, &[(0x0200 | u32::from(round), 16)]));
        rig.give(unit, order(TransactionPriority::Automatic, &[(0x0400 | u32::from(round), 16)]));
        rig.bus.run_for(90 * MILLISECOND);
    }
    rig.finish(5 * SECOND);
    let heard = &rig.bus.heard;
    let questions = heard.iter().filter(|heard| heard.frame == Some(IS_A_CONTROLLER_ACTIVE)).count();
    assert_eq!(questions, 60);
    for two in heard.windows(2).filter(|two| two[0].frame == Some(IS_A_CONTROLLER_ACTIVE)) {
        assert_eq!(two[1].speakers, [Speaker::Master(unit)], "{}", rig.trace(two[0].start));
        assert!(ANSWER_SETTLE_US.contains(&two[1].idle_before), "{} us", two[1].idle_before);
    }
}

#[test]
fn a_question_that_only_waited_behind_another_masters_frame_is_asked_once() {
    const NOBODY: Meant = (0x5190, 16);
    const TAKEN: Meant = (0xA3FF, 16);
    const STEP_US: u64 = 370;
    for step in 1..=60 {
        let mut rig = Rig::default();
        let (master, foreign) = (rig.add_master(step as u32), rig.bus.add_foreign(77));
        rig.bus.run_for(100 * MILLISECOND);
        rig.ask(foreign, 2, &[TAKEN]);
        rig.bus.run_for(step * STEP_US);
        rig.give(master, question(TransactionPriority::PeriodicQuery, NOBODY));
        rig.finish(SECOND);
        assert_eq!(rig.frames(), [TAKEN, NOBODY], "{} us after the other master began", step * STEP_US);
    }
}

#[test]
fn a_frame_read_late_that_came_before_our_question_does_not_repeat_it() {
    const NOBODY: Meant = (0x5190, 16);
    const TAKEN: Meant = (0xA3FF, 16);
    for held_ms in 35..60 {
        let mut rig = Rig::default();
        let (master, foreign) = (rig.add_master(held_ms as u32), rig.bus.add_foreign(77));
        rig.bus.run_for(100 * MILLISECOND);
        rig.ask(foreign, 2, &[TAKEN]);
        rig.bus.run_for(10 * MILLISECOND);
        let until = rig.bus.now + held_ms * MILLISECOND;
        rig.bus.masters[master].stall_sniffer_until(until);
        rig.give(master, question(TransactionPriority::PeriodicQuery, NOBODY));
        rig.finish(SECOND);
        assert_eq!(rig.frames(), [TAKEN, NOBODY], "the sniffer read it {held_ms} ms later");
    }
}

fn unit_with_a_question(master_seed: u32, answers_after_us: u64) -> Rig {
    const STAGED: Meant = (0xA310, 16);
    let mut rig = Rig::default();
    rig.bus.add_lamps(&[LAMP]);
    rig.bus.gear_answer_us = answers_after_us;
    let master = rig.add_master(master_seed);
    rig.bus.run_for(100 * MILLISECOND + u64::from(master_seed) * 137);
    let frames = [(u32::from(ASK_LEVEL), 16), STAGED];
    rig.give(master, Order { asks: true, ..order(TransactionPriority::UserAction, &frames) });
    rig.finish(SECOND);
    rig
}

// IEC 62386-101 §9.2, Table 20
#[test]
fn an_answer_later_than_a_master_may_wait_breaks_no_transaction() {
    for (seed, late_us) in (1..).zip((12_600..=13_300).step_by(50)) {
        let rig = unit_with_a_question(seed, late_us);
        assert_eq!(rig.told()[0].fault, None, "{late_us} us\n{}", rig.trace(0));
        assert_eq!(rig.frames().len(), 2, "{late_us} us: a late answer writes no register\n{}", rig.trace(0));
    }
}

// IEC 62386-101 Table 20
#[test]
fn the_latest_answer_a_master_must_accept_is_received() {
    const LATEST_US: u64 = 12_300;
    for seed in 1..=60 {
        let (mut rig, master) = lit_lamps(&[LAMP]);
        rig.bus.gear_answer_us = LATEST_US;
        rig.bus.run_for(seed * 137);
        let answer = asked(&mut rig, master, ASK_LEVEL);
        assert!(matches!(answer, Ok(DaliResponse::Answer(_))), "phase {seed}: {answer:?}\n{}", rig.trace(0));
        assert_eq!(rig.frames().len(), 1);
    }
}

#[test]
fn the_table_of_answers_is_ready_after_one_look_at_the_line() {
    const ANY: Meant = (0x0701, 16);
    const ONE_LOOK_BEFORE_THE_QUESTION_ENDS_US: u64 = 28 * MILLISECOND;
    for seed in 1..=8 {
        let mut rig = Rig::default();
        let (unit, foreign) = (rig.add_bus_unit(seed, Some(GROUP)), rig.bus.add_foreign(seed + 50));
        rig.bus.run_for(100 * MILLISECOND);
        rig.ask(foreign, 2, &[ANY, IS_A_CONTROLLER_ACTIVE]);
        let looks_at = rig.wait_for(ANY, SECOND).end + ONE_LOOK_BEFORE_THE_QUESTION_ENDS_US;
        rig.bus.masters[unit].stall_sniffer_until(looks_at);
        rig.finish(SECOND);
        let answer = rig.bus.heard.last().expect("the question at least");
        assert_eq!(answer.speakers, [Speaker::Master(unit)], "seed {seed}\n{}", rig.trace(0));
    }
}
