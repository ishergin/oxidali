use std::time::Duration;

use cucumber::{then, when};
use dali2rust_button_sim::controller::Answer;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::line::Speaker;
use dali2rust_test_support::try_wait_until;
use serde_json::Value;

use super::button_controller_steps::{pass, wire};
use super::button_steps::{numbers, MILLISECOND, SECOND};
use super::polling::fetch_json;
use crate::button_wire::ButtonWire;
use crate::DaliWorld;

const RESOURCE: &str = "/api/v1/button-firmware";
const BUTTONS: &str = "/api/v1/button-firmware/buttons";
const UPDATES: &str = "/api/v1/button-firmware/updates";
const NO_ID: &str = "0000000000000000";
const PARTS: &str = "/api/v1/button-firmware/package/parts";
const PART_BYTES: usize = 16 * 1024;
const DAMAGED_AT: usize = 5_000;
const UPDATE_TIMEOUT: Duration = Duration::from_secs(60);
const HALF_AN_HOUR: Duration = Duration::from_secs(30 * 60);
const FIRMWARE_VERSION_AT: u8 = 0x09;
const FORWARD_24: u8 = 24;
const FORWARD_32: u8 = 32;
// IEC 62386-103 Table 22
const WRITE_MEMORY: u32 = 0xC120;
// IEC 62386-103 Table 3, Table 7
const COMMAND_FRAME: u32 = 1 << 16;
const POWER_NOTIFICATION: u32 = 0xFE_E000;
// IEC 62386-105 Table 6
const BEGIN_BLOCK: u32 = 0xCB;
const BLOCK_NUMBER: u32 = 0x00FF_FFFF;
const START_TRANSFER: u32 = 0xFB00;
const DEVICE_ADDRESS: fn(u8) -> u32 = |short| u32::from(short << 1 | 1);
const SENT_TWICE: usize = 2;
const LAMP_ON: (u32, u8) = (0xFF0A, 16);

fn crc32(bytes: &[u8]) -> u32 {
    let byte_in = |crc: u32, byte: &u8| (0..8).fold(crc ^ u32::from(*byte), |crc, _| (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg()));
    !bytes.iter().fold(u32::MAX, byte_in)
}

fn package((major, minor): (u8, u8), pages: usize, confirms: bool) -> Vec<u8> {
    let mut session = *b"BDD-0000";
    session[4..].copy_from_slice(&(pages as u32).to_be_bytes());
    Image::new([major, minor], pages, confirms).in_session(session).package().concat()
}

fn put_part(world: &mut DaliWorld, part: usize, bytes: &[u8]) {
    world.send_http_request("PUT", &format!("{PARTS}/{part}"), Some(bytes), "application/octet-stream");
}

fn declare(world: &mut DaliWorld, bytes: &[u8]) {
    let body = serde_json::json!({ "size_bytes": bytes.len(), "crc32": crc32(bytes) }).to_string();
    world.send_http_request("POST", "/api/v1/button-firmware/package", Some(body.as_bytes()), "application/json");
}

fn upload(world: &mut DaliWorld, bytes: &[u8]) {
    for (part, chunk) in bytes.chunks(PART_BYTES).enumerate() {
        put_part(world, part, chunk);
    }
    declare(world, bytes);
    super::polling::wait_for_operation_status(world, "succeeded");
}

fn update(world: &DaliWorld) -> Value {
    fetch_json(world.server_port(), RESOURCE).map_or(Value::Null, |resource| resource["update"].clone())
}

fn reading(world: &DaliWorld) -> Value {
    let read = |path| fetch_json(world.server_port(), path).unwrap_or_default();
    serde_json::json!({ "package": read(RESOURCE)["package"]["id"], "buttons": read(BUTTONS) })
}

fn order_update(world: &mut DaliWorld, read: &Value, addresses: &str) {
    let id = |value: &Value| value.as_str().unwrap_or(NO_ID).to_owned();
    let known = read["buttons"].as_array().cloned().unwrap_or_default();
    let chosen = numbers(addresses).into_iter().map(|address| {
        let button = known.iter().find(|button| button["short_address"] == address);
        serde_json::json!({ "short_address": address, "serial": id(button.map_or(&Value::Null, |button| &button["serial"])) })
    });
    let buttons: Vec<Value> = chosen.collect();
    let body = serde_json::json!({ "adapter_id": 0, "package": id(&read["package"]), "buttons": buttons }).to_string();
    world.send_http_request("POST", UPDATES, Some(body.as_bytes()), "application/json");
}

fn reaches(world: &DaliWorld, what: &str, there: impl Fn(&Value) -> bool) {
    let reached = try_wait_until(|| there(&update(world)), UPDATE_TIMEOUT);
    assert!(reached, "{what}: {}", update(world));
}

fn stand(update: &Value) -> String {
    let buttons = update["participants"].as_array().cloned().unwrap_or_default();
    let place = |button: &Value| format!("{} {}", button["short_address"], button["state"].as_str().unwrap_or_default());
    buttons.iter().map(place).collect::<Vec<_>>().join(", ")
}

fn own_update_frames(wire: &ButtonWire) -> impl Iterator<Item = u32> + '_ {
    let own = wire.rig.bus.heard.iter().filter(|heard| heard.speakers.contains(&Speaker::Controller));
    own.filter_map(|heard| heard.frame).filter(|&(_, bits)| bits == FORWARD_32).map(|(data, _)| data)
}

fn page_starts(wire: &ButtonWire) -> Vec<u32> {
    own_update_frames(wire).filter(|data| data >> 24 == BEGIN_BLOCK).map(|data| data & BLOCK_NUMBER).collect()
}

// KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109 KEYPAD-110 KEYPAD-113 KEYPAD-114 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-121 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 RED-079 KEYPAD-144 KEYPAD-145 KEYPAD-146
#[when(regex = r#"^firmware "(\d+)\.(\d+)" of (\d+) pages is uploaded for the buttons$"#)]
async fn good_firmware(world: &mut DaliWorld, major: u8, minor: u8, pages: usize) {
    upload(world, &package((major, minor), pages, true));
}

// KEYPAD-111
#[when(regex = r#"^firmware "(\d+)\.(\d+)" of (\d+) pages that never confirms itself is uploaded for the buttons$"#)]
async fn hanging_firmware(world: &mut DaliWorld, major: u8, minor: u8, pages: usize) {
    upload(world, &package((major, minor), pages, false));
}

// KEYPAD-143
#[when(regex = r#"^the parts of a service image "(\d+)\.(\d+)" of (\d+) pages are uploaded$"#)]
async fn service_image(world: &mut DaliWorld, major: u8, minor: u8, pages: usize) {
    let bytes = Image::new([major, minor], pages, true).for_service().package().concat();
    for (part, chunk) in bytes.chunks(PART_BYTES).enumerate() {
        put_part(world, part, chunk);
    }
    world.kept_body = bytes;
}

// KEYPAD-112 KEYPAD-113
#[when(regex = r#"^the parts of firmware "(\d+)\.(\d+)" of (\d+) pages are uploaded without part (\d+)$"#)]
async fn incomplete_upload(world: &mut DaliWorld, major: u8, minor: u8, pages: usize, missing: usize) {
    let bytes = package((major, minor), pages, true);
    for (part, chunk) in bytes.chunks(PART_BYTES).enumerate().filter(|(part, _)| *part != missing) {
        put_part(world, part, chunk);
    }
    world.kept_body = bytes;
}

// KEYPAD-112
#[when(regex = r#"^the parts of firmware "(\d+)\.(\d+)" of (\d+) pages are uploaded backwards and twice( with a damaged byte)?$"#)]
async fn upload_backwards(world: &mut DaliWorld, major: u8, minor: u8, pages: usize, damaged: String) {
    let mut bytes = package((major, minor), pages, true);
    if !damaged.is_empty() {
        bytes[DAMAGED_AT] ^= 1;
    }
    for (part, chunk) in bytes.chunks(PART_BYTES).enumerate().collect::<Vec<_>>().into_iter().rev() {
        put_part(world, part, chunk);
        put_part(world, part, chunk);
    }
    world.kept_body = bytes;
}

// KEYPAD-112 KEYPAD-113 KEYPAD-143
#[when("the uploaded parts are declared a package")]
async fn declared(world: &mut DaliWorld) {
    let bytes = std::mem::take(&mut world.kept_body);
    declare(world, &bytes);
}

// KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109 KEYPAD-110 KEYPAD-111 KEYPAD-112 KEYPAD-113 KEYPAD-114 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-121 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-144 KEYPAD-145 KEYPAD-146 RED-079
#[when(regex = r#"^I order the update of buttons "([\d, ]+)"$"#)]
async fn ordered(world: &mut DaliWorld, addresses: String) {
    let read = reading(world);
    order_update(world, &read, &addresses);
}

// KEYPAD-125 KEYPAD-144
#[when("the package and the buttons are read")]
async fn read_for_an_update(world: &mut DaliWorld) {
    world.remembered_json = Some(reading(world));
}

// KEYPAD-125 KEYPAD-144
#[when(regex = r#"^I order the update of buttons "([\d, ]+)" by that reading$"#)]
async fn ordered_by_an_old_reading(world: &mut DaliWorld, addresses: String) {
    let read = world.remembered_json.take().expect("a reading");
    order_update(world, &read, &addresses);
}

// KEYPAD-144 KEYPAD-145
#[when(regex = r"^the button at address (\d+) is swapped for another one at the same address$")]
async fn swapped(world: &mut DaliWorld, address: u8) {
    wire(world).rig.swap_the_button_at(address);
}

// KEYPAD-146
#[when(regex = r"^the memory of button (\d+) stores no choice of an image$")]
async fn stores_no_choice(world: &mut DaliWorld, address: u8) {
    let rig = &mut wire(world).rig;
    let index = rig.at(address);
    rig.bus.buttons[index].chip_mut().stores_the_choice = false;
}

// KEYPAD-104 KEYPAD-106 KEYPAD-107 KEYPAD-109 KEYPAD-113 KEYPAD-114 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-120 KEYPAD-123 KEYPAD-145 RED-079
#[when(regex = r"^the transfer is held at page (\d+)$")]
async fn hold_transfer(world: &mut DaliWorld, page: u32) {
    world.button_storage.hold_at_page(page);
}

// KEYPAD-104 KEYPAD-106 KEYPAD-107 KEYPAD-109 KEYPAD-113 KEYPAD-114 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-120 KEYPAD-123 RED-079 KEYPAD-145
#[then("the transfer waits at its page")]
async fn transfer_waits(world: &mut DaliWorld) {
    assert!(try_wait_until(|| world.button_storage.holds(), UPDATE_TIMEOUT), "{}", update(world));
}

// KEYPAD-104 KEYPAD-106 KEYPAD-107 KEYPAD-113 KEYPAD-114 KEYPAD-117 KEYPAD-118 KEYPAD-120 KEYPAD-123 RED-079 KEYPAD-145
#[when("the held transfer goes on")]
async fn transfer_goes_on(world: &mut DaliWorld) {
    world.button_storage.release();
}

// KEYPAD-108 KEYPAD-116
#[when("the controller under test restarts")]
async fn controller_restarts(world: &mut DaliWorld) {
    world.remembered_json = Some(update(world));
    world.restart_server();
}

// KEYPAD-109
#[when("the stored package decays and the controller under test restarts")]
async fn package_decays(world: &mut DaliWorld) {
    world.remembered_json = Some(update(world));
    world.button_storage.decay();
    world.restart_server();
}

// KEYPAD-106
#[when(regex = r"^the button at address (\d+) has its wire back$")]
async fn wire_back(world: &mut DaliWorld, address: u8) {
    {
        let rig = &mut wire(world).rig;
        let (index, now) = (rig.at(address), rig.bus.now);
        rig.bus.buttons[index].power(now, true);
    }
    pass(world, SECOND);
}

// KEYPAD-107
#[then(regex = r"^the update stands at (\d+) percent without an estimate$")]
async fn stands_at(world: &mut DaliWorld, percent: u64) {
    let update = update(world);
    assert_eq!((update["percent"].as_u64(), &update["seconds_left"]), (Some(percent), &Value::Null), "{update}");
}

fn openings(world: &DaliWorld, address: u8) -> usize {
    let start = DEVICE_ADDRESS(address) << 24 | START_TRANSFER << 8;
    own_update_frames(&wire(world)).filter(|data| *data == start).count()
}

// KEYPAD-117
#[then(regex = r"^button (\d+) was opened for the transfer (once|twice)$")]
async fn opened(world: &mut DaliWorld, address: u8, times: String) {
    assert_eq!(openings(world, address), if times == "once" { SENT_TWICE } else { 2 * SENT_TWICE });
}

// KEYPAD-144
#[then(regex = r"^button (\d+) was never opened for the transfer$")]
async fn never_opened(world: &mut DaliWorld, address: u8) {
    assert_eq!(openings(world, address), 0);
}

// KEYPAD-109 KEYPAD-116
#[then("the update keeps its operation")]
async fn same_operation(world: &mut DaliWorld) {
    let before = world.remembered_json.take().expect("the update before the restart");
    reaches(world, "the same operation", |update| update["operation_id"] == before["operation_id"]);
    let operation = format!("/api/v1/operations/{}", before["operation_id"].as_str().expect("an id"));
    let known = || fetch_json(world.server_port(), &operation).is_some();
    assert!(try_wait_until(known, UPDATE_TIMEOUT), "{operation}");
}

// KEYPAD-117
#[when(regex = r"^this bus loses its power for (\d+) seconds$")]
async fn bus_loses_power(world: &mut DaliWorld, seconds: u64) {
    wire(world).rig.bus.set_power(false);
    pass(world, seconds * SECOND);
    wire(world).rig.bus.set_power(true);
}

// KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-110 KEYPAD-111 KEYPAD-116 KEYPAD-118 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-145
#[when("half an hour passes on this bus")]
async fn half_an_hour(world: &mut DaliWorld) {
    let mut wire = wire(world);
    wire.rig.bus.run_for(HALF_AN_HOUR.as_secs() * SECOND);
    world.button_storage.clock.skip(HALF_AN_HOUR);
}

// KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109 KEYPAD-110 KEYPAD-111 KEYPAD-113 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-144 KEYPAD-145 KEYPAD-146
#[then(regex = r#"^the update of the buttons is eventually "([a-z]+)"$"#)]
async fn update_reaches(world: &mut DaliWorld, phase: String) {
    reaches(world, &phase, |update| update["phase"] == phase.as_str());
}

// KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-109 KEYPAD-110 KEYPAD-111 KEYPAD-114 KEYPAD-116 KEYPAD-118 KEYPAD-120 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-145 KEYPAD-146 KEYPAD-144
#[then(regex = r#"^the buttons of the update stand as "([^"]+)"$"#)]
async fn buttons_stand(world: &mut DaliWorld, expected: String) {
    reaches(world, &expected, |update| stand(update) == expected);
}

// KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-109 KEYPAD-110 KEYPAD-111 KEYPAD-114 KEYPAD-116 KEYPAD-118 KEYPAD-120 KEYPAD-122 KEYPAD-125 KEYPAD-145 KEYPAD-146 KEYPAD-144
#[then(regex = r#"^the operation of the update eventually is "([a-z]+)"$"#)]
async fn operation_reaches(world: &mut DaliWorld, status: String) {
    let path = operation_path(world);
    let ended = || fetch_json(world.server_port(), &path).is_some_and(|operation| operation["status"] == status.as_str());
    assert!(try_wait_until(ended, UPDATE_TIMEOUT), "{:?}", fetch_json(world.server_port(), &path));
}

fn operation_path(world: &DaliWorld) -> String {
    format!("/api/v1/operations/{}", update(world)["operation_id"].as_str().expect("an update"))
}

// KEYPAD-104 KEYPAD-114 KEYPAD-115
#[when("I cancel the operation of the update")]
async fn cancel_update(world: &mut DaliWorld) {
    let path = format!("{}/cancel", operation_path(world));
    world.send_http_request("POST", &path, None, "");
}

// KEYPAD-114
#[when("I POST JSON {} to the cancellation of the last operation")]
async fn cancel_last(world: &mut DaliWorld) {
    let last = super::last_json(world)["operation_id"].as_str().expect("an operation").to_owned();
    world.send_http_request("POST", &format!("/api/v1/operations/{last}/cancel"), Some(b"{}"), "application/json");
}

// KEYPAD-105 KEYPAD-106 KEYPAD-108 KEYPAD-109 KEYPAD-110 KEYPAD-111 KEYPAD-114 KEYPAD-116 KEYPAD-117 KEYPAD-122 RED-079 KEYPAD-144 KEYPAD-145 KEYPAD-146
#[then(regex = r#"^button (\d+) on this bus runs firmware "(\d+)\.(\d+)"$"#)]
async fn button_runs(world: &mut DaliWorld, address: u8, major: u8, minor: u8) {
    let version = wire(world).rig.bus.read_bank(address, 0, FIRMWARE_VERSION_AT, 2);
    assert_eq!(version, [Answer::Byte(major), Answer::Byte(minor)]);
}

// KEYPAD-116
#[then(regex = r"^pages (\d+) to (\d+) went over the bus once$")]
async fn pages_went_once(world: &mut DaliWorld, first: u32, last: u32) {
    let starts = page_starts(&wire(world));
    let repeated: Vec<u32> = (first..=last).filter(|page| starts.iter().filter(|start| *start == page).count() != SENT_TWICE).collect();
    assert_eq!(repeated, Vec::<u32>::new(), "{starts:?}");
}

// KEYPAD-119 KEYPAD-122
#[when(regex = r"^a person holds key (\d) of button (\d+) for (\d+) ms during the transfer$")]
async fn person_holds_during_transfer(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    reaches(world, "some pages went", |update| update["percent"].as_u64() > Some(0));
    {
        let rig = &mut wire(world).rig;
        let (index, now) = (rig.at(address), rig.bus.now);
        rig.bus.buttons[index].set_keys(1 << (key - 1), now);
        rig.bus.run_for(duration * MILLISECOND);
        let now = rig.bus.now;
        rig.bus.buttons[index].set_keys(0, now);
    }
    pass(world, SECOND);
}

fn last_own(wire: &ButtonWire, wanted: impl Fn((u32, u8)) -> bool) -> usize {
    let mut heard = wire.rig.bus.heard.iter();
    heard.rposition(|heard| heard.frame.is_some_and(&wanted)).expect("such a frame")
}

fn last_page(wire: &ButtonWire) -> usize {
    last_own(wire, |(data, bits)| bits == FORWARD_32 && data >> 24 == BEGIN_BLOCK)
}

// KEYPAD-119
#[then("the lamps turned on before the last page of the transfer")]
async fn lamps_before_the_end(world: &mut DaliWorld) {
    let wire = wire(world);
    let (lamps, page) = (last_own(&wire, |frame| frame == LAMP_ON), last_page(&wire));
    assert!(lamps < page, "{lamps} of {page}");
}

// KEYPAD-123
#[then("the settings of the button were written before the last page of the transfer")]
async fn settings_before_the_end(world: &mut DaliWorld) {
    let wire = wire(world);
    let (written, page) = (last_own(&wire, |(data, bits)| bits == FORWARD_24 && data >> 8 == WRITE_MEMORY), last_page(&wire));
    assert!(written < page, "{written} of {page}");
}

// KEYPAD-121
#[then(regex = r#"^the WebSocket client sees the update "([a-z]+)" and then "([a-z]+)"$"#)]
async fn mirrored(world: &mut DaliWorld, first: String, then: String) {
    let client = world.ws_clients.last_mut().expect("a WebSocket client");
    for phase in [first, then] {
        let shows = |frame: &Value| frame["type"] == "ButtonFirmware" && frame["payload"]["update"]["phase"] == phase.as_str();
        let frame = client.wait_for(shows).unwrap_or_else(|| panic!("no frame showed the update {phase}"));
        world.remembered_json = Some(frame["payload"].clone());
    }
}

// KEYPAD-121
#[then(regex = r#"^the last such frame is the answer of "([^"]+)" word for word$"#)]
async fn same_as_rest(world: &mut DaliWorld, path: String) {
    let answer = fetch_json(world.server_port(), &path).expect("the resource");
    assert_eq!(world.remembered_json.take(), Some(answer));
}

// KEYPAD-122
#[then("no button on this bus ever sent an input event")]
async fn no_input_event(world: &mut DaliWorld) {
    let wire = wire(world);
    let of_a_button = wire.rig.bus.heard.iter().filter(|heard| heard.speakers.iter().any(|speaker| matches!(speaker, Speaker::Button(_))));
    let is_event = |&(data, bits): &(u32, u8)| bits == FORWARD_24 && data & COMMAND_FRAME == 0 && data & POWER_NOTIFICATION != POWER_NOTIFICATION;
    let events: Vec<_> = of_a_button.filter_map(|heard| heard.frame).filter(is_event).collect();
    assert!(events.is_empty(), "{events:06x?}");
}
