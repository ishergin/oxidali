use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_platform::http_fetch::FetchError;
use dali2rust_test_support::{remains_false_for, try_wait_until, SeenRequest};
use serde_json::Value;

use crate::steps::cluster_info_steps::announce_until;
use crate::steps::cluster_steps::rig;
use crate::steps::last_json;
use crate::steps::polling::fetch_json;
use crate::DaliWorld;

const ACCEPTED: u16 = 202;
const RELAY_TYPE: &str = "cluster_relay";
const OUTCOME_TIMEOUT: Duration = Duration::from_secs(10);
const ABSENT: &str = "absent";

fn relay_operation(world: &mut DaliWorld) -> String {
    rig(world).relay_operation.clone().expect("a relay was accepted earlier in the scenario")
}

fn operation(world: &mut DaliWorld) -> Option<Value> {
    let path = format!("/api/v1/operations/{}", relay_operation(world));
    fetch_json(world.server_port(), &path)
}

fn status_and_outcome(view: Option<&Value>) -> (Option<String>, Option<String>) {
    let text = |pointer: &str| view.and_then(|view| view.pointer(pointer)).and_then(Value::as_str).map(str::to_owned);
    (text("/status"), text("/result/outcome"))
}

fn is(view: Option<&Value>, status: &str, outcome: &str) -> bool {
    status_and_outcome(view) == (Some(status.to_owned()), Some(outcome.to_owned()))
}

fn seen(world: &mut DaliWorld) -> Vec<SeenRequest> {
    rig(world).neighbour_rest.seen()
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("JSON")
}

// CLU-263 CLU-264 CLU-265 CLU-266 CLU-267 CLU-268 CLU-269 CLU-270 CLU-271 CLU-272 CLU-273 CLU-275 CLU-276 CLU-326 CLU-327 CLU-354 CLU-363 CLU-394 CLU-398
#[then(regex = r"^the response should accept a relay to node (\d)$")]
async fn accepts_a_relay(world: &mut DaliWorld, node: u64) {
    let status = world.last_response().map(|response| response.status);
    let answer = last_json(world);
    assert_eq!(status, Some(ACCEPTED), "{answer}");
    assert_eq!((answer["type"].as_str(), answer["node"].as_u64()), (Some(RELAY_TYPE), Some(node)), "{answer}");
    let id = answer["operation_id"].as_str().expect("an operation id").to_owned();
    rig(world).relay_operation = Some(id);
}

// CLU-271 CLU-275
#[then("the response should name the relayed operation")]
async fn names_the_relayed_operation(world: &mut DaliWorld) {
    let answer = last_json(world);
    assert_eq!(answer["operation_id"].as_str(), Some(relay_operation(world).as_str()), "{answer}");
}

// CLU-263 CLU-264 CLU-266 CLU-267 CLU-268 CLU-270 CLU-271 CLU-272 CLU-273 CLU-276 CLU-326 CLU-327 CLU-354 CLU-363
#[then(regex = r#"^the relayed operation should eventually be "([a-z_]+)" with outcome "([a-z_]+)"$"#)]
async fn relayed_operation_ends(world: &mut DaliWorld, status: String, outcome: String) {
    let ended = try_wait_until(|| is(operation(world).as_ref(), &status, &outcome), OUTCOME_TIMEOUT);
    assert!(ended, "{:?}", operation(world));
}

// CLU-266 CLU-267
#[then(regex = r#"^the relayed operation should stay "([a-z_]+)" with outcome "([a-z_]+)" for (\d+) ms$"#)]
async fn relayed_operation_stays(world: &mut DaliWorld, status: String, outcome: String, window_ms: u64) {
    let moved = || !is(operation(world).as_ref(), &status, &outcome);
    assert!(remains_false_for(moved, Duration::from_millis(window_ms)), "{:?}", operation(world));
}

// CLU-264 CLU-273 CLU-354
#[then(regex = r#"^the relayed operation's JSON pointer "([^"]*)" should be (.+)$"#)]
async fn relayed_operation_pointer(world: &mut DaliWorld, pointer: String, expected: String) {
    let view = operation(world).expect("the relayed operation");
    let held = view.pointer(&pointer);
    if expected == ABSENT {
        assert_eq!(held, None, "{view}");
    } else {
        assert_eq!(held, Some(&json(&expected)), "{view}");
    }
}

// CLU-264 CLU-263 CLU-270 CLU-271 CLU-272 CLU-276 CLU-326 CLU-327 CLU-354 CLU-363 CLU-394 CLU-398
#[given(regex = r"^the neighbours' REST answers the next request with status (\d+) and (\{.*\})$")]
async fn neighbour_answers_with(world: &mut DaliWorld, status: u16, body: String) {
    rig(world).neighbour_rest.answer_with(status, &body);
}

// CLU-273
#[given("the neighbours' REST has no free socket for the next request")]
async fn neighbour_has_no_socket(world: &mut DaliWorld) {
    rig(world).neighbour_rest.answer(Err(FetchError::NoSocket));
}

// CLU-269 CLU-271 CLU-275
#[given("the neighbours' REST holds every request")]
async fn neighbour_holds(world: &mut DaliWorld) {
    rig(world).neighbour_rest.hold();
}

// CLU-269 CLU-271 CLU-275
#[when("the neighbours' REST answers what it holds")]
async fn neighbour_releases(world: &mut DaliWorld) {
    rig(world).neighbour_rest.release();
}

// CLU-263 CLU-265 CLU-269 CLU-270 CLU-271 CLU-275 CLU-276
#[then(regex = r"^the neighbours' REST should eventually have seen (\d+) requests?$")]
async fn neighbour_saw_eventually(world: &mut DaliWorld, count: usize) {
    let reached = try_wait_until(|| seen(world).len() == count, OUTCOME_TIMEOUT);
    assert!(reached, "{:?}", seen(world));
}

// CLU-265 CLU-270 CLU-271 CLU-268 CLU-274 CLU-275 CLU-394 CLU-398
#[then(regex = r"^the neighbours' REST should have seen (\d+) requests? for (\d+) ms$")]
async fn neighbour_saw_for(world: &mut DaliWorld, count: usize, window_ms: u64) {
    let moved = || seen(world).len() != count;
    assert!(remains_false_for(moved, Duration::from_millis(window_ms)), "{:?}", seen(world));
}

// CLU-263 CLU-272 CLU-326
#[then(regex = r#"^the neighbours' REST should have seen a "([A-Z]+)" to "([^"]+)" at "([^"]+)" with (\{.*\})$"#)]
async fn neighbour_saw_request(world: &mut DaliWorld, method: String, path: String, base: String, body: String) {
    let wanted = json(&body);
    let requests = seen(world);
    let matches = |request: &SeenRequest| {
        (request.method.as_str(), request.path.as_str(), request.base.as_str()) == (&method, &path, &base)
            && serde_json::from_str::<Value>(&request.body).is_ok_and(|sent| sent == wanted)
    };
    assert!(requests.iter().any(matches), "{requests:?}");
}

// CLU-266 CLU-267 CLU-326 CLU-327 CLU-354 CLU-363
#[when(regex = r#"^the board "([0-9a-f:]{17})" announces one-page sets from (\d+) with (\[.*\]) until the relayed operation is "([a-z_]+)"$"#)]
async fn board_announces_until_relay_ends(world: &mut DaliWorld, mac: String, first: u32, elements: String, status: String) {
    let id = relay_operation(world);
    let port = world.server_port();
    let ended = || {
        let view = fetch_json(port, &format!("/api/v1/operations/{id}"));
        view.as_ref().and_then(|view| view["status"].as_str()) == Some(status.as_str())
    };
    let reached = announce_until(world, (&mac, first, &elements), ended);
    assert!(reached, "{id} never became {status:?}: {:?}", fetch_json(port, &format!("/api/v1/operations/{id}")));
}

// CLU-269
#[when(regex = r"^I PUT JSON (.+?) to the channel parts of node (\d) for groups (\d+) to (\d+)$")]
async fn put_to_groups(world: &mut DaliWorld, body: String, node: u8, first: u8, last: u8) {
    for group in first..=last {
        let path = format!("/api/v1/cluster/nodes/{node}/channel-parts/0/{group}");
        world.send_http_request("PUT", &path, Some(body.as_bytes()), "application/json");
        let status = world.last_response().map(|response| response.status);
        assert_eq!(status, Some(ACCEPTED), "{path}: {}", last_json(world));
    }
}

// CLU-270
#[then(regex = r#"^the neighbours' REST should have seen a "([A-Z]+)" to "([^"]+)" with (\{.*\}) and the accepted nonce$"#)]
async fn neighbour_saw_the_nonce(world: &mut DaliWorld, method: String, path: String, body: String) {
    let mut wanted = json(&body);
    wanted["nonce"] = last_json(world)["nonce"].clone();
    assert!(wanted["nonce"].is_u64(), "the response names no nonce: {}", last_json(world));
    let requests = seen(world);
    let matches = |request: &SeenRequest| {
        (request.method.as_str(), request.path.as_str()) == (&method, &path)
            && serde_json::from_str::<Value>(&request.body).is_ok_and(|sent| sent == wanted)
    };
    assert!(requests.iter().any(matches), "{requests:?}");
}
