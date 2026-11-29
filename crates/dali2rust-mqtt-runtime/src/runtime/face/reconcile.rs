use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use dali2rust_api::ha::face::{FaceDevice, FaceTopics};
use dali2rust_api::http::cluster_info_state::{ClusterInfoSource, ClusterView};
use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_domain::registry::{ClusterIdentity, CLUSTER_INPUT_DEVICES, CLUSTER_NODE_COUNT};
use dali2rust_platform::mqtt::{MqttClient, MqttError, MqttQos};

use crate::runtime::face::bucket::PublishBucket;
use crate::runtime::ha_out::HaOut;
use crate::runtime::session::{announce_online, PAYLOAD_ONLINE};
use crate::runtime::worker::WORKER_STACK;

mod channels;
pub(crate) use channels::scenes_by_number;
mod inputs;
use inputs::FaceInputs;
pub(in crate::runtime) use inputs::FaceInputEvent;
mod lamps;
use lamps::node_bit;

pub const FACE_FIRST_PASS_HOLD_MS: u32 = 3_000;

pub const FACE_READS_PER_TURN: u32 = 16;

pub const FACE_RECHECK_MS: u32 = 1_000;

const NODES: usize = CLUSTER_NODE_COUNT as usize;

pub(crate) const fn elapsed_ms(now_ms: u32, since_ms: u32) -> u32 {
    now_ms.wrapping_sub(since_ms)
}

fn digest(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NodeMark {
    source: Option<ClusterInfoSource>,
    info_set: Option<u32>,
    state_set: Option<u32>,
    lamps: u8,
}

impl NodeMark {
    const fn whole(&self) -> bool {
        match self.source {
            Some(ClusterInfoSource::Own) => true,
            Some(ClusterInfoSource::Cached) => self.info_set.is_some(),
            Some(ClusterInfoSource::Stale | ClusterInfoSource::Copy) | None => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LampMark {
    adapter: u8,
    owner: u64,
    config: u64,
    state: Option<u64>,
    available: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChannelMark {
    topic: String,
    config: u64,
    state: u64,
}

pub(crate) struct FaceSync {
    pub(crate) topics: FaceTopics,
    identity: ClusterIdentity,
    bucket: PublishBucket,
    began_ms: u32,
    checked_ms: Option<u32>,
    wake: bool,
    pub(crate) echo_online: bool,
    nodes: [NodeMark; NODES],
    nodes_due: u8,
    nodes_shown: [Option<bool>; NODES],
    records: [Option<(ClusterInfoSource, Option<u32>)>; NODES],
    owners: [Option<String>; NODES],
    former_owners: [Option<String>; NODES],
    lamps_due: [u64; NODES],
    ghosts_due: [u64; NODES],
    ghosts_swept: u8,
    lamps_shown: [u64; NODES],
    lamps: HashMap<(u8, u8), LampMark>,
    channels_due: u128,
    channels: HashMap<u8, ChannelMark>,
    scenes_due: bool,
    scenes: Option<u64>,
    inputs: Box<FaceInputs>,
}

impl FaceSync {
    pub(crate) fn new(topics: FaceTopics, identity: ClusterIdentity, shares_own_inputs: bool, now_ms: u32) -> Box<Self> {
        Box::new(Self {
            topics,
            identity,
            bucket: PublishBucket::full(now_ms),
            began_ms: now_ms,
            checked_ms: None,
            wake: true,
            echo_online: false,
            nodes: [NodeMark::default(); NODES],
            nodes_due: u8::MAX,
            nodes_shown: [None; NODES],
            records: [None; NODES],
            owners: [const { None }; NODES],
            former_owners: [const { None }; NODES],
            lamps_due: [0; NODES],
            ghosts_due: [0; NODES],
            ghosts_swept: 0,
            lamps_shown: [0; NODES],
            lamps: HashMap::new(),
            channels_due: 0,
            channels: HashMap::new(),
            scenes_due: true,
            scenes: None,
            inputs: FaceInputs::new(shares_own_inputs),
        })
    }

    pub(crate) fn retired_topics(&self) -> Vec<String> {
        let channels = self.channels.values().map(|mark| mark.topic.clone());
        channels.chain(self.scenes.map(|_| self.topics.scene_select_discovery_topic())).collect()
    }

    fn device(&self) -> FaceDevice<'_> {
        FaceDevice { cluster_id: &self.topics.cluster_id, name: &self.identity.name }
    }

    fn held(&self, now_ms: u32) -> bool {
        elapsed_ms(now_ms, self.began_ms) < FACE_FIRST_PASS_HOLD_MS
    }

    pub(crate) fn note_own_lamp(&mut self, node: u8, lamp: u8) {
        if let Some(due) = self.lamps_due.get_mut(usize::from(node)) {
            *due |= 1_u64.checked_shl(u32::from(lamp)).unwrap_or(0);
        }
        self.wake = true;
    }

    #[inline(never)]
    fn recheck(&mut self, out: &HaOut<'_>, now_ms: u32) {
        let due = self.checked_ms.is_none_or(|at_ms| elapsed_ms(now_ms, at_ms) >= FACE_RECHECK_MS);
        if !(self.wake || due) {
            return;
        }
        self.wake = false;
        self.checked_ms = Some(now_ms);
        for node in 0..CLUSTER_NODE_COUNT {
            self.recheck_lamps(out, node);
            self.recheck_records(out, node);
            self.recheck_inputs(out, node);
        }
        if self.scenes_due || self.channels_due != 0 {
            self.channels_due |= channel_numbers(out) | self.shown_channels();
        }
    }

    fn recheck_lamps(&mut self, out: &HaOut<'_>, node: u8) {
        let lamps = out.ports.cluster.lamps.as_ref();
        let read = lamps.lamps_node(node);
        let mark = NodeMark {
            source: read.map(|dto| dto.source),
            info_set: read.and_then(|dto| dto.info_set),
            state_set: read.and_then(|dto| dto.state_set),
            lamps: read.map_or(0, |dto| dto.lamps),
        };
        let index = usize::from(node);
        if self.nodes[index] != mark {
            self.nodes[index] = mark;
            self.nodes_due |= node_bit(node);
            if mark.whole() && self.ghosts_swept & node_bit(node) == 0 {
                self.ghosts_swept |= node_bit(node);
                self.ghosts_due[index] = u64::MAX;
            }
            self.lamps_due[index] |= lamps.lamp_ids(node) | self.lamps_shown[index];
        }
    }

    fn recheck_records(&mut self, out: &HaOut<'_>, node: u8) {
        let read = out.ports.cluster.info.node_info(node).map(|info| (info.source, info.set));
        let index = usize::from(node);
        if self.records[index] != read {
            self.records[index] = read;
            self.channels_due = u128::MAX;
            self.scenes_due = true;
        }
    }

    pub(crate) fn note_channels_moved(&mut self) {
        self.channels_due = u128::MAX;
        self.wake = true;
    }

    fn shown_channels(&self) -> u128 {
        self.channels.keys().fold(0, |mask, number| mask | 1_u128.checked_shl(u32::from(*number)).unwrap_or(0))
    }

    fn echo(&mut self, out: &mut HaOut<'_>) {
        if !self.echo_online || !self.bucket.holds(1) {
            return;
        }
        self.bucket.spend();
        self.echo_online = !out.publish(&self.topics.availability_topic(), PAYLOAD_ONLINE, true);
    }

    fn run(&mut self, out: &mut HaOut<'_>) {
        let mut reads = FACE_READS_PER_TURN;
        self.sync_nodes(out);
        self.sync_lamps(out, &mut reads);
        if reads > 0 && self.lamps_due.iter().all(|due| *due == 0) {
            self.sync_records(out, &mut reads);
        }
        if self.lamps_due.iter().all(|due| *due == 0) && self.channels_due == 0 && !self.scenes_due {
            self.sync_ghosts(out);
            self.sync_inputs(out, &mut reads);
        }
    }

    #[inline(never)]
    fn sync_records(&mut self, out: &mut HaOut<'_>, reads: &mut u32) {
        let view = ClusterView::read(out.ports.cluster.info.as_ref());
        self.sync_channels(out, &view, reads);
        if self.channels_due == 0 && self.scenes_due && *reads > 0 {
            *reads -= 1;
            self.sync_scenes(out, &view);
        }
    }
}

fn channel_numbers(out: &HaOut<'_>) -> u128 {
    let view = ClusterView::read(out.ports.cluster.info.as_ref());
    let numbers = view.records(ClusterRecordKind::Channel).map(|record| record.number);
    numbers.fold(0, |mask, number| mask | 1_u128.checked_shl(u32::from(number)).unwrap_or(0))
}

#[inline(never)]
pub(in crate::runtime) fn advance_face(out: &mut HaOut<'_>, now_ms: u32) {
    let Some(mut sync) = out.session.face.take() else {
        return;
    };
    sync.bucket.refill(now_ms);
    sync.echo(out);
    if !sync.held(now_ms) {
        sync.recheck(out, now_ms);
        sync.run(out);
    }
    out.session.face = Some(sync);
    WORKER_STACK.note("face");
}

pub(in crate::runtime) fn wake_face(out: &mut HaOut<'_>) {
    if let Some(sync) = out.session.face.as_mut() {
        sync.note_channels_moved();
    }
}

pub(in crate::runtime) fn note_face_event(out: &mut HaOut<'_>, lamps: impl IntoIterator<Item = u8>) {
    let own = out.ports.cluster.lamps.own_node();
    let Some(sync) = out.session.face.as_mut() else {
        return;
    };
    sync.note_channels_moved();
    for lamp in lamps {
        sync.note_own_lamp(own, lamp);
    }
}

pub(in crate::runtime) fn note_face_inputs(out: &mut HaOut<'_>) {
    let own = out.ports.cluster.lamps.own_node();
    if let Some(sync) = out.session.face.as_mut() {
        sync.inputs.renew(own);
        sync.wake = true;
    }
}

#[inline(never)]
pub(in crate::runtime) fn publish_face_input(out: &mut HaOut<'_>, event: FaceInputEvent) {
    let Some(mut sync) = out.session.face.take() else {
        return;
    };
    sync.publish_input_event(out, event);
    out.session.face = Some(sync);
    WORKER_STACK.note("face-input-event");
}

pub(in crate::runtime) fn face_covers_own_input(out: &HaOut<'_>, adapter: u8, short_address: u8) -> bool {
    if !out.session.role.leaves_own_inputs_to_the_face() {
        return false;
    }
    let mut carried = out.ports.cluster.own_inputs.input_device_keys().iter().take(CLUSTER_INPUT_DEVICES);
    carried.any(|key| key == (adapter, short_address))
}

pub(in crate::runtime) fn announce_face(client: &mut dyn MqttClient, face: Option<&FaceSync>) -> Result<Vec<(String, u32)>, MqttError> {
    let Some(face) = face else {
        return Ok(Vec::new());
    };
    announce_online(client, &face.topics.availability_topic())?;
    let subscribe = |filter: String| client.subscribe(&filter, MqttQos::AtLeastOnce).map(|message_id| (filter, message_id));
    face.topics.command_subscriptions().into_iter().map(subscribe).collect()
}
