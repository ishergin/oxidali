#![allow(dead_code, reason = "one binary per test file; only the cluster's files read it")]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dali2rust_api::http::cluster_info_state::{ClusterInfoHttpState, ClusterInfoNodeDto, ClusterInfoSource};
use dali2rust_api::http::cluster_lamps_state::{
    ha_identity_dto, ClusterLampAddressDto, ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto,
};
use dali2rust_api::http::cluster_parts_state::ClusterPartDto;
use dali2rust_api::http::cluster_records_state::{ClusterBirthMarkDto, ClusterRecordDto};
use dali2rust_api::http::virtual_lamp_state::{virtual_lamp_view_to_dto, VirtualLampDto};
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind, ClusterRecordRef, PowerState};
use dali2rust_domain::registry::{
    CapabilityFlagsView, ChannelPartLit, ClusterFace, ClusterFaceReadPort, ClusterIdentity, ClusterPartKeys,
    ClusterRecordNumbers, PhysicalDeviceStateView, VirtualLampView, CLUSTER_NUMBERS_PER_NODE,
};
use dali2rust_mqtt_runtime::ClusterHaPorts;

pub const CLUSTER_TAG: u32 = 0x00c0_ffee;
pub const CLUSTER_ROOT: &str = "dali/dali-cluster-00c0ffee";
pub const DISCOVERY_PREFIX: &str = "homeassistant";

#[derive(Clone, Debug)]
pub struct WorldLamp {
    pub name: String,
    pub power: PowerState,
    pub level: Option<u8>,
    pub ha_entity: bool,
}

impl WorldLamp {
    pub fn lit(name: &str, level: u8) -> Self {
        Self { name: name.to_owned(), power: PowerState::On, level: Some(level), ha_entity: true }
    }

    pub fn unknown(name: &str) -> Self {
        Self { name: name.to_owned(), power: PowerState::Unknown, level: None, ha_entity: true }
    }
}

#[derive(Clone, Debug)]
pub struct WorldNode {
    pub controller_id: String,
    pub source: ClusterInfoSource,
    pub info_set: Option<u32>,
    pub state_set: Option<u32>,
    pub lamps: BTreeMap<u8, WorldLamp>,
    pub channels: BTreeMap<u8, ClusterRecordDto>,
    pub scenes: BTreeMap<u8, ClusterRecordDto>,
}

impl WorldNode {
    pub fn whole(controller_id: &str) -> Self {
        Self {
            controller_id: controller_id.to_owned(),
            source: ClusterInfoSource::Cached,
            info_set: Some(1),
            state_set: Some(1),
            lamps: BTreeMap::new(),
            channels: BTreeMap::new(),
            scenes: BTreeMap::new(),
        }
    }
}

pub fn record(number: u8, name: &str, generation: u32) -> ClusterRecordDto {
    ClusterRecordDto {
        number,
        home_node: number / CLUSTER_NUMBERS_PER_NODE,
        birth_mark: ClusterBirthMarkDto { generation, nonce: 0xdead_beef },
        name: name.to_owned(),
        revision: 1,
        source: ClusterInfoSource::Cached,
    }
}

#[derive(Default)]
pub struct World {
    pub nodes: BTreeMap<u8, WorldNode>,
    pub refusal: Option<&'static str>,
    pub tombstones: BTreeMap<u8, ClusterBirthMark>,
    pub behind: u8,
}

pub type SharedWorld = Arc<Mutex<World>>;

pub fn shared_world() -> SharedWorld {
    Arc::new(Mutex::new(World::default()))
}

pub fn edit(world: &SharedWorld, change: impl FnOnce(&mut World)) {
    change(&mut world.lock().unwrap_or_else(PoisonError::into_inner));
}

pub fn edit_node(world: &SharedWorld, node: u8, change: impl FnOnce(&mut WorldNode)) {
    edit(world, |w| change(w.nodes.get_mut(&node).expect("a node of the world")));
}

const HOMES_OF_THE_WORLD_S_SCENES: u32 = u32::MAX;

pub struct FakeCluster {
    own: u8,
    world: SharedWorld,
    face: Mutex<ClusterFace>,
    face_cycle: Mutex<(Vec<ClusterFace>, u32)>,
    face_reads: AtomicU32,
    identity: Mutex<ClusterIdentity>,
    announced_homes: AtomicU32,
    held_homes: AtomicU32,
}

impl FakeCluster {
    pub fn new(own: u8, world: &SharedWorld, face: ClusterFace) -> Arc<Self> {
        let identity = Mutex::new(ClusterIdentity { tag: CLUSTER_TAG, name: "home".to_owned() });
        Arc::new(Self { own, world: Arc::clone(world), face: Mutex::new(face), face_cycle: Mutex::default(), face_reads: AtomicU32::new(0), identity, announced_homes: AtomicU32::new(HOMES_OF_THE_WORLD_S_SCENES), held_homes: AtomicU32::new(0) })
    }

    #[allow(dead_code, reason = "one binary per test file; not every file renames the cluster")]
    pub fn set_identity(&self, tag: u32, name: &str) {
        *self.identity.lock().unwrap_or_else(PoisonError::into_inner) = ClusterIdentity { tag, name: name.to_owned() };
    }

    #[allow(dead_code, reason = "one binary per test file; only the face tests hold the announcement back")]
    pub fn announce_homes(&self, homes: u8) {
        self.announced_homes.store(u32::from(homes), Ordering::Relaxed);
    }

    #[allow(dead_code, reason = "one binary per test file; only the face tests hold homes the last set did not show")]
    pub fn hold_homes(&self, homes: u8) {
        self.held_homes.store(u32::from(homes), Ordering::Relaxed);
    }

    fn homes_of_the_world_s_scenes(&self) -> u8 {
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        let scenes = world.nodes.values().flat_map(|node| node.scenes.values());
        scenes.fold(0, |homes, scene| homes | 1_u8.checked_shl(u32::from(scene.home_node)).unwrap_or(0))
    }

    pub fn set_face(&self, face: ClusterFace) {
        *self.face.lock().unwrap_or_else(PoisonError::into_inner) = face;
    }

    #[allow(dead_code, reason = "one binary per test file; only the wire record moves the face")]
    pub fn cycle_faces(&self, faces: &[ClusterFace], every_reads: u32) {
        *self.face_cycle.lock().unwrap_or_else(PoisonError::into_inner) = (faces.to_vec(), every_reads.max(1));
    }

    #[allow(dead_code, reason = "one binary per test file; only the wire record and the face tests count the reads")]
    pub fn face_reads(&self) -> u32 {
        self.face_reads.load(Ordering::Relaxed)
    }

    pub fn ports(self: &Arc<Self>) -> ClusterHaPorts {
        ClusterHaPorts {
            face: Arc::clone(self) as _,
            lamps: Arc::clone(self) as _,
            info: Arc::clone(self) as _,
        }
    }

    fn read<T>(&self, node: u8, read: impl FnOnce(&WorldNode, ClusterInfoSource) -> T) -> Option<T> {
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        let held = world.nodes.get(&node)?;
        let source = if node == self.own { ClusterInfoSource::Own } else { held.source };
        Some(read(held, source))
    }

    fn records(node: &WorldNode, kind: ClusterRecordKind) -> &BTreeMap<u8, ClusterRecordDto> {
        match kind {
            ClusterRecordKind::Channel => &node.channels,
            ClusterRecordKind::Scene => &node.scenes,
        }
    }
}

fn lamp_dto(node: u8, lamp: u8, held: &WorldNode, world_lamp: &WorldLamp, source: ClusterInfoSource) -> ClusterLampDto {
    let view = VirtualLampView {
        adapter_id: 0,
        virtual_lamp_id: lamp,
        name: world_lamp.name.clone(),
        ha_entity_enabled: world_lamp.ha_entity,
        state: PhysicalDeviceStateView { power: world_lamp.power.rest_name().to_owned(), level: world_lamp.level, ..PhysicalDeviceStateView::default() },
        capabilities: CapabilityFlagsView { brightness: true, ..CapabilityFlagsView::default() },
        ..VirtualLampView::default()
    };
    ClusterLampDto {
        cluster_address: ClusterLampAddressDto { node, adapter: 0, lamp },
        source,
        lamp: VirtualLampDto { cluster_lamp: None, ha_device: None, ..virtual_lamp_view_to_dto(view) },
        bound: true,
        shared: true,
        observation_age_ms: None,
        home_assistant: Some(ha_identity_dto(&held.controller_id, DISCOVERY_PREFIX, 0, lamp)),
        channels: Vec::new(),
    }
}

impl ClusterFaceReadPort for FakeCluster {
    fn cluster_face(&self) -> ClusterFace {
        let read = self.face_reads.fetch_add(1, Ordering::Relaxed);
        let (cycle, every) = &*self.face_cycle.lock().unwrap_or_else(PoisonError::into_inner);
        let turn = usize::try_from(read / (*every).max(1)).unwrap_or(0);
        cycle.get(turn % cycle.len().max(1)).copied().unwrap_or_else(|| *self.face.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn cluster_identity(&self) -> Option<ClusterIdentity> {
        Some(self.identity.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }
}

impl ClusterLampsHttpState for FakeCluster {
    fn lamps_node(&self, node: u8) -> Option<ClusterLampsNodeDto> {
        self.read(node, |held, source| ClusterLampsNodeDto {
            node,
            source,
            lamps: u8::try_from(held.lamps.len()).unwrap_or(u8::MAX),
            state_set: held.state_set,
            info_set: held.info_set,
            age_ms: None,
            sequence_gaps: None,
        })
    }

    fn lamp_ids(&self, node: u8) -> u64 {
        self.read(node, |held, _| held.lamps.keys().fold(0, |ids, lamp| ids | 1 << lamp)).unwrap_or(0)
    }

    fn lamp(&self, node: u8, lamp: u8) -> Option<ClusterLampDto> {
        self.read(node, |held, source| held.lamps.get(&lamp).map(|l| lamp_dto(node, lamp, held, l, source))).flatten()
    }

    fn part_lit(&self, _node: u8, _adapter: u8, _group: u8, _channel: ClusterRecordRef) -> ChannelPartLit {
        ChannelPartLit::UNHEARD
    }

    fn own_node(&self) -> u8 {
        self.own
    }

    fn command_refusal(&self) -> Option<&'static str> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner).refusal
    }
}

impl ClusterInfoHttpState for FakeCluster {
    fn info_behind(&self, node: u8) -> bool {
        self.world.lock().unwrap_or_else(PoisonError::into_inner).behind & (1 << node) != 0
    }

    fn channel_tombstone(&self, _node: u8, number: u8) -> Option<ClusterBirthMark> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner).tombstones.get(&number).copied()
    }

    fn scene_select_homes(&self, node: u8) -> u8 {
        if node != self.own {
            return 0;
        }
        let held_back = u8::try_from(self.announced_homes.load(Ordering::Relaxed)).ok();
        held_back.unwrap_or_else(|| self.homes_of_the_world_s_scenes())
    }

    fn held_scene_select_homes(&self) -> u8 {
        u8::try_from(self.held_homes.load(Ordering::Relaxed)).unwrap_or(0)
    }

    fn node_info(&self, node: u8) -> Option<ClusterInfoNodeDto> {
        self.read(node, |held, source| ClusterInfoNodeDto {
            node,
            source,
            set: held.info_set,
            age_ms: None,
            channels: u8::try_from(held.channels.len()).unwrap_or(u8::MAX),
            scenes: u8::try_from(held.scenes.len()).unwrap_or(u8::MAX),
            channel_parts: 0,
            scene_parts: 0,
            skipped: 0,
        })
    }

    fn record(&self, node: u8, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordDto> {
        self.read(node, |held, _| Self::records(held, kind).get(&number).cloned()).flatten()
    }

    fn record_numbers(&self, node: u8, kind: ClusterRecordKind) -> ClusterRecordNumbers {
        let first = node * CLUSTER_NUMBERS_PER_NODE;
        let live = self.read(node, |held, _| Self::records(held, kind).keys().fold(0_u16, |live, number| live | 1 << (number - first)));
        ClusterRecordNumbers { first, live: live.unwrap_or(0) }
    }

    fn part(&self, _node: u8, _kind: ClusterRecordKind, _adapter: u8, _local: u8) -> Option<ClusterPartDto> {
        None
    }

    fn part_keys(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterPartKeys {
        ClusterPartKeys::default()
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        Ok(self.own)
    }

    fn own_number(&self) -> u8 {
        self.own
    }

    fn relay_home(&self) -> Option<u8> {
        None
    }
}
