use dali2rust_api::ha::face::{face_lamp_available, face_lamp_discovery_json, face_lamp_state_json};
use dali2rust_api::http::cluster_lamps_state::{ha_identity_dto, ClusterLampAddressDto, ClusterLampDto, ClusterLampHaDto};

use super::{digest, FaceSync, LampMark, NODES};
use crate::runtime::ha_out::HaOut;
use crate::runtime::session::{PAYLOAD_OFFLINE, PAYLOAD_ONLINE};

const LAMP_PUBLISHES: u32 = 3;

const fn bit(lamp: u8) -> u64 {
    1_u64 << (lamp & 63)
}

fn owner_of(ha: &ClusterLampHaDto, address: ClusterLampAddressDto) -> Option<String> {
    let suffix = format!("_a{}_vl_{}", address.adapter, address.lamp);
    ha.unique_id.strip_suffix(suffix.as_str()).map(str::to_owned)
}

impl FaceSync {
    pub(super) fn sync_lamps(&mut self, out: &mut HaOut<'_>, reads: &mut u32) {
        for node in 0..NODES {
            while self.lamps_due[node] != 0 {
                if *reads == 0 || !self.bucket.holds(LAMP_PUBLISHES) {
                    return;
                }
                *reads -= 1;
                let lamp = u8::try_from(self.lamps_due[node].trailing_zeros()).unwrap_or(u8::MAX);
                if self.sync_lamp(out, u8::try_from(node).unwrap_or(u8::MAX), lamp) {
                    self.lamps_due[node] &= !bit(lamp);
                }
            }
        }
    }

    #[inline(never)]
    fn sync_lamp(&mut self, out: &mut HaOut<'_>, node: u8, lamp: u8) -> bool {
        let whole = self.nodes[usize::from(node)].whole();
        let read = out.ports.cluster.lamps.lamp(node, lamp);
        let shown = read.as_ref().filter(|dto| dto.lamp.ha_entity_enabled && dto.home_assistant.is_some());
        match (shown, whole) {
            (Some(dto), true) => self.show_lamp(out, dto),
            (None, true) => self.retract_lamp(out, node, lamp),
            (_, false) => self.lamp_unavailable(out, node, lamp),
        }
    }

    #[inline(never)]
    fn show_lamp(&mut self, out: &mut HaOut<'_>, dto: &ClusterLampDto) -> bool {
        let address = dto.cluster_address;
        let Some(ha) = dto.home_assistant.as_ref() else {
            return true;
        };
        self.owners[usize::from(address.node)] = owner_of(ha, address);
        let config = face_lamp_discovery_json(&self.topics, &self.device(), dto, ha);
        let held = self.lamps.get(&(address.node, address.lamp)).copied();
        let mut mark = held.unwrap_or(LampMark { adapter: address.adapter, config: 0, state: None, available: false });
        let shown = held.is_some() && mark.config == digest(&config);
        if !shown && !self.spend_publish(out, &ha.discovery_topic, &config, true) {
            return false;
        }
        mark.config = digest(&config);
        self.lamps.insert((address.node, address.lamp), mark);
        self.lamps_shown[usize::from(address.node)] |= bit(address.lamp);
        let available = self.show_availability(out, address, face_lamp_available(dto), held.is_none());
        available && self.show_state(out, dto)
    }

    fn show_availability(&mut self, out: &mut HaOut<'_>, address: ClusterLampAddressDto, available: bool, fresh: bool) -> bool {
        let key = (address.node, address.lamp);
        if !fresh && self.lamps.get(&key).is_some_and(|mark| mark.available == available) {
            return true;
        }
        let payload = if available { PAYLOAD_ONLINE } else { PAYLOAD_OFFLINE };
        if !self.spend_publish(out, &self.topics.lamp_topic(address, "availability"), payload, true) {
            return false;
        }
        if let Some(mark) = self.lamps.get_mut(&key) {
            mark.available = available;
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

    fn lamp_unavailable(&mut self, out: &mut HaOut<'_>, node: u8, lamp: u8) -> bool {
        let Some(mark) = self.lamps.get(&(node, lamp)).copied() else {
            return true;
        };
        let address = ClusterLampAddressDto { node, adapter: mark.adapter, lamp };
        self.show_availability(out, address, false, false)
    }

    #[inline(never)]
    fn retract_lamp(&mut self, out: &mut HaOut<'_>, node: u8, lamp: u8) -> bool {
        let Some(mark) = self.lamps.get(&(node, lamp)).copied() else {
            return true;
        };
        let Some(owner) = self.owners[usize::from(node)].as_deref() else {
            return true;
        };
        let address = ClusterLampAddressDto { node, adapter: mark.adapter, lamp };
        let topic = ha_identity_dto(owner, &self.topics.discovery_prefix, mark.adapter, lamp).discovery_topic;
        let retracted = self.spend_publish(out, &topic, "", true)
            && self.spend_publish(out, &self.topics.lamp_topic(address, "availability"), "", true)
            && self.spend_publish(out, &self.topics.lamp_topic(address, "state"), "", true);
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
