use dali2rust_button_link::tag::{Opcode, Outcome};
use dali2rust_button_link::time::{Micros, SECOND};

use super::{Bench, ACCEPTED};

const TICK: Micros = 10_000;
const OUTAGE: Micros = 0x9000_0000;

impl Bench {
    fn disturb(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.chip().event = true;
            self.run(TICK);
        }
    }

    fn tire(&mut self) {
        for _ in 0..6 {
            self.chip().event = true;
            self.run(9 * SECOND);
        }
    }
}

#[test]
fn a_busy_radio_is_waited_for() {
    let mut bench = Bench::mailbox();
    for refusals in 1..12_u8 {
        bench.chip().busy_for = refusals.into();
        assert!(bench.chip().phone_sends(&[Opcode::Query as u8]));
        assert_eq!(bench.wait_reply(300_000)[1], Outcome::Accepted as u8);
    }
    let mut bench = Bench::guarded();
    bench.chip().busy_for = 20;
    bench.write_settings(1, 1);
    bench.rest_quietly(5 * SECOND);
    assert_eq!(bench.settings.len(), 1);
}

#[test]
fn an_absent_tag_is_left_alone() {
    let mut bench = Bench::open();
    bench.chip().faults.absent = true;
    bench.rest_quietly(5 * SECOND);
    let transfers = bench.chip().counts.transfers;
    assert!(transfers < 200);
    bench.run(600 * SECOND);
    assert_eq!(bench.chip().counts.transfers, transfers);
    bench.disturb(6_000);
    assert!(bench.chip().counts.transfers - transfers < 600);
    bench.chip().faults.stall = true;
    bench.chip().event = true;
    bench.rest_quietly(20 * SECOND);
}

#[test]
fn events_without_news_are_rationed() {
    let mut bench = Bench::guarded();
    let looks = bench.chip().counts.looks;
    bench.disturb(6_000);
    assert!((6..=12).contains(&(bench.chip().counts.looks - looks)));
    bench.chip().faults.glitch_off = true;
    let looks = bench.chip().counts.looks;
    bench.run(60 * SECOND);
    assert!(bench.chip().counts.looks - looks <= 9);
    bench.chip().faults.glitch_off = false;
    bench.chip().event = false;
    bench.rest_quietly(20 * SECOND);
    let looks = bench.chip().counts.looks;
    bench.chip().faults.glitch_on = true;
    bench.chip().event = true;
    bench.rest_quietly(10 * SECOND);
    assert_eq!(bench.chip().counts.looks, looks + 1);
}

#[test]
fn news_restores_a_quick_response() {
    let mut bench = Bench::guarded();
    bench.tire();
    for generation in 1..4 {
        bench.write_settings(generation, 1);
        bench.run(SECOND);
        assert_eq!(bench.settings.len(), usize::from(generation));
    }
    bench.tire();
    bench.request_mailbox(1);
    bench.run(11 * SECOND);
    assert!(!bench.chip().powered && bench.chip().counts.openings == 1);
    bench.write_settings(4, 4);
    bench.run(SECOND);
    assert_eq!(bench.settings.len(), 4);
}

#[test]
fn endless_events_do_not_postpone_the_look() {
    let mut bench = Bench::guarded();
    bench.run(10 * SECOND);
    bench.write_settings(1, 1);
    bench.disturb(230);
    assert_eq!(bench.settings.len(), 1);
}

#[test]
fn an_interrupted_look_survives_a_long_outage() {
    let mut bench = Bench::guarded();
    bench.write_settings(1, 1);
    while !bench.chip().powered {
        bench.pass();
    }
    bench.lose_supply(SECOND);
    bench.chip().at = bench.chip().at.wrapping_add(OUTAGE);
    bench.run(SECOND);
    assert_eq!(bench.settings.len(), 1);
}

#[test]
fn a_long_idle_time_does_not_delay_a_look() {
    let mut bench = Bench::guarded();
    for generation in 0..3 {
        bench.chip().event = true;
        bench.run(10 * SECOND);
        bench.chip().at = bench.chip().at.wrapping_add(OUTAGE);
        bench.write_settings(generation, 1);
        bench.run(SECOND);
        assert_eq!(bench.settings.len(), usize::from(generation) + 1);
    }
}

fn interrupted_after(passes: usize, commit: bool) {
    let mut bench = Bench::guarded();
    bench.chip().byte_us = 200;
    bench.chip().faults.commit_on_cancel = commit;
    bench.write_settings(11, 2);
    bench.passes(passes);
    bench.permitted = false;
    bench.rest_quietly(TICK);
    bench.permitted = true;
    bench.rest_quietly(5 * SECOND);
    assert_eq!(bench.settings.len(), 1, "after {passes} passes");
    bench.assert_status(Some((11, ACCEPTED)), None);
}

#[test]
fn a_low_store_at_any_step_applies_the_settings_once() {
    for passes in 0..1_200 {
        interrupted_after(passes, false);
        interrupted_after(passes, true);
    }
}

#[test]
fn repeated_brownouts_stop() {
    let mut bench = Bench::guarded();
    bench.chip().byte_us = 200;
    bench.write_settings(12, 2);
    let mut looks = 0;
    for _ in 0..20_000 {
        bench.pass();
        if bench.chip().powered {
            looks += 1;
            bench.lose_supply(20_000);
        }
    }
    assert!(looks == 3 && bench.settings.is_empty());
    bench.chip().event = true;
    bench.rest_quietly(20 * SECOND);
    assert_eq!(bench.settings.len(), 1);
}
