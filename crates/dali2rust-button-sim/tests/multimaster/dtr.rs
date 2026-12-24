use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::ses::TransactionPriority;

use crate::rig::*;

const LAMPS: [u8; 4] = [1, 2, 3, 4];
const ROUNDS: u32 = 30;
const SET_MAX_LEVEL: u32 = 0x2A;
const LOWEST: u32 = 0xC0;

fn stores(lamp: u8, level: u32) -> [Meant; 3] {
    let store = (u32::from(lamp) << 9 | 0x100 | SET_MAX_LEVEL, 16);
    [(0xA300 | level, 16), store, store]
}

#[test]
fn masters_that_all_write_through_dtr0_at_once_never_store_each_others_value() {
    let mut rig = Rig::default();
    rig.bus.add_lamps(&LAMPS);
    let masters = [rig.add_master(31), rig.add_master(32)];
    let foreigners = [rig.bus.add_foreign(33), rig.bus.add_foreign(34)];
    for round in 0..ROUNDS {
        let level = |own: usize| LOWEST + (round * 4 + own as u32) % 0x3E;
        for (own, master) in masters.into_iter().enumerate() {
            rig.give(master, order(TransactionPriority::Configuration, &stores(LAMPS[own], level(own))));
        }
        for (own, foreign) in (2..).zip(foreigners) {
            rig.ask(foreign, 3, &stores(LAMPS[own], level(own)));
        }
        rig.finish(3 * SECOND);
        for (own, &lamp) in LAMPS.iter().enumerate() {
            assert_eq!(u32::from(rig.bus.lamp(lamp).max_level), level(own), "round {round}, lamp {lamp}");
        }
    }
    assert!(rig.told().iter().all(|told| told.fault.is_none()));
    assert!(rig.forward().iter().any(|heard| heard.speakers == [Speaker::Foreign(1)]));
}
