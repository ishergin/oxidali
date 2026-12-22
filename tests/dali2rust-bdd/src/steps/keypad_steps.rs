use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, Instance103Command, InstanceAddress};
use dali2rust_test_support::{remains_false_for, try_wait_until};

use crate::steps::wire::{frame_claim, FrameClaim};
use crate::DaliWorld;

const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const LAST_SCANNED_ADDRESS: u8 = 63;
const SUPERVISION_PRIORITY: u8 = 5;

const PUSH_BUTTON: u8 = 1;
const KEYS: u8 = 4;
const CAPABILITIES_CONTROLLER_AND_INSTANCES: u8 = 0x03;
const VERSION_2_0: u8 = 0x08;
const STATUS_APPLICATION_ACTIVE: u8 = 0x08;
const STATUS_CLEAR: u8 = 0x00;

const IDENTITY_BANK: u8 = 0;
const SETTINGS_BANK: u8 = 2;
const IDENTITY_LAST: u8 = 0x1A;
const LAST_BANK_AT: usize = 0x02;
const GTIN_AT: usize = 0x03;
const GTIN: [u8; 6] = [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30];
const FIRMWARE: [u8; 2] = [1, 2];
const SERIAL: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const HARDWARE: [u8; 2] = [4, 1];

const SETTINGS_BYTES: usize = 116;
const SETTINGS_AT: usize = 0x10;
const SETTINGS_LAST: u8 = 0x83;
const LOCKED: u8 = 0xFF;
const FORMAT_VERSION: u8 = 1;
const GENERATION: u16 = 7;
const LOSS_TIMEOUT_BYTE: usize = 2;
const RETURN_QUERIES_BYTE: usize = 3;
const TRANSITIONS_BYTE: usize = 6;
const DEFAULT_LOSS_TIMEOUT_S: u8 = 30;
const DEFAULT_RETURN_QUERIES: u8 = 2;
const DEFAULT_TRANSITIONS: u8 = 4;

const CRC16_REFLECTED: u16 = 0xA001;

// IEC 62386-105 Annex B
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(u16::MAX, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { CRC16_REFLECTED } else { 0 }
        })
    })
}

fn identity_bank(last_bank: u8) -> Vec<Option<u8>> {
    let mut locations = vec![None; usize::from(IDENTITY_LAST) + 1];
    locations[0] = Some(IDENTITY_LAST);
    locations[LAST_BANK_AT] = Some(last_bank);
    let identity = GTIN.iter().chain(&FIRMWARE).chain(&SERIAL).chain(&HARDWARE);
    for (location, byte) in locations[GTIN_AT..].iter_mut().zip(identity) {
        *location = Some(*byte);
    }
    locations
}

fn settings_record(loss_timeout_s: u8, return_queries: u8) -> [u8; SETTINGS_BYTES] {
    let mut record = [0; SETTINGS_BYTES];
    record[LOSS_TIMEOUT_BYTE] = loss_timeout_s;
    record[RETURN_QUERIES_BYTE] = return_queries;
    record[TRANSITIONS_BYTE] = DEFAULT_TRANSITIONS;
    record
}

fn settings_bank(record: &[u8; SETTINGS_BYTES], checksum: u16) -> Vec<Option<u8>> {
    let [generation_high, generation_low] = GENERATION.to_be_bytes();
    let [checksum_high, checksum_low] = checksum.to_be_bytes();
    let header = [
        SETTINGS_LAST, 0, LOCKED, FORMAT_VERSION, generation_high, generation_low, checksum_high, checksum_low, 0, 0,
    ];
    let mut locations: Vec<Option<u8>> = header.into_iter().map(Some).collect();
    locations.resize(SETTINGS_AT, None);
    locations.extend(record.iter().copied().map(Some));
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
    status: u8,
    record: [u8; SETTINGS_BYTES],
    checksum: u16,
}

impl Keypad {
    fn armed(short: u8, loss_timeout_s: u8, return_queries: u8) -> Self {
        let record = settings_record(loss_timeout_s, return_queries);
        Self { short, status: STATUS_APPLICATION_ACTIVE, record, checksum: crc16(&record) }
    }

    fn factory(short: u8) -> Self {
        Self::armed(short, DEFAULT_LOSS_TIMEOUT_S, DEFAULT_RETURN_QUERIES)
    }

    pub fn answer_on(&self, mock: &MockDaliTransport) {
        answer_device_queries(mock, self.short, self.status);
        mock.hold_memory_bank24(self.short, IDENTITY_BANK, identity_bank(SETTINGS_BANK));
        mock.hold_memory_bank24(self.short, SETTINGS_BANK, settings_bank(&self.record, self.checksum));
    }
}

fn put_on_the_bus(world: &mut DaliWorld, keypad: Keypad) {
    keypad.answer_on(&world.dali_mock().lock().expect("mock lock"));
    world.keypads.retain(|known| known.short != keypad.short);
    world.keypads.push(keypad);
}

// KEYPAD-001 KEYPAD-004 KEYPAD-010 KEYPAD-013 KEYPAD-016 KEYPAD-017 RED-042
#[given(regex = r"^a DB4B button answers at control-device address (\d+)$")]
async fn given_button(world: &mut DaliWorld, short: u8) {
    put_on_the_bus(world, Keypad::factory(short));
}

// KEYPAD-015
#[given(regex = r"^a DB4B button with its application controller disabled answers at control-device address (\d+)$")]
async fn given_disarmed_button(world: &mut DaliWorld, short: u8) {
    put_on_the_bus(world, Keypad { status: STATUS_CLEAR, ..Keypad::factory(short) });
}

// KEYPAD-011 KEYPAD-012 KEYPAD-014
#[given(regex = r"^a DB4B button answers at control-device address (\d+) with a loss timeout of (\d+) s and (\d+) return queries$")]
#[when(regex = r"^a DB4B button answers at control-device address (\d+) with a loss timeout of (\d+) s and (\d+) return queries$")]
async fn button_with_timing(world: &mut DaliWorld, short: u8, loss_timeout_s: u8, return_queries: u8) {
    put_on_the_bus(world, Keypad::armed(short, loss_timeout_s, return_queries));
}

// KEYPAD-003
#[given(regex = r"^a panel whose settings record fails its checksum answers at control-device address (\d+)$")]
async fn given_unsound_record(world: &mut DaliWorld, short: u8) {
    let keypad = Keypad::factory(short);
    put_on_the_bus(world, Keypad { checksum: !keypad.checksum, ..keypad });
}

// KEYPAD-002 KEYPAD-010
#[given(regex = r"^an ordinary panel answers at control-device address (\d+)$")]
async fn given_ordinary_panel(world: &mut DaliWorld, short: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    answer_device_queries(&mock, short, STATUS_CLEAR);
    mock.hold_memory_bank24(short, IDENTITY_BANK, identity_bank(IDENTITY_BANK));
}

// KEYPAD-014
#[when(regex = r"^the button at address (\d+) stops answering$")]
async fn button_stops_answering(world: &mut DaliWorld, short: u8) {
    world.keypads.retain(|known| known.short != short);
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.clear_frame24_answers();
    mock.forget_memory_banks24(short);
}

fn frames_after_the_scan(world: &DaliWorld) -> Vec<([u8; 3], FrameClaim)> {
    let last_probe = Device103Command::QueryNumberOfInstances
        .frame(Device103Address::Short(LAST_SCANNED_ADDRESS))
        .as_bytes();
    let mock = world.dali_mock().lock().expect("mock lock");
    let frames = mock.sent_frames24();
    let settles = mock.sent_frame24_settle_us();
    let start = frames.iter().rposition(|frame| *frame == last_probe).map_or(0, |index| index + 1);
    let claims = settles.iter().enumerate().map(|(index, settle)| frame_claim(index, *settle));
    frames.iter().copied().zip(claims).skip(start).collect()
}

// KEYPAD-010
#[then(regex = r"^after the scan only button (\d+) should be asked for its status, (\d+) times at priority 5 and no more for (\d+) ms$")]
async fn only_button_asked(world: &mut DaliWorld, short: u8, times: usize, window_ms: u64) {
    let status = Device103Command::QueryDeviceStatus.frame(Device103Address::Short(short)).as_bytes();
    try_wait_until(|| frames_after_the_scan(world).len() >= times, QUERY_TIMEOUT);
    let held = remains_false_for(|| frames_after_the_scan(world).len() > times, Duration::from_millis(window_ms));
    let sent = frames_after_the_scan(world);
    assert!(held && sent.len() == times, "expected {times} status queries after the scan, got {sent:02X?}");
    assert!(sent.iter().all(|(frame, _)| *frame == status), "only {status:02X?} may follow the scan: {sent:02X?}");
    let quiet = |claim: &FrameClaim| matches!(claim, FrameClaim::Priority(SUPERVISION_PRIORITY) | FrameClaim::BusRelease);
    assert!(sent.iter().all(|(_, claim)| quiet(claim)), "every query is priority 5: {sent:?}");
}

fn arbitration_probes(world: &DaliWorld) -> Vec<[u8; 3]> {
    let opcode = Device103Command::QueryApplicationControlEnabled.metadata().opcode;
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    sent.into_iter().filter(|frame| frame[2] == opcode).collect()
}

// RED-039 RED-041
#[then(regex = r#"^the first (\d+) arbitration probes should eventually be exactly "([0-9A-F ,]+)"$"#)]
async fn first_probes_are(world: &mut DaliWorld, count: usize, expected: String) {
    try_wait_until(|| arbitration_probes(world).len() >= count, PROBE_TIMEOUT);
    let probes = arbitration_probes(world);
    let shown: Vec<String> = probes
        .iter()
        .take(count)
        .map(|[address, instance, opcode]| format!("{address:02X} {instance:02X} {opcode:02X}"))
        .collect();
    assert_eq!(shown.join(", "), expected, "whom a standby asks is the contract");
}
