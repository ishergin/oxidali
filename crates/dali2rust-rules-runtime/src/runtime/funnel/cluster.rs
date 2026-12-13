use std::collections::HashMap;

use dali2rust_contracts::msg::{
    BusEventPayload, ClusterCommandHintEvent, ClusterInputEventObservedEvent, ClusterRecordRef, RulesPartialCause,
};

use dali2rust_rules_model::{InputRef, ReadScope};

use super::event_kinds;
use crate::runtime::cluster_port::{ClusterChannelReading, ClusterRead, LinkedGroups, RulesClusterPort};
use crate::runtime::engine::EngineInput;
pub(crate) use crate::runtime::engine::ClusterWatch;

type GroupKey = (u8, u16, ReadScope);
type ChannelKey = (u8, ReadScope);
type Baseline = (ClusterRecordRef, bool);

#[derive(Default)]
pub(super) struct ClusterFunnel {
    watch: ClusterWatch,
    lamps: HashMap<(u8, u8, u8), (bool, Option<u8>)>,
    channels: HashMap<ChannelKey, Baseline>,
    groups: HashMap<GroupKey, Baseline>,
    occupied: HashMap<(u8, u8, u8, u8), bool>,
}

impl ClusterFunnel {
    pub(super) fn set_watch(&mut self, watch: ClusterWatch) {
        self.lamps.retain(|key, _| watch.lamps.contains(key));
        self.channels.retain(|key, _| watch.channels.contains(key));
        self.groups.retain(|key, _| watch.groups.contains(key));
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
        self.forget_unheard_occupancy(port);
        let mut inputs = self.lamp_edges(port);
        let linked = if self.watch.groups.is_empty() { LinkedGroups::default() } else { port.linked_groups() };
        let sweep = ChannelSweep::read(port, &self.watch, &linked);
        inputs.extend(self.channel_edges(&sweep));
        inputs.extend(self.group_edges(&linked, &sweep));
        inputs
    }

    fn forget_unheard_occupancy(&mut self, port: &dyn RulesClusterPort) {
        self.occupied.retain(|&(node, adapter_id, device_short_address, instance_number), _| {
            let input = InputRef { adapter_id, device_short_address, instance_number };
            !unheard(port.input(node, input))
        });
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

    fn channel_edges<'a>(&mut self, sweep: &ChannelSweep) -> Vec<EngineInput<'a>> {
        let mut inputs = Vec::new();
        for &key in &self.watch.channels {
            let (channel, reads) = key;
            let Some((was_any_on, any_on)) = sweep.get(key).and_then(|reading| next_baseline(&mut self.channels, key, reading)) else {
                continue;
            };
            if was_any_on != any_on {
                inputs.push(EngineInput::ClusterChannelChanged { channel, reads, any_on, was_any_on });
            }
        }
        inputs
    }

    fn group_edges<'a>(&mut self, linked: &LinkedGroups, sweep: &ChannelSweep) -> Vec<EngineInput<'a>> {
        let Self { watch, groups, .. } = self;
        watch.groups.iter().filter_map(|&key| group_edge(groups, linked, sweep, key)).collect()
    }
}

struct ChannelSweep {
    wanted: Vec<ChannelKey>,
    readings: Vec<ClusterRead<ClusterChannelReading>>,
}

impl ChannelSweep {
    fn read(port: &dyn RulesClusterPort, watch: &ClusterWatch, linked: &LinkedGroups) -> Self {
        let linked = watch.groups.iter().filter_map(|&(adapter, group, reads)| Some((linked.channel(adapter, group)?, reads)));
        let mut wanted: Vec<ChannelKey> = Vec::new();
        for key in watch.channels.iter().copied().chain(linked) {
            if !wanted.contains(&key) {
                wanted.push(key);
            }
        }
        let mut readings = vec![Err(RulesPartialCause::ClusterTargetUnknown); wanted.len()];
        if !wanted.is_empty() {
            port.channels(&wanted, &mut readings);
        }
        Self { wanted, readings }
    }

    fn get(&self, key: ChannelKey) -> Option<ClusterRead<ClusterChannelReading>> {
        let index = self.wanted.iter().position(|held| *held == key)?;
        self.readings.get(index).copied()
    }
}

fn next_baseline<K: Copy + Eq + std::hash::Hash>(
    held: &mut HashMap<K, Baseline>,
    key: K,
    reading: ClusterRead<ClusterChannelReading>,
) -> Option<(bool, bool)> {
    let Ok(reading) = reading else {
        held.remove(&key);
        return None;
    };
    if held.get(&key).is_some_and(|(record, _)| *record != reading.record) {
        held.remove(&key);
    }
    let any_on = reading.on?;
    let (_, was_any_on) = held.insert(key, (reading.record, any_on))?;
    Some((was_any_on, any_on))
}

fn group_edge<'a>(groups: &mut HashMap<GroupKey, Baseline>, linked: &LinkedGroups, sweep: &ChannelSweep, key: GroupKey) -> Option<EngineInput<'a>> {
    let (adapter_id, group_id, reads) = key;
    let Some(channel) = linked.channel(adapter_id, group_id) else {
        groups.remove(&key);
        return None;
    };
    let reading = sweep.get((channel, reads)).unwrap_or(Err(RulesPartialCause::ClusterTargetUnknown));
    let (was_any_on, any_on) = next_baseline(groups, key, reading)?;
    (was_any_on != any_on).then_some(EngineInput::LinkedGroupChanged { adapter_id, group_id, channel, reads, any_on, was_any_on })
}

pub(crate) fn unheard<T>(read: ClusterRead<T>) -> bool {
    matches!(read, Err(cause) if cause != RulesPartialCause::ClusterTargetUnknown)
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

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::sync::Mutex;

    use dali2rust_contracts::msg::{
        ClusterBirthMark, ClusterRecordKind, ClusterRecordRef, InputEventKind as WireKind, RulesPartialCause,
    };
    use super::*;
    use dali2rust_rules_model::ReadScope;
    use crate::runtime::cluster_port::{
        ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, OwnParts, MAX_OWN_PARTS,
    };
    use crate::runtime::engine::InputEventKind;

    const NODE: u8 = 2;
    const CHANNEL: u8 = 3;
    const LIT: ClusterLampReading = ClusterLampReading { is_on: true, level: Some(200), kelvin: None };
    const DARK: ClusterLampReading = ClusterLampReading { is_on: false, level: Some(0), kelvin: None };

    const LINKED_GROUP: u8 = 5;

    struct Port(Mutex<(ClusterRead<Option<ClusterLampReading>>, Option<bool>)>, Calls);

    #[derive(Default)]
    struct Calls {
        channels: AtomicU32,
        wanted: AtomicU32,
        linked: AtomicU32,
    }

    fn port(lamp: ClusterRead<Option<ClusterLampReading>>, channel: Option<bool>) -> Port {
        Port(Mutex::new((lamp, channel)), Calls::default())
    }

    impl Port {
        fn set(&self, lamp: ClusterRead<Option<ClusterLampReading>>, channel: Option<bool>) {
            *self.0.lock().expect("port") = (lamp, channel);
        }

        fn calls(&self) -> (u32, u32, u32) {
            let calls = &self.1;
            (calls.channels.load(Relaxed), calls.wanted.load(Relaxed), calls.linked.load(Relaxed))
        }
    }

    impl RulesClusterPort for Port {
        fn own_node(&self) -> u8 {
            1
        }
        fn refusal(&self) -> Option<RulesPartialCause> {
            None
        }
        fn lamp(&self, _node: u8, _adapter: u8, _lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
            self.0.lock().expect("port").0
        }
        fn lamp_shared(&self, _node: u8, _adapter: u8, _lamp: u8) -> Option<bool> {
            None
        }
        fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]) {
            self.1.channels.fetch_add(1, Relaxed);
            self.1.wanted.fetch_add(u32::try_from(wanted.len()).unwrap_or(u32::MAX), Relaxed);
            let mark = ClusterBirthMark { generation: 1, nonce: 1 };
            let on = self.0.lock().expect("port").1;
            for (slot, &(number, _)) in out.iter_mut().zip(wanted) {
                *slot = Ok(ClusterChannelReading { record: ClusterRecordRef { number, mark }, on });
            }
        }
        fn scene(&self, _number: u8) -> ClusterRead<ClusterRecordRef> {
            Err(RulesPartialCause::ClusterTargetUnknown)
        }
        fn input(&self, _node: u8, _input: InputRef) -> ClusterRead<ClusterInputReading> {
            let held = self.0.lock().expect("port").0;
            let known = held?.ok_or(RulesPartialCause::ClusterTargetUnknown)?;
            Ok(ClusterInputReading { occupied: Some(known.is_on), light: None })
        }
        fn own_parts(&self, _kind: ClusterRecordKind, _number: u8) -> OwnParts {
            [None; MAX_OWN_PARTS]
        }
        fn part_nodes(&self, _kind: ClusterRecordKind, _number: u8) -> u8 {
            0
        }
        fn linked_groups(&self) -> LinkedGroups {
            self.1.linked.fetch_add(1, Relaxed);
            let mut linked = LinkedGroups::default();
            linked.link(0, LINKED_GROUP, CHANNEL);
            linked
        }
    }

    fn watching() -> ClusterFunnel {
        let mut funnel = ClusterFunnel::default();
        funnel.set_watch(ClusterWatch { lamps: vec![(NODE, 0, 6), (1, 0, 6)], channels: vec![(CHANNEL, ReadScope::Cluster)], groups: Vec::new() });
        funnel
    }

    fn edges(funnel: &mut ClusterFunnel, port: &Port) -> usize {
        funnel.edges(port).len()
    }

    #[test]
    fn only_a_change_between_two_known_values_is_an_edge() {
        let port = port(Ok(Some(LIT)), Some(true));
        let mut funnel = watching();
        assert_eq!(edges(&mut funnel, &port), 0, "the first known value is the baseline");
        assert_eq!(edges(&mut funnel, &port), 0, "a refresh with the same value is no edge");
        port.set(Ok(Some(DARK)), Some(false));
        let moved = funnel.edges(&port);
        assert!(matches!(moved[0], EngineInput::ClusterLampChanged { was_on: true, is_on: false, node: NODE, .. }), "{moved:?}");
        assert!(matches!(moved[1], EngineInput::ClusterChannelChanged { was_any_on: true, any_on: false, .. }), "{moved:?}");
        assert_eq!(moved.len(), 2, "the own node is never read as a neighbour");
    }

    #[test]
    fn a_sweep_reads_the_links_once_and_every_channel_reading_in_one_call() {
        let port = port(Ok(None), Some(false));
        let mut funnel = ClusterFunnel::default();
        edges(&mut funnel, &port);
        assert_eq!(port.calls(), (0, 0, 0), "nothing watched, nothing read");
        let groups = vec![
            (0, u16::from(LINKED_GROUP), ReadScope::Cluster),
            (0, u16::from(LINKED_GROUP), ReadScope::Reachable),
            (0, u16::from(LINKED_GROUP) + 1, ReadScope::Cluster),
        ];
        let channels = vec![(CHANNEL, ReadScope::Cluster), (CHANNEL, ReadScope::Reachable)];
        funnel.set_watch(ClusterWatch { lamps: Vec::new(), channels, groups });
        edges(&mut funnel, &port);
        port.set(Ok(None), Some(true));
        assert_eq!(edges(&mut funnel, &port), 4, "two channel and two linked-group edges");
        assert_eq!(port.calls(), (2, 4, 2), "one links read and one call of two distinct readings per sweep");
    }

    #[test]
    fn a_lamp_that_goes_unknown_drops_its_baseline_so_its_return_fires_nothing() {
        let port = port(Ok(Some(DARK)), Some(false));
        let mut funnel = watching();
        edges(&mut funnel, &port);
        port.set(Err(RulesPartialCause::ClusterNodeSilent), Some(false));
        assert_eq!(edges(&mut funnel, &port), 0);
        port.set(Ok(Some(LIT)), Some(false));
        assert_eq!(edges(&mut funnel, &port), 0, "a neighbour that returns lit is a new baseline");
        port.set(Ok(None), Some(false));
        edges(&mut funnel, &port);
        port.set(Ok(Some(DARK)), Some(false));
        assert_eq!(edges(&mut funnel, &port), 0, "a stale reading is unknown too");
    }

    #[test]
    fn a_channel_keeps_its_last_known_value_across_an_unknown_one() {
        let port = port(Ok(None), Some(false));
        let mut funnel = watching();
        edges(&mut funnel, &port);
        port.set(Ok(None), None);
        assert_eq!(edges(&mut funnel, &port), 0, "unknown is no edge");
        port.set(Ok(None), Some(true));
        let moved = funnel.edges(&port);
        assert!(matches!(moved[..], [EngineInput::ClusterChannelChanged { was_any_on: false, any_on: true, .. }]), "{moved:?}");
        port.set(Ok(None), None);
        edges(&mut funnel, &port);
        port.set(Ok(None), Some(true));
        assert_eq!(edges(&mut funnel, &port), 0, "back to the value it held before the gap");
    }

    fn occupancy(typed_value: u16) -> ClusterInputEventObservedEvent {
        ClusterInputEventObservedEvent {
            node: NODE,
            registry_adapter_id: 0,
            short_address: 3,
            instance_number: Some(0),
            instance_type: Some(3),
            instance_groups: [None; 3],
            scheme: 0,
            event_info: 0,
            typed: WireKind::Occupancy,
            typed_value,
            received_at_mono_ms: 0,
        }
    }

    fn kinds(funnel: &mut ClusterFunnel, typed_value: u16) -> Vec<InputEventKind> {
        funnel
            .input(&occupancy(typed_value))
            .into_iter()
            .filter_map(|input| match input {
                EngineInput::ClusterInputEvent { kind, .. } => Some(kind),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn occupancy_is_inferred_from_a_neighbour_s_reports_with_the_first_as_an_edge() {
        let mut funnel = ClusterFunnel::default();
        assert_eq!(kinds(&mut funnel, 0b11), [InputEventKind::Movement, InputEventKind::BecameOccupied]);
        assert_eq!(kinds(&mut funnel, 0b10), [InputEventKind::NoMovement]);
        assert_eq!(kinds(&mut funnel, 0b00), [InputEventKind::NoMovement, InputEventKind::BecameVacant]);
        assert_eq!(kinds(&mut funnel, 0b11), [InputEventKind::Movement, InputEventKind::BecameOccupied]);
    }

    #[test]
    fn a_neighbour_that_falls_silent_while_occupied_and_returns_occupied_reports_a_new_edge() {
        let port = port(Ok(Some(LIT)), Some(true));
        let mut funnel = ClusterFunnel::default();
        kinds(&mut funnel, 0b11);
        port.set(Err(RulesPartialCause::ClusterNodeSilent), None);
        edges(&mut funnel, &port);
        port.set(Ok(Some(LIT)), Some(true));
        edges(&mut funnel, &port);
        assert_eq!(
            kinds(&mut funnel, 0b11),
            [InputEventKind::Movement, InputEventKind::BecameOccupied],
            "the silence forgot the occupancy"
        );
    }

    #[test]
    fn a_neighbour_s_first_still_repeat_is_no_edge() {
        let mut funnel = ClusterFunnel::default();
        assert_eq!(kinds(&mut funnel, 0b110), [InputEventKind::OccupancyRepeat]);
        assert_eq!(kinds(&mut funnel, 0b00), [InputEventKind::NoMovement, InputEventKind::BecameVacant]);
    }

    #[test]
    fn a_neighbour_instance_missing_from_its_inventory_keeps_its_occupancy() {
        let port = port(Ok(None), None);
        let mut funnel = ClusterFunnel::default();
        kinds(&mut funnel, 0b11);
        edges(&mut funnel, &port);
        assert_eq!(kinds(&mut funnel, 0b11), [InputEventKind::Movement], "the kept occupancy makes a repeat no edge");
    }
}
