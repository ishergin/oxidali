use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_test_support::try_wait_until;
use serde_json::{json, Value};

use super::button_controller_steps::{lamp_command, last_frames, pass};
use super::button_steps::{ButtonRig, MILLISECOND, REST, SECOND};
use super::cluster_steps::{hardware_address, ipv4};
use super::hcl_steps::{scenario_clock, scenario_time};
use super::polling::{fetch_json, wait_for_operation_status_within};
use crate::button_wire::{ButtonWire, FIRST_SEAT};
use crate::other_controller::{Board, OtherController};
use crate::served_stack::ServedStack;
use crate::DaliWorld;

const THIS: &str = "this controller";
const STANDBY: &str = "the standby";
pub(super) const NEIGHBOUR: &str = "the neighbour";
const ROLE_DEADLINE: Duration = Duration::from_secs(6);
const COPY_DEADLINE: Duration = Duration::from_secs(45);
const LAMP_DEADLINE: Duration = Duration::from_secs(20);
const OPERATION_BUDGET: Duration = Duration::from_secs(30);
const STILL_FOR: u64 = 3 * SECOND;
const GROUPS: usize = 16;
const LAMPS_PER_BANK: u8 = 4;
const CONFIGURED: &[(&str, &str)] = &[
    ("/api/v1/adapters/0/input-devices/5", "/name"),
    ("/api/v1/rules", "/revision"),
    (SLICES, ""),
];
const SLICES: &str = "/api/v1/config/slices";
const KEYS: &str = "/api/v1/adapters/0/input-devices/5/keys";
pub(super) const CLUSTER: &str = "/api/v1/cluster";
const CLUSTER_STATUS: &str = "/api/v1/cluster/status";
const CLUSTER_DEADLINE: Duration = Duration::from_secs(15);
const REDUNDANCY: &str = "/api/v1/redundancy";
const REDUNDANCY_SETTINGS: &str = "/api/v1/settings/redundancy";

pub(super) fn other<'w>(world: &'w mut DaliWorld, name: &str) -> &'w mut OtherController {
    world.others.get_mut(name).unwrap_or_else(|| panic!("no controller is called {name:?}"))
}

pub(super) fn port_of(world: &DaliWorld, name: &str) -> u16 {
    if name == THIS {
        return world.turned_away.as_ref().map_or(world.server_port(), |face| face.port);
    }
    world.others[name].face().port
}

fn own_line(world: &DaliWorld) -> MutexGuard<'_, ButtonWire> {
    let line = world.button_wire.as_ref().expect("the buttons share a bus with the controller");
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send_ok(port: u16, method: &str, path: &str, body: &Value) {
    let body = body.to_string();
    let response = DaliWorld::send_http_request_raw(port, method, path, Some(body.as_bytes()), "application/json");
    assert_eq!(response.status, 200, "{method} {path}: {}", String::from_utf8_lossy(&response.body));
}

fn make_a_pair(world: &DaliWorld) {
    let (own, theirs) = (port_of(world, THIS), port_of(world, STANDBY));
    let pair = |role: &str, peer: u16| {
        json!({ "enabled": true, "role": role, "boot_listen_ms": 0, "peer_url": format!("http://127.0.0.1:{peer}") })
    };
    send_ok(own, "PATCH", REDUNDANCY_SETTINGS, &pair("primary", theirs));
    send_ok(theirs, "PATCH", REDUNDANCY_SETTINGS, &pair("standby", own));
    wait_for_the_role(world, STANDBY, false);
}

fn wait_for_the_role(world: &DaliWorld, name: &str, active: bool) {
    let (port, role) = (port_of(world, name), if active { "active" } else { "passive" });
    let held = || fetch_json(port, REDUNDANCY).and_then(|state| state["active"].as_bool());
    assert!(try_wait_until(|| held() == Some(active), ROLE_DEADLINE), "{name} is not {role}: {:?}", fetch_json(port, REDUNDANCY));
}

pub(super) fn told(port: u16, path: &str, at: &str) -> Option<Value> {
    fetch_json(port, path)?.pointer(at).cloned()
}

fn key_actions(port: u16) -> Option<Value> {
    let keys = told(port, KEYS, "/keys")?;
    Some(keys.as_array()?.iter().map(|key| json!([key["instance"], key["gesture"], key["action"]])).collect())
}

fn without_what_was_only_observed(mut rows: Value) -> Value {
    for row in rows.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        row.remove("observed_over");
    }
    rows
}

fn all_told(port: u16) -> Option<Vec<Value>> {
    let told = CONFIGURED.iter().map(|(path, at)| told(port, path, at).map(without_what_was_only_observed));
    told.chain([key_actions(port)]).collect()
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 RED-097 RED-098 RED-099 RED-100 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 NIGHT-090 MASTER-015 MASTER-080
#[given(regex = r#"^this controller and a standby(?: board "([0-9a-f:]{17})" at "([0-9.]+)")? are a pair on this bus$"#)]
async fn a_pair(world: &mut DaliWorld, mac: String, address: String) {
    world.enable_in_memory_persistence();
    let rig = world.button.take().expect("the scenario sets up a button bus");
    let line = ButtonWire::start(rig);
    let seat = line.lock().expect("the button bus").add_a_seat();
    world.button_wire = Some(Arc::clone(&line));
    world.restart_server();
    world.pinned_port = Some(world.server_port());
    let board = (!mac.is_empty()).then(|| Board { mac: hardware_address(&mac), address: ipv4(&address) });
    let mut standby = OtherController::new(line, seat, board, world.clocks());
    standby.switch_on(world.cluster.as_ref());
    world.others.insert(STANDBY.to_owned(), standby);
    make_a_pair(world);
}

pub(super) fn succeeds(world: &mut DaliWorld, method: &str, path: &str, body: &Value) {
    world.send_http_request(method, path, Some(body.to_string().as_bytes()), "application/json");
    let response = world.last_response().expect("a response");
    match response.status {
        200 | 201 | 204 => {}
        202 => wait_for_operation_status_within(world, "succeeded", OPERATION_BUDGET),
        status => panic!("{method} {path} answered {status}: {}", String::from_utf8_lossy(&response.body)),
    }
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-090 RED-097 RED-098 RED-099 RED-100 KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 KEYPAD-153 KEYPAD-154 KEYPAD-155 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-148 ROOM-149 ROOM-150 ROOM-151 NIGHT-090 MASTER-015 MASTER-080 ROOM-290 KEYPAD-156
#[when(regex = r"^lamps (\d+) and (\d+) become virtual lamps 1 and 2 in group (\d+)$")]
async fn lamps_are_set_up(world: &mut DaliWorld, one: u8, two: u8, group: usize) {
    find_the_lamps(world);
    for (lamp, short) in [(1, one), (2, two)] {
        bind(world, lamp, short);
    }
    let desired: Vec<bool> = (0..GROUPS).map(|index| index == group).collect();
    let rows = [1, 2].map(|lamp| json!({ "virtual_lamp_id": lamp, "desired": desired }));
    succeeds(world, "PATCH", "/api/v1/adapters/0/group-membership-matrix", &json!({ "rows": rows }));
    succeeds(world, "POST", "/api/v1/adapters/0/groups/apply", &json!({}));
}

fn find_the_lamps(world: &mut DaliWorld) {
    succeeds(world, "POST", "/api/v1/adapters/0/discovery-runs", &json!({ "mode": "scan_known_short_addresses" }));
}

fn bind(world: &mut DaliWorld, lamp: u8, short: u8) {
    let binding = format!("/api/v1/adapters/0/virtual-lamps/{lamp}/binding");
    succeeds(world, "PUT", &binding, &json!({ "physical_short_address": short }));
}

// RED-093 RED-094 RED-095 RED-096
#[when("I find the lamps")]
async fn lamps_are_found(world: &mut DaliWorld) {
    find_the_lamps(world);
}

fn stored_slice(world: &DaliWorld, name: &str) -> Vec<u8> {
    let path = format!("{SLICES}/{}", name.replace('/', "%2F"));
    DaliWorld::send_http_request_raw(world.server_port(), "GET", &path, None, "").body
}

// RED-093 RED-094
#[when(regex = r#"^I name lamp (\d+) "([^"]+)", remove lamp (\d+) and wait until both are saved$"#)]
async fn one_lamp_named_another_removed(world: &mut DaliWorld, named: u8, name: String, removed: u8) {
    let stored = |world: &DaliWorld| stored_slice(world, &format!("a0/physical_devices_b{}", named / LAMPS_PER_BANK));
    let lamp = |short: u8| format!("/api/v1/adapters/0/physical-devices/{short}");
    succeeds(world, "PATCH", &lamp(named), &json!({ "name": name }));
    let holds_the_name = |bytes: Vec<u8>| bytes.windows(name.len()).any(|part| part == name.as_bytes());
    assert!(try_wait_until(|| holds_the_name(stored(world)), COPY_DEADLINE), "the name never reached the flash");
    let before = stored(world);
    succeeds(world, "DELETE", &lamp(removed), &json!({}));
    assert!(try_wait_until(|| stored(world) != before, COPY_DEADLINE), "the removal never reached the flash");
}

// RED-087 RED-089 RED-093 RED-094 RED-095 RED-096
#[when(regex = r"^I (find the lamps and )?bind virtual lamp (\d+) to lamp (\d+)$")]
async fn lamp_is_bound(world: &mut DaliWorld, find: String, lamp: u8, short: u8) {
    if !find.is_empty() {
        find_the_lamps(world);
    }
    let lamps = |world: &DaliWorld| {
        let rows = told(world.server_port(), SLICES, "")?;
        rows.as_array()?.iter().find(|row| row["name"] == "a0/virtual_lamps").map(|row| row["crc32"].clone())
    };
    let before = lamps(world);
    bind(world, lamp, short);
    assert!(try_wait_until(|| lamps(world) != before, COPY_DEADLINE), "the binding never reached the flash");
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 BTN-085 RED-097 RED-098 RED-099 RED-100 KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 KEYPAD-153 KEYPAD-154 KEYPAD-155 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-148 ROOM-149 ROOM-150 ROOM-151 NIGHT-090 MASTER-015 MASTER-080 ROOM-290 KEYPAD-156 CLU-447
#[when(regex = r"^button (\d+) is found and its settings are read$")]
async fn button_is_set_up(world: &mut DaliWorld, address: u8) {
    succeeds(world, "POST", "/api/v1/adapters/0/input-devices/scan", &json!({}));
    let (port, button) = (world.server_port(), format!("/api/v1/adapters/0/input-devices/{address}/button"));
    let group = || fetch_json(port, &button).and_then(|state| state.pointer("/presence/controllers_group")?.as_u64());
    assert!(try_wait_until(|| group().is_some(), ROLE_DEADLINE), "the button asks no group");
    succeeds(world, "POST", &format!("{button}/settings/refresh"), &json!({}));
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-088 RED-090 RED-091 RED-092 BTN-085 RED-097 RED-098 RED-099 RED-100 KEYPAD-148 KEYPAD-151 KEYPAD-152 KEYPAD-155 CLU-439
#[when(regex = r#"^I give the "(\w+)" of key (\d) of button (\d+) the action (\{.*\})$"#)]
async fn key_gets_an_action(world: &mut DaliWorld, gesture: String, key: u8, address: u8, action: String) {
    let action: Value = serde_json::from_str(&action).expect("an action as JSON");
    let path = format!("/api/v1/adapters/0/input-devices/{address}/keys/{}/{gesture}", key - 1);
    succeeds(world, "PUT", &path, &json!({ "action": action }));
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-063 RED-067 RED-069 RED-073 RED-074 RED-078 RED-079 RED-080 RED-082 RED-065 RED-084 RED-085 RED-086 RED-071 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 RED-097 RED-098 RED-077 RED-100 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 NIGHT-090 MASTER-015 CLU-447
#[when(regex = r"^I turn to (this controller|the standby|the neighbour)$")]
async fn turn_to(world: &mut DaliWorld, name: String) {
    world.turn_back();
    if name != THIS {
        let face = other(world, &name).face();
        world.turn_to(face);
    }
}

// RED-060 CLU-420 CLU-425 CLU-427 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 RED-097 RED-098 RED-099 RED-100 CLU-439 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-086 NIGHT-090 MASTER-080
#[then(regex = r"^(this controller|the standby|the neighbour) should eventually be (active|passive)$")]
async fn takes_the_role(world: &mut DaliWorld, name: String, role: String) {
    wait_for_the_role(world, &name, role == "active");
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 RED-097 RED-098 RED-099 RED-100 CLU-439 ROOM-025 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 NIGHT-090 MASTER-015 MASTER-080
#[then("the standby should eventually hold the configuration of this controller")]
async fn holds_the_copy(world: &mut DaliWorld) {
    let (own, theirs) = (port_of(world, THIS), port_of(world, STANDBY));
    let same = || all_told(own).is_some_and(|ours| Some(ours) == all_told(theirs));
    assert!(try_wait_until(same, COPY_DEADLINE), "{:?}\n{:?}", all_told(own), all_told(theirs));
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-090 RED-088 RED-091 RED-092 RED-087 RED-089 RED-093 RED-094 RED-095 RED-096 RED-097 RED-098 RED-099 RED-100 CLU-439 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 ROOM-027 NIGHT-090 MASTER-080
#[then("the standby should eventually know the group that holds only controllers")]
async fn knows_the_group(world: &mut DaliWorld) {
    let port = port_of(world, STANDBY);
    let known = || fetch_json(port, REDUNDANCY).is_some_and(|state| state["controllers_group_confirmed"] == true);
    assert!(try_wait_until(known, ROLE_DEADLINE), "{:?}", fetch_json(port, REDUNDANCY));
}

// RED-060 CLU-420 CLU-421 CLU-423 CLU-424 CLU-425 CLU-430 CLU-432 RED-061 RED-062 RED-063 RED-066 RED-067 RED-069 RED-070 RED-071 RED-072 RED-073 RED-074 RED-075 RED-076 RED-077 RED-078 RED-079 RED-080 RED-081 RED-082 RED-083 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-090 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096 RED-097 RED-098 RED-099 RED-100 CLU-434 CLU-439 ROOM-027 NIGHT-080 NIGHT-081 NIGHT-085 NIGHT-086 NIGHT-090 MASTER-080 CLU-447
#[when(regex = r"^(this controller|the standby|the neighbour) loses power$")]
async fn loses_power(world: &mut DaliWorld, name: String) {
    world.turn_back();
    if name == THIS {
        own_line(world).cut_off(FIRST_SEAT);
        world.stop_server();
    } else {
        other(world, &name).lose_power();
    }
}

// RED-060 CLU-420 CLU-421 CLU-432 RED-063 RED-067 RED-070 RED-074 RED-078 RED-080 RED-084 RED-085 RED-086 RED-087 RED-088 RED-089 RED-091 RED-092 RED-093 RED-094 RED-097 RED-098 RED-099 RED-100 CLU-434 CLU-439 ROOM-027 NIGHT-081 NIGHT-085 NIGHT-086 NIGHT-090 CLU-447
#[when(regex = r"^(this controller|the standby|the neighbour) is switched on again$")]
async fn is_switched_on(world: &mut DaliWorld, name: String) {
    world.turn_back();
    if name == THIS {
        own_line(world).join_again(FIRST_SEAT);
        world.restart_server();
        return;
    }
    let mut controller = world.others.remove(&name).expect("a controller of this name");
    controller.switch_on(world.cluster.as_ref());
    world.others.insert(name, controller);
}

// CLU-439
#[given("every board switched on from now on pulses as rarely as a real one")]
async fn boards_pulse_rarely(world: &mut DaliWorld) {
    world.cluster.as_ref().expect("a cluster hub").boots_from_now_on_pulse_like_a_real_board();
}

fn sent_by(world: &DaliWorld, name: &str, wanted: (u32, u8)) -> usize {
    let count = |sent: Vec<(u32, u8)>| sent.into_iter().filter(|frame| *frame == wanted).count();
    if name == THIS {
        return count(own_line(world).sent_from(FIRST_SEAT));
    }
    let controller = &world.others[name];
    count(controller.line().sent_from(controller.seat()))
}

// RED-060 RED-061 RED-063 RED-064 RED-065 RED-067 RED-090 RED-098 NIGHT-084 NIGHT-086 NIGHT-087
#[then(regex = r#"^(this controller|the standby|the neighbour) has sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})" (\d+) times?$"#)]
async fn has_sent(world: &mut DaliWorld, name: String, address: String, command: String, times: usize) {
    let wanted = lamp_command(&address, &command);
    let reached = try_wait_until(|| sent_by(world, &name, wanted) >= times, LAMP_DEADLINE);
    let sent = sent_by(world, &name, wanted);
    assert!(reached && sent == times, "{name} sent {address} {command} {sent} times; {:x?}", last_frames(world));
}

// RED-060 CLU-420 CLU-421 CLU-422 CLU-423 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-431 CLU-439
#[then(regex = r"^lamps (\d+) and (\d+) of the neighbour turn (on|off)$")]
async fn neighbours_lamps(world: &mut DaliWorld, one: u8, two: u8, state: String) {
    let neighbour = &world.others[NEIGHBOUR];
    for lamp in [one, two] {
        let reached = || neighbour.line().rig.bus.lamp(lamp).lamp_on() == (state == "on");
        assert!(try_wait_until(reached, LAMP_DEADLINE), "lamp {lamp} of the neighbour");
    }
}

// CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 CLU-439
#[given(regex = r#"^a neighbour board "([0-9a-f:]{17})" at "([0-9.]+)" with lamps (\d+) and (\d+) in group (\d+) runs on the cluster hub$"#)]
async fn a_neighbour(world: &mut DaliWorld, mac: String, address: String, one: u8, two: u8, group: u8) {
    start_the_neighbour(world, (&mac, &address), ButtonRig::with_lamps([one, two], group));
}

pub(super) fn start_the_neighbour(world: &mut DaliWorld, (mac, address): (&str, &str), rig: ButtonRig) {
    let board = Board { mac: hardware_address(mac), address: ipv4(address) };
    let mut neighbour = OtherController::new(ButtonWire::start(rig), FIRST_SEAT, Some(board), world.clocks());
    neighbour.switch_on(world.cluster.as_ref());
    world.others.insert(NEIGHBOUR.to_owned(), neighbour);
}

// RED-060 CLU-427 RED-064
#[when(regex = r"^(this controller|the standby|the neighbour) is (cut off from|back on) the DALI line$")]
async fn on_the_line(world: &mut DaliWorld, name: String, state: String) {
    let (mut line, seat) = match name.as_str() {
        THIS => (own_line(world), FIRST_SEAT),
        _ => (world.others[&name].line(), world.others[&name].seat()),
    };
    if state == "cut off from" { line.cut_off(seat) } else { line.join_again(seat) }
}

fn every_stack(world: &mut DaliWorld) -> impl Iterator<Item = &mut ServedStack> {
    let own = world.stack.as_mut().expect("this controller runs");
    std::iter::once(own).chain(world.others.values_mut().map(OtherController::stack))
}

// RED-060 CLU-422 RED-065 CLU-435
#[when("the network goes down")]
async fn network_goes_down(world: &mut DaliWorld) {
    if let Some(cluster) = &world.cluster {
        cluster.hub().lose_sends(|_| true);
    }
    every_stack(world).for_each(ServedStack::leave_the_network);
}

// RED-060 CLU-422 RED-065 CLU-435
#[when("the network is back")]
async fn network_is_back(world: &mut DaliWorld) {
    if let Some(cluster) = &world.cluster {
        cluster.hub().lose_sends(|_| false);
    }
    every_stack(world).for_each(ServedStack::join_the_network);
}

// CLU-447
#[when(regex = r"^this controller (loses its network address|has its network address again)$")]
async fn network_address(world: &mut DaliWorld, state: String) {
    let address = world.cluster.as_ref().expect("a cluster hub").address();
    let link = world.network_link.as_ref().expect("this controller has a network link");
    link.lease((state != "loses its network address").then_some(address));
}

// RED-065 NIGHT-083 NIGHT-085
#[when(regex = r"^(this controller|the standby) (leaves the network|is back on the network)$")]
async fn one_on_the_network(world: &mut DaliWorld, name: String, state: String) {
    let stack = if name == THIS { world.stack.as_mut().expect("this controller runs") } else { other(world, &name).stack() };
    if state == "leaves the network" { stack.leave_the_network() } else { stack.join_the_network() }
}

// RED-060 CLU-425 RED-062
#[when(regex = r"^a person presses key (\d) of button (\d+) and keeps holding it$")]
async fn person_keeps_holding(world: &mut DaliWorld, key: u8, address: u8) {
    set_the_keys(world, address, 1 << (key - 1));
}

// RED-060 CLU-425 RED-062
#[when(regex = r"^the person lets go of button (\d+)$")]
async fn person_lets_go(world: &mut DaliWorld, address: u8) {
    set_the_keys(world, address, 0);
    pass(world, REST);
}

fn set_the_keys(world: &DaliWorld, address: u8, pressed: u8) {
    let rig = &mut own_line(world).rig;
    let (index, now) = (rig.at(address), rig.bus.now);
    rig.bus.buttons[index].set_keys(pressed, now);
}

// RED-060 CLU-425 CLU-428 RED-062 RED-068 MASTER-080
#[when(regex = r"^(\d+) ms pass on this bus$")]
async fn time_passes_here(world: &mut DaliWorld, duration: u64) {
    pass(world, duration * MILLISECOND);
}

// RED-060 CLU-424 CLU-425 CLU-430 RED-062 RED-083 RED-097
#[then(regex = r"^the light of lamps (\d+) and (\d+) on this bus stands still$")]
async fn light_stands_still(world: &mut DaliWorld, one: u8, two: u8) {
    let levels = || [one, two].map(|lamp| own_line(world).rig.bus.lamp(lamp).level);
    let before = levels();
    pass(world, STILL_FOR);
    assert_eq!(levels(), before, "the lamps go on dimming with nobody at the key");
}

fn neighbours_levels(world: &DaliWorld, lamps: [u8; 2]) -> [u8; 2] {
    let line = world.others[NEIGHBOUR].line();
    lamps.map(|lamp| line.rig.bus.lamp(lamp).level)
}

// CLU-425 CLU-429 CLU-431 CLU-421 CLU-422
#[then(regex = r"^the light of lamps (\d+) and (\d+) of the neighbour stands still$")]
async fn neighbours_light_stands_still(world: &mut DaliWorld, one: u8, two: u8) {
    let before = neighbours_levels(world, [one, two]);
    pass(world, STILL_FOR);
    assert_eq!(neighbours_levels(world, [one, two]), before, "the neighbour's light moved");
}

// CLU-432
#[when(regex = r#"^I rename channel (\d+) to "([^"]+)"$"#)]
async fn rename_channel(world: &mut DaliWorld, channel: u8, name: String) {
    let record = format!("{CLUSTER}/channels/{channel}");
    let revision = told(world.server_port(), &record, "/revision").expect("the channel has a revision");
    succeeds(world, "PATCH", &record, &json!({ "name": name, "revision": revision }));
}

// CLU-432 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 CLU-447
#[then(regex = r#"^channel (\d+) is eventually called "([^"]+)" by (this controller|the standby|the neighbour)$"#)]
async fn channel_is_called(world: &mut DaliWorld, channel: u8, wanted: String, name: String) {
    wait_for_value(port_of(world, &name), &format!("{CLUSTER}/channels/{channel}"), "/name", &json!(wanted));
}

// RED-068 CLU-428 KEYPAD-150
#[when(regex = r"^this bus (loses its power|has its power again)$")]
async fn bus_power(world: &mut DaliWorld, state: String) {
    own_line(world).rig.bus.set_power(state == "has its power again");
}

fn wait_for_value(port: u16, path: &str, at: &str, wanted: &Value) {
    let held = || told(port, path, at);
    let reached = try_wait_until(|| held().as_ref() == Some(wanted), CLUSTER_DEADLINE);
    assert!(reached, "{path}{at} is {:?}, not {wanted}", held());
}

// CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 CLU-432 CLU-439
#[when(regex = r"^this controller and the neighbour are nodes 0 and 1 of one cluster and channel (\d+) is group (\d+) of both$")]
async fn one_channel(world: &mut DaliWorld, channel: u8, group: u8) {
    let ports = join_one_cluster(world);
    succeeds(world, "POST", &format!("{CLUSTER}/channels"), &json!({ "number": channel, "name": "Hall" }));
    let record = format!("{CLUSTER}/channels/{channel}");
    wait_for_value(ports[1], &record, "/name", &json!("Hall"));
    let birth_mark = told(ports[0], &record, "/birth_mark").expect("a birth mark");
    let part = json!({ "record": { "number": channel, "birth_mark": birth_mark }, "send": true, "accept": true });
    for port in ports {
        send_ok(port, "PUT", &format!("{CLUSTER}/channel-parts/0/{group}"), &part);
    }
}

pub(super) fn join_one_cluster(world: &DaliWorld) -> [u16; 2] {
    let ports = [port_of(world, THIS), port_of(world, NEIGHBOUR)];
    for (node, port) in ports.into_iter().enumerate() {
        send_ok(port, "PATCH", CLUSTER, &json!({ "cluster_name": "hall", "node_number": node, "enabled": true }));
    }
    for port in ports {
        wait_for_value(port, CLUSTER_STATUS, "/own/state", &json!("running"));
        wait_for_value(port, CLUSTER_STATUS, "/own/block", &json!("settled"));
        wait_for_value(port, CLUSTER_STATUS, "/nodes/0/heard", &json!(true));
    }
    ports
}

// CLU-420 CLU-421 CLU-422 CLU-424 CLU-431 CLU-439
#[then(regex = r"^(this controller|the standby|the neighbour) should eventually hear node (\d) (stay away|again)$")]
async fn hears_the_node(world: &mut DaliWorld, name: String, node: u64, state: String) {
    let port = port_of(world, &name);
    let heard = || {
        let nodes = told(port, CLUSTER_STATUS, "/nodes")?;
        let row = nodes.as_array()?.iter().find(|row| row["node"] == node)?.clone();
        row["heard"].as_bool()
    };
    let wanted = state == "again";
    assert!(try_wait_until(|| heard() == Some(wanted), CLUSTER_DEADLINE), "{:?}", told(port, CLUSTER_STATUS, ""));
}

// RED-073
#[then("the last operation is unknown here")]
async fn operation_is_unknown(world: &mut DaliWorld) {
    let id = super::last_json(world)["operation_id"].as_str().expect("an operation was accepted").to_owned();
    world.send_http_request("GET", &format!("/api/v1/operations/{id}"), None, "");
    assert_eq!(world.last_response().expect("an answer").status, 404);
}

// RED-074 CLU-431
#[when(regex = r#"^I replace the rules with "([^"]+)"$"#)]
async fn rules_are_replaced(world: &mut DaliWorld, rule: String) {
    let revision = told(world.server_port(), "/api/v1/rules", "/revision").expect("a revision");
    let source = format!("rule \"written\" {{\n  {rule}\n}}\n").replace(" do ", "\n  do ");
    succeeds(world, "PUT", "/api/v1/rules", &json!({ "base_revision": revision, "source": source }));
}

// RED-075 RED-076 RED-077 RED-100
#[given(regex = r"^the clocks of the pair read (\d+) minutes past midnight$")]
async fn clocks_read(world: &mut DaliWorld, minutes: u64) {
    send_ok(port_of(world, THIS), "PUT", "/api/v1/time", &scenario_time(minutes));
    send_ok(port_of(world, STANDBY), "PUT", "/api/v1/time", &scenario_clock(minutes));
}

// RED-075 RED-100
#[then(regex = r#"^(this controller|the standby|the neighbour) should eventually send the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})"$"#)]
async fn sends_the_command(world: &mut DaliWorld, name: String, address: String, command: String) {
    let wanted = lamp_command(&address, &command);
    let sent = || sent_by(world, &name, wanted) > 0;
    assert!(try_wait_until(sent, LAMP_DEADLINE), "{name}: {:x?}", last_frames(world));
}

// RED-073 RED-080 MASTER-080
#[then(regex = r"^lamp (\d+) on this bus reaches level (\d+)$")]
async fn lamp_reaches(world: &mut DaliWorld, lamp: u8, level: u8) {
    let at = || own_line(world).rig.bus.lamp(lamp).level;
    assert!(try_wait_until(|| at() == level, ROLE_DEADLINE), "lamp {lamp} is at {}", at());
}

// RED-077 RED-100
#[then(regex = r#"^the schedule "([^"]+)" of (this controller|the standby) is eventually held by hand$"#)]
async fn schedule_is_held(world: &mut DaliWorld, schedule: String, name: String) {
    let path = format!("/api/v1/hcl-schedules/{schedule}/override");
    let port = port_of(world, &name);
    let held = || told(port, &path, "/suspended") == Some(json!(true));
    assert!(try_wait_until(held, COPY_DEADLINE), "{name}: {:?}", told(port, &path, ""));
}

// RED-077
#[when("the standby is told that something changed")]
async fn standby_is_told(world: &mut DaliWorld) {
    let port = port_of(world, STANDBY);
    let told = DaliWorld::send_http_request_raw(port, "POST", "/api/v1/redundancy/config-changed", None, "application/json");
    assert_eq!(told.status, 204);
}

// RED-076 RED-077
#[given(regex = r"^the clock of the standby reads (\d+) minutes past midnight$")]
async fn clock_reads(world: &mut DaliWorld, minutes: u64) {
    send_ok(port_of(world, STANDBY), "PUT", "/api/v1/time", &scenario_clock(minutes));
}

// RED-078 RED-082 RED-084 RED-085 RED-086
#[when(regex = r#"^I name button (\d+) "([^"]+)" and wait until it is saved$"#)]
async fn name_is_saved(world: &mut DaliWorld, address: u8, name: String) {
    let stored = || told(world.server_port(), SLICES, "");
    let before = stored();
    let path = format!("/api/v1/adapters/0/input-devices/{address}");
    send_ok(world.server_port(), "PATCH", &path, &json!({ "name": name }));
    assert!(try_wait_until(|| stored() != before, COPY_DEADLINE), "the name never reached the flash");
}

// RED-082
#[when("a blank board takes the place of this controller and is told to stay passive in the pair")]
async fn blank_board(world: &mut DaliWorld) {
    start_blank(world);
    send_ok(world.server_port(), "PATCH", "/api/v1/settings/dali", &json!({ "application_active": false }));
    name_the_standby_to_it(world);
}

// RED-095
#[when("a blank board takes the place of this controller and leads at once")]
async fn blank_board_leads(world: &mut DaliWorld) {
    start_blank(world);
    name_the_standby_to_it(world);
}

// RED-096
#[when("I save a backup of this controller")]
async fn backup_is_saved(world: &mut DaliWorld) {
    let rows = told(world.server_port(), SLICES, "").expect("the list of slices");
    let written = rows.as_array().into_iter().flatten().filter(|row| !row["bytes"].is_null());
    let names = written.filter_map(|row| row["name"].as_str());
    world.kept_slices = names.map(|name| (name.to_owned(), stored_slice(world, name))).collect();
}

// RED-096
#[when("a board restored from that backup takes the place of this controller")]
async fn restored_board(world: &mut DaliWorld) {
    start_blank(world);
    for (name, bytes) in std::mem::take(&mut world.kept_slices) {
        let path = format!("{SLICES}/{}", name.replace('/', "%2F"));
        world.send_http_request("PUT", &path, Some(&bytes), "application/octet-stream");
        assert_eq!(world.last_response().map(|response| response.status), Some(202), "{name}");
        wait_for_operation_status_within(world, "succeeded", OPERATION_BUDGET);
    }
    name_the_standby_to_it(world);
}

fn start_blank(world: &mut DaliWorld) {
    world.turn_back();
    own_line(world).join_again(FIRST_SEAT);
    world.start_on_a_blank_board();
}

fn name_the_standby_to_it(world: &DaliWorld) {
    let peer = format!("http://127.0.0.1:{}", port_of(world, STANDBY));
    let pair = json!({ "enabled": true, "role": "primary", "peer_url": peer });
    send_ok(world.server_port(), "PATCH", REDUNDANCY_SETTINGS, &pair);
}

// RED-086
#[when("this controller learns the address of the standby again")]
async fn learns_the_address(world: &mut DaliWorld) {
    let peer = format!("http://127.0.0.1:{}", port_of(world, STANDBY));
    send_ok(port_of(world, THIS), "PATCH", REDUNDANCY_SETTINGS, &json!({ "peer_url": peer }));
}

// RED-084 RED-085 RED-086 RED-074 RED-078 RED-087 RED-088 RED-089 RED-091 RED-092 RED-093 RED-094 RED-095 RED-096
#[then(regex = r#"^the standby should eventually report "([a-z_/0-9]+)" as (\S+) of its replication$"#)]
async fn reports_of_replication(world: &mut DaliWorld, at: String, wanted: String) {
    let wanted: Value = serde_json::from_str(&wanted).expect("a JSON value");
    let port = port_of(world, STANDBY);
    let held = || told(port, REDUNDANCY, &format!("/replication/{at}"));
    let reached = try_wait_until(|| held().as_ref() == Some(&wanted), COPY_DEADLINE);
    assert!(reached, "{at} is {:?}, not {wanted}", told(port, REDUNDANCY, "/replication"));
}

// RED-090
#[when(regex = r"^the standby takes the bus between the event of key (\d) of button (\d+) and the question that follows$")]
async fn takes_the_bus_after_the_event(world: &mut DaliWorld, key: u8, address: u8) {
    set_the_keys(world, address, 1 << (key - 1));
    pass(world, 200 * MILLISECOND);
    let mut line = own_line(world);
    let (index, now) = (line.rig.at(address), line.rig.bus.now);
    line.rig.bus.buttons[index].set_keys(0, now);
    line.run_until_a_button_speaks();
    send_ok(port_of(world, STANDBY), "PATCH", "/api/v1/settings/dali", &json!({ "application_active": true }));
}
