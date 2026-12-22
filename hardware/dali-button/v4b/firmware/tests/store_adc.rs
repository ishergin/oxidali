use dali2rust_button_link::store::STORE_FRESH_US;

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
