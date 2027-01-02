use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_test_support::try_wait_until;
use serde_json::{json, Value};

use super::button_controller_steps::{hold_a_key, lit_on};
use super::button_steps::{numbers, ButtonRig};
use super::other_controller_steps::{join_one_cluster, start_the_neighbour, told, CLUSTER, NEIGHBOUR};
use crate::DaliWorld;

const FOLLOWS_WITHIN: Duration = Duration::from_secs(20);

// CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 CLU-447
#[given(regex = r#"^a neighbour board "([0-9a-f:]{17})" at "([0-9.]+)" with a lit button at address (\d+) runs on the cluster hub$"#)]
async fn a_neighbour_with_a_button(world: &mut DaliWorld, mac: String, address: String, button: u8) {
    start_the_neighbour(world, (&mac, &address), ButtonRig::with_a_lit_button_at(button));
}

// CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 CLU-447
#[when("this controller and the neighbour are nodes 0 and 1 of one cluster")]
async fn one_cluster(world: &mut DaliWorld) {
    join_one_cluster(world);
}

// CLU-433 CLU-434 CLU-435 CLU-438
#[when(regex = r"^a person holds key (\d) of button (\d+) of the neighbour for (\d+) ms$")]
async fn person_holds_there(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    let neighbour = &world.others[NEIGHBOUR];
    hold_a_key(|| neighbour.line(), (key, address), duration);
}

// CLU-433 CLU-434 CLU-435 CLU-437 CLU-438 CLU-447
#[then(regex = r#"^the lit indicators of button (\d+) of the neighbour are eventually "([^"]*)"$"#)]
async fn lit_there(world: &mut DaliWorld, address: u8, expected: String) {
    let (neighbour, expected) = (&world.others[NEIGHBOUR], numbers(&expected));
    let lit = || lit_on(&neighbour.line().rig, address);
    assert!(try_wait_until(|| lit() == expected, FOLLOWS_WITHIN), "lit are {:?}, not {expected:?}", lit());
}

fn live_record(world: &DaliWorld, channel: u8) -> Value {
    let birth_mark = told(world.server_port(), &format!("{CLUSTER}/channels/{channel}"), "/birth_mark");
    json!({ "number": channel, "birth_mark": birth_mark.expect("the channel lives") })
}

// CLU-433 CLU-436
#[when(regex = r"^I link channel (\d+) to group (\d+)$")]
async fn link_a_group(world: &mut DaliWorld, channel: u8, group: u8) {
    let body = json!({ "record": live_record(world, channel), "send": true, "accept": true });
    put(world, &format!("{CLUSTER}/channel-parts/0/{group}"), &body);
}

// CLU-433 CLU-436
#[when(regex = r"^I put virtual lamp (\d+) into channel (\d+)$")]
async fn put_a_lamp_in(world: &mut DaliWorld, lamp: u8, channel: u8) {
    let mut record = live_record(world, channel);
    record["virtual_lamps"] = json!([lamp]);
    put(world, &format!("{CLUSTER}/channel-lamps"), &json!({ "channels": [record] }));
}

fn put(world: &mut DaliWorld, path: &str, body: &Value) {
    world.send_http_request("PUT", path, Some(body.to_string().as_bytes()), "application/json");
}
