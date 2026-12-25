use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_button_record::bank::{
    crc16, Stage, FORMAT_VERSION, GENERATION_AT, LOCKED, LOCK_AT, SETTINGS_AT, SETTINGS_BANK, SETTINGS_LAST,
};
use dali2rust_button_record::{
    Condition, Gesture, NewAction, PortMode, Settings, SettingsWriter, Source, Step, Target, SETTINGS_BYTES,
};
use dali2rust_domain::dali::dev103::{
    Device103Address, Device103Command, Instance103Command, InstanceAddress, Special103Command,
};
use dali2rust_gear_model::device_memory::ButtonMemory;
use dali2rust_test_support::{remains_false_for, try_wait_until};

use crate::steps::wire::{frame_claim, FrameClaim};
use crate::DaliWorld;

const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const LAST_SCANNED_ADDRESS: u8 = 63;
const SUPERVISION_PRIORITY: u8 = 5;

const PUSH_BUTTON: u8 = 1;
const ABSOLUTE_INPUT: u8 = 2;
const KEYS: u8 = 4;
const CAPABILITIES_CONTROLLER_AND_INSTANCES: u8 = 0x03;
const VERSION_2_0: u8 = 0x08;
const STATUS_APPLICATION_ACTIVE: u8 = 0x08;
const STATUS_CLEAR: u8 = 0x00;

const IDENTITY_BANK: u8 = 0;
const IDENTITY_LAST: u8 = 0x1A;
const LAST_BANK_AT: usize = 0x02;
const GTIN_AT: usize = 0x03;
const SERIAL_AT: usize = 0x0B;
const GTIN: [u8; 6] = [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30];
const FIRMWARE: [u8; 2] = [1, 2];
const SERIAL: [u8; 8] = [0xDB, 0x4B, 3, 4, 5, 6, 7, 8];
const OTHER_SERIAL: [u8; 8] = [0xDB, 0x4B, 9, 9, 9, 9, 9, 9];
const HARDWARE: [u8; 2] = [4, 1];

const FOREIGN_LAST: u8 = 0x1F;
const GENERATION: u16 = 7;
const LAMP_GROUP: u8 = 3;
const LAMP_LEVEL: u8 = 200;

fn identity_bank(last_bank: u8, serial: &[u8; 8]) -> Vec<Option<u8>> {
    let mut locations = vec![None; usize::from(IDENTITY_LAST) + 1];
    locations[0] = Some(IDENTITY_LAST);
    locations[LAST_BANK_AT] = Some(last_bank);
    let identity = GTIN.iter().chain(&FIRMWARE).chain(serial).chain(&HARDWARE);
    for (location, byte) in locations[GTIN_AT..].iter_mut().zip(identity) {
        *location = Some(*byte);
    }
    locations
}

fn settings_bank(keypad: &Keypad) -> Vec<Option<u8>> {
    let [generation_high, generation_low] = keypad.generation.to_be_bytes();
    let [checksum_high, checksum_low] = crc16(&keypad.record).to_be_bytes();
    let header = [
        keypad.settings_last,
        keypad.stage as u8,
        LOCKED,
        FORMAT_VERSION,
        generation_high,
        generation_low,
        checksum_high,
        checksum_low,
        keypad.stage as u8,
        0,
    ];
    let mut locations: Vec<Option<u8>> = header.into_iter().map(Some).collect();
    locations.resize(usize::from(SETTINGS_AT), None);
    locations.extend(keypad.record.iter().copied().map(Some));
    locations
}

fn answer_device_queries(mock: &MockDaliTransport, short: u8, status: u8) {
    let address = Device103Address::Short(short);
    for (query, answer) in [
        (Device103Command::QueryNumberOfInstances, KEYS),
        (Device103Command::QueryDeviceCapabilities, CAPABILITIES_CONTROLLER_AND_INSTANCES),
        (Device103Command::QueryVersionNumber, VERSION_2_0),
        (Device103Command::QueryDeviceStatus, status),
    ] {
        mock.script_frame24_answer(query.frame(address).as_bytes(), answer);
    }
    for instance in 0..KEYS {
        let query = Instance103Command::QueryInstanceType.frame(address, InstanceAddress::Number(instance));
        mock.script_frame24_answer(query.as_bytes(), PUSH_BUTTON);
    }
}

#[derive(Debug, Clone)]
pub struct Keypad {
    short: u8,
    serial: [u8; 8],
    status: u8,
    record: [u8; SETTINGS_BYTES],
    settings_last: u8,
    generation: u16,
    stage: Stage,
}

impl Keypad {
    fn factory(short: u8) -> Self {
        Self {
            short,
            serial: SERIAL,
            status: STATUS_APPLICATION_ACTIVE,
            record: *Settings::DEFAULT.bytes(),
            settings_last: SETTINGS_LAST,
            generation: GENERATION,
            stage: Stage::Applied,
        }
    }

    pub fn answer_on(&self, mock: &MockDaliTransport) {
        answer_device_queries(mock, self.short, self.status);
        mock.hold_memory_bank24(self.short, IDENTITY_BANK, identity_bank(SETTINGS_BANK, &self.serial));
        match self.settled() {
            Some(settings) => mock.hold_button_settings24(self.short, ButtonMemory::new(settings, self.generation)),
            None => mock.hold_memory_bank24(self.short, SETTINGS_BANK, settings_bank(self)),
        }
    }

    fn settled(&self) -> Option<Settings> {
        let own_bank = self.settings_last == SETTINGS_LAST && self.stage == Stage::Applied;
        own_bank.then(|| Settings::parse(&self.record).expect("a valid record"))
    }
}

fn put_on_the_bus(world: &mut DaliWorld, keypad: Keypad) {
    {
        let mock = world.dali_mock().lock().expect("mock lock");
        mock.forget_memory_banks24(keypad.short);
        keypad.answer_on(&mock);
    }
    world.keypads.retain(|known| known.short != keypad.short);
    world.keypads.push(keypad);
}

// KEYPAD-001 KEYPAD-002 KEYPAD-003 KEYPAD-004 KEYPAD-010 KEYPAD-011 KEYPAD-012 KEYPAD-013 KEYPAD-014 KEYPAD-016 KEYPAD-017 KEYPAD-018 KEYPAD-019 KEYPAD-020 RED-039 RED-040 RED-041 RED-042 KEYPAD-021 KEYPAD-022 KEYPAD-023 KEYPAD-024 KEYPAD-025 KEYPAD-031 KEYPAD-032 KEYPAD-035 KEYPAD-036 KEYPAD-037 KEYPAD-038 KEYPAD-039 KEYPAD-040 KEYPAD-041 KEYPAD-042 RED-043 RED-045 RED-046 RED-048 RED-049 RED-050 RED-051 RED-052 KEYPAD-052 KEYPAD-054 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-063 KEYPAD-064 KEYPAD-065 KEYPAD-068 KEYPAD-072 KEYPAD-073 KEYPAD-074 KEYPAD-075 KEYPAD-076 KEYPAD-083 KEYPAD-084 KEYPAD-085 KEYPAD-136 KEYPAD-138 KEYPAD-139 KEYPAD-147
#[given(regex = r"^a DB4B button answers at control-device address (\d+)$")]
async fn given_button(world: &mut DaliWorld, short: u8) {
    put_on_the_bus(world, Keypad::factory(short));
}

// KEYPAD-072 KEYPAD-074
#[given(regex = r"^a DB4B button with another serial number answers at control-device address (\d+)$")]
async fn given_other_button(world: &mut DaliWorld, short: u8) {
    put_on_the_bus(world, Keypad { serial: OTHER_SERIAL, ..Keypad::factory(short) });
}

fn toggle_a_lamp_group(mode: PortMode) -> [u8; SETTINGS_BYTES] {
    let lamps = Target::Group(LAMP_GROUP);
    let mut writer = SettingsWriter::new(mode).indicators(true).controllers_group(Some(31));
    let action = NewAction {
        instance: u8::from(mode.has_encoder()),
        source: Source::Key(Gesture::Short),
        repeats: false,
        condition: Condition::Lamp(lamps),
        lit: &[Step::Off(lamps)],
        dark: &[Step::Level(lamps, LAMP_LEVEL)],
    };
    writer.action(&action).expect("one action fits");
    *writer.finish().expect("a valid record").bytes()
}

fn change_the_button(world: &mut DaliWorld, short: u8, change: impl FnOnce(&mut Keypad)) {
    let mut keypad = world.keypads.iter().find(|known| known.short == short).cloned().expect("the button is on the bus");
    change(&mut keypad);
    put_on_the_bus(world, keypad);
}

// KEYPAD-030 KEYPAD-033 KEYPAD-034
#[given(regex = r"^a DB4B button that toggles lamp group 3 by itself answers at control-device address (\d+)$")]
async fn given_toggling_button(world: &mut DaliWorld, short: u8) {
    let record = toggle_a_lamp_group(PortMode::FourKeys);
    put_on_the_bus(world, Keypad { record, ..Keypad::factory(short) });
}

// KEYPAD-032 KEYPAD-034 KEYPAD-037 KEYPAD-085
#[when(regex = r"^another tool sets the button at address (\d+) up for a knob$")]
async fn another_tool_changes_the_button(world: &mut DaliWorld, short: u8) {
    change_the_button(world, short, |keypad| {
        keypad.record = toggle_a_lamp_group(PortMode::EncoderAndTwoKeys);
        keypad.generation += 1;
    });
}

// KEYPAD-036
#[then(regex = r"^the button at address (\d+) should hold generation (\d+), toggle lamp group 3 by itself and be locked$")]
async fn button_holds_the_toggle(world: &mut DaliWorld, short: u8, generation: u16) {
    let button = world.dali_mock().lock().expect("mock lock").button_settings24(short).expect("a button that takes writes");
    assert_eq!(button.settings().bytes(), &toggle_a_lamp_group(PortMode::FourKeys));
    let stored = [LOCK_AT, GENERATION_AT, GENERATION_AT + 1].map(|location| button.read(location));
    let [high, low] = generation.to_be_bytes();
    assert_eq!(stored, [Some(LOCKED), Some(high), Some(low)]);
}

// KEYPAD-036 KEYPAD-041
#[given(regex = r"^the keys of the button at address (\d+) have event scheme (\d+)$")]
async fn keys_have_a_scheme(world: &mut DaliWorld, short: u8, scheme: u8) {
    world.dali_mock().lock().expect("mock lock").hold_event_schemes24(short, scheme);
}

// KEYPAD-042
#[given(regex = r"^the instances of the button at address (\d+) report event scheme (\d+)$")]
async fn instances_report_a_scheme(world: &mut DaliWorld, short: u8, scheme: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    for instance in 0..KEYS {
        let query = Instance103Command::QueryEventScheme.frame(Device103Address::Short(short), InstanceAddress::Number(instance));
        mock.script_frame24_answer(query.as_bytes(), scheme);
    }
}

// KEYPAD-035
#[when(regex = r"^another tool is writing the settings of the button at address (\d+)$")]
async fn another_tool_is_writing(world: &mut DaliWorld, short: u8) {
    change_the_button(world, short, |keypad| keypad.stage = Stage::Staged);
}

// KEYPAD-015 RED-047 RED-053
#[given(regex = r"^a DB4B button with its application controller disabled answers at control-device address (\d+)$")]
async fn given_disarmed_button(world: &mut DaliWorld, short: u8) {
    put_on_the_bus(world, Keypad { status: STATUS_CLEAR, ..Keypad::factory(short) });
}

// KEYPAD-003
#[given(regex = r"^a panel with a button's serial number and a foreign settings bank answers at control-device address (\d+)$")]
async fn given_foreign_settings(world: &mut DaliWorld, short: u8) {
    put_on_the_bus(world, Keypad { settings_last: FOREIGN_LAST, ..Keypad::factory(short) });
}

// KEYPAD-002 KEYPAD-010 KEYPAD-031 KEYPAD-039 KEYPAD-040 KEYPAD-050 KEYPAD-051 KEYPAD-053 KEYPAD-055 KEYPAD-056 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-062 KEYPAD-069 KEYPAD-073 KEYPAD-075 KEYPAD-076 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-139 KEYPAD-140 KEYPAD-141 KEYPAD-142
#[given(regex = r"^an ordinary panel answers at control-device address (\d+)$")]
async fn given_ordinary_panel(world: &mut DaliWorld, short: u8) {
    put_a_panel_on_the_bus(world, short);
}

// KEYPAD-134 KEYPAD-135 KEYPAD-136
#[given(regex = r"^an ordinary panel with a knob answers at control-device address (\d+)$")]
async fn given_ordinary_knob(world: &mut DaliWorld, short: u8) {
    put_a_panel_on_the_bus(world, short);
    let query = Instance103Command::QueryInstanceType.frame(Device103Address::Short(short), InstanceAddress::Number(0));
    world.dali_mock().lock().expect("mock lock").script_frame24_answer(query.as_bytes(), ABSOLUTE_INPUT);
}

pub(crate) fn put_a_panel_on_the_bus(world: &DaliWorld, short: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    answer_device_queries(&mock, short, STATUS_CLEAR);
    let mut identity = identity_bank(IDENTITY_BANK, &SERIAL);
    identity[SERIAL_AT] = Some(short);
    mock.hold_memory_bank24(short, IDENTITY_BANK, identity);
}

// KEYPAD-018
#[given(regex = r"^a foreign control device answers in device group (\d+)$")]
async fn given_occupied_group(world: &mut DaliWorld, group: u8) {
    let query = Device103Command::QueryDeviceStatus.frame(Device103Address::Group(group));
    world.dali_mock().lock().expect("mock lock").script_frame24_answer(query.as_bytes(), STATUS_CLEAR);
}

// KEYPAD-014 KEYPAD-022 KEYPAD-058
#[when(regex = r"^the button at address (\d+) stops answering$")]
async fn button_stops_answering(world: &mut DaliWorld, short: u8) {
    world.keypads.retain(|known| known.short != short);
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.clear_frame24_answers();
    mock.forget_memory_banks24(short);
}

fn reads_a_bank(frame: [u8; 3]) -> bool {
    let [_, _, operand] = frame;
    let staged = [Special103Command::Dtr1, Special103Command::Dtr0]
        .iter()
        .any(|register| register.frame(operand).as_bytes() == frame);
    let asked = [
        Device103Command::QueryContentDtr1,
        Device103Command::QueryContentDtr0,
        Device103Command::ReadMemoryLocation,
    ];
    let addressed = |command: &Device103Command| {
        (0..=LAST_SCANNED_ADDRESS).any(|short| command.frame(Device103Address::Short(short)).as_bytes() == frame)
    };
    staged || asked.iter().any(addressed)
}

fn frames_after_the_scan(world: &DaliWorld) -> Vec<([u8; 3], FrameClaim)> {
    let last_probe = Device103Command::QueryNumberOfInstances
        .frame(Device103Address::Short(LAST_SCANNED_ADDRESS))
        .as_bytes();
    let mock = world.dali_mock().lock().expect("mock lock");
    let frames = mock.sent_frames24();
    let settles = mock.sent_frame24_settle_us();
    let listed = frames.iter().rposition(|frame| *frame == last_probe).map_or(0, |index| index + 1);
    let start = listed + frames[listed..].iter().take_while(|frame| reads_a_bank(**frame)).count();
    let claims = settles.iter().enumerate().map(|(index, settle)| frame_claim(index, *settle));
    frames.iter().copied().zip(claims).skip(start).collect()
}

// KEYPAD-010 KEYPAD-018 KEYPAD-021 KEYPAD-024
#[then(regex = r#"^the 24-bit frames after the scan should be exactly "([0-9A-F ,]+)" at priority 5 and no more for (\d+) ms$"#)]
async fn frames_after_the_scan_are(world: &mut DaliWorld, expected: String, window_ms: u64) {
    let times = expected.split(',').count();
    try_wait_until(|| frames_after_the_scan(world).len() >= times, QUERY_TIMEOUT);
    let held = remains_false_for(|| frames_after_the_scan(world).len() > times, Duration::from_millis(window_ms));
    let sent = frames_after_the_scan(world);
    let frames: Vec<[u8; 3]> = sent.iter().map(|(frame, _)| *frame).collect();
    assert_eq!(shown(&frames), expected, "what follows the scan is the contract");
    assert!(held, "nothing may follow for {window_ms} ms");
    let quiet = |claim: &FrameClaim| matches!(claim, FrameClaim::Priority(SUPERVISION_PRIORITY) | FrameClaim::BusRelease);
    assert!(sent.iter().all(|(_, claim)| quiet(claim)), "every query is priority 5: {sent:?}");
}

// KEYPAD-024
#[then(regex = r"^no 24-bit frame should follow the scan for (\d+) ms$")]
async fn nothing_follows_the_scan(world: &mut DaliWorld, window_ms: u64) {
    let held = remains_false_for(|| !frames_after_the_scan(world).is_empty(), Duration::from_millis(window_ms));
    let frames: Vec<[u8; 3]> = frames_after_the_scan(world).iter().map(|(frame, _)| *frame).collect();
    assert!(held, "nothing may follow the scan: {}", shown(&frames));
}

fn shown(frames: &[[u8; 3]]) -> String {
    let texts: Vec<String> =
        frames.iter().map(|[address, instance, opcode]| format!("{address:02X} {instance:02X} {opcode:02X}")).collect();
    texts.join(", ")
}

// KEYPAD-032
#[then(regex = r"^the button at address (\d+) should have been read (\d+) locations since then$")]
async fn locations_read(world: &mut DaliWorld, short: u8, locations: usize) {
    let read = Device103Command::ReadMemoryLocation.frame(Device103Address::Short(short)).as_bytes();
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    assert_eq!(sent.iter().filter(|frame| **frame == read).count(), locations);
}

fn arbitration_probes(world: &DaliWorld) -> Vec<[u8; 3]> {
    let opcode = Device103Command::QueryApplicationControlEnabled.metadata().opcode;
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    sent.into_iter().filter(|frame| frame[2] == opcode).collect()
}

// RED-039 RED-041 RED-044 RED-045 RED-046 RED-047 RED-049
#[then(regex = r#"^the first (\d+) arbitration probes should eventually be exactly "([0-9A-F ,]+)"$"#)]
async fn first_probes_are(world: &mut DaliWorld, count: usize, expected: String) {
    try_wait_until(|| arbitration_probes(world).len() >= count, PROBE_TIMEOUT);
    let probes = arbitration_probes(world);
    assert_eq!(shown(&probes[..count.min(probes.len())]), expected, "whom a standby asks is the contract");
}

// RED-043 RED-052
#[then(regex = r#"^the arbitration probe "([0-9A-F ]+)" should eventually be followed by "([0-9A-F ]+)"$"#)]
async fn probe_is_followed_by(world: &mut DaliWorld, first: String, second: String) {
    let after_the_first = |world: &DaliWorld| {
        let probes = arbitration_probes(world);
        let mut from_the_first = probes.into_iter().skip_while(|frame| shown(&[*frame]) != first);
        from_the_first.nth(1).map(|frame| shown(&[frame]))
    };
    try_wait_until(|| after_the_first(world).is_some(), PROBE_TIMEOUT);
    assert_eq!(after_the_first(world), Some(second), "what follows {first}");
}
