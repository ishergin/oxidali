use std::sync::Arc;

use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_contracts::msg::{ColorMode, ColorValue, LightSetpoint, PowerState};
use dali2rust_dali_runtime::runtime::controller::BACKGROUND_YIELD_BUDGET_MS;
use dali2rust_dali_runtime::runtime::executor::target_state::{
    apply_short_target_state, AssertRgbwafControl, ColorWritePolicy, RepairAutoActivation,
};
use dali2rust_domain::dali::controller::LineWait;
use dali2rust_domain::dali::frame::ForwardFrame;
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;
use dali2rust_platform::dali::{WireActivity, WireLease, WirePriority, YieldGranularity};

use crate::rig::*;

const LAMPS: [u8; 3] = [1, 2, 3];
const OPERATOR: Meant = (0x02FE, 16);
const OTHERS: [Meant; 3] = [(0xA3FF, 16), (0xC300, 16), (0x0705, 16)];
// IEC 62386-101 §9.2
const FOREIGN_TRANSACTION_MS: u64 = 100;
const OWN_EXCHANGE_MS: u64 = 60;

fn poll_until_an_operator_comes(rig: &mut Rig, master: usize, gate: &Arc<WireActivity>) {
    let lease = WireLease::new(Arc::clone(gate), WirePriority::Unattended, YieldGranularity::Frame);
    let now = rig.bus.now;
    rig.bus.masters[master].start(now, move |c| {
        c.with_wire_class(Some(TransactionPriority::PeriodicQuery), |c| {
            c.with_wire_lease(lease, |c| {
                let asked = |c: &mut dali2rust_button_sim::master::Controller, lamp: u8| {
                    c.send_raw(ForwardFrame(u16::from(lamp) << 9 | 0x1A0), true)
                };
                while LAMPS.iter().all(|&lamp| asked(c, lamp).is_ok()) {}
            });
        });
    });
}

#[test]
fn background_reads_never_hold_an_operator_back_even_beside_another_master() {
    let mut rig = Rig::default();
    rig.bus.add_lamps(&LAMPS);
    let (master, foreign) = (rig.add_master(41), rig.bus.add_foreign(42));
    let gate = Arc::new(WireActivity::new());
    for round in 0..60 {
        poll_until_an_operator_comes(&mut rig, master, &gate);
        rig.bus.run_for((200 + 7 * round) * MILLISECOND);
        if round % 2 == 0 {
            rig.ask(foreign, 4, &OTHERS);
            rig.bus.run_for(round * MILLISECOND);
        }
        gate.note_arrival(WirePriority::Interactive);
        rig.give(master, order(TransactionPriority::UserAction, &[OPERATOR]));
        rig.finish(SECOND);
        let told = rig.told().pop().expect("the operator's order was told");
        assert_eq!(told.fault, None);
        let waited_ms = (told.finished - told.asked) / MILLISECOND;
        let limit = BACKGROUND_YIELD_BUDGET_MS + FOREIGN_TRANSACTION_MS + OWN_EXCHANGE_MS;
        assert!(waited_ms <= limit, "round {round}: waited {waited_ms} ms of {limit}\n{}", rig.trace(told.asked - 50_000));
    }
}

#[test]
fn a_button_is_heard_soon_by_the_side_of_a_master_of_its_own_priority_that_never_rests() {
    const PRESSES: usize = 80;
    const RIVALS_ERRANDS: usize = 40;
    const LOST_IN_A_ROW: usize = 9;
    let mut rig = Rig::default();
    let button = rig.add_button(None, &[]);
    let master = rig.add_master(43);
    rig.bus.run_for(100 * MILLISECOND);
    for press in 0..PRESSES {
        rig.press(button, true);
        rig.bus.run_for(100 * MILLISECOND);
        for value in 0..RIVALS_ERRANDS as u32 {
            rig.give(master, order(TransactionPriority::Configuration, &[(0x0200 | value, 16)]));
        }
        rig.press(button, false);
        while !rig.bus.buttons[button].wants_the_line() {
            rig.bus.run_for(MILLISECOND);
        }
        let from = rig.bus.heard.len();
        rig.finish(5 * SECOND);
        let lost = rig.bus.heard[from..].iter().take_while(|heard| heard.speakers != [Speaker::Button(button)]).count();
        assert!(lost <= LOST_IN_A_ROW, "press {press} lost the line {lost} times in a row");
    }
}

fn set_full_colour_behind(foreign_frames: usize) -> (bool, u64, usize) {
    const LAMP: u8 = 3;
    const TC_RANGE: (u16, u16) = (153, 500);
    let policy = ColorWritePolicy { auto_activation: RepairAutoActivation::Yes, rgbwaf_control: AssertRgbwafControl::Yes };
    let mode = ColorMode::Rgbwaf;
    let color = ColorValue { mode, color_temperature_kelvin: 0, x: 0, y: 0, r: 200, g: 100, b: 50, w: 20, a: 0, f: 0 };
    let setpoint = LightSetpoint { power: PowerState::On, level: Some(200), color: Some(color) };
    let mut rig = Rig::default();
    rig.bus.add_full_colour_lamp(LAMP, TC_RANGE);
    let (master, foreign) = (rig.add_master(1), rig.bus.add_foreign(2));
    if foreign_frames > 0 {
        rig.ask(foreign, 2, &vec![OTHERS[0]; foreign_frames]);
        rig.wait_for(OTHERS[0], SECOND);
    }
    let asked = rig.bus.now;
    let done = rig.run(master, 10 * SECOND, move |c| {
        c.with_wire_class(Some(TransactionPriority::UserAction), |c| {
            c.with_line_wait(LineWait::WholeCommand, |c| apply_short_target_state(c, LAMP, &setpoint, policy))
        })
    });
    (done.is_ok(), (rig.bus.now - asked) / MILLISECOND, rig.by(Speaker::Master(master)).len())
}

#[test]
fn a_lamp_command_ends_within_its_wait_and_one_run_of_its_frames() {
    const LINE_WAIT_MS: u64 = 1_200;
    const LONGEST_RUN_MS: u64 = 1_900;
    const JUST_IN_TIME: std::ops::RangeInclusive<usize> = 38..=50;
    let (done, longest_run, frames) = set_full_colour_behind(0);
    assert!(done && longest_run < LONGEST_RUN_MS, "{longest_run} ms");
    let waited: Vec<_> = JUST_IN_TIME.map(set_full_colour_behind).collect();
    for &(done, took, sent) in &waited {
        assert_eq!(sent, if done { frames } else { 0 }, "{waited:?}");
        assert!(took < LINE_WAIT_MS + if done { LONGEST_RUN_MS } else { OWN_EXCHANGE_MS }, "{waited:?}");
    }
    assert!(waited.first().expect("the shortest wait").0 && !waited.last().expect("the longest wait").0, "{waited:?}");
}
