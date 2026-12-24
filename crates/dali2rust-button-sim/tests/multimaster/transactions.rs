use dali2rust_button_record::{Step, Target, MAX_STEPS};
use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;

use crate::rig::*;

const LAMP: u8 = 20;
const DTR0: Meant = (0xA310, 16);
const DTR1: Meant = (0xC322, 16);
const ENABLE_DT8: Meant = (0xC108, 16);
const TEMPERATURE: Meant = (0x29E7, 16);
const ACTIVATE: Meant = (0x29E2, 16);
const STAGED: [Meant; 6] = [DTR0, DTR1, ENABLE_DT8, TEMPERATURE, ENABLE_DT8, ACTIVATE];
const OTHERS_DTR0: Meant = (0xA3FF, 16);
const STORE: Meant = (0x292B, 16);
const IN_THE_SETTLE_US: u64 = 6_000;

fn staging_controller(seed: u32) -> (Rig, usize) {
    let mut rig = Rig::default();
    let master = rig.add_master(seed);
    rig.bus.run_for(100 * MILLISECOND);
    rig.give(master, order(TransactionPriority::UserAction, &STAGED));
    (rig, master)
}

#[test]
fn a_controller_repeats_an_interrupted_unit_whole_from_its_prelude() {
    for broken in 0..STAGED.len() - 1 {
        let (mut rig, _) = staging_controller(4);
        for &frame in &STAGED[..broken] {
            rig.wait_for(frame, SECOND);
        }
        rig.cut_in_after(STAGED[broken], IN_THE_SETTLE_US, OTHERS_DTR0);
        rig.finish(SECOND);
        let expected: Vec<_> = STAGED[..=broken].iter().chain([&OTHERS_DTR0]).chain(&STAGED).copied().collect();
        assert_eq!(rig.frames(), expected, "broken after frame {broken}");
        assert_eq!(rig.told()[0].fault, None);
    }
}

// IEC 62386-101 Table 16, Table 21
#[test]
fn a_command_from_a_master_with_a_fast_clock_breaks_a_unit_like_any_other() {
    const FASTEST_HALF_BITS_US: [u64; 2] = [367, 400];
    for (seed, half_bit_us) in (1..=36).flat_map(|seed| FASTEST_HALF_BITS_US.map(|half| (seed, half))) {
        let broken = seed as usize % (STAGED.len() - 1);
        let (mut rig, _) = staging_controller(seed);
        rig.bus.run_for(u64::from(seed) * 137);
        for &frame in &STAGED[..broken] {
            rig.wait_for(frame, SECOND);
        }
        rig.cut_in_at_speed((STAGED[broken], IN_THE_SETTLE_US), OTHERS_DTR0, half_bit_us);
        rig.finish(SECOND);
        let frames = rig.frames();
        let foreign = frames.iter().position(|&frame| frame == OTHERS_DTR0).expect("the foreign command");
        let (behind_it, repeated) = frames[foreign + 1..].split_at(frames.len() - foreign - 1 - STAGED.len());
        assert_eq!(repeated, STAGED, "{half_bit_us} us, seed {seed}\n{}", rig.trace(0));
        assert!(behind_it.len() <= 1, "{half_bit_us} us, seed {seed}\n{}", rig.trace(0));
        assert_eq!(rig.told()[0].fault, None);
    }
}

#[test]
fn a_waiting_master_gets_in_only_after_the_last_frame_of_a_transaction() {
    for seed in 1..=10 {
        let (mut rig, _) = staging_controller(seed);
        let button = rig.bus.add_button(&dali2rust_button_sim::image::Image::new([1, 0], 3, true));
        let foreign = rig.bus.add_foreign(seed);
        rig.wait_for(DTR0, SECOND);
        rig.ask(foreign, 2, &[OTHERS_DTR0, (0x2905, 16)]);
        rig.finish(SECOND);
        let expected: Vec<_> = STAGED.iter().copied().chain([OTHERS_DTR0, (0x2905, 16)]).collect();
        assert_eq!(rig.frames(), expected, "seed {seed}");
        assert_eq!(rig.bus.foreigners[foreign].counts.cut_in, 0);
        let _ = button;
    }
}

#[test]
fn a_button_stays_out_of_a_transaction_and_keeps_others_out_of_its_own() {
    let mut rig = Rig::default();
    rig.bus.add_lamps(&[LAMP]);
    let button = rig.add_button(None, &[Step::Temperature(Target::Short(LAMP), 0x0172)]);
    let (master, foreign) = (rig.add_master(9), rig.bus.add_foreign(10));
    for round in 0..20_u64 {
        let from = rig.bus.now;
        rig.press(button, true);
        rig.bus.run_for(200 * MILLISECOND);
        rig.ask(foreign, 2, &[OTHERS_DTR0, (0x2905, 16), (0x2906, 16)]);
        rig.give(master, order(TransactionPriority::UserAction, &STAGED));
        rig.bus.run_for(round * 11 * MILLISECOND);
        rig.press(button, false);
        rig.finish(2 * SECOND);
        rig.bus.run_for(SECOND);
        let staged = [(0xA372, 16), (0xC301, 16), ENABLE_DT8, TEMPERATURE, ENABLE_DT8, ACTIVATE];
        let now = rig.bus.now;
        assert!(rig.find(Speaker::Button(button), &staged, from, now), "round {round}\n{}", rig.trace(from));
        assert!(rig.find(Speaker::Master(master), &STAGED, from, now), "round {round}\n{}", rig.trace(from));
    }
    assert_eq!(rig.bus.foreigners[foreign].counts.cut_in, 0);
}

#[test]
fn a_controller_with_no_end_of_work_leaves_the_line_to_the_lowest_priority_in_time() {
    // IEC 62386-101 §9.2
    const LONGEST_HOLD_US: u64 = 400 * MILLISECOND;
    const ITS_OWN_FRAME_US: u64 = 60 * MILLISECOND;
    for seed in 1..=10 {
        let mut rig = Rig::default();
        let (master, foreign) = (rig.add_master(seed), rig.bus.add_foreign(seed));
        for round in 0..120 {
            rig.give(master, order(TransactionPriority::UserAction, &[(0x0200 | round, 16)]));
        }
        for _ in 0..4 {
            rig.bus.run_for(500 * MILLISECOND);
            rig.ask(foreign, 5, &[OTHERS_DTR0]);
        }
        rig.finish(20 * SECOND);
        for done in &rig.bus.foreigners[foreign].done {
            let waited = done.finished - done.asked;
            assert!(waited <= LONGEST_HOLD_US + ITS_OWN_FRAME_US, "seed {seed}: waited {waited} us");
        }
    }
}

#[test]
fn an_operator_waits_out_a_long_foreign_transaction() {
    let mut rig = Rig::default();
    let (master, foreign) = (rig.add_master(3), rig.bus.add_foreign(5));
    rig.bus.run_for(100 * MILLISECOND);
    let long: Vec<Meant> = (0..8).map(|value| (0xA300 + value, 16)).collect();
    rig.ask(foreign, 2, &long);
    rig.bus.run_for(20 * MILLISECOND);
    rig.give(master, order(TransactionPriority::UserAction, &[(0x02FE, 16)]));
    rig.finish(3 * SECOND);
    assert_eq!(rig.told()[0].fault, None);
    assert_eq!(rig.frames(), [long, vec![(0x02FE, 16)]].concat());
}

#[test]
fn the_longest_action_of_a_button_is_cut_into_transactions_that_leave_the_line_in_time() {
    const LONGEST_US: u64 = 400 * MILLISECOND;
    let mut rig = Rig::default();
    let button = rig.add_button(None, &[Step::Colour(Target::Short(LAMP), [1, 2, 3]); MAX_STEPS]);
    let from = rig.bus.now;
    for down in [true, false] {
        rig.press(button, down);
        rig.bus.run_for(200 * MILLISECOND);
    }
    rig.bus.run_for(5 * SECOND);
    let frames = rig.by(Speaker::Button(button));
    let transactions: Vec<_> = frames.chunk_by(|_, next| next.idle_before <= LATEST_INNER_SETTLE_US).collect();
    assert_eq!(transactions.len(), MAX_STEPS, "{}", rig.trace(from));
    for frames in transactions {
        let lasted = frames[frames.len() - 1].end - frames[0].start;
        assert!(lasted <= LONGEST_US, "{lasted} us\n{}", rig.trace(from));
    }
}

fn a_unit_stalled_for(stall: u64, seed: u32) -> Vec<Meant> {
    let mut rig = Rig::default();
    let (master, foreign) = (rig.add_master(3), rig.bus.add_foreign(seed));
    rig.bus.run_for(100 * MILLISECOND);
    let (now, berth, mut stalls) = (rig.bus.now, rig.bus.masters[master].berth(), Some(stall));
    rig.bus.masters[master].start(now, move |c| {
        let done = c.unit(|c| {
            send(c, DTR0, false)?;
            stalls.take().into_iter().for_each(|stall| berth.sleep_until(berth.now() + stall));
            send(c, STORE, false)
        });
        assert_eq!(done, Ok(()));
    });
    rig.wait_for(DTR0, SECOND);
    rig.ask(foreign, 2, &[OTHERS_DTR0]);
    rig.finish(SECOND);
    rig.frames()
}

#[test]
fn a_task_that_stalls_inside_a_unit_notices_who_took_the_line_and_repeats_the_unit() {
    const STALL_STEP_US: u64 = 1_700;
    let mut overtaken = 0;
    for step in 1..=40 {
        let stall = u64::from(step) * STALL_STEP_US;
        let frames = a_unit_stalled_for(stall, step);
        overtaken += u32::from(frames.last() != Some(&OTHERS_DTR0));
        let last = frames.iter().rposition(|&frame| frame == STORE).expect("the unit ends with its command");
        assert_eq!(frames[last - 1], DTR0, "a stall of {stall} us: {frames:x?}");
    }
    assert!(overtaken > 0, "no stall let the other master in");
}
