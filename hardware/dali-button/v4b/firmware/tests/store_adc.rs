use db4b_firmware::adc::StoreAdc;

#[path = "../host/converter.rs"]
mod converter;

use converter::Converter;

const SENSE: u32 = 900;
const REFERENCE: u32 = 1500;
const STORE_MV: u16 = 7978;
const RUN_US: u32 = 100_000;
const PASS_US: u32 = 100;
const BUSY_PASS_US: u32 = 3_000;

#[derive(Default)]
struct Run {
    readings: u32,
    zeros: u32,
    first_at: u32,
}

fn measure(pass_us: u32, stalled: bool) -> Run {
    let converter = Converter::default();
    let mut adc = StoreAdc::new(&converter);
    let mut run = Run::default();
    for now in 0..RUN_US {
        if !stalled {
            converter.run(now, SENSE, REFERENCE);
        }
        let Some(mv) = (now % pass_us == 0).then(|| adc.service(now)).flatten() else {
            continue;
        };
        run.first_at = if run.readings == 0 { now } else { run.first_at };
        run.readings += 1;
        run.zeros += u32::from(mv == 0);
        assert!(mv == 0 || mv == STORE_MV, "{mv} mV at {now} us");
    }
    run
}

#[test]
fn a_free_core_reads_the_store_at_its_cadence() {
    let run = measure(PASS_US, false);
    assert!(run.readings >= 7 && run.zeros == 0);
}

#[test]
fn a_busy_core_delays_a_reading_without_losing_it() {
    let run = measure(BUSY_PASS_US, false);
    assert!(run.readings >= 3 && run.zeros == 0);
}

#[test]
fn a_stalled_converter_gives_no_supply() {
    let run = measure(PASS_US, true);
    assert!(run.zeros > 0 && run.zeros == run.readings && (5_500..10_000).contains(&run.first_at));
}
