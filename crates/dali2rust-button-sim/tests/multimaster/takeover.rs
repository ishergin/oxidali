use std::sync::{Arc, Mutex};

use dali2rust_button_record::{Step, Target};
use dali2rust_button_sim::foreign::Errand;
use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_button_sim::master::MasterSetup;
use dali2rust_contracts::msg::ProbeAudience;
use dali2rust_dali_runtime::runtime::executor::arbitration::probe_application_controller;
use dali2rust_domain::dali::dev103::bus_unit::{BusUnitNvm, FACTORY_NVM};
use dali2rust_domain::dali::dev103::press_duty::PRESS_SILENCE_MS;
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;
use dali2rust_platform::dali::ObservedItem;

use crate::rig::*;

const GROUP: u8 = 9;
const EVENT: Meant = (0x82_8002, 24);
const EVENT_BYTES: [u8; 4] = [0x82, 0x80, 0x02, 0];
const QUESTION: Meant = (0x93_FE3D, 24);
const SPARE_COMMAND: Meant = (0x2905, 16);
const PRESS_US: u64 = 100 * MILLISECOND;
const SETTLED_US: u64 = 800 * MILLISECOND;
const SWEEP_STEP_US: u64 = 3 * MILLISECOND;
const RETURN_STEP_US: u64 = 11 * MILLISECOND;
const RETURNED_SEED: u32 = 777;
const ERRAND_US: u64 = 200 * MILLISECOND;
const PROBE_EVERY_US: u64 = 400 * MILLISECOND;
const BOOT_LISTEN_MS: u32 = 1_000;
const ROLE_DELAY_US: u64 = 5 * MILLISECOND;
const QUIET_QUESTIONS_MS: u64 = 100;
const OTHERS: [Meant; 3] = [(0xA3FF, 16), (0xC300, 16), (0x0705, 16)];

type Verdict = Arc<Mutex<Option<bool>>>;

struct Pair {
    rig: Rig,
    button: usize,
    leader: Option<usize>,
    probe_at: u64,
    asking: bool,
    verdict: Verdict,
    yields_at: Option<u64>,
}

fn unit_of(seed: u32, active: bool, boot_listen_ms: u32) -> MasterSetup {
    let nvm = BusUnitNvm { short_address: Some(seed as u8), device_groups: 1 << GROUP, application_active: active, ..FACTORY_NVM };
    MasterSetup { seed, bus_unit: Some(nvm), boot_listen_ms, ..MasterSetup::default() }
}

impl Pair {
    fn new() -> Self {
        let mut rig = Rig::default();
        let button = rig.add_button(Some(GROUP), &[Step::Max(Target::Short(20))]);
        Self { rig, button, leader: None, probe_at: u64::MAX, asking: false, verdict: Arc::default(), yields_at: None }
    }

    fn led(seed: u32, first_probe_us: u64) -> Self {
        let mut pair = Self::new();
        pair.leader = Some(pair.rig.bus.add_master(unit_of(seed, true, 0)));
        pair.rig.bus.run_for(100 * MILLISECOND);
        pair.probe_at = pair.rig.bus.now + first_probe_us;
        pair
    }

    fn pass(&mut self, until: u64) {
        while self.rig.bus.now < until {
            self.rig.bus.run_until((self.rig.bus.now + MILLISECOND).min(until));
            self.lead();
        }
    }

    fn lead(&mut self) {
        let Some(leader) = self.leader else {
            return;
        };
        let now = self.rig.bus.now;
        if self.yields_at.is_some_and(|at| at <= now) {
            self.rig.bus.masters[leader].take_role(false);
            (self.leader, self.yields_at) = (None, None);
            return;
        }
        if let Some(owned) = self.verdict.lock().expect("verdict").take() {
            self.asking = false;
            self.yields_at = owned.then_some(now + ROLE_DELAY_US);
        }
        if now >= self.probe_at && !self.asking && self.yields_at.is_none() {
            self.probe_at = now + PROBE_EVERY_US;
            self.asking = true;
            self.probe(leader);
        }
    }

    fn probe(&mut self, leader: usize) {
        let verdict = Arc::clone(&self.verdict);
        self.rig.bus.masters[leader].start(self.rig.bus.now, move |c| {
            let answer = c.with_wire_class(Some(TransactionPriority::PeriodicQuery), |c| {
                probe_application_controller(c, ProbeAudience::Group(GROUP))
            });
            *verdict.lock().expect("verdict") = Some(answer.is_ok_and(|answer| answer.owned));
        });
    }

    fn done_by(&self) -> (usize, usize) {
        let heard_leading = |item: &&ObservedItem| {
            matches!(item, ObservedItem::Frame(frame) if frame.bytes == EVENT_BYTES && !frame.heard_passive)
        };
        let controllers = self.rig.bus.masters.iter().map(|master| master.observed.iter().filter(heard_leading).count()).sum();
        (controllers, self.rig.runs(Speaker::Button(self.button), &[SPARE_COMMAND]).len())
    }

    fn assert_done_once(&self, what: &str) -> bool {
        let (controllers, button) = self.done_by();
        assert_eq!(controllers + button, 1, "{what}: {controllers} controllers and {button} buttons acted\n{}", self.rig.trace(self.rig.bus.now - 2 * SECOND));
        button == 1
    }

    fn event_to_second_question(&self) -> u64 {
        let own = self.rig.by(Speaker::Button(self.button));
        let event = own.iter().rposition(|heard| heard.frame == Some(EVENT)).expect("the event");
        let questions: Vec<_> = own[event..].iter().filter(|heard| heard.frame == Some(QUESTION)).collect();
        questions.last().expect("a question").end - own[event].end
    }
}

fn press_at(pair: &mut Pair, at: u64) {
    pair.pass(at);
    let button = pair.button;
    pair.rig.press(button, true);
    pair.pass(at + PRESS_US);
    pair.rig.press(button, false);
}

fn spread(steps: u64, turn: impl Fn(u64) -> bool + Sync) -> usize {
    const WORKERS: u64 = 4;
    std::thread::scope(|scope| {
        let turn = &turn;
        let workers: Vec<_> = (0..WORKERS)
            .map(|first| scope.spawn(move || (first..steps).step_by(WORKERS as usize).filter(|&step| turn(step)).count()))
            .collect();
        workers.into_iter().map(|worker| worker.join().expect("a worker")).sum()
    })
}

#[test]
fn the_silence_after_a_press_outlasts_the_second_question_of_the_button() {
    let latest = Mutex::new(0);
    spread(32, |step| {
        let mut pair = Pair::new();
        pair.rig.bus.add_master(unit_of(step as u32 + 1, false, 0));
        let at = pair.rig.bus.now + 50 * MILLISECOND + step * 311;
        press_at(&mut pair, at);
        pair.pass(at + SETTLED_US);
        let took = pair.event_to_second_question() / MILLISECOND;
        let mut latest = latest.lock().expect("latest");
        *latest = took.max(*latest);
        true
    });
    let latest = latest.into_inner().expect("latest");
    println!("event to the end of the second question: {latest} ms");
    assert!(latest < QUIET_QUESTIONS_MS && 2 * QUIET_QUESTIONS_MS <= u64::from(PRESS_SILENCE_MS), "{latest} ms");
}

fn take_over(pair: &mut Pair, standby: usize, press: u64, takeover: u64) {
    let (button, release) = (pair.button, press + PRESS_US);
    let mut turns = [(press, 0), (release, 1), (takeover, 2)];
    turns.sort_unstable();
    for (at, turn) in turns {
        pair.pass(at);
        match turn {
            0 => pair.rig.press(button, true),
            1 => pair.rig.press(button, false),
            _ => pair.rig.bus.masters[standby].take_role(true),
        }
    }
}

fn takeovers(steps: u64, errands: usize) -> usize {
    spread(steps, |step| {
        let mut pair = Pair::new();
        let standby = pair.rig.bus.add_master(unit_of(step as u32 + 1, false, 0));
        let foreign = pair.rig.bus.add_foreign(step as u32 + 9);
        let press = pair.rig.bus.now + 400 * MILLISECOND;
        for _ in 0..errands {
            pair.rig.bus.foreigners[foreign].ask(press + PRESS_US, Errand { priority: 4, frames: OTHERS.to_vec() });
        }
        take_over(&mut pair, standby, press, press + step * SWEEP_STEP_US);
        pair.pass(press + SETTLED_US + errands as u64 * ERRAND_US);
        pair.assert_done_once(&format!("a takeover {} ms after the press began", step * SWEEP_STEP_US / MILLISECOND))
    })
}

#[test]
fn a_press_at_any_moment_of_a_takeover_is_done_once() {
    const STEPS: u64 = 120;
    let by_the_button = takeovers(STEPS, 0);
    assert!((1..STEPS as usize).contains(&by_the_button), "{by_the_button} of {STEPS} by the button");
}

#[test]
fn a_press_at_any_moment_of_a_takeover_on_a_busy_line_is_done_once() {
    const STEPS: u64 = 180;
    const ERRANDS: usize = 2;
    let by_the_button = takeovers(STEPS, ERRANDS);
    assert!((1..STEPS as usize).contains(&by_the_button), "{by_the_button} of {STEPS} by the button");
}

fn returns(step: u64, pair: &mut Pair) {
    let returned = pair.rig.bus.now + 200 * MILLISECOND;
    let press = pair.rig.bus.now + step * RETURN_STEP_US;
    let button = pair.button;
    let mut turns = [(press, 0), (press + PRESS_US, 1), (returned, 2)];
    turns.sort_unstable();
    for (at, turn) in turns {
        pair.pass(at);
        match turn {
            0 => pair.rig.press(button, true),
            1 => pair.rig.press(button, false),
            _ => drop(pair.rig.bus.add_master(unit_of(RETURNED_SEED, true, BOOT_LISTEN_MS))),
        }
    }
    pair.pass(press.max(returned) + PRESS_US + SETTLED_US);
}

#[test]
fn a_press_at_any_moment_of_a_return_is_done_once_by_a_controller() {
    const STEPS: u64 = 130;
    let by_the_button = spread(STEPS, |step| {
        let mut pair = Pair::led(step as u32 + 1, (step * 37 % 400) * MILLISECOND);
        returns(step, &mut pair);
        pair.assert_done_once(&format!("a press {} ms after the start", step * RETURN_STEP_US / MILLISECOND))
    });
    assert!(by_the_button <= 2, "{by_the_button}");
}

#[test]
fn a_press_at_any_moment_of_a_return_with_nobody_leading_is_done_once() {
    const STEPS: u64 = 130;
    let by_the_button = spread(STEPS, |step| {
        let mut pair = Pair::new();
        returns(step, &mut pair);
        pair.assert_done_once(&format!("a press {} ms after the start", step * RETURN_STEP_US / MILLISECOND))
    });
    assert!((1..STEPS as usize).contains(&by_the_button), "{by_the_button} of {STEPS} by the button");
}
