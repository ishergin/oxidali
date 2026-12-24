use dali2rust_button_record::{Step, Target};
use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::ses::TransactionPriority;

use crate::rig::*;

const EVENT: Meant = (0x82_8002, 24);
const LAMP: u8 = 20;
const LEVEL: Meant = (0x28FE, 16);
const OTHERS: [Meant; 2] = [(0xA3FF, 16), (0x2905, 16)];
const COLLIDED_AT_MOST: usize = 12;

fn press_all(rig: &mut Rig) {
    for down in [true, false] {
        (0..rig.bus.buttons.len()).for_each(|button| rig.press(button, down));
        rig.bus.run_for(200 * MILLISECOND);
    }
}

struct Crowd {
    rig: Rig,
    masters: [usize; 2],
    foreign: usize,
}

fn crowd(seed: u32) -> Crowd {
    let mut rig = Rig::default();
    rig.bus.add_lamps(&[LAMP]);
    for _ in 0..2 {
        rig.add_button(Some(9), &[]);
    }
    rig.add_button(None, &[Step::Temperature(Target::Short(LAMP), 0x0172)]);
    let masters = [rig.add_master(seed), rig.add_master(seed + 50)];
    let foreign = rig.bus.add_foreign(seed + 90);
    Crowd { rig, masters, foreign }
}

fn everybody_wants_the_line(Crowd { rig, masters, foreign }: &mut Crowd) {
    for &master in &*masters {
        rig.give(master, order(TransactionPriority::UserAction, &[(LEVEL.0 - master as u32, 16)]));
    }
    rig.ask(*foreign, 2, &OTHERS);
    press_all(rig);
    rig.finish(2 * SECOND);
    rig.bus.run_for(SECOND);
}

#[test]
fn masters_queued_up_behind_a_dead_line_all_get_through_when_it_returns() {
    for seed in 1..=12 {
        let mut crowd = crowd(seed);
        crowd.rig.bus.set_power(false);
        crowd.rig.bus.run_for(300 * MILLISECOND);
        crowd.rig.bus.set_power(true);
        let back = crowd.rig.bus.now;
        everybody_wants_the_line(&mut crowd);
        let rig = &crowd.rig;
        assert!(rig.told().iter().all(|told| told.fault.is_none()), "seed {seed}: {:?}", rig.told());
        let others = (Speaker::Foreign(crowd.foreign), &OTHERS[..]);
        let events = [Speaker::Button(0), Speaker::Button(1)].map(|button| (button, &[EVENT][..]));
        for (speaker, frames) in events.into_iter().chain([others]) {
            assert!(rig.find(speaker, frames, back, u64::MAX), "seed {seed}, {speaker:?}\n{}", rig.trace(back));
        }
        let broken = rig.bus.heard.iter().filter(|heard| heard.start > back && heard.frame.is_none()).count();
        assert!(broken <= COLLIDED_AT_MOST, "seed {seed}: {broken} broken frames\n{}", rig.trace(back));
    }
}
