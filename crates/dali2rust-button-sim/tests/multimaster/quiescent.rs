use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_domain::dali::ses::TransactionPriority;

use crate::rig::*;

const START_QUIESCENT: Meant = (0xFF_FE1D, 24);
const STOP_QUIESCENT: Meant = (0xFF_FE1E, 24);
const IS_A_CONTROLLER_ACTIVE: Meant = (0xFF_FE3D, 24);
const LEVEL: Meant = (0x02FE, 16);
const MINUTE: u64 = 60 * SECOND;

fn quiet_line() -> (Rig, usize, usize, usize) {
    let mut rig = Rig::default();
    let button = rig.add_button(Some(9), &[]);
    let (master, foreign) = (rig.add_bus_unit(3, None), rig.bus.add_foreign(4));
    rig.bus.run_for(100 * MILLISECOND);
    rig.ask(foreign, 3, &[START_QUIESCENT, START_QUIESCENT]);
    rig.finish(SECOND);
    rig.bus.heard.clear();
    (rig, button, master, foreign)
}

fn click(rig: &mut Rig, button: usize) {
    for down in [true, false] {
        rig.press(button, down);
        rig.bus.run_for(200 * MILLISECOND);
    }
}

fn everyone_wants_the_line(rig: &mut Rig, button: usize, master: usize) -> Option<String> {
    click(rig, button);
    rig.give(master, order(TransactionPriority::UserAction, &[LEVEL]));
    rig.finish(SECOND);
    rig.told().pop().expect("the order was told").fault
}

#[test]
fn quiescent_masters_start_no_frame_and_still_answer() {
    let (mut rig, button, master, foreign) = quiet_line();
    let fault = everyone_wants_the_line(&mut rig, button, master);
    assert_eq!(fault.as_deref(), Some("Held(Quiescent)"));
    assert_eq!(rig.frames(), []);
    rig.ask(foreign, 2, &[IS_A_CONTROLLER_ACTIVE]);
    rig.finish(SECOND);
    let answer = rig.bus.heard.last().expect("an answer");
    for speaker in [Speaker::Button(button), Speaker::Master(master)] {
        assert!(answer.speakers.contains(&speaker), "{speaker:?} is silent");
    }
}

#[test]
fn a_stop_ends_the_silence_and_nothing_held_back_is_told_late() {
    let (mut rig, button, master, foreign) = quiet_line();
    click(&mut rig, button);
    rig.ask(foreign, 3, &[STOP_QUIESCENT, STOP_QUIESCENT]);
    rig.finish(SECOND);
    rig.bus.run_for(SECOND);
    assert_eq!(rig.frames(), [STOP_QUIESCENT, STOP_QUIESCENT]);
    assert_eq!(everyone_wants_the_line(&mut rig, button, master), None);
    assert_eq!(rig.by(Speaker::Button(button)).len(), 1);
    assert_eq!(rig.by(Speaker::Master(master)).len(), 1);
}

#[test]
fn the_silence_ends_by_itself_after_a_quarter_of_an_hour() {
    // IEC 62386-103 §9.9.3
    const SHORTEST: u64 = 13 * MINUTE + 30 * SECOND;
    const LONGEST: u64 = 16 * MINUTE + 30 * SECOND;
    let (mut rig, button, master, _) = quiet_line();
    let began = rig.bus.now;
    rig.bus.run_for(SHORTEST - 5 * SECOND);
    assert!(everyone_wants_the_line(&mut rig, button, master).is_some());
    assert_eq!(rig.frames(), []);
    rig.bus.run_until(began + LONGEST);
    assert_eq!(everyone_wants_the_line(&mut rig, button, master), None);
    assert_eq!((rig.by(Speaker::Button(button)).len(), rig.by(Speaker::Master(master)).len()), (1, 1));
}
