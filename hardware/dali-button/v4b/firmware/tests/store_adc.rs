use std::cell::{Cell, RefCell};

use dali2rust_button_link::store::STORE_FRESH_US;
use db4b_firmware::flash::Flash;
use db4b_firmware::reference::{Captures, Reference};
use db4b_firmware::registers::{rcc, Registers};

#[path = "../host/converter.rs"]
mod converter;

use converter::{Converter, Sampler, NOMINAL_HZ};

const SENSE: u32 = 900;
const REFERENCE: u32 = 1500;
const STORE_MV: u16 = 7978;
const RUN_US: u32 = 200_000;
const SLOWEST_HZ: u32 = 3_788_800;
const FASTEST_HZ: u32 = 4_505_600;
const LATEST_ENTRY_US: u32 = 200;
const CONVERSION_US: u32 = 5_000;
const INTERLEAVED_US: u32 = 26_000;
const MEASURE_US: u32 = 10_000;

static CAPTURES: Captures = Captures::new();

struct Run {
    readings: Vec<(u32, u16)>,
}

impl Run {
    fn longest_gap(&self) -> u32 {
        self.readings.windows(2).map(|pair| pair[1].0 - pair[0].0).max().unwrap()
    }

    fn all_read(&self, mv: u16) -> bool {
        !self.readings.is_empty() && self.readings.iter().all(|reading| reading.1 == mv)
    }
}

fn measure(clock_hz: u32, late: u32, stalled: bool) -> Run {
    let converter = Converter::new(clock_hz);
    let mut sampler = Sampler::new(&converter);
    let mut readings = Vec::new();
    for now in 0..RUN_US {
        if !stalled {
            converter.run(now, SENSE, REFERENCE);
        }
        readings.extend(sampler.run(now, late).map(|mv| (now, mv)));
    }
    Run { readings }
}

#[test]
fn the_store_is_read_at_one_cadence_over_the_whole_clock_range() {
    for clock_hz in [SLOWEST_HZ, NOMINAL_HZ, FASTEST_HZ] {
        let run = measure(clock_hz, 0, false);
        assert!(run.all_read(STORE_MV), "{clock_hz} Hz");
        assert!((10_000..13_000).contains(&run.longest_gap()), "{} us at {clock_hz} Hz", run.longest_gap());
        assert!(run.readings[0].0 < CONVERSION_US, "{clock_hz} Hz");
    }
}

#[test]
fn late_interrupts_leave_the_reading_fresh() {
    let run = measure(SLOWEST_HZ, LATEST_ENTRY_US, false);
    assert!(run.all_read(STORE_MV) && run.longest_gap() < STORE_FRESH_US * 3 / 4, "{} us", run.longest_gap());
}

#[test]
fn a_stalled_converter_gives_no_supply() {
    let run = measure(NOMINAL_HZ, 0, true);
    assert!(run.all_read(0) && (5_500..10_000).contains(&run.readings[0].0));
}

struct Board<'a> {
    converter: &'a Converter,
    sampler: RefCell<Sampler<'a>>,
    now: Cell<u32>,
    masked: Cell<bool>,
    readings: RefCell<Vec<(u32, u16)>>,
}

impl<'a> Board<'a> {
    fn new(converter: &'a Converter) -> Self {
        converter.write(rcc::CSR, rcc::LSE_READY);
        let sampler = RefCell::new(Sampler::new(converter));
        Self { converter, sampler, now: Cell::new(0), masked: Cell::new(false), readings: RefCell::default() }
    }

    fn sampler_irq(&self) {
        let now = self.now.get();
        self.readings.borrow_mut().extend(self.sampler.borrow_mut().run(now, 0).map(|mv| (now, mv)));
    }

    fn run(&self, mut service: impl FnMut(u32)) -> Vec<(u32, u16)> {
        for now in 0..INTERLEAVED_US {
            self.now.set(now);
            self.converter.run(now, SENSE, REFERENCE);
            service(now);
            self.sampler_irq();
        }
        self.readings.take()
    }
}

impl Registers for &Board<'_> {
    fn read(self, address: u32) -> u32 {
        self.converter.read(address)
    }

    fn write(self, address: u32, value: u32) {
        if !self.masked.get() {
            self.sampler_irq();
        }
        self.converter.write(address, value);
    }

    fn alone<T>(self, work: impl FnOnce() -> T) -> T {
        self.masked.set(true);
        let result = work();
        self.masked.set(false);
        result
    }
}

fn sampler_steps() -> Vec<u32> {
    let converter = Converter::new(NOMINAL_HZ);
    let board = Board::new(&converter);
    let mut steps = Vec::new();
    board.run(|now| steps.extend((board.sampler.borrow().due == now).then_some(now)));
    steps
}

fn assert_all_read(readings: &[(u32, u16)], what: &str) {
    assert!(readings.len() > 1 && readings.iter().all(|reading| reading.1 == STORE_MV), "{what}: {readings:?}");
}

#[test]
fn a_clock_reference_measured_across_a_sampler_step_leaves_the_supply_read() {
    for step in sampler_steps() {
        for due in [step, step.saturating_sub(MEASURE_US)] {
            let converter = Converter::new(NOMINAL_HZ);
            let board = Board::new(&converter);
            let mut reference = Reference::start(&board, &CAPTURES);
            reference.measured.due = due;
            assert_all_read(&board.run(|now| reference.service(now)), &format!("due at {due} us"));
        }
    }
}

#[test]
fn a_look_at_the_running_slot_across_a_sampler_step_leaves_the_supply_read() {
    for step in sampler_steps() {
        let converter = Converter::new(NOMINAL_HZ);
        let board = Board::new(&converter);
        let flash = Flash(&board);
        let look = |now| {
            if now == step {
                let _ = flash.running_slot();
            }
        };
        assert_all_read(&board.run(look), &format!("looked at {step} us"));
    }
}
