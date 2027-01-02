use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind, ClusterRecordRef};
use dali2rust_rules_model::{InputRef, ReadScope};
use dali2rust_rules_runtime::{
    ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, ClusterReader, LinkedGroups, OwnPart,
    OwnParts, PartialReason, RulesClusterPort, WorldSnapshot, MAX_OWN_PARTS,
};

pub const OWN: u8 = 1;
pub const FAR: u8 = 2;
pub const CHANNEL: u8 = 3;
pub const SCENE: u8 = 1;
pub const LAMP: u8 = 6;
pub const MARK: ClusterBirthMark = ClusterBirthMark { generation: 7, nonce: 9 };

#[derive(Default)]
pub struct Cluster {
    pub refusal: Option<PartialReason>,
    pub silent: Vec<u8>,
    pub lamps: HashMap<(u8, u8, u8), Option<ClusterLampReading>>,
    pub not_shared: Vec<(u8, u8, u8)>,
    pub channels: HashMap<u8, Option<bool>>,
    pub switches: Vec<u8>,
    pub scenes: Vec<u8>,
    pub inputs: HashMap<(u8, u8, u8), ClusterInputReading>,
    pub own_groups: Vec<(u8, u8)>,
    pub linked: Vec<(u8, u8)>,
    pub own_scenes: Vec<(u8, u8)>,
    pub part_nodes: u8,
}

#[derive(Clone, Default)]
pub struct FakePort(Arc<Mutex<Cluster>>);

impl FakePort {
    pub fn with(&self, edit: impl FnOnce(&mut Cluster)) {
        edit(&mut self.0.lock().expect("fake port"));
    }
}

pub const fn record(number: u8) -> ClusterRecordRef {
    ClusterRecordRef { number, mark: MARK }
}

impl RulesClusterPort for FakePort {
    fn own_node(&self) -> u8 {
        OWN
    }

    fn refusal(&self) -> Option<PartialReason> {
        self.0.lock().expect("fake port").refusal
    }

    fn channel_refusal(&self, number: u8) -> Option<PartialReason> {
        let held = self.0.lock().expect("fake port");
        held.refusal.filter(|_| !held.switches.contains(&number))
    }

    fn lamp(&self, node: u8, adapter: u8, lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
        let held = self.0.lock().expect("fake port");
        if held.silent.contains(&node) {
            return Err(PartialReason::ClusterNodeSilent);
        }
        held.lamps.get(&(node, adapter, lamp)).copied().ok_or(PartialReason::ClusterTargetUnknown)
    }

    fn lamp_shared(&self, node: u8, adapter: u8, lamp: u8) -> Option<bool> {
        let held = self.0.lock().expect("fake port");
        held.lamps.contains_key(&(node, adapter, lamp)).then(|| !held.not_shared.contains(&(node, adapter, lamp)))
    }

    fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]) {
        let held = self.0.lock().expect("fake port");
        for (slot, &(number, _)) in out.iter_mut().zip(wanted) {
            let on = held.channels.get(&number).copied().ok_or(PartialReason::ClusterTargetUnknown);
            *slot = on.map(|on| ClusterChannelReading { record: record(number), on });
        }
    }

    fn scene(&self, number: u8) -> ClusterRead<ClusterRecordRef> {
        let held = self.0.lock().expect("fake port");
        held.scenes.contains(&number).then_some(record(number)).ok_or(PartialReason::ClusterTargetUnknown)
    }

    fn input(&self, node: u8, input: InputRef) -> ClusterRead<ClusterInputReading> {
        let held = self.0.lock().expect("fake port");
        if held.silent.contains(&node) {
            return Err(PartialReason::ClusterNodeSilent);
        }
        let key = (node, input.device_short_address, input.instance_number);
        held.inputs.get(&key).copied().ok_or(PartialReason::ClusterTargetUnknown)
    }

    fn own_parts(&self, kind: ClusterRecordKind, _number: u8) -> OwnParts {
        let mut parts = [None; MAX_OWN_PARTS];
        let held = self.0.lock().expect("fake port");
        let own = if kind == ClusterRecordKind::Channel { &held.own_groups } else { &held.own_scenes };
        for (slot, (adapter, local)) in own.iter().enumerate() {
            parts[slot] = Some(OwnPart { adapter: *adapter, local: *local });
        }
        parts
    }

    fn part_nodes(&self, _kind: ClusterRecordKind, _number: u8) -> u8 {
        self.0.lock().expect("fake port").part_nodes
    }

    fn linked_groups(&self) -> LinkedGroups {
        let mut linked = LinkedGroups::default();
        for (adapter, group) in &self.0.lock().expect("fake port").linked {
            linked.link(*adapter, *group, CHANNEL);
        }
        linked
    }
}

pub fn known_cluster() -> FakePort {
    let port = FakePort::default();
    port.with(|c| {
        c.lamps.insert((FAR, 0, LAMP), Some(ClusterLampReading { is_on: true, level: Some(100), kelvin: Some(3000) }));
        c.channels.insert(CHANNEL, Some(true));
        c.scenes.push(SCENE);
    });
    port
}

pub fn world(port: &FakePort, now_ms: u64) -> WorldSnapshot {
    WorldSnapshot { cluster: Some(ClusterReader(Arc::new(port.clone()))), ..WorldSnapshot::empty(now_ms) }
}
