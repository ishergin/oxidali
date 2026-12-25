use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::controller::Answer;

const MS: u64 = 1_000;
const FADE_MS: u64 = 1_000;
const ONE_SECOND_FADE: u8 = 2;
const FROM: u8 = 110;
const TO: u8 = 210;
const HALFWAY: u8 = 160;
// IEC 62386-102 §9.4
const STOP_FADING: u8 = 0xFF;
const QUERY_LEVEL: u32 = 0x01A0;
const QUERY_A_DEVICE: [u8; 3] = [0x7F, 0xFE, 0x30];

fn fading(to: u8) -> Bus {
    let mut bus = Bus::default();
    bus.add_lamps(&[0]);
    let mut lamps = bus.lamps().to_vec();
    (lamps[0].level, lamps[0].fade_time) = (FROM, ONE_SECOND_FADE);
    bus.put_lamps(&lamps);
    bus.send(to.into(), 16);
    bus
}

fn level(bus: &Bus) -> u8 {
    bus.lamp(0).level
}

fn is_near(level: u8, expected: u8) -> bool {
    level.abs_diff(expected) <= 5
}

#[test]
fn a_lamp_fades_while_nobody_speaks() {
    let mut bus = fading(TO);
    assert!(is_near(level(&bus), FROM), "{}", level(&bus));
    bus.run_for(FADE_MS / 2 * MS);
    assert!(is_near(level(&bus), HALFWAY), "{}", level(&bus));
    bus.run_for(FADE_MS / 2 * MS);
    assert_eq!(level(&bus), TO);
    assert_eq!(bus.query(QUERY_LEVEL, 16), Answer::Byte(TO));
}

#[test]
fn a_lamp_fades_under_frames_that_are_not_for_it() {
    let mut bus = fading(TO);
    let (mut before, begun) = (level(&bus), bus.now);
    while bus.now < begun + FADE_MS * MS {
        bus.command(QUERY_A_DEVICE);
        assert!(level(&bus) > before || level(&bus) == TO, "{} after {before}", level(&bus));
        before = level(&bus);
    }
    assert_eq!(level(&bus), TO);
}

#[test]
fn a_fade_turned_back_halfway_leaves_from_the_level_it_reached() {
    let mut bus = fading(TO);
    bus.run_for(FADE_MS / 2 * MS);
    bus.send(FROM.into(), 16);
    let reached = level(&bus);
    assert!(is_near(reached, HALFWAY), "{reached}");
    bus.run_for(FADE_MS / 2 * MS);
    assert!(FROM < level(&bus) && level(&bus) < reached, "{}", level(&bus));
    bus.run_for(FADE_MS / 2 * MS);
    assert_eq!(level(&bus), FROM);
}

#[test]
fn a_stopped_fade_stays_where_it_was() {
    let mut bus = fading(TO);
    bus.run_for(FADE_MS / 2 * MS);
    bus.send(STOP_FADING.into(), 16);
    let stopped = level(&bus);
    assert!(is_near(stopped, HALFWAY), "{stopped}");
    bus.run_for(2 * FADE_MS * MS);
    assert_eq!(level(&bus), stopped);
}

#[test]
fn a_lamp_does_not_depend_on_how_often_the_clock_is_read() {
    let (mut whole, mut sliced) = (fading(TO), fading(TO));
    whole.run_for(700 * MS);
    for _ in 0..700 {
        sliced.run_for(MS);
    }
    assert_eq!(level(&whole), level(&sliced));
    assert!(HALFWAY < level(&whole) && level(&whole) < TO, "{}", level(&whole));
}
