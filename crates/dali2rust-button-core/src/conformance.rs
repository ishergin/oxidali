use crate::core::tests::Bus;
use crate::core::{Core, Stored};
use crate::frame::Reply;
use crate::outbox::Outcome;
use crate::settings::{PortMode, Settings, SETTINGS_BYTES};
use crate::time::{MILLISECOND, SECOND};
use crate::variables::{FeedbackVariables, Instance, Variables};

const YES: Option<u8> = Some(0xFF);
const NO: Option<u8> = None;
const DEVICE: u32 = 0xFF_FE00;
const INSTANCE_2: u32 = 0xFF_0200;
const ENCODER: u32 = 0xFF_0000;
const INDICATOR_2: u32 = 0xFF_2200;

fn answers(bus: &mut Bus, target: u32, expected: &[(u32, Option<u8>)]) {
    for &(opcode, answer) in expected {
        assert_eq!(bus.send(target | opcode), answer.map_or(Reply::None, Reply::Byte), "{:06x}", target | opcode);
    }
}

fn set(bus: &mut Bus, command: u32, value: u8) {
    bus.send(0xC1_3000 | u32::from(value));
    bus.twice(command);
}

pub(crate) fn with_settings(change: impl FnOnce(&mut [u8; SETTINGS_BYTES])) -> Bus {
    let mut bus = Bus::new();
    let mut bytes = *Settings::DEFAULT.bytes();
    change(&mut bytes);
    assert!(bus.core.offer_settings(&bytes, bus.now));
    bus
}

// IEC 62386-103 Table 21
#[test]
fn a_factory_device_answers_every_device_query() {
    let mut bus = Bus::new();
    answers(&mut bus, DEVICE, &[
        (0x30, Some(0b0110_1100)), (0x31, NO), (0x32, NO), (0x33, YES), (0x34, Some(8)), (0x35, Some(4)),
        (0x36, Some(0)), (0x37, Some(0)), (0x38, Some(0)), (0x39, YES), (0x3A, YES), (0x3B, YES), (0x3D, YES),
        (0x3E, Some(0)), (0x3F, NO), (0x40, NO), (0x41, Some(0)), (0x42, Some(0)), (0x43, Some(0)), (0x44, Some(0)),
        (0x45, NO), (0x46, Some(0b11)), (0x47, NO), (0x48, YES), (0x49, NO),
    ]);
}

#[test]
fn a_configured_device_answers_what_was_set_and_reset_keeps_only_the_address_and_the_switches() {
    let mut bus = Bus::new();
    set(&mut bus, 0xFF_FE14, 7);
    bus.send(0xC9_8421);
    bus.twice(0xFF_FE19);
    bus.send(0xC9_4812);
    bus.twice(0xFF_FE1A);
    bus.twice(0xFF_FE1F);
    bus.twice(0xFF_FE17);
    bus.twice(0xFF_FE1D);
    bus.twice(0xFF_FE01);
    bus.send(0xC7_5566);
    answers(&mut bus, 0x0F_FE00, &[
        (0x30, Some(0b0000_0010)), (0x33, NO), (0x36, Some(0x66)), (0x37, Some(0x55)), (0x38, Some(0x48)),
        (0x3D, NO), (0x40, YES), (0x41, Some(0x21)), (0x42, Some(0x84)), (0x43, Some(0x12)), (0x44, Some(0x48)),
        (0x45, YES), (0x48, NO),
    ]);
    bus.send(0xC9_0401);
    bus.twice(0x0F_FE1B);
    bus.send(0xC9_0802);
    bus.twice(0x0F_FE1C);
    answers(&mut bus, 0x0F_FE00, &[(0x41, Some(0x20)), (0x42, Some(0x80)), (0x43, Some(0x10)), (0x44, Some(0x40))]);
    bus.twice(0x0F_FE10);
    answers(&mut bus, 0x0F_FE00, &[
        (0x33, NO), (0x41, Some(0)), (0x44, Some(0)), (0x45, YES), (0x3D, NO), (0x40, NO), (0x48, YES),
    ]);
    bus.twice(0x0F_FE20);
    bus.twice(0x0F_FE16);
    answers(&mut bus, 0x0F_FE00, &[(0x45, NO), (0x3D, YES)]);
}

// IEC 62386-103 Table 21
#[test]
fn a_button_instance_answers_its_queries_before_and_after_configuration() {
    let mut bus = Bus::new();
    let fixed = [(0x80, Some(1)), (0x81, Some(1)), (0x82, NO), (0x83, Some(2)), (0x8C, Some(0)), (0x8D, NO),
        (0x8E, Some(0xFE)), (0x91, NO), (0x0B, Some(10)), (0x0D, Some(10))];
    answers(&mut bus, INSTANCE_2, &fixed);
    answers(&mut bus, INSTANCE_2, &[
        (0x84, Some(3)), (0x86, YES), (0x88, YES), (0x89, YES), (0x8A, YES), (0x8B, Some(0)), (0x90, Some(0xF4)),
        (0x0A, Some(25)), (0x0C, Some(0)), (0x0E, Some(8)), (0x0F, Some(20)),
    ]);
    let configured = [(0x61, 5, 0x84), (0x64, 9, 0x88), (0x65, 0, 0x89), (0x66, 31, 0x8A), (0x67, 4, 0x8B),
        (0x68, 0x3B, 0x90), (0x00, 77, 0x0A), (0x01, 100, 0x0C), (0x02, 5, 0x0E), (0x03, 255, 0x0F)];
    for (command, value, query) in configured {
        set(&mut bus, INSTANCE_2 | command, value);
        answers(&mut bus, INSTANCE_2, &[(query, Some(value))]);
    }
    for (command, value, query) in configured {
        answers(&mut bus, INSTANCE_2, &[(query, Some(value))]);
        assert_ne!(bus.send(0xFF_0100 | query), Reply::Byte(value), "{command:02x} reached another instance");
    }
    answers(&mut bus, INSTANCE_2, &fixed);
    bus.twice(INSTANCE_2 | 0x63);
    answers(&mut bus, INSTANCE_2, &[(0x83, Some(0)), (0x86, NO)]);
}

#[test]
fn values_outside_their_range_leave_an_instance_alone() {
    let mut bus = Bus::new();
    let refused = [(0x61, 1, 0x84, 3), (0x61, 6, 0x84, 3), (0x64, 32, 0x88, 255), (0x67, 5, 0x8B, 0),
        (0x00, 9, 0x0A, 25), (0x01, 9, 0x0C, 0), (0x01, 101, 0x0C, 0), (0x02, 4, 0x0E, 8), (0x02, 101, 0x0E, 8),
        (0x03, 4, 0x0F, 20), (0x67, 1, 0x8B, 0), (0x67, 3, 0x8B, 0)];
    for (command, value, query, kept) in refused {
        set(&mut bus, INSTANCE_2 | command, value);
        answers(&mut bus, INSTANCE_2, &[(query, Some(kept))]);
    }
    for (command, value, query) in [(0x03, 5, 0x0F), (0x02, 5, 0x0E), (0x02, 100, 0x0E), (0x00, 10, 0x0A), (0x01, 100, 0x0C)] {
        set(&mut bus, INSTANCE_2 | command, value);
        answers(&mut bus, INSTANCE_2, &[(query, Some(value))]);
    }
    let mut bus = with_settings(|bytes| bytes[0] = 1);
    set(&mut bus, 0xFF_FF68, 0xF4);
    answers(&mut bus, ENCODER, &[(0x90, Some(1))]);
}

#[test]
fn an_encoder_instance_answers_as_an_absolute_input() {
    let mut bus = with_settings(|bytes| bytes[0] = 1);
    answers(&mut bus, DEVICE, &[(0x35, Some(3))]);
    answers(&mut bus, ENCODER, &[
        (0x80, Some(2)), (0x81, Some(10)), (0x90, Some(1)), (0x0A, NO), (0x1D, Some(2)), (0x1E, Some(0)),
        (0x8C, Some(0x80)), (0x8D, Some(0x20)), (0x8D, NO),
    ]);
    answers(&mut bus, ENCODER, &[(0x8C, Some(0x80))]);
    answers(&mut bus, 0xFF_0100, &[(0x8D, NO)]);
    answers(&mut bus, ENCODER, &[(0x8D, Some(0x20))]);
    set(&mut bus, ENCODER | 0x10, 9);
    set(&mut bus, ENCODER | 0x11, 7);
    set(&mut bus, ENCODER | 0x68, 0);
    answers(&mut bus, ENCODER, &[(0x1E, Some(9)), (0x1D, Some(7)), (0x90, Some(0))]);
}

#[test]
fn an_extended_version_is_told_for_the_implemented_parts_alone() {
    let mut bus = with_settings(|bytes| (bytes[0], bytes[1]) = (1, 1));
    for (part, version) in [(0, NO), (1, Some(8)), (2, Some(8)), (3, NO), (32, Some(8)), (33, NO)] {
        bus.send(0xC1_3000 | part);
        answers(&mut bus, DEVICE, &[(0x47, version)]);
    }
}

// IEC 62386-332 Table 5
#[test]
fn an_indicator_answers_its_queries_and_follows_its_commands() {
    let mut bus = with_settings(|bytes| bytes[1] = 1);
    answers(&mut bus, INSTANCE_2, &[(0x8E, Some(32))]);
    answers(&mut bus, INDICATOR_2, &[(0x4F, Some(3)), (0x4E, NO), (0x4D, YES), (0x4C, YES), (0x4A, Some(0))]);
    for (command, value, query) in [(0x12, 0x5B, 0x4D), (0x13, 200, 0x4C), (0x15, 9, 0x4A)] {
        set(&mut bus, INDICATOR_2 | command, value);
        answers(&mut bus, INDICATOR_2, &[(query, Some(value))]);
        assert_ne!(bus.send(0xFF_2100 | query), Reply::Byte(value));
    }
    bus.send(INDICATOR_2 | 0x10);
    answers(&mut bus, INDICATOR_2, &[(0x4E, YES)]);
    answers(&mut bus, 0xFF_2100, &[(0x4E, NO)]);
    bus.send(INDICATOR_2 | 0x11);
    answers(&mut bus, INDICATOR_2, &[(0x4E, NO)]);
}

fn distinct(mode: PortMode) -> Variables {
    let mut variables = Variables::factory(mode);
    (variables.address, variables.random, variables.groups) = (41, 0x12_3456, 0x8421_1248);
    (variables.application_active, variables.power_notification) = (false, true);
    for (index, (instance, feedback)) in variables.instances.iter_mut().zip(&mut variables.feedback).enumerate() {
        let step = index as u8;
        let encoder = mode.has_encoder() && index == 0;
        let timers = if encoder { [3, 4, 0, 0] } else { [30 + step, 40 + step, 50 + step, 60 + step] };
        let filter = if encoder { 0 } else { 0xA0 + step };
        *instance = Instance {
            groups: [step, 31 - step, 0xFF], filter, priority: 2 + step, scheme: 1 + step, active: index & 1 == 0, timers,
        };
        *feedback = FeedbackVariables { timing: 70 + step, active_brightness: 80 + step, inactive_brightness: 90 + step };
    }
    variables
}

#[test]
fn every_variable_survives_the_record() {
    for mode in [PortMode::FourKeys, PortMode::EncoderAndTwoKeys] {
        let factory = Variables::factory(mode);
        for variables in [distinct(mode), factory, Variables { power_notification: true, ..factory }] {
            assert_eq!(Variables::from_words(&variables.to_words(), mode), Some(variables));
        }
    }
}

#[test]
fn a_record_with_an_impossible_variable_gives_way_to_factory_values() {
    const ADDRESS_64: u32 = 0x4000_0000;
    const GROUP_32: (usize, u32) = (2, 0x0000_0020);
    const SCHEME_5: (usize, u32) = (8, 0x1000_0000);
    let mode = PortMode::FourKeys;
    let words = distinct(mode).to_words();
    for (at, bits) in [GROUP_32, SCHEME_5] {
        let mut damaged = words;
        damaged[at] |= bits;
        assert_ne!(damaged, words);
        let Variables { address, random, groups, application_active, power_notification, .. } = distinct(mode);
        let kept = Variables {
            address, random, groups, application_active, power_notification, ..Variables::factory(mode)
        };
        assert_eq!(Variables::from_words(&damaged, mode), Some(kept), "word {at}");
    }
    let mut damaged = words;
    damaged[0] |= ADDRESS_64;
    assert_eq!(Variables::from_words(&damaged, mode), None);
    assert_eq!(Variables::from_words(&words[..1], mode), None);
}

// IEC 62386-103 §11.10.21
#[test]
fn a_test_frame_is_repeated_as_asked() {
    let mut bus = Bus::new();
    bus.send(0xC9_1122);
    bus.send(0xC1_3033);
    for (control, count, data) in [(0x01, 1, 0x33_2211), (0x1D, 4, 0x33_2211), (0x6A, 2, 0x3322), (0x00, 0, 0), (0x06, 0, 0),
        (0x81, 0, 0)] {
        bus.send(0xC1_3300 | control);
        let sent = bus.keys(0, (SECOND / MILLISECOND) / 10);
        assert_eq!(sent, vec![data; count], "{control:02x}");
    }
}

fn read_bank(bus: &mut Bus, bank: u32, count: usize) -> Vec<Option<u8>> {
    bus.send(0xC7_0000 | bank << 8);
    let mut read = Vec::new();
    for _ in 0..count {
        read.push(match bus.send(DEVICE | 0x3C) {
            Reply::Byte(byte) => Some(byte),
            _ => None,
        });
    }
    read
}

fn write_bank(bus: &mut Bus, location: u8, bytes: &[u8]) -> Vec<Reply> {
    bus.send(0xC7_0202);
    bus.twice(DEVICE | 0x15);
    assert_eq!(bus.send(0xC1_2055), Reply::Byte(0x55));
    bus.send(0xC1_3000 | u32::from(location));
    bytes.iter().map(|byte| bus.send(0xC1_2000 | u32::from(*byte))).collect()
}

// IEC 62386-103 Table 9
#[test]
fn memory_bank_0_tells_the_identity() {
    let mut bus = Bus::new();
    let mut expected: Vec<Option<u8>> = [0x1A].into_iter().map(Some).collect();
    expected.extend([None, Some(3)]);
    expected.extend([1, 2, 3, 4, 5, 6, 1, 0].map(Some));
    expected.extend([Some(1); 8]);
    expected.extend([1, 0, 8, 0xFF, 8, 1, 0, 0].map(Some));
    expected.push(None);
    assert_eq!(read_bank(&mut bus, 0, 0x1C), expected);
    assert_eq!(read_bank(&mut bus, 1, 3), [None; 3]);
}

fn lock_of_bank_3(bus: &mut Bus) -> Option<u8> {
    read_bank(bus, 3, 3)[2]
}

// IEC 62386-103 §9.10.2, Table 11
#[test]
fn memory_bank_3_tells_the_counters_and_lets_only_its_lock_be_written() {
    let mut bus = Bus::new();
    bus.send(DEVICE | 0x30);
    let read = read_bank(&mut bus, 3, 0x49);
    assert_eq!(read[..4], [Some(0x47), None, Some(0xFF), Some(1)]);
    assert_eq!(read[4..8], [Some(0); 4], "seconds");
    assert_eq!(read[0x0C..0x10], [0, 0, 0, 1].map(Some), "the pointer");
    assert_eq!(read[0x10..0x14], [0, 0, 0, 18].map(Some), "the status and every reading up to this one");
    assert_eq!(read[0x48], None);
    for (location, answer) in [(0x00, Reply::None), (0x03, Reply::None), (0x10, Reply::None), (0x02, Reply::Byte(0x55))] {
        bus.send(0xC7_0300 | location);
        bus.twice(DEVICE | 0x15);
        assert_eq!(bus.send(0xC1_2055), answer, "{location:02x}");
    }
    assert_eq!(lock_of_bank_3(&mut bus), Some(0x55));
}

// IEC 62386-103 §9.11.2
#[test]
fn a_reset_of_the_bank_closes_an_open_lock_and_keeps_the_counters() {
    for (bank, closes) in [(3, true), (0, true), (2, false)] {
        let mut bus = Bus::new();
        bus.counts.lost = 7;
        bus.send(0xC7_0302);
        bus.twice(DEVICE | 0x15);
        bus.send(0xC1_2055);
        bus.send(0xC1_3000 | bank);
        bus.twice(DEVICE | 0x11);
        assert_eq!(lock_of_bank_3(&mut bus), Some(if closes { 0xFF } else { 0x55 }), "bank {bank}");
        bus.send(0xC7_0324);
        assert_eq!([(); 4].map(|()| bus.send(DEVICE | 0x3C)), [0, 0, 0, 7].map(Reply::Byte));
    }
}

// IEC 62386-103 §9.10.4
#[test]
fn a_counter_is_whole_until_its_reading_is_broken_off() {
    let other_commands = [(DEVICE | 0x35, Some(0x00)), (0x03_FE35, Some(0xFF)), (0xC1_0007, Some(0x00))];
    for (between, second) in other_commands {
        let mut bus = Bus::new();
        bus.counts.lost = 0x00FF_FFFF;
        bus.send(0xC7_0324);
        assert_eq!(bus.send(DEVICE | 0x3C), Reply::Byte(0x00));
        bus.counts.lost = 0x0100_0000;
        bus.send(between);
        assert_eq!(bus.send(DEVICE | 0x3C), second.map_or(Reply::None, Reply::Byte), "{between:06x}");
    }
}

#[test]
fn memory_bank_2_takes_settings_and_one_commit() {
    let mut bus = Bus::new();
    let head = read_bank(&mut bus, 2, 10);
    assert_eq!(head[..6], [0xFB, 0, 0xFF, 2, 0, 0].map(Some));
    assert_eq!(head[8..], [0, 0].map(Some));
    assert_eq!(write_bank(&mut bus, 0x12, &[10, 1]), [10, 1].map(Reply::Byte));
    assert_eq!(bus.core.device.settings, Settings::DEFAULT);
    assert_eq!(write_bank(&mut bus, 0x08, &[0xA5]), [Reply::Byte(0xA5)]);
    assert_eq!(bus.core.device.settings.controllers_group(), Some(10));
    assert!(bus.core.device.settings.encoder_reversed());
    assert!(bus.core.unsaved().settings);
    assert_eq!(read_bank(&mut bus, 2, 6)[..6], [0xFB, 0, 0x55, 2, 0, 1].map(Some));
}

#[test]
fn a_direct_write_needs_the_write_enable_that_any_other_command_ends() {
    let mut bus = Bus::new();
    write_bank(&mut bus, 0x10, &[]);
    assert_eq!(bus.send(0xC5_1214), Reply::Byte(0x14));
    assert_eq!(bus.send(0xC5_1315), Reply::Byte(0x15));
    bus.send(DEVICE | 0x39);
    assert_eq!(bus.send(0xC5_1214), Reply::None);
    assert_eq!(bus.send(0xC1_2014), Reply::None);
}

// IEC 62386-301 Table 2
#[test]
fn every_gesture_has_the_event_code_of_the_standard() {
    let mut bus = Bus::new();
    set(&mut bus, 0xFF_0068, 0xFF);
    set(&mut bus, 0xFF_0001, 10);
    let event = |code: u32| 0x82_8000 | code;
    bus.keys(0, 40);
    assert_eq!(bus.keys(1, 100), [event(1)]);
    assert_eq!(bus.keys(0, 100), [event(0)]);
    assert_eq!(bus.keys(1, 60), [event(5)]);
    assert_eq!(bus.keys(0, 400), [event(0)]);
    assert_eq!(bus.click(0), [event(1), event(0)]);
    assert_eq!(bus.keys(0, 300), [event(2)]);
    let held = bus.keys(1, 21_000);
    assert_eq!(held[..3], [event(1), event(9), event(11)]);
    assert_eq!(held[held.len() - 1], event(15));
    assert_eq!(bus.keys(0, 100), [event(14)]);
}

// IEC 62386-301 §9.5.1
#[test]
fn a_delayed_short_press_is_told_before_the_next_press() {
    let mut bus = Bus::new();
    set(&mut bus, 0xFF_0068, 0b0110);
    set(&mut bus, 0xFF_0001, 20);
    bus.keys(0, 40);
    let mut sent = Vec::new();
    for _ in 0..2 {
        sent.extend(bus.keys(1, 100));
        sent.extend(bus.keys(0, 100));
    }
    sent.extend(bus.keys(0, 600));
    assert_eq!(sent, [0x82_8001, 0x82_8002, 0x82_8001, 0x82_8002]);
}

// IEC 62386-301 Table 3
#[test]
fn a_long_press_ends_with_an_event_when_stuck_events_are_off() {
    for (filter, code) in [(0x74, 0x0C), (0x31, 0x00), (0xF4, 0x0E)] {
        let mut bus = Bus::new();
        set(&mut bus, 0xFF_0068, filter);
        bus.keys(0, 40);
        bus.keys(1, 21_000);
        assert_eq!(bus.keys(0, 200), [0x82_8000 | code], "filter {filter:02x}");
    }
}

// IEC 62386-103 §9.12.2
#[test]
fn a_power_cycle_is_told_once_when_it_was_asked_for() {
    let mut bus = Bus::new();
    bus.twice(DEVICE | 0x1F);
    bus.core.power_cycle(bus.now, 0);
    assert_eq!(bus.keys(0, 5_000).len(), 1);
    assert_eq!(bus.keys(0, 5_000), []);
}

// IEC 62386-103 §11.10.4
#[test]
fn a_random_address_never_equals_the_mask() {
    for (entropy, middle) in [(0xFFFF_FFFF, 0xFE), (0xAA12_3456, 0x56)] {
        let mut bus = Bus::with_entropy(entropy);
        bus.twice(0xC1_0100 | 0xFF);
        assert_eq!(bus.send(0xC1_0200), Reply::None);
        answers(&mut bus, DEVICE, &[(0x3B, YES)]);
        bus.twice(0xC1_0200);
        answers(&mut bus, DEVICE, &[(0x3B, Some(middle))]);
    }
}

// IEC 62386-103 §9.14.3, Table 64
#[test]
fn identification_stops_on_every_instruction_but_a_query() {
    let kept = [0xC1_01FF, 0xC1_0300, 0xC1_0905, 0xC1_0A00, DEVICE | 0x30, INSTANCE_2 | 0x80, INSTANCE_2 | 0x0A,
        0xFF_FD4E, 0xFF_FE00];
    let stopping = [0xC1_0000, 0xC1_0400, 0xC1_3002, 0xC1_3102, 0xC1_3202, 0xC5_0102, 0xC7_0102, 0xC9_0102,
        0xC1_2000, 0xC1_2100, 0xC1_3300, DEVICE | 0x10, INSTANCE_2 | 0x62, INSTANCE_2, 0xFF_FD10];
    let runs_after = |word: u32| {
        let mut bus = with_settings(|bytes| bytes[1] = 1);
        bus.twice(DEVICE);
        bus.send(word);
        bus.core.device.is_identifying()
    };
    assert!(kept.iter().all(|&word| runs_after(word)), "{kept:06x?}");
    for word in stopping {
        assert!(!runs_after(word), "{word:06x}");
    }
}

// IEC 62386-302 §9.5.1
#[test]
fn an_encoder_reports_on_time_after_any_time_disabled() {
    let mut bus = with_settings(|bytes| bytes[0] = 1);
    set(&mut bus, ENCODER | 0x10, 10);
    bus.keys(0, 25_000);
    bus.twice(ENCODER | 0x63);
    for _ in 0..40 * 60 {
        bus.now = bus.now.wrapping_add(SECOND);
        bus.core.inputs(bus.now, 0);
        assert_eq!(bus.core.next(bus.now), None);
    }
    bus.twice(ENCODER | 0x62);
    assert_eq!(bus.keys(0, 11_000).len(), 1);
}

#[test]
fn a_power_loss_between_the_two_records_keeps_the_address() {
    let mut bus = Bus::new();
    set(&mut bus, DEVICE | 0x14, 7);
    bus.send(0xC9_0004);
    bus.twice(DEVICE | 0x19);
    let (old, old_settings) = (bus.core.variable_words(), bus.core.setting_words());
    let mut bytes = *Settings::DEFAULT.bytes();
    bytes[0] = 1;
    assert!(bus.core.offer_settings(&bytes, bus.now));
    let (new, new_settings) = (bus.core.variable_words(), bus.core.setting_words());
    for (variables, (words, generation)) in [(&new, &old_settings), (&old, &new_settings), (&new, &new_settings)] {
        let stored = Stored { variables: Some(variables), settings: Some((words, *generation)) };
        let restarted = Core::new(bus.core.device.identity, &stored, 0, 0);
        let restored = &restarted.device.variables;
        assert_eq!((restored.address, restored.groups), (7, 4));
        assert_eq!(restored.instances, crate::variables::Variables::factory(restarted.device.mode()).instances);
    }
}

// IEC 62386-103 Table 1, §11.10.3
#[test]
fn the_last_group_and_the_last_address_are_reached() {
    let mut bus = Bus::new();
    bus.send(0xC9_8000);
    bus.twice(DEVICE | 0x1A);
    assert_eq!(bus.send(0xBF_FE35), Reply::Byte(4));
    assert_eq!(bus.send(0xBD_FE35), Reply::None);
    set(&mut bus, DEVICE | 0x14, 63);
    assert_eq!(bus.send(0x7F_FE35), Reply::Byte(4));
    bus.twice(0xC1_013E);
    assert_eq!(bus.send(0xC1_0300), Reply::None, "INITIALISE for another address");
    bus.twice(0xC1_013F);
    assert_eq!(bus.send(0xC1_0300), Reply::Byte(0xFF));
}

// IEC 62386-103 §9.10.5
#[test]
fn a_reset_ends_the_write_enable() {
    let mut bus = Bus::new();
    write_bank(&mut bus, 0x10, &[]);
    bus.twice(DEVICE | 0x10);
    bus.send(0xC7_0210);
    assert_eq!(bus.send(0xC1_2001), Reply::None);
}

// IEC 62386-103 §11.10.21
#[test]
fn a_test_frame_in_a_transaction_follows_itself_first() {
    for (control, priorities) in [(0x4C, [4, 1]), (0x0C, [4, 4])] {
        let mut bus = Bus::new();
        bus.send(0xC1_3300 | control);
        let sent = priorities.map(|_| {
            let transmit = bus.core.next(bus.now).expect("a test frame waits");
            bus.core.transmitted(bus.now, Outcome::Sent(Reply::None));
            transmit.priority
        });
        assert_eq!(sent, priorities);
    }
}

// IEC 62386-103 §11.10.21
#[test]
fn foreign_frames_break_only_test_frames_of_one_transaction() {
    for (control, expected) in [(0x1D, 4), (0x5D, 20)] {
        let mut bus = Bus::new();
        bus.send(0xC1_3300 | control);
        let mut sent = 0;
        while bus.core.next(bus.now).is_some() && sent < 50 {
            bus.core.transmitted(bus.now, Outcome::Sent(Reply::None));
            sent += 1;
            bus.send(0xFF_FE30);
        }
        assert_eq!(sent, expected, "{control:02x}");
    }
}

pub(crate) fn turn(bus: &mut Bus) -> Vec<u32> {
    [0b01, 0b11, 0b10, 0b00].into_iter().flat_map(|contacts| bus.keys(contacts, 8)).collect()
}

#[test]
fn a_reversed_encoder_counts_the_other_way() {
    let position = |flags: u8| {
        let mut bus = with_settings(|bytes| (bytes[0], bytes[3]) = (1, flags));
        bus.keys(0, 40);
        turn(&mut bus);
        bus.keys(0, 200);
        bus.send(ENCODER | 0x8C)
    };
    let (forward, reversed) = (position(0), position(1));
    assert_ne!(forward, reversed);
    assert!([forward, reversed].contains(&Reply::Byte(0x7F)), "one step below the centre");
}

// IEC 62386-302 §9.4.5
#[test]
fn a_turn_is_forgotten_with_the_bus() {
    let mut bus = with_settings(|bytes| bytes[0] = 1);
    bus.keys(0, 40);
    for contacts in [0b01, 0b11, 0b10, 0b00] {
        bus.now += 8 * MILLISECOND;
        bus.core.inputs(bus.now, contacts);
    }
    bus.core.bus_down();
    assert_eq!(bus.keys(0, 400), []);
}

// IEC 62386-103 §9.9.3
#[test]
fn quiescent_mode_ends_after_a_quarter_of_an_hour() {
    let mut bus = Bus::new();
    bus.twice(DEVICE | 0x1D);
    for (minutes, answer) in [(14, YES), (2, NO)] {
        bus.now += minutes * 60 * SECOND;
        answers(&mut bus, DEVICE, &[(0x40, answer)]);
    }
}

#[test]
fn an_instance_beyond_the_port_mode_does_not_exist() {
    let mut bus = with_settings(|bytes| bytes[0] = 1);
    answers(&mut bus, 0xFF_0200, &[(0x80, Some(1))]);
    answers(&mut bus, 0xFF_0300, &[(0x80, NO), (0x84, NO)]);
    answers(&mut bus, 0xFF_C200, &[(0x80, Some(2))]);
}

// IEC 62386-103 §9.12.2
#[test]
fn a_power_cycle_is_told_after_1_3_to_5_seconds() {
    let told_after = |entropy: u32| {
        let mut bus = Bus::new();
        bus.twice(DEVICE | 0x1F);
        bus.core.power_cycle(bus.now, entropy);
        (0..6_000).step_by(20).find(|_| !bus.keys(0, 20).is_empty()).expect("it is told")
    };
    let delays = [0, 1, 0x1234_5678, 0x89AB_CDEF, u32::MAX].map(told_after);
    assert!(delays.iter().all(|delay| (1_280..=5_000).contains(delay)), "{delays:?}");
    assert!(delays.iter().max() > delays.iter().min().map(|least| least + 500).as_ref(), "{delays:?}");
}

// IEC 62386-301 §9.4.7
#[test]
fn an_event_that_waits_for_the_bus_is_lost_with_its_power() {
    let mut bus = Bus::new();
    bus.keys(0, 40);
    for pressed in [1; 50].into_iter().chain([0; 10]) {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, pressed);
    }
    bus.core.bus_down();
    assert_eq!(bus.keys(0, 1_000), []);
}

#[test]
fn a_power_cycle_does_not_forget_what_is_not_saved() {
    let mut bus = Bus::new();
    set(&mut bus, DEVICE | 0x14, 9);
    bus.core.power_cycle(bus.now, 0);
    assert!(bus.core.unsaved().variables);
}

#[test]
fn settings_from_a_phone_are_seen_in_the_memory_bank() {
    let mut bus = with_settings(|bytes| bytes[2] = 9);
    let bank = read_bank(&mut bus, 2, 0x13);
    assert_eq!([bank[4], bank[5], bank[0x12]], [Some(0), Some(1), Some(9)]);
}

// IEC 62386-301 Table 6, §9.6
#[test]
fn a_pressed_and_a_stuck_button_answer_for_themselves() {
    let mut bus = Bus::new();
    let button = 0xFF_0000;
    bus.keys(0, 40);
    answers(&mut bus, button, &[(0x8C, Some(0)), (0x82, NO)]);
    bus.keys(1, 100);
    answers(&mut bus, button, &[(0x8C, Some(0xFF)), (0x82, NO)]);
    bus.keys(1, 21_000);
    answers(&mut bus, button, &[(0x82, Some(1))]);
}

// IEC 62386-103 Table 21
#[test]
fn a_device_without_a_feature_says_so() {
    answers(&mut Bus::new(), DEVICE, &[(0x40, NO), (0x8E, Some(254))]);
}

// IEC 62386-103 §9.12.2
#[test]
fn own_frames_take_their_priority_and_expect_no_answer() {
    let mut bus = Bus::new();
    set(&mut bus, 0xFF_0061, 5);
    bus.twice(DEVICE | 0x1F);
    let sent = |bus: &mut Bus, pressed: u8| {
        for _ in 0..1_500 {
            bus.now += 4 * MILLISECOND;
            bus.core.inputs(bus.now, pressed);
            if let Some(transmit) = bus.core.next(bus.now) {
                bus.core.transmitted(bus.now, Outcome::Sent(Reply::None));
                return (transmit.priority, transmit.expects_answer);
            }
        }
        panic!("nothing is sent");
    };
    bus.core.power_cycle(bus.now, 0);
    assert_eq!(sent(&mut bus, 0), (2, false));
    assert_eq!(sent(&mut bus, 1), (5, false));
}

// IEC 62386-103 Table 1
#[test]
fn reserved_addresses_reach_nobody() {
    let mut bus = Bus::new();
    for address in [0xC3, 0xCB, 0xDF, 0xE1, 0xFB, 0xFE, 0x00] {
        assert_eq!(bus.send(address << 16 | 0xFE35), Reply::None, "{address:02x}");
    }
}

#[test]
fn a_write_recentres_the_encoder() {
    let mut bus = with_settings(|bytes| (bytes[0], bytes[4]) = (1, 1));
    bus.keys(0, 40);
    turn(&mut bus);
    bus.keys(0, 200);
    assert_ne!(bus.send(ENCODER | 0x8C), Reply::Byte(0x80));
    write_bank(&mut bus, 9, &[1]);
    bus.keys(0, 40);
    assert_eq!(bus.send(ENCODER | 0x8C), Reply::Byte(0x80));
}
