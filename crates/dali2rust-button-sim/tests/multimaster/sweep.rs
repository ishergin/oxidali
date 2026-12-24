use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_button_record::{Step, Target};
use dali2rust_button_sim::line::{Meant, Speaker};
use dali2rust_contracts::msg::ProbeAudience;
use dali2rust_dali_runtime::runtime::executor::arbitration::probe_application_controller;
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;

use crate::rig::*;

const LAMPS: [u8; 4] = [1, 2, 3, 20];
const GROUP: u8 = 9;
const TRAFFIC_US: u64 = 20 * SECOND;
const BACKLOG_US: u64 = 60 * SECOND;
const SHORT_PRESS_US: u64 = 100 * MILLISECOND;
const PRESS_GAP_US: u64 = SECOND;
const EVENT: Meant = (0x82_8002, 24);
const SPARE_COMMAND: Meant = (0x2805, 16);
const WHITE: [Meant; 6] =
    [(0xA372, 16), (0xC301, 16), (0xC108, 16), (0x29E7, 16), (0xC108, 16), (0x29E2, 16)];
const SEEDS_VARIABLE: &str = "MULTIMASTER_SEEDS";
const SEEDS: RangeInclusive<u32> = 1..=16;
const WORKERS: usize = 4;
const STARTS_AT_MOST: u32 = 60;
const RUSHES: u32 = 7;
const AUTOMATIC: u8 = TransactionPriority::Automatic as u8;
const AUTOMATIC_LOSSES_PER_MILLE: usize = 1;

#[derive(Debug, Clone, Copy)]
struct Load {
    pause_ms: u32,
    losses_per_mille: usize,
    rushes: bool,
}

const EVENING: Load = Load { pause_ms: 120, losses_per_mille: 0, rushes: false };
const OVERLOAD: Load = Load { pause_ms: 40, losses_per_mille: 30, rushes: false };
const RUSHED: Load = Load { pause_ms: 60, losses_per_mille: 15, rushes: true };
// IEC 62386-101 Table 20, Table 22
const TOO_EARLY_US: u64 = 13_450;
const RUSHED_FRAME: Meant = (0xA3FF, 16);

struct Dice(u32);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % sides
    }

    fn class(&mut self) -> TransactionPriority {
        TransactionPriority::from_priority(2 + self.roll(4) as u8).expect("2 to 5 open a transaction")
    }

    fn order(&mut self, own: u32) -> Order {
        let gear = u32::from(LAMPS[self.roll(3) as usize]) << 9;
        let value = self.roll(0x40) + own * 0x40;
        let class = self.class();
        match self.roll(8) {
            0 | 1 => order(class, &[(gear | value, 16)]),
            2 => question(class, (gear | 0x1A0, 16)),
            3 => order(class, &[(0xA300 | value, 16), (gear | 0x12B, 16), (gear | 0x12B, 16)]),
            4 => order(class, &[(0xA300 | value, 16), (0xC300 | value, 16), (0xC108, 16), (gear | 0x1E7, 16)]),
            5 => Order { class, frames: vec![(0xC1_3000 | value, 24), (0x7F_FE30, 24)], asks: true },
            6 => order(class, &[(0xC1_3000 | value, 24)]),
            _ => order(class, &[(0xBFFB_0800 | value, 32)]),
        }
    }
}

#[derive(Debug, Default)]
struct Finger {
    lifts_at: Option<u64>,
    free_at: u64,
    presses: usize,
}

struct Scene {
    rig: Rig,
    dice: Dice,
    masters: [usize; 2],
    standby: usize,
    foreigners: usize,
    fingers: [Finger; 2],
    verdicts: Arc<Mutex<Vec<Option<bool>>>>,
    from: u64,
    rushes: usize,
}

impl Scene {
    fn set(seed: u32) -> Self {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
        let mut rig = Rig::default();
        rig.bus.add_lamps(&LAMPS);
        rig.add_button(Some(GROUP), &[Step::Max(Target::Short(20))]);
        rig.add_button(None, &[Step::Temperature(Target::Short(20), 0x0172)]);
        let masters = [rig.add_bus_unit(seed, Some(GROUP)), rig.add_master(seed + 1_000)];
        let standby = rig.add_master(seed + 2_000);
        let foreigners = 1 + dice.roll(2) as usize;
        for index in 0..foreigners as u32 {
            rig.bus.add_foreign(seed * 8 + index);
        }
        rig.bus.run_for(200 * MILLISECOND);
        rig.bus.heard.clear();
        let from = rig.bus.now;
        Self { rig, dice, masters, standby, foreigners, fingers: Default::default(), verdicts: Arc::default(), from, rushes: 0 }
    }

    fn probe(&mut self) {
        let (now, verdicts) = (self.rig.bus.now, Arc::clone(&self.verdicts));
        self.rig.bus.masters[self.standby].start(now, move |c| {
            let verdict = c.with_wire_class(Some(TransactionPriority::PeriodicQuery), |c| {
                probe_application_controller(c, ProbeAudience::Group(GROUP))
            });
            verdicts.lock().expect("verdicts").push(verdict.ok().map(|verdict| verdict.owned));
        });
    }

    fn press(&mut self, button: usize) {
        let now = self.rig.bus.now;
        let finger = &mut self.fingers[button];
        if finger.lifts_at.is_none() && now >= finger.free_at {
            finger.lifts_at = Some(now + SHORT_PRESS_US);
            finger.presses += 1;
            self.rig.press(button, true);
        }
    }

    fn lift(&mut self) {
        let now = self.rig.bus.now;
        for (button, finger) in self.fingers.iter_mut().enumerate() {
            if finger.lifts_at.is_some_and(|at| at <= now) {
                (finger.lifts_at, finger.free_at) = (None, now + PRESS_GAP_US);
                self.rig.press(button, false);
            }
        }
    }

    fn pass(&mut self, until: u64) {
        while self.rig.bus.now < until {
            let lift = self.fingers.iter().filter_map(|finger| finger.lifts_at).min();
            self.rig.bus.run_until(lift.map_or(until, |at| at.clamp(self.rig.bus.now, until)));
            self.lift();
        }
    }

    fn rush(&mut self) {
        let Some(since) = self.rig.bus.idle_since() else {
            return;
        };
        self.pass(self.rig.bus.now.max(since + TOO_EARLY_US));
        let now = self.rig.bus.now;
        if self.rig.bus.idle_since() == Some(since) && now == since + TOO_EARLY_US {
            self.rushes += 1;
            self.rig.bus.source(Speaker::Controller).frame(now, RUSHED_FRAME.0, RUSHED_FRAME.1);
        }
    }

    fn give_something(&mut self, load: Load) {
        match self.dice.roll(7 + if load.rushes { RUSHES } else { 0 }) as usize {
            who @ (0 | 1) => {
                let order = self.dice.order(who as u32);
                self.rig.give(self.masters[who], order);
            }
            who @ (2 | 3) if who - 2 < self.foreigners => {
                let order = self.dice.order(who as u32);
                self.rig.ask(who - 2, order.class as u8, &order.frames);
            }
            button @ (4 | 5) => self.press(button - 4),
            6 => self.probe(),
            7.. => self.rush(),
            _ => {}
        }
    }

    fn play(&mut self, load: Load) {
        let end = self.rig.bus.now + TRAFFIC_US;
        while self.rig.bus.now < end {
            let pause = u64::from(1 + self.dice.roll(2 * load.pause_ms)) * MILLISECOND;
            self.pass(self.rig.bus.now + pause);
            self.give_something(load);
        }
        self.pass(end + PRESS_GAP_US);
        self.rig.finish(BACKLOG_US);
        self.rig.bus.run_for(2 * SECOND);
    }

    fn assert_controllers(&self, load: Load, what: &str) -> Tally {
        let told = self.rig.told();
        assert_eq!(told.len(), self.rig.ordered, "{what}: an order was never answered for");
        let mut tally = Tally { orders: told.len(), ..Tally::default() };
        for told in &told {
            let class = told.order.class as u8;
            tally.waits.entry(class).or_default().push((told.finished - told.asked) / MILLISECOND);
            if let Some(fault) = &told.fault {
                assert!(matches!(fault.as_str(), "Collision" | "BusBusy" | "PairSplit" | "ContendedNoAnswer")
                    || fault.starts_with("Contended("), "{what}: {told:x?}");
                *tally.faults.entry((class, fault.clone())).or_default() += 1;
                let may_lose = load.rushes || load.losses_per_mille > 0 && class >= AUTOMATIC;
                assert!(may_lose, "{what}: {told:x?}\n{}", self.rig.trace(told.asked));
                continue;
            }
            let whole = self.rig.find(Speaker::Master(told.master), &told.order.frames, told.asked, told.finished);
            assert!(whole, "{what}: told as done, not whole on the line: {told:x?}\n{}", self.rig.trace(told.asked));
        }
        tally
    }

    fn assert_foreigners(&self, load: Load, what: &str) {
        for (index, foreign) in self.rig.bus.foreigners.iter().enumerate() {
            assert!(load.rushes || foreign.counts.cut_in == 0, "{what}: somebody cut into a foreign transaction");
            for done in &foreign.done {
                let whole = self.rig.find(Speaker::Foreign(index), &done.errand.frames, done.started, done.finished);
                assert!(whole, "{what}: {done:x?}\n{}", self.rig.trace(done.started));
                assert!(done.attempts <= STARTS_AT_MOST, "{what}: {done:x?}");
            }
        }
    }

    fn assert_buttons(&self, what: &str) {
        let said = |button: usize, frames: &[Meant]| {
            let runs = self.rig.runs(Speaker::Button(button), frames);
            runs.iter().filter(|run| is_transaction(run)).count()
        };
        assert_eq!(said(0, &[EVENT]), self.fingers[0].presses, "{what}: events of the spare button");
        assert_eq!(said(0, &[SPARE_COMMAND]), 0, "{what}: a spare button acted beside a live controller");
        assert_eq!(said(1, &WHITE), self.fingers[1].presses, "{what}: transactions of the button on its own");
    }

    fn assert_all(&self, load: Load, what: &str) -> Tally {
        assert!(self.rig.bus.merged.is_empty(), "{what}: a frame nobody sent {:x?}", self.rig.bus.merged);
        self.assert_foreigners(load, what);
        self.assert_buttons(what);
        let verdicts = self.verdicts.lock().expect("verdicts");
        assert!(!verdicts.contains(&Some(false)), "{what}: the standby took a live controller for a dead one");
        let mut tally = self.assert_controllers(load, what);
        tally.frames = self.rig.bus.heard.len();
        tally.broken = self.rig.bus.heard.iter().filter(|heard| heard.frame.is_none()).count();
        tally.overlaid = self.rig.bus.heard.iter().filter(|heard| self.rig.overlaid(heard).is_some()).count();
        tally.seconds = (self.rig.bus.now - self.from) / SECOND;
        tally.rushes = self.rushes;
        tally.probes = verdicts.len();
        tally.unsure = verdicts.iter().filter(|verdict| verdict.is_none()).count();
        tally
    }
}

#[derive(Debug, Default)]
struct Tally {
    seconds: u64,
    orders: usize,
    frames: usize,
    broken: usize,
    overlaid: usize,
    rushes: usize,
    probes: usize,
    unsure: usize,
    faults: BTreeMap<(u8, String), usize>,
    waits: BTreeMap<u8, Vec<u64>>,
}

impl Tally {
    fn add(&mut self, other: Self) {
        self.seconds += other.seconds;
        self.orders += other.orders;
        self.frames += other.frames;
        self.broken += other.broken;
        self.overlaid += other.overlaid;
        self.rushes += other.rushes;
        self.probes += other.probes;
        self.unsure += other.unsure;
        other.faults.into_iter().for_each(|(fault, count)| *self.faults.entry(fault).or_default() += count);
        other.waits.into_iter().for_each(|(class, waits)| self.waits.entry(class).or_default().extend(waits));
    }

    fn assert_worked(&self, load: Load, report: &str) {
        let lost: usize = self.faults.values().sum();
        assert!(lost * 1_000 <= load.losses_per_mille * self.orders, "{lost} orders lost: {report}");
        let automatic: usize = self.faults.iter().filter(|((class, _), _)| *class == AUTOMATIC).map(|(_, lost)| lost).sum();
        let given = self.waits.get(&AUTOMATIC).map_or(0, Vec::len);
        let allowed = if load.rushes { load.losses_per_mille } else { AUTOMATIC_LOSSES_PER_MILLE };
        assert!(automatic * 1_000 <= allowed * given, "{automatic} automatic orders lost: {report}");
        assert!(self.probes > self.unsure, "no probe of the standby got its answer: {report}");
        assert!(self.broken > 0, "nothing ever met on the line: {report}");
        assert_eq!(self.rushes > 0, load.rushes, "{report}");
    }

    fn report(&mut self, load: Load) -> String {
        let waits: Vec<String> = self.waits.iter_mut().map(|(class, waits)| {
            waits.sort_unstable();
            let (last, count) = (waits.len() - 1, waits.len());
            format!("P{class}: {count} orders, median {}, p99 {}, max {} ms", waits[last / 2], waits[last * 99 / 100], waits[last])
        }).collect();
        let Self { seconds, orders, frames, broken, overlaid, rushes, probes, unsure, faults, .. } = self;
        format!("{load:?}: {seconds} s, {orders} orders, {frames} frames, {broken} broken, {overlaid} of them one frame of two controllers, {rushes} rushed, faults {faults:?}, \
                 {probes} probes, {unsure} unsure\n  {}", waits.join("\n  "))
    }
}

fn seeds() -> RangeInclusive<u32> {
    let Ok(asked) = std::env::var(SEEDS_VARIABLE) else {
        return SEEDS;
    };
    let parsed = asked.split_once("..").and_then(|(from, to)| Some(from.parse().ok()?..=to.parse().ok()?));
    parsed.unwrap_or_else(|| panic!("{SEEDS_VARIABLE} is a range such as 1..400, not {asked}"))
}

fn sweep(load: Load) {
    let (seeds, total) = (seeds(), Mutex::new(Tally::default()));
    let next = AtomicU32::new(*seeds.start());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if !seeds.contains(&seed) {
                    return;
                }
                let what = format!("{SEEDS_VARIABLE}={seed}..{seed}, {load:?}");
                let mut scene = Scene::set(seed);
                scene.play(load);
                let tally = scene.assert_all(load, &what);
                total.lock().expect("no other seed failed").add(tally);
            });
        }
    });
    let mut total = total.into_inner().expect("every seed held");
    let report = total.report(load);
    println!("{report}");
    total.assert_worked(load, &report);
}

#[test]
fn an_evening_of_random_traffic_loses_nothing() {
    sweep(EVENING);
}

#[test]
fn an_overloaded_line_breaks_no_transaction_and_reports_every_loss() {
    sweep(OVERLOAD);
}

#[test]
fn a_master_that_starts_too_early_breaks_transactions_and_every_one_is_repeated_whole() {
    sweep(RUSHED);
}
