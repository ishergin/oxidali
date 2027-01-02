use std::collections::BTreeMap;

use cucumber::{given, then, when};
use dali2rust_button_record::bank::{COMMIT, COMMIT_AT, SETTINGS_AT, SETTINGS_BANK};
use dali2rust_button_record::settings::KEYS;
use dali2rust_button_record::{Condition, Gesture, PortMode, Source, Step, Target, Turn};
use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::controller::Answer;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::line::{Heard, Speaker};
use dali2rust_button_sim::phone::Outcome;

use super::button_plan::{Mapping, Plan};
use crate::DaliWorld;

pub(super) const MILLISECOND: u64 = 1_000;
pub(super) const SECOND: u64 = 1_000 * MILLISECOND;
// IEC 62386-101 Table 22
const TRANSACTION_GAP: std::ops::RangeInclusive<u64> = 13_500..=14_700;
const FORWARD_16: u8 = 16;
const BACKWARD: u8 = 8;
pub(super) const START: u64 = SECOND;
pub(super) const REST: u64 = SECOND;
const DELAYED_SAVE: u64 = 10 * SECOND;
const BLINK_SAMPLE: u64 = 100 * MILLISECOND;
const BLINK_SAMPLES: usize = 20;
const FACTORY_VERSION: [u8; 2] = [1, 0];
const IMAGE_PAGES: usize = 4;

const DEVICE: u8 = 0xFE;
const UNADDRESSED: u8 = 0xFD;
const EVERY: u8 = 0x7F;
pub(super) const LAMP_FRAME_TEXT: usize = 5;
const SET_EVENT_FILTER: u8 = 0x68;
const SET_DOUBLE_TIMER: u8 = 0x01;
const DEFAULT_FILTER: u8 = 0b1111_0100;
const DOUBLE_FILTER: u8 = 0b1000;
const DOUBLE_UNIT_MS: u64 = 20;
const TUNABLE_MIREK: (u16, u16) = (153, 370);
pub(super) const ENCODER_PATTERN: [u8; 4] = [0b01, 0b11, 0b10, 0b00];

#[derive(Debug)]
pub struct ButtonRig {
    pub(crate) bus: Bus,
    addresses: BTreeMap<u8, usize>,
    plans: BTreeMap<u8, Plan>,
    supervision: Option<u64>,
    supervised_at: u64,
    checked: usize,
    answer: Answer,
    reading: (u8, Vec<Answer>),
    written: Vec<Answer>,
    pub(super) firmware: Image,
    faults: Vec<usize>,
    pub(super) told: Option<Outcome>,
    pub(super) unanswered: Option<usize>,
}

pub(super) fn factory_image() -> Image {
    Image::new(FACTORY_VERSION, IMAGE_PAGES, true)
}

impl ButtonRig {
    fn new() -> Self {
        Self {
            bus: Bus::default(),
            addresses: BTreeMap::new(),
            plans: BTreeMap::new(),
            supervision: None,
            supervised_at: 0,
            checked: 0,
            answer: Answer::None,
            reading: (0, Vec::new()),
            written: Vec::new(),
            firmware: Image::new([2, 0], IMAGE_PAGES, true),
            faults: Vec::new(),
            told: None,
            unanswered: None,
        }
    }

    pub(super) fn with_lamps(lamps: [u8; 2], group: u8) -> Self {
        let mut rig = Self::new();
        rig.bus.add_lamps(&lamps);
        put_in_a_group(&mut rig, lamps, group);
        rig
    }

    pub(super) fn with_a_lit_button_at(address: u8) -> Self {
        let mut rig = Self::new();
        rig.put_a_button_at(address);
        rig.plan(address, |plan| plan.indicators = true);
        rig.checked = rig.bus.heard.len();
        rig
    }

    fn add_button(&mut self) -> usize {
        let index = self.bus.add_button(&factory_image());
        self.bus.run_for(START);
        index
    }

    fn put_a_button_at(&mut self, address: u8) {
        let index = self.add_button();
        self.bus.set_dtr(0, address);
        self.bus.command_twice([UNADDRESSED, DEVICE, 0x14]);
        self.addresses.insert(address, index);
    }

    pub(super) fn swap_the_button_at(&mut self, address: u8) {
        let (old, now) = (self.at(address), self.bus.now);
        self.bus.buttons[old].power(now, false);
        self.bus.run_for(REST);
        self.put_a_button_at(address);
    }

    pub(super) fn stands_at(&mut self, address: u8, index: usize) {
        self.addresses.insert(address, index);
    }

    pub(super) fn at(&self, address: u8) -> usize {
        *self.addresses.get(&address).expect("a button with this address")
    }

    pub(super) fn run(&mut self, duration: u64) {
        let end = self.bus.now + duration;
        while let Some(due) = self.supervision.map(|period| self.supervised_at + period).filter(|due| *due <= end) {
            self.bus.run_until(due);
            self.supervised_at = due;
            for address in self.addresses.keys().copied().collect::<Vec<_>>() {
                self.bus.device_query(address, 0x30);
            }
        }
        self.bus.run_until(end);
    }

    fn press(&mut self, buttons: &[u8], key: u8, duration: u64) {
        for pressed in [1 << (key - 1), 0] {
            for index in buttons.iter().map(|address| self.at(*address)).collect::<Vec<_>>() {
                let now = self.bus.now;
                self.bus.buttons[index].set_keys(pressed, now);
            }
            self.run(if pressed == 0 { REST } else { duration });
        }
    }

    fn configure(&mut self, address: u8, instance: u8, opcode: u8, value: u8) {
        self.bus.set_dtr(0, value);
        self.bus.command_twice([address << 1 | 1, instance, opcode]);
    }

    fn write_settings(&mut self, address: u8, at: u8, bytes: &[u8]) {
        self.bus.unlock_bank(address, SETTINGS_BANK);
        self.written = self.bus.write_bank(address, SETTINGS_BANK, at, bytes);
    }

    fn commit_settings(&mut self, address: u8) {
        self.write_settings(address, COMMIT_AT, &[COMMIT]);
        self.bus.run_for(REST);
    }

    fn plan(&mut self, address: u8, change: impl FnOnce(&mut Plan)) {
        let plan = self.plans.entry(address).or_default();
        change(plan);
        let bytes = plan.record();
        self.write_settings(address, SETTINGS_AT, &bytes);
        self.commit_settings(address);
    }

    fn lose_power(&mut self, duration: u64) {
        self.bus.set_power(false);
        self.bus.run_for(duration);
        self.bus.set_power(true);
        self.bus.run_for(START);
    }

    fn press_without_power(&mut self, address: u8, key: u8, duration: u64) {
        let index = self.at(address);
        self.bus.set_power(false);
        for pressed in [0, 1 << (key - 1), 0] {
            let now = self.bus.now;
            self.bus.buttons[index].set_keys(pressed, now);
            self.bus.run_for(duration);
        }
        self.bus.set_power(true);
        self.bus.run_for(START);
        self.run(REST);
    }

    fn transfer_until(&mut self, address: u8, last: usize) {
        assert_ne!(self.bus.start_transfer(address), Answer::None, "the transfer starts");
        for (number, block) in self.firmware.package().iter().enumerate().take(last + 1) {
            assert!(self.bus.send_block(number, block));
        }
        assert!(self.bus.transfer_runs());
    }

    fn button_frames(&self) -> Vec<String> {
        let by_button = |speakers: &[Speaker]| speakers.iter().any(|speaker| matches!(speaker, Speaker::Button(_)));
        let heard = self.bus.heard[self.checked..].iter();
        heard
            .filter(|heard| by_button(&heard.speakers))
            .filter_map(|heard| heard.frame)
            .filter(|&(_, bits)| bits != 8)
            .map(|(data, bits)| hex(&data.to_be_bytes()[4 - usize::from(bits) / 8..]))
            .collect()
    }

    pub(super) fn take_button_frames(&mut self) -> Vec<String> {
        let frames = self.button_frames();
        self.checked = self.bus.heard.len();
        frames
    }

    fn transfer(&mut self, address: u8, damaged: Option<usize>) {
        assert_ne!(self.bus.start_transfer(address), Answer::None, "the transfer starts");
        self.faults.clear();
        for (number, mut block) in self.firmware.package().into_iter().enumerate() {
            if damaged == Some(number) {
                block[20] ^= 0x10;
            }
            if !self.bus.send_block(number, &block) {
                self.faults.push(number);
            }
        }
        if damaged.is_none() {
            assert_eq!(self.bus.finish_transfer(), Answer::None, "the transfer is complete");
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ")
}

fn bytes(text: &str) -> Vec<u8> {
    text.split_whitespace().map(|byte| u8::from_str_radix(byte, 16).expect("hex")).collect()
}

pub(super) fn numbers(text: &str) -> Vec<u8> {
    text.split([',', ' ']).filter(|part| !part.is_empty()).map(|part| part.parse().expect("a number")).collect()
}

pub(super) fn frames(text: &str) -> Vec<String> {
    text.split(',').map(|frame| frame.trim().to_string()).filter(|frame| !frame.is_empty()).collect()
}

fn location(text: &str) -> u8 {
    u8::from_str_radix(text, 16).expect("hex")
}

pub(super) fn rig(world: &mut DaliWorld) -> &mut ButtonRig {
    world.button.as_mut().expect("the scenario sets up a button bus")
}

// BTN-001 BTN-002 BTN-003 BTN-004 BTN-005 BTN-006 BTN-007 BTN-008 BTN-009 BTN-011 BTN-012 BTN-014 BTN-015 BTN-020 BTN-021 BTN-022 BTN-023 BTN-024 BTN-025 BTN-026 BTN-027 BTN-028 BTN-030 BTN-031 BTN-032 BTN-033 BTN-040 BTN-041 BTN-042 BTN-043 BTN-050 BTN-051 BTN-052 BTN-053 BTN-054 BTN-055 BTN-056 BTN-057 BTN-060 BTN-061 BTN-062 BTN-063 BTN-064 BTN-065 BTN-066 BTN-067 BTN-070 BTN-071 BTN-072 BTN-073 BTN-074 BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 BTN-081 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-086 KEYPAD-087 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-110 KEYPAD-111 KEYPAD-112 KEYPAD-113 KEYPAD-114 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-121 KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-132 KEYPAD-133 KEYPAD-137 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-060 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 BTN-082 BTN-083 BTN-084 BTN-085 RED-097 RED-098 RED-099 RED-100 KEYPAD-143 KEYPAD-144 KEYPAD-145 KEYPAD-146 KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 KEYPAD-153 KEYPAD-154 KEYPAD-155 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-148 ROOM-149 ROOM-150 ROOM-151 NIGHT-090 MASTER-015 MASTER-080 ROOM-290 KEYPAD-156 CLU-447
#[given(regex = r#"^a DALI bus with buttons at addresses "([^"]+)"$"#)]
async fn buttons_at(world: &mut DaliWorld, addresses: String) {
    let mut rig = ButtonRig::new();
    numbers(&addresses).into_iter().for_each(|address| rig.put_a_button_at(address));
    rig.checked = rig.bus.heard.len();
    world.button = Some(rig);
}

// BTN-010 BTN-013 BTN-075
#[given(regex = r"^a DALI bus with (\d+) buttons without addresses$")]
async fn new_buttons(world: &mut DaliWorld, count: usize) {
    let mut rig = ButtonRig::new();
    for _ in 0..count {
        rig.add_button();
    }
    world.button = Some(rig);
}

// BTN-010 BTN-013
#[when(regex = r"^the controller commissions control devices from address (\d+)$")]
async fn commission(world: &mut DaliWorld, first: u8) {
    rig(world).bus.commission(first);
}

// BTN-010 BTN-013 BTN-054
#[then(regex = r#"^buttons hold the addresses "([^"]+)"$"#)]
async fn hold_addresses(world: &mut DaliWorld, addresses: String) {
    let rig = rig(world);
    let present = |address: &u8| rig.bus.device_query(*address, 0x30) != Answer::None;
    let found: Vec<u8> = (0..64).filter(present).collect();
    assert_eq!(found, numbers(&addresses));
    assert_eq!(found.len(), rig.bus.buttons.len(), "one address per button");
}

// BTN-013 BTN-014 BTN-015 BTN-033 BTN-063
#[when(regex = r"^the bus loses power for (\d+) (seconds|ms)$")]
async fn power_loss(world: &mut DaliWorld, amount: u64, unit: String) {
    let unit = if unit == "ms" { MILLISECOND } else { SECOND };
    let rig = rig(world);
    rig.bus.run_for(REST);
    rig.lose_power(amount * unit);
}

// BTN-055
#[when(regex = r"^the bus loses power for (\d+) seconds after block (\d+) reached button (\d+)$")]
async fn power_loss_in_transfer(world: &mut DaliWorld, seconds: u64, last: usize, address: u8) {
    let rig = rig(world);
    rig.transfer_until(address, last);
    rig.lose_power(seconds * SECOND);
    assert!(!rig.bus.transfer_runs(), "a power cycle ends the transfer");
}

// BTN-001 BTN-002 BTN-003 BTN-004 BTN-005 BTN-006 BTN-007 BTN-008 BTN-009 BTN-020
#[given(regex = r"^a controller queries every button each (\d+) seconds$")]
async fn supervise(world: &mut DaliWorld, seconds: u64) {
    let rig = rig(world);
    rig.supervision = Some(seconds * SECOND);
    rig.supervised_at = rig.bus.now;
}

// BTN-015 BTN-020 BTN-043 BTN-053 BTN-057 BTN-063 BTN-072 KEYPAD-087
#[when(regex = r"^(\d+) seconds pass$")]
async fn time_passes(world: &mut DaliWorld, seconds: u64) {
    rig(world).run(seconds * SECOND);
}

// BTN-001 BTN-002 BTN-003 BTN-005 BTN-007 BTN-008 BTN-009 BTN-020 BTN-021 BTN-022 BTN-023 BTN-024 BTN-027 BTN-028 BTN-060 BTN-061 BTN-070 BTN-071 BTN-072 BTN-073
#[when(regex = r"^key (\d) of button (\d+) is held for (\d+) ms$")]
async fn hold_key(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    rig(world).press(&[address], key, duration * MILLISECOND);
}

// BTN-009
#[when(regex = r"^key (\d) of button (\d+) is held for (\d+) ms while the bus is without power$")]
async fn hold_without_power(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    rig(world).press_without_power(address, key, duration * MILLISECOND);
}

// BTN-004
#[when(regex = r"^key (\d) of buttons (\d+) and (\d+) is held for (\d+) ms$")]
async fn hold_two(world: &mut DaliWorld, key: u8, one: u8, two: u8, duration: u64) {
    rig(world).press(&[one, two], key, duration * MILLISECOND);
}

// BTN-025
#[when(regex = r"^key (\d) of buttons (\d+) and (\d+) is held for (\d+) ms, the second (\d+) ms later$")]
async fn hold_staggered(world: &mut DaliWorld, key: u8, one: u8, two: u8, duration: u64, delay: u64) {
    let rig = rig(world);
    for (pressed, rest) in [(1 << (key - 1), duration * MILLISECOND), (0, REST)] {
        for (address, pause) in [(one, delay * MILLISECOND), (two, 0)] {
            let (index, now) = (rig.at(address), rig.bus.now);
            rig.bus.buttons[index].set_keys(pressed, now);
            rig.run(pause);
        }
        rig.run(rest);
    }
}

// BTN-008
#[given(regex = r"^key (\d) of button (\d+) reports double presses within (\d+) ms$")]
async fn double_time(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    let rig = rig(world);
    rig.configure(address, key - 1, SET_EVENT_FILTER, DEFAULT_FILTER | DOUBLE_FILTER);
    rig.configure(address, key - 1, SET_DOUBLE_TIMER, (duration / DOUBLE_UNIT_MS) as u8);
}

// BTN-008 BTN-074
#[when(regex = r"^key (\d) of button (\d+) is pressed twice (\d+) ms apart$")]
async fn press_twice(world: &mut DaliWorld, key: u8, address: u8, apart: u64) {
    let rig = rig(world);
    let index = rig.at(address);
    let (down, pause) = (1 << (key - 1), apart * MILLISECOND);
    for (pressed, duration) in [(down, pause), (0, pause), (down, pause), (0, REST)] {
        let now = rig.bus.now;
        rig.bus.buttons[index].set_keys(pressed, now);
        rig.run(duration);
    }
}

// BTN-026 KEYPAD-130
#[given(regex = r"^the encoder of button (\d+) dims group (\d+)$")]
async fn encoder_dims(world: &mut DaliWorld, address: u8, group: u8) {
    let lamps = Target::Group(group);
    let turn = |turn, lit, dark| Mapping::new(0, Source::Knob(turn), Condition::Lamp(lamps), &[lit], &[dark]);
    rig(world).plan(address, |plan| {
        plan.map(turn(Turn::Clockwise, Step::StepUp(lamps), Step::OnAndStepUp(lamps)));
        plan.map(turn(Turn::CounterClockwise, Step::StepDown(lamps), Step::StepDown(lamps)));
    });
}

// BTN-006 BTN-026
#[when(regex = r"^the encoder of button (\d+) turns (\d+) detents clockwise within (\d+) ms$")]
async fn turn(world: &mut DaliWorld, address: u8, detents: usize, duration: u64) {
    let rig = rig(world);
    let index = rig.at(address);
    let steps = detents * ENCODER_PATTERN.len();
    for contacts in ENCODER_PATTERN.iter().cycle().take(steps) {
        let now = rig.bus.now;
        rig.bus.buttons[index].set_keys(*contacts, now);
        rig.run(duration * MILLISECOND / steps as u64);
    }
    rig.run(REST);
}

// BTN-001 BTN-002 BTN-003 BTN-005 BTN-008 BTN-009 BTN-015 BTN-020 BTN-021 BTN-022 BTN-024 BTN-060 BTN-061 BTN-070 BTN-071 BTN-072 BTN-074
#[then(regex = r#"^the buttons send exactly "([^"]+)"$"#)]
async fn send_exactly(world: &mut DaliWorld, expected: String) {
    assert_eq!(rig(world).take_button_frames(), frames(&expected));
}

// BTN-071
#[when("the buttons have sent what they had to send")]
async fn forget_sent(world: &mut DaliWorld) {
    rig(world).take_button_frames();
}

// BTN-005 BTN-009 BTN-020 BTN-027
#[then("the buttons send nothing")]
async fn send_nothing(world: &mut DaliWorld) {
    assert_eq!(rig(world).take_button_frames(), Vec::<String>::new());
}

// BTN-007
#[then(regex = r#"^the buttons send at the end "([^"]+)"$"#)]
async fn send_last(world: &mut DaliWorld, expected: String) {
    let (sent, expected) = (rig(world).take_button_frames(), frames(&expected));
    assert!(sent.ends_with(&expected), "{sent:?}");
}

// BTN-025 BTN-026 BTN-073
#[then(regex = r#"^the lamp commands from the buttons are "([^"]+)"$"#)]
async fn lamp_commands(world: &mut DaliWorld, expected: String) {
    let mut sent = rig(world).take_button_frames();
    sent.retain(|frame| frame.len() == LAMP_FRAME_TEXT);
    assert_eq!(sent, frames(&expected));
}

// BTN-028 BTN-073
#[then(regex = r#"^the button sends "([^"]+)" as a transaction with "([^"]+)"$"#)]
async fn one_transaction(world: &mut DaliWorld, last: String, first: String) {
    let heard = &rig(world).bus.heard;
    let is = |expected: &str| {
        let data = u32::from_str_radix(&expected.replace(' ', ""), 16).expect("hexadecimal bytes");
        move |frame: &&Heard| frame.frame == Some((data, FORWARD_16))
    };
    let opened = heard.iter().position(|frame| is(&first)(&frame)).expect("the first frame");
    let command = heard[opened + 1..].iter().find(|frame| !matches!(frame.frame, None | Some((_, BACKWARD))));
    let command = command.filter(is(&last)).expect("the last frame follows the first");
    assert!(TRANSACTION_GAP.contains(&command.idle_before), "{} us", command.idle_before);
}

// BTN-004
#[then(regex = r#"^the buttons send in any order "([^"]+)"$"#)]
async fn send_unordered(world: &mut DaliWorld, expected: String) {
    let (mut sent, mut expected) = (rig(world).take_button_frames(), frames(&expected));
    sent.sort();
    expected.sort();
    assert_eq!(sent, expected);
}

// BTN-023
#[then(regex = r#"^the buttons send the lamp command "([^"]+)"$"#)]
async fn send_command(world: &mut DaliWorld, expected: String) {
    let sent = rig(world).take_button_frames();
    assert!(sent.contains(&expected), "{sent:?}");
}

// BTN-006
#[then(regex = r#"^the last frame from the buttons is "([^"]+)"$"#)]
async fn last_frame(world: &mut DaliWorld, expected: String) {
    assert_eq!(rig(world).button_frames().last(), Some(&expected));
}

// BTN-006
#[then(regex = r"^at most (\d+) frames came from the buttons$")]
async fn at_most(world: &mut DaliWorld, limit: usize) {
    let sent = rig(world).button_frames();
    assert!(sent.len() <= limit, "{sent:?}");
}

// BTN-002
#[given(regex = r"^button (\d+) belongs to device group (\d+) and its key (\d) to instance group (\d+)$")]
async fn groups(world: &mut DaliWorld, address: u8, device_group: u8, key: u8, instance_group: u8) {
    let rig = rig(world);
    rig.bus.set_dtr(1, 1 << device_group);
    rig.bus.set_dtr(2, 0);
    rig.bus.command_twice([address << 1 | 1, DEVICE, 0x19]);
    rig.configure(address, key - 1, 0x64, instance_group);
}

// BTN-040
#[given(regex = r"^key (\d) of button (\d+) has primary instance group (\d+)$")]
async fn primary_group(world: &mut DaliWorld, key: u8, address: u8, group: u8) {
    rig(world).configure(address, key - 1, 0x64, group);
}

// BTN-002 BTN-004 BTN-011 BTN-077 KEYPAD-087 KEYPAD-089 KEYPAD-088 KEYPAD-119 KEYPAD-122
#[given(regex = r"^key (\d) of button (\d+) uses event scheme (\d)$")]
async fn event_scheme(world: &mut DaliWorld, key: u8, address: u8, scheme: u8) {
    rig(world).configure(address, key - 1, 0x67, scheme);
}

// BTN-005 BTN-011 BTN-013 BTN-014 BTN-015 BTN-024 BTN-027 BTN-040 BTN-041 BTN-042 BTN-043 KEYPAD-087
#[when(regex = r#"^the controller sends "([^"]+)"( twice)?$"#)]
async fn controller_sends(world: &mut DaliWorld, frame: String, twice: String) {
    let rig = rig(world);
    let frame = bytes(&frame).try_into().expect("three bytes");
    rig.answer = if twice.is_empty() { rig.bus.command(frame) } else { rig.bus.command_twice(frame) };
}

// BTN-011
#[then("the answer is a violation")]
async fn answer_violation(world: &mut DaliWorld) {
    assert_eq!(rig(world).answer, Answer::Violation);
}

// BTN-014 KEYPAD-087
#[then(regex = r#"^the answer is "([0-9A-F]{2})"$"#)]
async fn answer_byte(world: &mut DaliWorld, expected: String) {
    assert_eq!(rig(world).answer, Answer::Byte(location(&expected)));
}

// BTN-042 KEYPAD-087
#[then("there is no answer")]
async fn no_answer(world: &mut DaliWorld) {
    assert_eq!(rig(world).answer, Answer::None);
}

// BTN-012 BTN-067
#[when(regex = r"^the controller reads (\d+) bytes of memory bank (\d+) of button (\d+) from location (\d+)$")]
async fn read_bank(world: &mut DaliWorld, count: usize, bank: u8, address: u8, from: u8) {
    let rig = rig(world);
    rig.reading = (from, rig.bus.read_bank(address, bank, from, count));
}

// BTN-067
#[then(regex = r"^button (\d+) answers the same reading of memory bank (\d+) with other bytes$")]
async fn reading_differs(world: &mut DaliWorld, address: u8, bank: u8) {
    let rig = rig(world);
    let (from, reading) = rig.reading.clone();
    let other = rig.bus.read_bank(address, bank, from, reading.len());
    assert!(other.iter().all(|answer| matches!(answer, Answer::Byte(_))), "{other:?}");
    assert_ne!(other, reading);
}

// BTN-012 BTN-067
#[then(regex = r"^byte 0x([0-9A-F]+) of the reading is 0x([0-9A-F]+)$")]
async fn byte_read(world: &mut DaliWorld, at: String, expected: String) {
    let (from, reading) = &rig(world).reading;
    assert_eq!(reading[usize::from(location(&at) - from)], Answer::Byte(location(&expected)));
}

// KEYPAD-089 KEYPAD-088
#[given(regex = r"^the memory writes of button (\d+) are counted from here$")]
async fn count_writes(world: &mut DaliWorld, address: u8) {
    let rig = rig(world);
    rig.bus.run_for(DELAYED_SAVE);
    let button = rig.at(address);
    rig.bus.buttons[button].chip_mut().write_starts.clear();
}

// BTN-030 BTN-031 BTN-033 BTN-063
#[when(regex = r#"^the controller writes "([^"]+)" to location 0x([0-9A-F]+) of memory bank 2 of button (\d+)$"#)]
async fn write_bank(world: &mut DaliWorld, values: String, at: String, address: u8) {
    let rig = rig(world);
    rig.write_settings(address, location(&at), &bytes(&values));
    assert_eq!(rig.written, bytes(&values).into_iter().map(Answer::Byte).collect::<Vec<_>>());
}

// BTN-032
#[when(regex = r#"^the controller writes "([^"]+)" to location 0x([0-9A-F]+) of locked memory bank 2 of button (\d+)$"#)]
async fn write_locked(world: &mut DaliWorld, values: String, at: String, address: u8) {
    let rig = rig(world);
    rig.written = rig.bus.write_bank(address, SETTINGS_BANK, location(&at), &bytes(&values));
}

// BTN-032
#[then("the write is not acknowledged")]
async fn write_refused(world: &mut DaliWorld) {
    assert!(rig(world).written.iter().all(|answer| *answer == Answer::None));
}

// BTN-030 BTN-031 BTN-033 BTN-063
#[when(regex = r"^the controller commits memory bank 2 of button (\d+)$")]
async fn commit(world: &mut DaliWorld, address: u8) {
    rig(world).commit_settings(address);
}

// BTN-030 BTN-031
#[then(regex = r#"^the commit of button (\d+) reads "([^"]+)"$"#)]
async fn commit_reads(world: &mut DaliWorld, address: u8, expected: String) {
    let read = rig(world).bus.read_bank(address, SETTINGS_BANK, COMMIT_AT, 1);
    assert_eq!(read, [Answer::Byte(location(&expected))]);
}

// BTN-030 BTN-031 BTN-033 BTN-062 BTN-063
#[then(regex = r"^button (\d+) has (\d) instances$")]
async fn instances(world: &mut DaliWorld, address: u8, count: u8) {
    assert_eq!(rig(world).bus.device_query(address, 0x35), Answer::Byte(count));
}

// BTN-006 BTN-026 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-132 KEYPAD-133 KEYPAD-137 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 RED-100
#[given(regex = r"^button (\d+) is configured with port mode (\d)$")]
async fn port_mode(world: &mut DaliWorld, address: u8, mode: u8) {
    rig(world).plan(address, |plan| plan.mode = PortMode::from_byte(mode).expect("a port mode"));
}

// BTN-040 BTN-041 BTN-042 BTN-043 BTN-081 KEYPAD-070 KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 KEYPAD-153 KEYPAD-154 KEYPAD-155 KEYPAD-156 CLU-447
#[given(regex = r"^button (\d+) has indicators fitted$")]
async fn indicators(world: &mut DaliWorld, address: u8) {
    rig(world).plan(address, |plan| plan.indicators = true);
}

// BTN-041
#[given(regex = r"^the stored supply of button (\d+) is (\d+) mV$")]
async fn stored_supply(world: &mut DaliWorld, address: u8, millivolts: u16) {
    let rig = rig(world);
    let index = rig.at(address);
    rig.bus.buttons[index].supply_mv = millivolts;
    rig.run(REST);
}

// BTN-040 BTN-041
#[then(regex = r#"^the lit indicators of button (\d+) are "([^"]*)"$"#)]
async fn lit(world: &mut DaliWorld, address: u8, expected: String) {
    let rig = rig(world);
    rig.run(REST);
    let index = rig.at(address);
    let lights = rig.bus.buttons[index].lights();
    let lit: Vec<u8> = (1..).zip(lights).filter(|(_, duty)| *duty > 0).map(|(key, _)| key).collect();
    assert_eq!(lit, numbers(&expected));
}

// BTN-043
#[then(regex = r"^(no|every) indicator of button (\d+) blinks$")]
async fn blinks(world: &mut DaliWorld, quantity: String, address: u8) {
    let expected = if quantity == "every" { vec![true, false] } else { vec![false] };
    let rig = rig(world);
    let index = rig.at(address);
    let mut seen = [const { Vec::new() }; KEYS];
    for _ in 0..BLINK_SAMPLES {
        rig.run(BLINK_SAMPLE);
        for (states, duty) in seen.iter_mut().zip(rig.bus.buttons[index].lights()) {
            states.push(duty > 0);
        }
    }
    for states in &mut seen {
        states.sort_by(|a, b| b.cmp(a));
        states.dedup();
        assert_eq!(*states, expected);
    }
}

// BTN-020 BTN-021 BTN-022 BTN-023 BTN-024 BTN-025 BTN-026 BTN-027 BTN-028 BTN-070 BTN-071 BTN-072 BTN-073 BTN-074 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-119 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-130 KEYPAD-131 KEYPAD-132 KEYPAD-133 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-060 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 BTN-082 BTN-083 BTN-084 BTN-085 RED-097 RED-098 RED-099 RED-100 KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 KEYPAD-153 KEYPAD-154 KEYPAD-155 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-148 ROOM-149 ROOM-150 ROOM-151 NIGHT-090 MASTER-015 MASTER-080 ROOM-290 KEYPAD-156
#[given(regex = r"^lamps (\d+) and (\d+) in group (\d+)$")]
async fn lamps(world: &mut DaliWorld, one: u8, two: u8, group: u8) {
    let rig = rig(world);
    rig.bus.add_lamps(&[one, two]);
    put_in_a_group(rig, [one, two], group);
}

// KEYPAD-129 KEYPAD-137
#[given(regex = r"^tunable white lamps (\d+) and (\d+) in group (\d+)$")]
async fn tunable_lamps(world: &mut DaliWorld, one: u8, two: u8, group: u8) {
    let rig = rig(world);
    rig.bus.add_tunable_white_lamps(&[one, two], TUNABLE_MIREK);
    put_in_a_group(rig, [one, two], group);
}

fn put_in_a_group(rig: &mut ButtonRig, lamps: [u8; 2], group: u8) {
    for lamp in lamps {
        rig.bus.send_twice(u32::from_be_bytes([0, 0, lamp << 1 | 1, 0x60 + group]), 16);
        rig.bus.send(u32::from_be_bytes([0, 0, lamp << 1 | 1, 0x00]), 16);
    }
}

// BTN-020 BTN-021 BTN-022 BTN-023 BTN-024 BTN-025 BTN-026 BTN-027 BTN-028 BTN-070 BTN-071 BTN-072 BTN-073 BTN-074 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-119 BTN-082 BTN-083
#[given(regex = r"^button (\d+) asks the controllers of device group (\d+)$")]
async fn asks_group(world: &mut DaliWorld, address: u8, group: u8) {
    rig(world).plan(address, |plan| plan.group = Some(group));
}

// BTN-020 BTN-070 BTN-071
#[given(regex = r"^(\d) controllers? belongs? to device group (\d+)$")]
#[when(regex = r"^(\d) controllers? belongs? to device group (\d+)$")]
async fn controllers_present(world: &mut DaliWorld, count: usize, group: u8) {
    rig(world).bus.controllers = vec![group; count];
}

// BTN-020 BTN-021 BTN-022 BTN-023 BTN-024 BTN-025 BTN-026 BTN-027 BTN-028 BTN-070 BTN-071 BTN-072 BTN-073 BTN-074 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-079 KEYPAD-088 KEYPAD-089 KEYPAD-091 KEYPAD-092 KEYPAD-119 KEYPAD-122 KEYPAD-124 BTN-082 BTN-083 BTN-084
#[given(regex = r"^key (\d) of button (\d+) toggles group (\d+)$")]
async fn toggles(world: &mut DaliWorld, key: u8, address: u8, group: u8) {
    rig(world).plan(address, |plan| plan.map(Mapping::toggle(key - 1, Target::Group(group))));
}

// BTN-020 BTN-021 BTN-022 BTN-023 BTN-024 BTN-025 BTN-026 BTN-027 BTN-028 BTN-070 BTN-071 BTN-072 BTN-073 BTN-074
#[given(regex = r"^key (\d) of button (\d+) dims group (\d+) in alternating directions$")]
async fn dims(world: &mut DaliWorld, key: u8, address: u8, group: u8) {
    let lamps = Target::Group(group);
    let (source, dim) = (Source::Key(Gesture::LongStart), [Step::DimAlternate(lamps)]);
    let hold = Mapping::new(key - 1, source, Condition::Lamp(lamps), &dim, &dim).repeating();
    rig(world).plan(address, |plan| plan.map(hold));
}

// BTN-072
#[given(regex = r"^key (\d) of button (\d+) switches group (\d+) on and (\d+) ms later off$")]
async fn staircase(world: &mut DaliWorld, key: u8, address: u8, group: u8, pause: u16) {
    let lamps = Target::Group(group);
    let steps = [Step::Max(lamps), Step::Pause(pause), Step::Off(lamps)];
    let list = Mapping::new(key - 1, Source::Key(Gesture::Short), Condition::Always, &steps, &[]);
    rig(world).plan(address, |plan| plan.map(list));
}

// BTN-073
#[given(regex = r"^key (\d) of button (\d+) sets group (\d+) to (\d+) mirek at level (\d+)$")]
async fn white(world: &mut DaliWorld, key: u8, address: u8, group: u8, mirek: u16, level: u8) {
    let lamps = Target::Group(group);
    let steps = [Step::Temperature(lamps, mirek), Step::Level(lamps, level)];
    let list = Mapping::new(key - 1, Source::Key(Gesture::Short), Condition::Always, &steps, &[]);
    rig(world).plan(address, |plan| plan.map(list));
}

// BTN-074
#[given(regex = r"^two presses of key (\d) of button (\d+) switch group (\d+) to the maximum$")]
async fn double_maximum(world: &mut DaliWorld, key: u8, address: u8, group: u8) {
    let steps = [Step::Max(Target::Group(group))];
    let list = Mapping::new(key - 1, Source::Key(Gesture::Double), Condition::Always, &steps, &[]);
    rig(world).plan(address, |plan| plan.map(list));
}

// BTN-022 BTN-023 BTN-025 BTN-028
#[given(regex = r"^lamps (\d+) and (\d+) are on$")]
async fn lamps_on(world: &mut DaliWorld, one: u8, two: u8) {
    let rig = rig(world);
    for lamp in [one, two] {
        rig.bus.send(u32::from_be_bytes([0, 0, lamp << 1 | 1, 0x05]), 16);
        assert!(rig.bus.lamp(lamp).lamp_on());
    }
}

// BTN-020 BTN-021 BTN-022 BTN-023 BTN-025 BTN-071 BTN-072
#[then(regex = r"^lamps (\d+) and (\d+) are (on|off)$")]
async fn lamps_are(world: &mut DaliWorld, one: u8, two: u8, state: String) {
    for lamp in [one, two] {
        assert_eq!(rig(world).bus.lamp(lamp).lamp_on(), state == "on", "lamp {lamp}");
    }
}

// BTN-050 BTN-051 BTN-052 BTN-053 BTN-054 BTN-055 BTN-056 BTN-057 BTN-064 BTN-065 BTN-066
#[given(regex = r#"^firmware "(\d+)\.(\d+)" for the button$"#)]
async fn firmware(world: &mut DaliWorld, major: u8, minor: u8) {
    let rig = rig(world);
    rig.firmware = Image::new([major, minor], IMAGE_PAGES, true);
}

// BTN-052 BTN-065
#[given("the firmware does not match its own checksum")]
async fn damaged_firmware(world: &mut DaliWorld) {
    let rig = rig(world);
    rig.firmware = rig.firmware.clone().damaged();
}

// BTN-053
#[given("the firmware never confirms itself")]
async fn hanging_firmware(world: &mut DaliWorld) {
    rig(world).firmware = Image::new([2, 0], IMAGE_PAGES, false);
}

// BTN-050 BTN-052 BTN-053 BTN-055 BTN-057
#[when(regex = r"^the controller transfers the firmware to button (\d+)$")]
async fn transfer(world: &mut DaliWorld, address: u8) {
    rig(world).transfer(address, None);
}

// BTN-056
#[when("the controller transfers the firmware to every button")]
async fn transfer_all(world: &mut DaliWorld) {
    rig(world).transfer(EVERY, None);
}

// BTN-056
#[when("the controller restarts every button")]
async fn restart_all(world: &mut DaliWorld) {
    rig(world).bus.restart_firmware(EVERY);
}

// BTN-051
#[when(regex = r"^the controller transfers the firmware to button (\d+) with block (\d+) damaged$")]
async fn transfer_damaged(world: &mut DaliWorld, address: u8, block: usize) {
    rig(world).transfer(address, Some(block));
}

// BTN-050 BTN-056
#[then("every block is accepted")]
async fn all_accepted(world: &mut DaliWorld) {
    assert_eq!(rig(world).faults, Vec::<usize>::new());
}

// BTN-051
#[then(regex = r"^block (\d+) is reported faulty$")]
async fn one_faulty(world: &mut DaliWorld, block: usize) {
    assert_eq!(rig(world).faults, [block]);
}

// BTN-051
#[when(regex = r"^the controller sends block (\d+) again and finishes$")]
async fn resend(world: &mut DaliWorld, block: usize) {
    let rig = rig(world);
    let blocks = rig.firmware.package();
    assert_eq!(rig.bus.finish_transfer(), Answer::Byte(0xFF), "a block is missing");
    assert!(rig.bus.send_block(block, &blocks[block]));
    assert_eq!(rig.bus.finish_transfer(), Answer::None);
}

// BTN-050 BTN-051 BTN-052 BTN-053 BTN-055 BTN-057
#[when(regex = r"^the controller restarts button (\d+)$")]
async fn restart(world: &mut DaliWorld, address: u8) {
    rig(world).bus.restart_firmware(address);
}

// BTN-054
#[when(regex = r"^the controller cancels the transfer to button (\d+) after block (\d+)$")]
async fn cancel(world: &mut DaliWorld, address: u8, last: usize) {
    let rig = rig(world);
    rig.transfer_until(address, last);
    rig.bus.cancel_transfer();
    assert!(!rig.bus.transfer_runs());
}

// BTN-050 BTN-051 BTN-052 BTN-053 BTN-054 BTN-055 BTN-056 BTN-057 BTN-064 BTN-065
#[then(regex = r#"^button (\d+) runs firmware "(\d+)\.(\d+)"$"#)]
async fn runs(world: &mut DaliWorld, address: u8, major: u8, minor: u8) {
    let version = rig(world).bus.read_bank(address, 0, 0x09, 2);
    assert_eq!(version, [Answer::Byte(major), Answer::Byte(minor)]);
}
