use std::time::{Duration, Instant};

use cucumber::{then, when};
use dali2rust_cluster_runtime::frame::{
    decode, BirthMark, ChannelPart, DatagramBuffer, Frame, GroupMap, Header, Hello, InfoElement, InfoPageWriter, LocalName,
    PartFlags, Record, RecordRef, ScenePart,
};
use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;
use dali2rust_test_support::{remains_false_for, try_wait_until, wait_until};
use serde::Deserialize;

use crate::steps::cluster_second_steps::second_address;
use crate::steps::cluster_steps::{hardware_address, rig};
use crate::steps::polling::fetch_json;
use crate::DaliWorld;

const INFO_TIMEOUT: Duration = Duration::from_secs(4);
const JUDGED_TIMEOUT: Duration = Duration::from_secs(20);
const ANNOUNCE_GAP: Duration = Duration::from_millis(400);
const FIRST_REVISION: u32 = 1;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ElementSpec {
    channel: Option<u8>,
    scene: Option<u8>,
    channel_part: Option<[u8; 2]>,
    scene_part: Option<[u8; 2]>,
    group_map: Option<u8>,
    group_name: Option<[u8; 2]>,
    scene_name: Option<[u8; 2]>,
    channel_tombstone: Option<u8>,
    scene_select_homes: Option<u8>,
    record: Option<u8>,
    #[serde(default)]
    mark: [u32; 2],
    #[serde(default)]
    name: String,
    #[serde(default)]
    send: bool,
    #[serde(default)]
    accept: bool,
    #[serde(default)]
    lamps: u64,
    #[serde(default)]
    taken: bool,
    revision: Option<u32>,
}

impl ElementSpec {
    fn reference(&self, number: u8) -> RecordRef {
        let [generation, nonce] = self.mark;
        RecordRef { number, mark: BirthMark { generation, nonce } }
    }

    fn record(&self, number: u8) -> Record<'_> {
        Record { id: self.reference(number), name: &self.name, revision: self.revision.unwrap_or(FIRST_REVISION) }
    }

    fn named(&self) -> RecordRef {
        self.reference(self.record.expect("a part names its record"))
    }

    fn flags(&self) -> PartFlags {
        PartFlags { send: self.send, accept: self.accept }
    }

    fn element(&self) -> InfoElement<'_> {
        let name = |[adapter, number]: [u8; 2]| LocalName { adapter, number, name: &self.name };
        if let Some(number) = self.channel {
            return InfoElement::ChannelRecord(self.record(number));
        }
        if let Some(number) = self.scene {
            return InfoElement::SceneRecord(self.record(number));
        }
        if let Some(key) = self.channel_part {
            return InfoElement::ChannelPart(self.channel_part(key));
        }
        if let Some([adapter, node_scene]) = self.scene_part {
            let (scene, flags) = (self.named(), self.flags());
            return InfoElement::ScenePart(ScenePart { adapter, scene, node_scene, flags, revision: 1 });
        }
        if let Some(key) = self.group_name {
            return InfoElement::GroupName(name(key));
        }
        if let Some(key) = self.scene_name {
            return InfoElement::SceneName(name(key));
        }
        if let Some(number) = self.channel_tombstone {
            return InfoElement::ChannelTombstone(self.reference(number));
        }
        if let Some(homes) = self.scene_select_homes {
            return InfoElement::SceneSelectHomes(homes);
        }
        let adapter = self.group_map.expect("an element names its kind");
        InfoElement::GroupMap(GroupMap { adapter, occupied: 1 })
    }

    fn channel_part(&self, [adapter, group]: [u8; 2]) -> ChannelPart {
        ChannelPart {
            adapter,
            channel: self.named(),
            group,
            taken: self.taken,
            flags: self.flags(),
            revision: 1,
            desired_lamps: self.lamps,
            written_lamps: 0,
        }
    }
}

fn parse_elements(json: &str) -> Vec<ElementSpec> {
    serde_json::from_str(json).expect("a JSON array of info elements")
}

fn page_datagram(header: &Header, (set, page, last): (u32, u8, bool), specs: &[ElementSpec]) -> Vec<u8> {
    let mut buffer: Box<DatagramBuffer> = Box::new([0; MAX_CLUSTER_DATAGRAM_BYTES]);
    let mut writer = InfoPageWriter::start(&mut buffer, header, set, page).expect("the page opens");
    for spec in specs {
        writer.push(&spec.element()).expect("the element fits the page");
    }
    let len = writer.finish(last);
    buffer.get(..len).expect("the encoded length").to_vec()
}

// CLU-057 CLU-058 CLU-059 CLU-060 CLU-061 CLU-062 CLU-063 CLU-064 CLU-068 CLU-071 CLU-072 CLU-073 CLU-074 CLU-075 CLU-083 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-146 CLU-147 CLU-209 CLU-300 CLU-305 CLU-355 CLU-364 CLU-309 CLU-310 CLU-398 CLU-400 CLU-401 CLU-402 CLU-403 CLU-404 CLU-405 CLU-406 CLU-407 CLU-408 CLU-409 CLU-410 CLU-411 CLU-412 CLU-413 KEYPAD-136 RULE-118 RULE-119 CLU-443 ROOM-055
#[when(regex = r#"^the board "([0-9a-f:]{17})" sends info page (\d+) of set (\d+) as (the last page|a page before the last) with (\[.*\])$"#)]
async fn board_sends_page(world: &mut DaliWorld, mac: String, page: u8, set: u32, last: String, json: String) {
    let specs = parse_elements(&json);
    let place = (set, page, last == "the last page");
    rig(world).speaker(hardware_address(&mac)).speak(|header| page_datagram(header, place, &specs));
}

// CLU-068 CLU-070
#[when(regex = r#"^the board "([0-9a-f:]{17})" says hello$"#)]
async fn board_says_hello(world: &mut DaliWorld, mac: String) {
    let rig = rig(world);
    let mut buffer: Box<DatagramBuffer> = Box::new([0; MAX_CLUSTER_DATAGRAM_BYTES]);
    rig.speaker(hardware_address(&mac)).say(&mut buffer, &Frame::Hello(Hello { ha_face: false }));
}

fn carries(datagram: &[u8], mac: [u8; 6], wanted: &ElementSpec) -> bool {
    decode(datagram).is_ok_and(|decoded| decoded.header.sender_mac == mac) && carries_element(datagram, wanted)
}

fn carries_element(datagram: &[u8], wanted: &ElementSpec) -> bool {
    let Ok(decoded) = decode(datagram) else {
        return false;
    };
    let Frame::ChannelSceneInfo(page) = decoded.frame else {
        return false;
    };
    page.elements().any(|element| same_entry(&element, &wanted.element()))
}

fn same_entry(sent: &InfoElement<'_>, wanted: &InfoElement<'_>) -> bool {
    match (sent, wanted) {
        (InfoElement::ChannelRecord(sent), InfoElement::ChannelRecord(wanted))
        | (InfoElement::SceneRecord(sent), InfoElement::SceneRecord(wanted)) => {
            (sent.id.number, sent.name) == (wanted.id.number, wanted.name)
        }
        (InfoElement::ChannelPart(sent), InfoElement::ChannelPart(wanted)) => {
            let key = |part: &ChannelPart| (part.adapter, part.group, part.channel.number, part.flags);
            key(sent) == key(wanted)
        }
        (InfoElement::ScenePart(sent), InfoElement::ScenePart(wanted)) => {
            let key = |part: &ScenePart| (part.adapter, part.node_scene, part.scene.number, part.flags);
            key(sent) == key(wanted)
        }
        (InfoElement::SceneSelectHomes(sent), InfoElement::SceneSelectHomes(wanted)) => sent == wanted,
        _ => false,
    }
}

fn is_info_page(datagram: &[u8]) -> bool {
    decode(datagram).is_ok_and(|decoded| matches!(decoded.frame, Frame::ChannelSceneInfo(_)))
}

// CLU-065 CLU-066 CLU-068 CLU-070 CLU-401 CLU-402 CLU-403 CLU-404 CLU-405 CLU-406 CLU-407 CLU-408 CLU-409 CLU-410 CLU-412 CLU-413
#[then(regex = r#"^the cluster hub should carry an info page from this controller with (\{.*\}) within (\d+) ms$"#)]
async fn hub_carries_info(world: &mut DaliWorld, json: String, window_ms: u64) {
    let wanted: ElementSpec = serde_json::from_str(&json).expect("a JSON info element");
    let rig = rig(world);
    let mac = rig.mac();
    let deadline = Instant::now() + Duration::from_millis(window_ms);
    let found = std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now())))
        .any(|sent| carries(&sent.bytes, mac, &wanted));
    assert!(found, "no info page from this controller carried {json} within {window_ms} ms");
}

// CLU-408 CLU-409
#[then(regex = r"^the cluster hub should carry an info set from this controller without a scene select's homes within (\d+) ms$")]
async fn hub_carries_set_without_homes(world: &mut DaliWorld, window_ms: u64) {
    let rig = rig(world);
    let mac = rig.mac();
    let deadline = Instant::now() + Duration::from_millis(window_ms);
    let found = std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now())))
        .any(|sent| closes_set_without_homes(&sent.bytes, mac));
    assert!(found, "no info set from this controller closed without a scene select's homes within {window_ms} ms");
}

fn closes_set_without_homes(datagram: &[u8], mac: [u8; 6]) -> bool {
    let Ok(decoded) = decode(datagram) else {
        return false;
    };
    let Frame::ChannelSceneInfo(page) = decoded.frame else {
        return false;
    };
    let homes = page.elements().any(|element| matches!(element, InfoElement::SceneSelectHomes(_)));
    decoded.header.sender_mac == mac && page.meta().last && !homes
}

// CLU-370
#[then(regex = r#"^the cluster hub should carry an info page from the second controller with (\{.*\}) within (\d+) ms$"#)]
async fn hub_carries_second_info(world: &mut DaliWorld, json: String, window_ms: u64) {
    let wanted: ElementSpec = serde_json::from_str(&json).expect("a JSON info element");
    let source = second_address(world);
    let hub = rig(world).hub();
    let deadline = Instant::now() + Duration::from_millis(window_ms);
    let found = std::iter::from_fn(|| hub.next_sent(deadline.saturating_duration_since(Instant::now())))
        .any(|sent| sent.source == source && carries_element(&sent.bytes, &wanted));
    assert!(found, "no info page from the second controller carried {json} within {window_ms} ms");
}

// CLU-068 CLU-069
#[then(regex = r"^the cluster hub should carry no info page from this controller within (\d+) ms$")]
async fn hub_carries_no_info(world: &mut DaliWorld, window_ms: u64) {
    let rig = rig(world);
    let deadline = Instant::now() + Duration::from_millis(window_ms);
    let pages = std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now())))
        .filter(|sent| is_info_page(&sent.bytes))
        .count();
    assert_eq!(pages, 0, "this controller sent {pages} info pages");
}

fn wait_cluster_info(world: &mut DaliWorld, node: u64, source: &str, field: &str, count: u64) {
    let client = world.ws_clients.last_mut().expect("an open WebSocket connection");
    let frame = client.wait_for(|frame| {
        let rows = frame["payload"]["nodes"].as_array().cloned().unwrap_or_default();
        frame["type"] == "ClusterInfo"
            && frame["channel"] == "cluster"
            && rows.iter().any(|row| row["node"] == node && row["source"] == source && row[field] == count)
    });
    assert!(frame.is_some(), "no ClusterInfo frame showed node {node} as {source} with {count} {field}");
}

// CLU-073
#[then(regex = r#"^the WebSocket client should receive a cluster info frame showing node (\d) as "([a-z]+)" with (\d+) channels?$"#)]
async fn ws_cluster_info(world: &mut DaliWorld, node: u64, source: String, channels: u64) {
    wait_cluster_info(world, node, &source, "channels", channels);
}

// CLU-260
#[then(regex = r#"^the WebSocket client should receive a cluster info frame showing node (\d) as "([a-z]+)" with (\d+) channel parts?$"#)]
async fn ws_cluster_info_parts(world: &mut DaliWorld, node: u64, source: String, parts: u64) {
    wait_cluster_info(world, node, &source, "channel_parts", parts);
}

// CLU-074 CLU-075 CLU-204 CLU-361 CLU-390
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually be absent$"#)]
async fn json_pointer_eventually_absent(world: &mut DaliWorld, pointer: String, path: String) {
    let port = world.server_port();
    let read = || fetch_json(port, &path).map(|json| json.pointer(&pointer).cloned());
    wait_until(|| matches!(read(), Some(None)), INFO_TIMEOUT);
    let found = read();
    assert!(matches!(found, Some(None)), "{path}{pointer} is still there: {found:?}");
}

fn pointer_text(port: u16, path: &str, pointer: &str) -> Option<String> {
    let value = fetch_json(port, path)?.pointer(pointer).cloned()?;
    Some(value.as_str().map_or_else(|| value.to_string(), str::to_owned))
}

// CLU-072 CLU-144 CLU-355
#[when(regex = r#"^the board "([0-9a-f:]{17})" announces one-page sets from (\d+) with (\[.*\]) until the JSON pointer "([^"]*)" at "([^"]+)" is "([^"]*)"$"#)]
async fn board_announces_until(
    world: &mut DaliWorld,
    mac: String,
    first: u32,
    json: String,
    pointer: String,
    path: String,
    expected: String,
) {
    let port = world.server_port();
    let reached = announce_until(world, (&mac, first, &json), || {
        pointer_text(port, &path, &pointer).as_deref() == Some(expected.as_str())
    });
    assert!(reached, "{path}{pointer} never became {expected:?}: {:?}", pointer_text(port, &path, &pointer));
}

pub(crate) fn announce_until(world: &DaliWorld, (mac, first, json): (&str, u32, &str), mut done: impl FnMut() -> bool) -> bool {
    let specs = parse_elements(json);
    let speaker = hardware_address(mac);
    let rig = world.cluster.as_ref().expect("the controller runs on a cluster hub");
    let mut set = first;
    try_wait_until(
        || {
            rig.speaker(speaker).speak(|header| page_datagram(header, (set, 0, true), &specs));
            set = set.wrapping_add(1);
            try_wait_until(&mut done, ANNOUNCE_GAP)
        },
        JUDGED_TIMEOUT,
    )
}

// CLU-140 CLU-142 CLU-144 CLU-146 CLU-147 CLU-247 CLU-302 CLU-355 CLU-391 CLU-392 RULE-117 ROOM-236 ROOM-297
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should stay "([^"]*)" for (\d+) ms$"#)]
async fn json_pointer_stays(world: &mut DaliWorld, pointer: String, path: String, expected: String, window_ms: u64) {
    let port = world.server_port();
    let moved = || pointer_text(port, &path, &pointer).as_deref() != Some(expected.as_str());
    assert!(remains_false_for(moved, Duration::from_millis(window_ms)), "{path}{pointer}: {:?}", pointer_text(port, &path, &pointer));
}
