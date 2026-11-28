use std::collections::HashMap;

use dali2rust_contracts::msg::{BusEventPayload, ClusterCommandHintEvent, ClusterInputEventObservedEvent};

use super::event_kinds;
use crate::runtime::cluster_port::RulesClusterPort;
use crate::runtime::engine::EngineInput;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ClusterWatch {
    pub lamps: Vec<(u8, u8, u8)>,
    pub channels: Vec<u8>,
}

#[derive(Default)]
pub(super) struct ClusterFunnel {
    watch: ClusterWatch,
    lamps: HashMap<(u8, u8, u8), (bool, Option<u8>)>,
    channels: HashMap<u8, bool>,
    occupied: HashMap<(u8, u8, u8, u8), bool>,
}

impl ClusterFunnel {
    pub(super) fn set_watch(&mut self, watch: ClusterWatch) {
        self.lamps.retain(|key, _| watch.lamps.contains(key));
        self.channels.retain(|key, _| watch.channels.contains(key));
        self.watch = watch;
    }

    pub(super) fn map<'a>(&mut self, payload: &'a BusEventPayload) -> Vec<EngineInput<'a>> {
        match payload {
            BusEventPayload::ClusterCommandHintEvent(hint) => vec![seen(hint)],
            BusEventPayload::ClusterInputEventObservedEvent(ev) => self.input(ev),
            _ => Vec::new(),
        }
    }

    fn input<'a>(&mut self, ev: &ClusterInputEventObservedEvent) -> Vec<EngineInput<'a>> {
        let key = ev.instance_number.map(|instance| (ev.node, ev.registry_adapter_id, ev.short_address, instance));
        event_kinds(ev.typed, ev.typed_value, ev.event_info, &mut self.occupied, key)
            .into_iter()
            .map(|(kind, value)| EngineInput::ClusterInputEvent {
                node: ev.node,
                adapter_id: ev.registry_adapter_id,
                short_address: ev.short_address,
                instance_number: ev.instance_number,
                instance_type: ev.instance_type,
                instance_groups: ev.instance_groups,
                kind,
                value,
            })
            .collect()
    }

    pub(super) fn edges<'a>(&mut self, port: &dyn RulesClusterPort) -> Vec<EngineInput<'a>> {
        let mut inputs = self.lamp_edges(port);
        inputs.extend(self.channel_edges(port));
        inputs
    }

    fn lamp_edges<'a>(&mut self, port: &dyn RulesClusterPort) -> Vec<EngineInput<'a>> {
        let own = port.own_node();
        let mut inputs = Vec::new();
        for &(node, adapter_id, lamp) in self.watch.lamps.iter().filter(|(node, ..)| *node != own) {
            let key = (node, adapter_id, lamp);
            let Ok(Some(reading)) = port.lamp(node, adapter_id, lamp) else {
                self.lamps.remove(&key);
                continue;
            };
            let now = (reading.is_on, reading.level);
            match self.lamps.insert(key, now) {
                Some((was_on, previous_level)) if (was_on, previous_level) != now => {
                    inputs.push(EngineInput::ClusterLampChanged {
                        node,
                        adapter_id,
                        lamp,
                        is_on: reading.is_on,
                        level: reading.level,
                        was_on,
                        previous_level,
                    });
                }
                _ => {}
            }
        }
        inputs
    }

    fn channel_edges<'a>(&mut self, port: &dyn RulesClusterPort) -> Vec<EngineInput<'a>> {
        let mut inputs = Vec::new();
        for &channel in &self.watch.channels {
            let Some(any_on) = port.channel(channel).ok().and_then(|reading| reading.any_on) else {
                self.channels.remove(&channel);
                continue;
            };
            match self.channels.insert(channel, any_on) {
                Some(was_any_on) if was_any_on != any_on => {
                    inputs.push(EngineInput::ClusterChannelChanged { channel, any_on, was_any_on });
                }
                _ => {}
            }
        }
        inputs
    }
}

const fn seen<'a>(hint: &ClusterCommandHintEvent) -> EngineInput<'a> {
    EngineInput::ClusterCommandSeen {
        node: hint.node,
        outgoing: hint.outgoing,
        source: hint.source,
        depth: hint.chain_depth,
        target: hint.target,
    }
}
