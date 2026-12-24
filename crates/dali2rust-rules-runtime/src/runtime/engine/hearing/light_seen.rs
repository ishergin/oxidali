use std::collections::BTreeMap;

use dali2rust_rules_model::InputRef;

use crate::runtime::engine::input::{EngineInput as In, InputEventKind};
use crate::runtime::engine::world::{WorldSnapshot, INPUT_VALUE_MASK_10BIT};
use crate::runtime::funnel::unheard;

type Instance = (u8, u8, u8);

#[derive(Debug, Default)]
pub(crate) struct LightSeen {
    own: BTreeMap<Instance, u16>,
    of_neighbours: BTreeMap<(u8, Instance), u16>,
}

const fn instance_of(input: &InputRef) -> Instance {
    (input.adapter_id, input.device_short_address, input.instance_number)
}

const fn is_a_light_report(kind: InputEventKind) -> bool {
    matches!(kind, InputEventKind::LightCrossedAbove | InputEventKind::LightCrossedBelow)
}

fn note<K: Ord>(seen: &mut BTreeMap<K, u16>, key: K, value: u16) {
    if value == INPUT_VALUE_MASK_10BIT {
        seen.remove(&key);
    } else {
        seen.insert(key, value);
    }
}

impl LightSeen {
    pub fn locally(&self, input: &InputRef) -> Option<u16> {
        self.own.get(&instance_of(input)).copied()
    }

    pub fn at(&self, node: u8, input: &InputRef) -> Option<u16> {
        self.of_neighbours.get(&(node, instance_of(input))).copied()
    }

    pub fn note(&mut self, input: &In<'_>) {
        match *input {
            In::ClusterInputEvent { node, adapter_id, short_address, instance_number: Some(number), kind, value, .. }
                if is_a_light_report(kind) =>
            {
                note(&mut self.of_neighbours, (node, (adapter_id, short_address, number)), value);
            }
            In::InputEvent { adapter_id, short_address: Some(short), instance_number: Some(number), kind, value, .. }
                if is_a_light_report(kind) =>
            {
                note(&mut self.own, (adapter_id, short, number), value);
            }
            _ => {}
        }
    }

    pub fn forget_the_silent(&mut self, world: &WorldSnapshot) {
        let port = world.cluster();
        self.of_neighbours.retain(|&(node, (adapter_id, device_short_address, instance_number)), _| {
            let input = InputRef { adapter_id, device_short_address, instance_number };
            port.is_some_and(|port| !unheard(port.input(node, input)))
        });
    }
}
