#![allow(dead_code, reason = "one binary per test file; only the face's file reads the cluster")]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dali2rust_api::http::cluster_info_state::{ClusterInfoHttpState, ClusterInfoNodeDto, ClusterInfoSource};
use dali2rust_api::http::cluster_inputs_state::{
    ClusterInputDeviceDto, ClusterInputInstanceDto, ClusterInputOwnerDto, ClusterInputRuntimeDto, ClusterInputsHttpState,
    ClusterInputsNodeDto,
};
use dali2rust_api::http::cluster_lamps_state::{
    ha_identity_dto, ClusterLampAddressDto, ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto,
};
use dali2rust_api::http::cluster_parts_state::ClusterPartDto;
use dali2rust_api::http::cluster_records_state::{ClusterBirthMarkDto, ClusterRecordDto};
use dali2rust_api::http::virtual_lamp_state::virtual_lamp_view_to_dto;
use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef, PowerState};
use dali2rust_domain::registry::{
    CapabilityFlagsView, ChannelPartLit, ClusterFace, ClusterFaceReadPort, ClusterIdentity, ClusterInputReadPort,
    ClusterPartKeys, ClusterRecordNumbers, ClusterSettingsReadPort, ClusterSettingsView, InputDeviceKeys, InputDeviceView,
    InputInstanceView, PhysicalDeviceStateView, VirtualLampView, CLUSTER_NUMBERS_PER_NODE, INPUT_INSTANCE_GROUPS,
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
pub struct WorldInputDevice {
    pub name: Option<String>,
    pub ha_entity: bool,
    pub instances: Vec<(u8, u8)>,
}

impl WorldInputDevice {
    pub fn named(name: &str, instances: &[(u8, u8)]) -> Self {
        Self { name: Some(name.to_owned()), ha_entity: true, instances: instances.to_vec() }
    }
}

#[derive(Clone, Debug)]
pub struct WorldInputs {
    pub source: ClusterInfoSource,
    pub set: Option<u32>,
    pub devices: BTreeMap<(u8, u8), WorldInputDevice>,
}

impl WorldInputs {
    pub fn whole() -> Self {
        Self { source: ClusterInfoSource::Cached, set: Some(1), devices: BTreeMap::new() }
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
    pub inputs: Option<WorldInputs>,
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
            inputs: None,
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

pub struct FakeCluster {
    own: u8,
    shares_inputs: Mutex<bool>,
    device_reads: AtomicU32,
    list_ends: Mutex<BTreeMap<u8, u32>>,
    world: SharedWorld,
    face: Mutex<ClusterFace>,
    identity: Mutex<ClusterIdentity>,
}

impl FakeCluster {
    pub fn new(own: u8, world: &SharedWorld, face: ClusterFace) -> Arc<Self> {
        let identity = Mutex::new(ClusterIdentity { tag: CLUSTER_TAG, name: "home".to_owned() });
        Arc::new(Self { own, shares_inputs: Mutex::new(true), device_reads: AtomicU32::new(0), list_ends: Mutex::default(), world: Arc::clone(world), face: Mutex::new(face), identity })
    }

    #[allow(dead_code, reason = "one binary per test file; not every file renames the cluster")]
    pub fn set_identity(&self, tag: u32, name: &str) {
        *self.identity.lock().unwrap_or_else(PoisonError::into_inner) = ClusterIdentity { tag, name: name.to_owned() };
    }

    pub fn set_face(&self, face: ClusterFace) {
        *self.face.lock().unwrap_or_else(PoisonError::into_inner) = face;
    }

    pub fn input_device_reads(&self) -> u32 {
        self.device_reads.load(Ordering::Relaxed)
    }

    #[allow(dead_code, reason = "one binary per test file; not every file reads a node's devices")]
    pub fn input_list_ends(&self, node: u8) -> u32 {
        self.list_ends.lock().unwrap_or_else(PoisonError::into_inner).get(&node).copied().unwrap_or(0)
    }

    pub fn set_shares_inputs(&self, shares: bool) {
        *self.shares_inputs.lock().unwrap_or_else(PoisonError::into_inner) = shares;
    }

    pub fn ports(self: &Arc<Self>) -> ClusterHaPorts {
        ClusterHaPorts {
            face: Arc::clone(self) as _,
            lamps: Arc::clone(self) as _,
            info: Arc::clone(self) as _,
            inputs: Arc::clone(self) as _,
            settings: Arc::clone(self) as _,
            own_inputs: Arc::clone(self) as _,
        }
    }

    fn read_inputs<T>(&self, node: u8, read: impl FnOnce(&WorldNode, &WorldInputs, ClusterInfoSource) -> Option<T>) -> Option<T> {
        self.read(node, |held, source| {
            let inputs = held.inputs.as_ref()?;
            let source = if source == ClusterInfoSource::Own { source } else { inputs.source };
            read(held, inputs, source)
        })
        .flatten()
    }

    fn input_device_at(&self, node: u8, index: usize) -> Option<((u8, u8), WorldInputDevice, ClusterInfoSource)> {
        self.read_inputs(node, |_, inputs, source| inputs.devices.iter().nth(index).map(|(key, device)| (*key, device.clone(), source)))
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
        lamp: virtual_lamp_view_to_dto(view),
        bound: true,
        observation_age_ms: None,
        home_assistant: Some(ha_identity_dto(&held.controller_id, DISCOVERY_PREFIX, 0, lamp)),
        channels: Vec::new(),
    }
}

impl ClusterFaceReadPort for FakeCluster {
    fn cluster_face(&self) -> ClusterFace {
        *self.face.lock().unwrap_or_else(PoisonError::into_inner)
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

impl ClusterInputsHttpState for FakeCluster {
    fn inputs_node(&self, node: u8) -> Option<ClusterInputsNodeDto> {
        self.read_inputs(node, |_, inputs, source| {
            Some(ClusterInputsNodeDto {
                node,
                source,
                set: inputs.set,
                age_ms: None,
                device_count: u8::try_from(inputs.devices.len()).unwrap_or(u8::MAX),
            })
        })
    }

    fn input_owner(&self, node: u8) -> Option<ClusterInputOwnerDto> {
        self.read_inputs(node, |held, _, _| {
            let known = !held.controller_id.is_empty();
            known.then(|| ClusterInputOwnerDto { controller_id: held.controller_id.clone(), discovery_prefix: DISCOVERY_PREFIX.to_owned() })
        })
    }

    fn input_device(&self, node: u8, index: usize) -> Option<ClusterInputDeviceDto> {
        self.device_reads.fetch_add(1, Ordering::Relaxed);
        let Some(((adapter_id, short_address), device, source)) = self.input_device_at(node, index) else {
            *self.list_ends.lock().unwrap_or_else(PoisonError::into_inner).entry(node).or_default() += 1;
            return None;
        };
        Some(ClusterInputDeviceDto {
            node,
            source,
            adapter_id,
            short_address,
            name: device.name.clone(),
            present: true,
            instance_count: u8::try_from(device.instances.len()).unwrap_or(u8::MAX),
            ha_entity: device.ha_entity,
        })
    }

    fn input_instance(&self, node: u8, device_index: usize, index: usize) -> Option<ClusterInputInstanceDto> {
        let (_, device, _) = self.input_device_at(node, device_index)?;
        let (instance_number, instance_type) = *device.instances.get(index)?;
        Some(ClusterInputInstanceDto {
            instance_number,
            instance_type: Some(instance_type),
            instance_type_name: None,
            instance_groups: [None; INPUT_INSTANCE_GROUPS],
            runtime: ClusterInputRuntimeDto::new(None, None, None, None),
        })
    }
}

impl ClusterSettingsReadPort for FakeCluster {
    fn cluster_settings_view(&self) -> ClusterSettingsView {
        let shares = *self.shares_inputs.lock().unwrap_or_else(PoisonError::into_inner);
        ClusterSettingsView { share_input_events: shares, node_number: self.own, ..ClusterSettingsView::default() }
    }
}

impl ClusterInputReadPort for FakeCluster {
    fn input_device_keys(&self) -> InputDeviceKeys {
        let mut keys = InputDeviceKeys::default();
        let own = self.read_inputs(self.own, |_, inputs, _| Some(inputs.devices.keys().copied().collect::<Vec<_>>()));
        own.unwrap_or_default().into_iter().for_each(|(adapter, short)| keys.insert(adapter, short));
        keys
    }

    fn input_device_view(&self, _adapter_id: u8, _short_address: u8) -> Option<InputDeviceView> {
        None
    }

    fn input_instance_view(&self, _adapter_id: u8, _short_address: u8, _index: usize) -> Option<InputInstanceView> {
        None
    }

    fn input_instance_groups(&self, _adapter_id: u8, _short_address: u8, _instance_number: u8) -> [Option<u8>; INPUT_INSTANCE_GROUPS] {
        [None; INPUT_INSTANCE_GROUPS]
    }
}
