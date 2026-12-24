use dali2rust_button_sim::line::Meant;
use dali2rust_contracts::msg::ProbeAudience;
use dali2rust_dali_runtime::runtime::executor::arbitration::probe_application_controller;
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;

use crate::rig::*;

const GROUP: u8 = 9;
const DISABLE_CONTROLLER: Meant = (0xFF_FE17, 24);
const OTHERS: [Meant; 3] = [(0xA3FF, 16), (0xC300, 16), (0x0705, 16)];
const PROBES: usize = 60;
const BACKLOG_US: u64 = 20 * SECOND;

fn probe(rig: &mut Rig, standby: usize) -> Result<bool, String> {
    rig.run(standby, 2 * SECOND, |c| {
        c.with_wire_class(Some(TransactionPriority::PeriodicQuery), |c| {
            let verdict = probe_application_controller(c, ProbeAudience::Group(GROUP));
            verdict.map(|verdict| verdict.owned).map_err(|fault| format!("{fault:?}"))
        })
    })
}

#[test]
fn a_standby_never_takes_a_busy_controller_for_a_dead_one() {
    for seed in 1..=4 {
        let mut rig = Rig::default();
        let button = rig.add_button(None, &[]);
        let controller = rig.add_bus_unit(seed, Some(GROUP));
        let (standby, foreign) = (rig.add_master(seed + 40), rig.bus.add_foreign(seed + 80));
        rig.bus.run_for(100 * MILLISECOND);
        for round in 0..PROBES {
            rig.ask(foreign, 2 + (round % 4) as u8, &OTHERS);
            rig.give(controller, order(TransactionPriority::UserAction, &[(0x0200 | round as u32, 16)]));
            rig.press(button, round % 2 == 0);
            let owned = probe(&mut rig, standby);
            assert_ne!(owned, Ok(false), "seed {seed}, probe {round}\n{}", rig.trace(rig.bus.now - SECOND));
        }
        rig.ask(foreign, 3, &[DISABLE_CONTROLLER, DISABLE_CONTROLLER]);
        rig.finish(BACKLOG_US);
        assert_eq!(probe(&mut rig, standby), Ok(false), "seed {seed}: nobody is left to answer");
    }
}
