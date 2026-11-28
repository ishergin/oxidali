use dali2rust_api::ha::face::{face_lamp_available, face_lamp_discovery_json, face_lamp_state_json};
use dali2rust_api::http::cluster_lamps_state::{ha_identity_dto, ClusterLampAddressDto, ClusterLampDto, ClusterLampHaDto};

use super::{digest, FaceSync, LampMark, NODES};
use crate::runtime::ha_out::HaOut;
use crate::runtime::session::{PAYLOAD_OFFLINE, PAYLOAD_ONLINE};

const LAMP_PUBLISHES: u32 = 3;

const LAMP_ID_MASK: u8 = 63;

const NODE_ID_MASK: u8 = 7;

const fn bit(lamp: u8) -> u64 {
    1_u64 << (lamp & LAMP_ID_MASK)
}

pub(super) const fn node_bit(node: u8) -> u8 {
    1_u8 << (node & NODE_ID_MASK)
}

const fn availability(available: bool) -> &'static str {
    if available {
        PAYLOAD_ONLINE
    } else {
        PAYLOAD_OFFLINE
    }
}

fn owner_of(ha: &ClusterLampHaDto, address: ClusterLampAddressDto) -> Option<String> {
    let suffix = format!("_a{}_vl_{}", address.adapter, address.lamp);
    ha.unique_id.strip_suffix(suffix.as_str()).map(str::to_owned)
}

fn owner_digest(owner: Option<&str>) -> u64 {
    owner.map_or(0, digest)
}

impl FaceSync {
    pub(super) fn sync_nodes(&mut self, out: &mut HaOut<'_>) {
        while self.nodes_due != 0 && self.bucket.holds(1) {
            let node = u8::try_from(self.nodes_due.trailing_zeros()).unwrap_or(u8::MAX);
            let index = usize::from(node);
            let available = self.nodes[index].whole();
            if self.nodes_shown[index] != Some(available) {
                if !self.spend_publish(out, &self.topics.node_availability_topic(node), availability(available), true) {
                    return;
                }
                self.nodes_shown[index] = Some(available);
            }
            self.nodes_due &= !node_bit(node);
        }
    }

    pub(super) fn sync_lamps(&mut self, out: &mut HaOut<'_>, reads: &mut u32) {
        for node in 0..NODES {
            if self.lamps_due[node] == 0 {
                continue;
            }
            let present = out.ports.cluster.lamps.lamp_ids(u8::try_from(node).unwrap_or(u8::MAX));
            while self.lamps_due[node] != 0 {
                if *reads == 0 || !self.bucket.holds(LAMP_PUBLISHES) {
                    return;
                }
                *reads -= 1;
                let first = if self.lamps_due[node] & present != 0 { self.lamps_due[node] & present } else { self.lamps_due[node] };
                let lamp = u8::try_from(first.trailing_zeros()).unwrap_or(u8::MAX);
                if self.sync_lamp(out, u8::try_from(node).unwrap_or(u8::MAX), lamp) {
                    self.lamps_due[node] &= !bit(lamp);
                }
            }
        }
    }

    pub(super) fn sync_ghosts(&mut self, out: &mut HaOut<'_>) {
        for node in 0..NODES {
            let number = u8::try_from(node).unwrap_or(u8::MAX);
            if self.ghosts_due[node] != 0 && !self.nodes[node].whole() {
                self.ghosts_due[node] = 0;
                self.ghosts_swept &= !node_bit(number);
            }
            if self.ghosts_due[node] == 0 {
                continue;
            }
            self.ghosts_due[node] &= !(out.ports.cluster.lamps.lamp_ids(number) | self.lamps_shown[node]);
            while self.ghosts_due[node] != 0 && self.bucket.holds(1) {
                let lamp = u8::try_from(self.ghosts_due[node].trailing_zeros()).unwrap_or(u8::MAX);
                if !self.spend_publish(out, &self.topics.lamp_availability_topic(number, lamp), PAYLOAD_OFFLINE, true) {
                    return;
                }
                self.ghosts_due[node] &= !bit(lamp);
            }
        }
    }

    #[inline(never)]
    fn sync_lamp(&mut self, out: &mut HaOut<'_>, node: u8, lamp: u8) -> bool {
        if !self.nodes[usize::from(node)].whole() {
            return true;
        }
        let read = out.ports.cluster.lamps.lamp(node, lamp);
        match read.as_ref().filter(|dto| dto.lamp.ha_entity_enabled && dto.home_assistant.is_some()) {
            Some(dto) => self.show_lamp(out, dto),
            None => self.retract_lamp(out, node, lamp),
        }
    }

    #[inline(never)]
    fn show_lamp(&mut self, out: &mut HaOut<'_>, dto: &ClusterLampDto) -> bool {
        let address = dto.cluster_address;
        let Some(ha) = dto.home_assistant.as_ref() else {
            return true;
        };
        let owner = self.take_owner(address.node, owner_of(ha, address));
        let held = self.lamps.get(&(address.node, address.lamp)).copied();
        if held.is_some_and(|mark| mark.owner != owner) && !self.retract_former(out, address) {
            return false;
        }
        let config = face_lamp_discovery_json(&self.topics, &self.device(), dto, ha);
        let mut mark = held.unwrap_or(LampMark { adapter: address.adapter, owner, config: 0, state: None, available: None });
        if mark.config != digest(&config) && !self.spend_publish(out, &ha.discovery_topic, &config, true) {
            return false;
        }
        mark.config = digest(&config);
        mark.owner = owner;
        self.lamps.insert((address.node, address.lamp), mark);
        self.lamps_shown[usize::from(address.node)] |= bit(address.lamp);
        self.show_availability(out, address, face_lamp_available(dto)) && self.show_state(out, dto)
    }

    fn take_owner(&mut self, node: u8, owner: Option<String>) -> u64 {
        let index = usize::from(node);
        let fresh = owner_digest(owner.as_deref());
        if owner_digest(self.owners[index].as_deref()) != fresh {
            self.former_owners[index] = self.owners[index].take();
            self.owners[index] = owner;
        }
        fresh
    }

    fn retract_former(&mut self, out: &mut HaOut<'_>, address: ClusterLampAddressDto) -> bool {
        let Some(former) = self.former_owners[usize::from(address.node)].as_deref() else {
            return true;
        };
        let topic = ha_identity_dto(former, &self.topics.discovery_prefix, address.adapter, address.lamp).discovery_topic;
        self.spend_publish(out, &topic, "", true)
    }

    fn show_availability(&mut self, out: &mut HaOut<'_>, address: ClusterLampAddressDto, available: bool) -> bool {
        let key = (address.node, address.lamp);
        if self.lamps.get(&key).is_some_and(|mark| mark.available == Some(available)) {
            return true;
        }
        if !self.spend_publish(out, &self.topics.lamp_availability_topic(address.node, address.lamp), availability(available), true) {
            return false;
        }
        if let Some(mark) = self.lamps.get_mut(&key) {
            mark.available = Some(available);
        }
        true
    }

    #[inline(never)]
    fn show_state(&mut self, out: &mut HaOut<'_>, dto: &ClusterLampDto) -> bool {
        let address = dto.cluster_address;
        let Some(state) = face_lamp_state_json(dto) else {
            return true;
        };
        let key = (address.node, address.lamp);
        if self.lamps.get(&key).is_some_and(|mark| mark.state == Some(digest(&state))) {
            return true;
        }
        let retain = out.settings.retain_state;
        if !self.spend_publish(out, &self.topics.lamp_topic(address, "state"), &state, retain) {
            return false;
        }
        if let Some(mark) = self.lamps.get_mut(&key) {
            mark.state = Some(digest(&state));
        }
        true
    }

    #[inline(never)]
    fn retract_lamp(&mut self, out: &mut HaOut<'_>, node: u8, lamp: u8) -> bool {
        let Some(mark) = self.lamps.get(&(node, lamp)).copied() else {
            return true;
        };
        let address = ClusterLampAddressDto { node, adapter: mark.adapter, lamp };
        let retracted = match self.owners[usize::from(node)].as_deref() {
            Some(owner) => {
                let topic = ha_identity_dto(owner, &self.topics.discovery_prefix, mark.adapter, lamp).discovery_topic;
                self.spend_publish(out, &topic, "", true)
                    && self.spend_publish(out, &self.topics.lamp_availability_topic(node, lamp), "", true)
                    && self.spend_publish(out, &self.topics.lamp_topic(address, "state"), "", true)
            }
            None => self.spend_publish(out, &self.topics.lamp_availability_topic(node, lamp), PAYLOAD_OFFLINE, true),
        };
        if retracted {
            self.lamps.remove(&(node, lamp));
            self.lamps_shown[usize::from(node)] &= !bit(lamp);
        }
        retracted
    }

    pub(super) fn spend_publish(&mut self, out: &mut HaOut<'_>, topic: &str, payload: &str, retain: bool) -> bool {
        self.bucket.spend();
        out.publish(topic, payload, retain)
    }
}
