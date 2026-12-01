use cucumber::{given, when};
use dali2rust_domain::dali::net::address::DaliAddress;
use dali2rust_domain::dali::pres::command::DaliCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;

use serde_json::json;

use crate::steps::last_json;
use crate::DaliWorld;

const PRESENT: u8 = 0xFF;

fn presence_frame(address: DaliAddress) -> u16 {
    DaliCommand::Standard { address, command: StandardCommand::QueryControlGearPresent }.to_forward_frame().raw()
}

fn answer(world: &DaliWorld, address: DaliAddress, answers: bool) {
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.answer_frame(presence_frame(address), answers.then_some(PRESENT));
}

// CLU-320 CLU-321 CLU-323 CLU-324 CLU-328 CLU-329 CLU-393 CLU-399
#[given(regex = r"^gear in group (\d+) (answers|stays silent) to QUERY CONTROL GEAR PRESENT$")]
async fn given_group_presence(world: &mut DaliWorld, group: u8, answers: String) {
    answer(world, DaliAddress::Group(group), answers == "answers");
}

// CLU-320 CLU-321 CLU-323 CLU-324 CLU-328 CLU-329 CLU-393 CLU-399
#[given(regex = r"^the broadcast QUERY CONTROL GEAR PRESENT (is answered|stays silent)$")]
async fn given_broadcast_presence(world: &mut DaliWorld, answered: String) {
    answer(world, DaliAddress::Broadcast, answered == "is answered");
}

// CLU-324 CLU-328 CLU-329 CLU-362
#[given(regex = r"^adapter 0 group remove for short (\d+) group (\d+) is scripted$")]
async fn given_group_remove_scripted(world: &mut DaliWorld, short: u8, group: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    let address = DaliAddress::short(short).expect("short address");
    let remove = DaliCommand::Standard { address, command: StandardCommand::RemoveFromGroup { group } };
    let remove = remove.to_forward_frame().raw();
    mock.expect_forward_frame(remove);
    mock.expect_forward_frame(remove);
    for command in [StandardCommand::QueryGroups0To7, StandardCommand::QueryGroups8To15] {
        let query = DaliCommand::Standard { address, command }.to_forward_frame().raw();
        mock.expect_forward_frame_with_backward(query, Some(0));
    }
}

// CLU-328
#[when(regex = r#"^I PUT the lamps \[([\d, ]*)\] of the cluster record "([^"]+)" to "([^"]+)"$"#)]
async fn put_lamps_of_record(world: &mut DaliWorld, lamps: String, record: String, path: String) {
    world.send_http_request("GET", &record, None, "");
    let held = last_json(world);
    let lamps: Vec<u8> = lamps.split(',').filter_map(|lamp| lamp.trim().parse().ok()).collect();
    let channel = json!({ "number": held["number"], "birth_mark": held["birth_mark"], "virtual_lamps": lamps });
    let body = json!({ "channels": [channel] }).to_string();
    world.send_http_request("PUT", &path, Some(body.as_bytes()), "application/json");
}
