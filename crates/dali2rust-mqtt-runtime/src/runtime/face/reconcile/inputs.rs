use std::collections::HashMap;

use dali2rust_api::ha::face::inputs::{face_input_discovery, face_input_discovery_topic, FaceInput};
use dali2rust_api::ha::face::FaceInputAddress;
use dali2rust_api::ha::{input_component, input_event_state_payload};
use dali2rust_api::http::cluster_info_state::ClusterInfoSource;
use dali2rust_api::http::cluster_inputs_state::{ClusterInputDeviceDto, ClusterInputInstanceDto, ClusterInputOwnerDto};
use dali2rust_contracts::msg::InputEventKind;
use dali2rust_domain::registry::{CLUSTER_INPUT_DEVICES, CLUSTER_INPUT_INSTANCES, CLUSTER_NODE_COUNT};

use super::lamps::{availability, node_bit};
use super::{digest, FaceSync, NODES};
use crate::runtime::ha_out::HaOut;
use crate::runtime::worker::WORKER_STACK;

const ALL_DEVICES: u32 = u32::MAX;

const _: () = assert!(CLUSTER_INPUT_DEVICES <= u32::BITS as usize, "a node's due devices are one bit each");

const RETRACT_PUBLISHES: u32 = 2;

const DEVICE_MARKS_RESERVED: usize = 16;

const INSTANCE_MARKS_RESERVED: usize = 32;

type DeviceKey = (u8, u8, u8);

type InstanceKey = (u8, u8, u8, u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InputNodeMark {
    source: Option<ClusterInfoSource>,
    set: Option<u32>,
    devices: u8,
    exposes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InstanceMark {
    instance_type: u8,
    config: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct DeviceMark {
    pass: u32,
    owner: u64,
    shown: u32,
}

#[derive(Clone, Debug, Default)]
struct OwnerSlot {
    now: Option<ClusterInputOwnerDto>,
    former: Option<ClusterInputOwnerDto>,
}

impl OwnerSlot {
    fn shown_under(&self, digest: u64) -> Option<&ClusterInputOwnerDto> {
        [self.now.as_ref(), self.former.as_ref()].into_iter().flatten().find(|owner| owner_digest(owner) == digest)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) struct FaceInputEvent {
    pub(in crate::runtime) node: u8,
    pub(in crate::runtime) adapter: u8,
    pub(in crate::runtime) short_address: u8,
    pub(in crate::runtime) instance: Option<u8>,
    pub(in crate::runtime) typed: InputEventKind,
    pub(in crate::runtime) typed_value: u16,
}

pub(super) struct FaceInputs {
    shares_own: bool,
    nodes: [InputNodeMark; NODES],
    owners: Vec<OwnerSlot>,
    due: [u32; NODES],
    passes: [u32; NODES],
    sweeps_due: u8,
    rescanned: u8,
    availability_due: u8,
    availability_shown: [Option<bool>; NODES],
    devices: HashMap<DeviceKey, DeviceMark>,
    instances: HashMap<InstanceKey, InstanceMark>,
}

impl FaceInputs {
    #[inline(never)]
    pub(super) fn new(shares_own: bool) -> Box<Self> {
        Box::new(Self {
            shares_own,
            nodes: [InputNodeMark::default(); NODES],
            owners: vec![OwnerSlot::default(); NODES],
            due: [0; NODES],
            passes: [0; NODES],
            sweeps_due: 0,
            rescanned: 0,
            availability_due: u8::MAX,
            availability_shown: [None; NODES],
            devices: HashMap::with_capacity(DEVICE_MARKS_RESERVED),
            instances: HashMap::with_capacity(INSTANCE_MARKS_RESERVED),
        })
    }

    fn shows(&self, node: u8) -> bool {
        if self.owners.get(usize::from(node)).is_none_or(|slot| slot.now.is_none()) {
            return false;
        }
        match self.nodes.get(usize::from(node)).and_then(|mark| mark.source) {
            Some(ClusterInfoSource::Own) => self.shares_own,
            Some(ClusterInfoSource::Cached) => true,
            Some(ClusterInfoSource::Stale | ClusterInfoSource::Copy) | None => false,
        }
    }

    pub(super) fn renew(&mut self, node: u8) {
        let index = usize::from(node);
        if let (Some(due), Some(pass)) = (self.due.get_mut(index), self.passes.get_mut(index)) {
            *due = ALL_DEVICES;
            *pass = pass.wrapping_add(1);
            self.sweeps_due |= node_bit(node);
            self.rescanned &= !node_bit(node);
        }
    }

    fn shows_instance(&self, key: DeviceKey, instance: u8) -> bool {
        self.devices.get(&key).is_some_and(|mark| mark.shown & instance_bit(instance) != 0)
    }
}

fn wanted(device: &ClusterInputDeviceDto, instance: &ClusterInputInstanceDto) -> Option<u8> {
    let instance_type = instance.instance_type?;
    input_component(instance_type)?;
    let numbered = usize::from(instance.instance_number) < CLUSTER_INPUT_INSTANCES;
    (device.ha_entity && numbered).then_some(instance_type)
}

const fn address(key: DeviceKey, instance: u8) -> FaceInputAddress {
    let (node, adapter, short_address) = key;
    FaceInputAddress { node, adapter, short_address, instance }
}

const fn instance_key((node, adapter, short_address): DeviceKey, instance: u8) -> InstanceKey {
    (node, adapter, short_address, instance)
}

fn owner_digest(owner: &ClusterInputOwnerDto) -> u64 {
    digest(&owner.controller_id) ^ digest(&owner.discovery_prefix).rotate_left(1)
}

fn instance_bit(instance: u8) -> u32 {
    1_u32.checked_shl(u32::from(instance)).unwrap_or(0)
}

fn index_bit(index: usize) -> u32 {
    u32::try_from(index).ok().and_then(|shift| 1_u32.checked_shl(shift)).unwrap_or(0)
}

impl FaceSync {
    #[inline(never)]
    pub(super) fn recheck_inputs(&mut self, out: &HaOut<'_>, node: u8) {
        let port = out.ports.cluster.inputs.as_ref();
        let read = port.inputs_node(node);
        let source = read.as_ref().map(|dto| dto.source);
        let exposes = source == Some(ClusterInfoSource::Own) && out.settings.expose_input_devices;
        let mark = InputNodeMark { source, set: read.as_ref().and_then(|dto| dto.set), devices: read.map_or(0, |dto| dto.device_count), exposes };
        let owner = port.input_owner(node);
        let index = usize::from(node);
        if self.inputs.owners[index].now != owner {
            if let Some(held) = self.inputs.owners[index].now.take() {
                self.inputs.owners[index].former = Some(held);
            }
            self.inputs.owners[index].now = owner;
            self.inputs.availability_due |= node_bit(node);
            self.inputs.renew(node);
        }
        if self.inputs.nodes[index] != mark {
            self.inputs.nodes[index] = mark;
            self.inputs.availability_due |= node_bit(node);
            self.inputs.renew(node);
        }
    }

    pub(super) fn sync_inputs(&mut self, out: &mut HaOut<'_>, reads: &mut u32) {
        if !self.sync_inputs_availability(out) {
            return;
        }
        for node in 0..CLUSTER_NODE_COUNT {
            if !self.sync_node_inputs(out, node, reads) {
                return;
            }
        }
        self.sync_input_sweeps(out);
        WORKER_STACK.note("face-inputs");
    }

    fn sync_inputs_availability(&mut self, out: &mut HaOut<'_>) -> bool {
        while self.inputs.availability_due != 0 && self.bucket.holds(1) {
            let node = u8::try_from(self.inputs.availability_due.trailing_zeros()).unwrap_or(u8::MAX);
            let index = usize::from(node);
            let available = self.inputs.shows(node);
            if self.inputs.availability_shown[index] != Some(available) {
                if !self.spend_publish(out, &self.topics.inputs_availability_topic(node), availability(available), true) {
                    return false;
                }
                self.inputs.availability_shown[index] = Some(available);
            }
            self.inputs.availability_due &= !node_bit(node);
        }
        self.inputs.availability_due == 0
    }

    fn sync_node_inputs(&mut self, out: &mut HaOut<'_>, node: u8, reads: &mut u32) -> bool {
        let index = usize::from(node);
        if self.inputs.due[index] == 0 {
            return true;
        }
        if !self.inputs.shows(node) {
            self.inputs.due[index] = 0;
            self.inputs.sweeps_due &= !node_bit(node);
            return true;
        }
        while self.inputs.due[index] != 0 {
            if *reads == 0 {
                return false;
            }
            *reads -= 1;
            let at = usize::try_from(self.inputs.due[index].trailing_zeros()).unwrap_or(usize::MAX);
            let Some(device) = out.ports.cluster.inputs.input_device(node, at) else {
                self.inputs.due[index] = 0;
                break;
            };
            if !self.sync_input_device(out, node, at, &device) {
                return false;
            }
            self.inputs.due[index] &= !index_bit(at);
        }
        true
    }

    #[inline(never)]
    fn sync_input_device(&mut self, out: &mut HaOut<'_>, node: u8, at: usize, device: &ClusterInputDeviceDto) -> bool {
        let index = usize::from(node);
        let Some(owner) = self.inputs.owners[index].now.clone() else {
            return true;
        };
        let key = (node, device.adapter_id, device.short_address);
        let mut mark = self.inputs.devices.get(&key).copied().unwrap_or_default();
        let synced = self.sync_device_mark(out, (key, at), device, &owner, &mut mark);
        self.inputs.devices.insert(key, mark);
        synced
    }

    fn sync_device_mark(
        &mut self,
        out: &mut HaOut<'_>,
        (key, at): (DeviceKey, usize),
        device: &ClusterInputDeviceDto,
        owner: &ClusterInputOwnerDto,
        mark: &mut DeviceMark,
    ) -> bool {
        let owner_digest = owner_digest(owner);
        if mark.owner != owner_digest {
            let shown_under = self.inputs.owners[usize::from(key.0)].shown_under(mark.owner).cloned();
            if !self.retract_instances(out, key, shown_under.as_ref(), mark, |_, _| true) {
                return false;
            }
            mark.owner = owner_digest;
        }
        mark.pass = self.inputs.passes[usize::from(key.0)];
        let port = out.ports.cluster.inputs.as_ref();
        let instances: Vec<ClusterInputInstanceDto> = (0..CLUSTER_INPUT_INSTANCES).map_while(|instance| port.input_instance(key.0, at, instance)).collect();
        let kept: Vec<(u8, u8)> = instances.iter().filter_map(|instance| wanted(device, instance).map(|kind| (instance.instance_number, kind))).collect();
        let gone = |instance: u8, held: &InstanceMark| !kept.contains(&(instance, held.instance_type));
        if !self.retract_instances(out, key, Some(owner), mark, gone) {
            return false;
        }
        kept.iter().all(|(instance, instance_type)| self.show_instance(out, (key, owner), device, mark, (*instance, *instance_type)))
    }

    #[inline(never)]
    fn show_instance(
        &mut self,
        out: &mut HaOut<'_>,
        (key, owner): (DeviceKey, &ClusterInputOwnerDto),
        device: &ClusterInputDeviceDto,
        mark: &mut DeviceMark,
        (instance, instance_type): (u8, u8),
    ) -> bool {
        let input = FaceInput { address: address(key, instance), name: device.name.as_deref(), instance_type };
        let Some(config) = face_input_discovery(&self.topics, &self.device(), owner, input) else {
            return true;
        };
        let held = InstanceMark { instance_type, config: digest(&config.payload) };
        let at = instance_key(key, instance);
        if mark.shown & instance_bit(instance) != 0 && self.inputs.instances.get(&at) == Some(&held) {
            return true;
        }
        if !self.bucket.holds(1) || !self.spend_publish(out, &config.discovery_topic, &config.payload, true) {
            return false;
        }
        self.inputs.instances.insert(at, held);
        mark.shown |= instance_bit(instance);
        true
    }

    fn retract_instances(
        &mut self,
        out: &mut HaOut<'_>,
        key: DeviceKey,
        owner: Option<&ClusterInputOwnerDto>,
        mark: &mut DeviceMark,
        gone: impl Fn(u8, &InstanceMark) -> bool,
    ) -> bool {
        let mut shown = mark.shown;
        while shown != 0 {
            let instance = u8::try_from(shown.trailing_zeros()).unwrap_or(u8::MAX);
            shown &= !instance_bit(instance);
            let at = instance_key(key, instance);
            let Some(held) = self.inputs.instances.get(&at).copied() else {
                mark.shown &= !instance_bit(instance);
                continue;
            };
            if !gone(instance, &held) {
                continue;
            }
            if let Some(owner) = owner {
                if !self.retract_instance(out, owner, address(key, instance), held.instance_type) {
                    return false;
                }
            }
            self.inputs.instances.remove(&at);
            mark.shown &= !instance_bit(instance);
        }
        true
    }

    #[inline(never)]
    fn retract_instance(&mut self, out: &mut HaOut<'_>, owner: &ClusterInputOwnerDto, address: FaceInputAddress, instance_type: u8) -> bool {
        let Some(topic) = face_input_discovery_topic(owner, instance_type, address) else {
            return true;
        };
        self.bucket.holds(RETRACT_PUBLISHES)
            && self.spend_publish(out, &topic, "", true)
            && self.spend_publish(out, &self.topics.input_topic(address, "state"), "", true)
    }

    fn sync_input_sweeps(&mut self, out: &mut HaOut<'_>) {
        for node in 0..CLUSTER_NODE_COUNT {
            let index = usize::from(node);
            if self.inputs.sweeps_due & node_bit(node) == 0 || self.inputs.due[index] != 0 {
                continue;
            }
            if self.inputs.shows(node) && !self.sweep_node_inputs(out, node) {
                return;
            }
            self.inputs.sweeps_due &= !node_bit(node);
        }
    }

    #[inline(never)]
    fn sweep_node_inputs(&mut self, out: &mut HaOut<'_>, node: u8) -> bool {
        let index = usize::from(node);
        let pass = self.inputs.passes[index];
        let slot = self.inputs.owners[index].clone();
        let stale: Vec<DeviceKey> = self.inputs.devices.iter().filter(|(key, mark)| key.0 == node && mark.pass != pass).map(|(key, _)| *key).collect();
        for key in stale {
            let mut mark = self.inputs.devices.get(&key).copied().unwrap_or_default();
            let retracted = self.retract_instances(out, key, slot.shown_under(mark.owner), &mut mark, |_, _| true);
            if !retracted {
                self.inputs.devices.insert(key, mark);
                return false;
            }
            self.inputs.devices.remove(&key);
        }
        true
    }

    #[inline(never)]
    pub(super) fn publish_input_event(&mut self, out: &mut HaOut<'_>, event: FaceInputEvent) {
        let Some(instance) = event.instance else {
            return;
        };
        let key = (event.node, event.adapter, event.short_address);
        if !(self.inputs.shows(event.node) && self.inputs.shows_instance(key, instance)) {
            self.rescan_once(event.node);
            return;
        }
        let Some(payload) = input_event_state_payload(event.typed, event.typed_value) else {
            return;
        };
        let retain = out.settings.retain_state && event.typed != InputEventKind::Button;
        out.publish(&self.topics.input_topic(address(key, instance), "state"), &payload, retain);
    }

    fn rescan_once(&mut self, node: u8) {
        let bit = node_bit(node);
        if self.inputs.rescanned & bit != 0 {
            return;
        }
        if let Some(due) = self.inputs.due.get_mut(usize::from(node)) {
            *due = ALL_DEVICES;
            self.inputs.rescanned |= bit;
            self.wake = true;
        }
    }
}
