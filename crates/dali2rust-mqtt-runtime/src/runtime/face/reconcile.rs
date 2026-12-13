use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use dali2rust_views::ha::face::{FaceDevice, FaceTopics};
use dali2rust_views::http::cluster_info_state::{ClusterInfoSource, ClusterView};
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind, ClusterSceneSelectHomesCommand};
use dali2rust_domain::registry::{ClusterIdentity, CLUSTER_NODE_COUNT};
use dali2rust_platform::mqtt::{MqttClient, MqttQos};

use crate::runtime::bus_out::publish_command_unreported;
use crate::runtime::face::bucket::PublishBucket;
use crate::runtime::ha_out::HaOut;
use crate::runtime::session::{announce_online, PAYLOAD_ONLINE};
use crate::runtime::subscriptions::Subscriptions;
use crate::runtime::worker::{MqttWorkerPorts, WORKER_STACK};

mod channels;
mod homes;
use channels::node_bit;
use homes::HomesStatement;
pub(crate) use channels::scenes_by_number;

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

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChannelMark {
    topic: String,
    config: u64,
    state: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneMask {
    scene_homes: u8,
    inherited: [Option<Option<u32>>; NODES],
    doubt: bool,
    adopt_due: bool,
    adopting: u8,
}

impl SceneMask {
    const UNTAKEN: Self = Self { scene_homes: 0, inherited: [None; NODES], doubt: false, adopt_due: true, adopting: 0 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FaceMemory {
    tag: u32,
    mask: SceneMask,
}

pub(crate) struct FaceSync {
    pub(crate) topics: FaceTopics,
    identity: ClusterIdentity,
    bucket: PublishBucket,
    began_ms: u32,
    checked_ms: Option<u32>,
    wake: bool,
    pub(crate) echo_online: bool,
    online_said: bool,
    records: [Option<(ClusterInfoSource, Option<u32>)>; NODES],
    channels_due: u128,
    channel_cursor: u8,
    states_moved: bool,
    now_ms: u32,
    refused_ms: Option<u32>,
    channels: HashMap<u8, ChannelMark>,
    scenes_due: bool,
    scenes: Option<u64>,
    scene_state_owed: bool,
    mask: SceneMask,
    homes: HomesStatement,
    buried: HashMap<u8, ClusterBirthMark>,
}

impl FaceSync {
    pub(crate) fn new(topics: FaceTopics, identity: ClusterIdentity, now_ms: u32) -> Box<Self> {
        Box::new(Self {
            topics,
            identity,
            bucket: PublishBucket::full(now_ms),
            began_ms: now_ms,
            checked_ms: None,
            wake: true,
            echo_online: false,
            online_said: false,
            records: [None; NODES],
            channels_due: 0,
            channel_cursor: 0,
            states_moved: false,
            now_ms,
            refused_ms: None,
            channels: HashMap::new(),
            scenes_due: true,
            scenes: None,
            scene_state_owed: false,
            mask: SceneMask::UNTAKEN,
            homes: HomesStatement::default(),
            buried: HashMap::new(),
        })
    }

    pub(crate) fn memory(&self) -> FaceMemory {
        FaceMemory { tag: self.identity.tag, mask: self.mask }
    }

    pub(crate) fn following(mut self: Box<Self>, held: Option<FaceMemory>) -> Box<Self> {
        if let Some(held) = held.filter(|held| held.tag == self.identity.tag) {
            self.mask = held.mask;
        }
        self
    }

    pub(crate) fn retired_topics(&self) -> Vec<String> {
        let channels = self.channels.iter().flat_map(|(number, mark)| [self.topics.channel_topic(*number, "state"), mark.topic.clone()]);
        let scenes = self.scenes.into_iter().flat_map(|_| [self.topics.scene_select_topic("state"), self.topics.scene_select_discovery_topic()]);
        channels.chain(scenes).collect()
    }

    fn device(&self) -> FaceDevice<'_> {
        FaceDevice { cluster_id: &self.topics.cluster_id, name: &self.identity.name }
    }

    fn held(&self, now_ms: u32) -> bool {
        elapsed_ms(now_ms, self.began_ms) < FACE_FIRST_PASS_HOLD_MS
    }

    #[inline(never)]
    fn recheck(&mut self, out: &HaOut<'_>, now_ms: u32) {
        let due = self.checked_ms.is_none_or(|at_ms| elapsed_ms(now_ms, at_ms) >= FACE_RECHECK_MS);
        if !(self.wake || due) {
            return;
        }
        self.wake = false;
        if due {
            self.checked_ms = Some(now_ms);
            if announced_homes(out) != self.mask.scene_homes {
                self.homes.forget();
            }
        }
        if core::mem::take(&mut self.mask.adopt_due) {
            self.adopt_all(out);
        }
        self.settle_awaited(out);
        for node in 0..CLUSTER_NODE_COUNT {
            self.recheck_records(out, node);
        }
        if core::mem::take(&mut self.states_moved) || self.scenes_due {
            self.channels_due |= channel_numbers(out) | self.shown_channels();
        }
    }

    fn adopt_all(&mut self, out: &HaOut<'_>) {
        (0..CLUSTER_NODE_COUNT).for_each(|node| self.adopt(out, node));
        self.take_homes(out, out.ports.cluster.info.held_scene_select_homes());
    }

    fn adopt(&mut self, out: &HaOut<'_>, from: u8) {
        let info = out.ports.cluster.info.as_ref();
        if info.node_info(from).is_none() {
            return;
        }
        if info.info_behind(from) {
            self.mask.adopting |= node_bit(from);
        }
        self.take_homes(out, info.scene_select_homes(from));
    }

    fn take_homes(&mut self, out: &HaOut<'_>, homes: u8) {
        let info = out.ports.cluster.info.as_ref();
        for node in (0..CLUSTER_NODE_COUNT).filter(|node| homes & node_bit(*node) != 0) {
            let held = info.node_info(node).and_then(|held| held.set);
            if let Some(slot) = self.mask.inherited.get_mut(usize::from(node)) {
                *slot = Some(held);
            }
        }
        self.mask.scene_homes |= homes;
    }

    fn settle_awaited(&mut self, out: &HaOut<'_>) {
        let adopting = self.mask.adopting;
        for node in (0..CLUSTER_NODE_COUNT).filter(|node| adopting & node_bit(*node) != 0) {
            let info = out.ports.cluster.info.as_ref();
            if info.info_behind(node) {
                continue;
            }
            self.mask.adopting &= !node_bit(node);
            self.mask.doubt |= info.node_info(node).is_none();
        }
    }

    fn state_homes(&mut self, ports: &MqttWorkerPorts, now_ms: u32) {
        if !self.homes.due(self.mask.scene_homes, now_ms) {
            return;
        }
        let queued = publish_command_unreported(ports, ClusterSceneSelectHomesCommand { homes: self.mask.scene_homes });
        if self.homes.note(self.mask.scene_homes, queued, now_ms) {
            log::warn!("mqtt: the scene select's homes wait for the bus ingress");
        }
    }

    fn recheck_records(&mut self, out: &HaOut<'_>, node: u8) {
        let read = out.ports.cluster.info.node_info(node).map(|info| (info.source, info.set));
        let index = usize::from(node);
        if self.records[index] != read {
            self.records[index] = read;
            self.channels_due = u128::MAX;
            self.scenes_due = true;
            if read.is_some_and(|(source, _)| source != ClusterInfoSource::Own) {
                self.take_homes(out, out.ports.cluster.info.scene_select_homes(node) & !self.mask.scene_homes);
            }
        }
    }

    pub(crate) fn note_states_moved(&mut self) {
        self.states_moved = true;
        self.wake = true;
    }

    fn note_retain_moved(&mut self) {
        self.note_states_moved();
        self.scenes_due = true;
        self.scene_state_owed = self.scenes.is_some();
    }

    fn note_records_moved(&mut self) {
        self.channels_due = u128::MAX;
        self.wake = true;
        self.scenes_due = true;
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

    fn spend_publish(&mut self, out: &mut HaOut<'_>, topic: &str, payload: &str, retain: bool) -> bool {
        self.bucket.spend();
        let published = out.publish(topic, payload, retain);
        self.refused_ms = (!published).then_some(self.now_ms);
        published
    }

    fn refused_lately(&self) -> bool {
        self.refused_ms.is_some_and(|at_ms| elapsed_ms(self.now_ms, at_ms) < FACE_RECHECK_MS)
    }

    #[inline(never)]
    fn sync_records(&mut self, out: &mut HaOut<'_>) {
        if self.refused_lately() {
            return;
        }
        let mut reads = FACE_READS_PER_TURN;
        let view = ClusterView::read(out.ports.cluster.info.as_ref());
        if self.scenes_due {
            self.sync_scenes(out, &view);
        }
        self.sync_channels(out, &view, &mut reads);
    }
}

fn announced_homes(out: &HaOut<'_>) -> u8 {
    let info = out.ports.cluster.info.as_ref();
    let own = (0..CLUSTER_NODE_COUNT).find(|node| info.node_info(*node).is_some_and(|held| held.source == ClusterInfoSource::Own));
    own.map_or(0, |node| info.scene_select_homes(node))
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
    sync.now_ms = now_ms;
    sync.echo(out);
    if !sync.held(now_ms) {
        sync.recheck(out, now_ms);
        sync.sync_records(out);
        sync.state_homes(out.ports, now_ms);
    }
    out.session.face = Some(sync);
    WORKER_STACK.note("face");
}

pub(in crate::runtime) fn wake_face(out: &mut HaOut<'_>) {
    if let Some(sync) = out.session.face.as_mut() {
        sync.note_states_moved();
    }
}

pub(in crate::runtime) fn wake_face_restate(out: &mut HaOut<'_>) {
    if let Some(sync) = out.session.face.as_mut() {
        sync.note_retain_moved();
    }
}

pub(in crate::runtime) fn wake_face_records(out: &mut HaOut<'_>) {
    if let Some(sync) = out.session.face.as_mut() {
        sync.note_records_moved();
    }
}

pub(in crate::runtime) fn announce_face(client: &mut dyn MqttClient, face: &mut FaceSync, subscriptions: &mut Subscriptions) {
    if !face.online_said {
        face.online_said = announce_online(client, &face.topics.availability_topic()).is_ok();
    }
    for filter in face.topics.command_subscriptions() {
        if subscriptions.holds(&filter) {
            continue;
        }
        match client.subscribe(&filter, MqttQos::AtLeastOnce) {
            Ok(message_id) => subscriptions.sent(&filter, message_id),
            Err(e) => log::warn!("mqtt: could not subscribe the cluster's {filter}: {e:?}"),
        }
    }
}
