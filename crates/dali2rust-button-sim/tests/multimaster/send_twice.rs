use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::ses::TransactionPriority;

use crate::rig::*;

const DTR0: Meant = (0xA3C8, 16);
const STORE_MAX: Meant = (0x032A, 16);
const OTHERS: Meant = (0xFF05, 16);
const DEVICE_PAIR: Meant = (0x0B_FE1D, 24);
const TRANSFER_PAIR: Meant = (0x0B_FB_0700, 32);
const LAMP: u8 = 1;
// IEC 62386-101 Table 17
const PAIR_GAP_US: u64 = 75 * MILLISECOND;

fn told_to_store() -> Rig {
    let mut rig = Rig::default();
    rig.bus.add_lamps(&[LAMP]);
    let master = rig.add_master(5);
    rig.bus.run_for(100 * MILLISECOND);
    rig.give(master, order(TransactionPriority::Configuration, &[DTR0, STORE_MAX, STORE_MAX]));
    rig
}

fn gap_between_the_pair(rig: &Rig) -> u64 {
    let forward = rig.forward();
    let first = forward.windows(2).rfind(|two| two[0].frame == two[1].frame).expect("a pair");
    first[1].start - first[0].end
}

#[test]
fn a_foreign_frame_between_the_two_has_the_whole_unit_repeated() {
    let mut rig = told_to_store();
    rig.cut_in_after(STORE_MAX, 5_000, OTHERS);
    rig.finish(2 * SECOND);
    assert_eq!(rig.frames(), [DTR0, STORE_MAX, OTHERS, DTR0, STORE_MAX, STORE_MAX], "{}", rig.trace(0));
    assert_eq!(rig.told()[0].fault, None);
}

#[test]
fn a_second_copy_hit_in_flight_is_repeated_only_with_its_first() {
    let mut rig = told_to_store();
    let second = rig.wait_for(STORE_MAX, SECOND).end + 13_900;
    let line = rig.bus.source(Speaker::Controller);
    line.change(second + 3_000, true);
    line.change(second + 5_000, false);
    rig.finish(2 * SECOND);
    assert_eq!(rig.frames(), [DTR0, STORE_MAX, DTR0, STORE_MAX, STORE_MAX], "{}", rig.trace(0));
    assert_eq!(rig.bus.lamp(LAMP).max_level, 0xC8);
}

#[test]
fn both_copies_of_every_length_lie_inside_the_window_of_a_pair() {
    for frame in [STORE_MAX, DEVICE_PAIR, TRANSFER_PAIR] {
        for seed in 1..=10 {
            let mut rig = Rig::default();
            let (master, foreign) = (rig.add_master(seed), rig.bus.add_foreign(seed));
            rig.give(master, order(TransactionPriority::Configuration, &[frame, frame]));
            rig.ask(foreign, 2, &[OTHERS]);
            rig.finish(SECOND);
            assert!(rig.find(Speaker::Master(master), &[frame, frame], 0, u64::MAX), "{}", rig.trace(0));
            let gap = gap_between_the_pair(&rig);
            assert!(gap <= PAIR_GAP_US, "{frame:x?}: {gap} us");
        }
    }
}
