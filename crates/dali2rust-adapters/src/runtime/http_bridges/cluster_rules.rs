use std::sync::Arc;

use dali2rust_cluster_runtime::{ClusterPresenceReadPort, command_refusal};
use dali2rust_cluster_runtime::inputs::{CachedInstance, ClusterInputsReadPort, DEVICE_SLOTS, INSTANCE_SLOTS};
use dali2rust_cluster_runtime::lamps::{CachedLampView, ClusterLampsReadPort};
use dali2rust_contracts::msg::{
    ClusterBirthMark, ClusterChannelKind, ClusterRecordKind, ClusterRecordRef, ClusterSourceClass, PowerState,
    RulesPartialCause,
};
use dali2rust_domain::dali::dev103::{OccupancyEvent, instance_type};
use dali2rust_rules_model::{InputRef, ReadScope};
use dali2rust_rules_runtime::{
    ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, LinkedGroups, MAX_OWN_PARTS, OwnPart,
    OwnParts, RulesClusterPort,
};
use dali2rust_views::http::cluster_info_state::{ClusterInfoHttpState, ClusterView};
use dali2rust_views::http::cluster_lamps_state::ClusterLampsHttpState;
use dali2rust_views::http::cluster_records_state::ClusterRecordDto;

pub(crate) fn heard_fresh(presence: &dyn ClusterPresenceReadPort, node: u8, mac: [u8; 6], fresh: bool) -> bool {
    fresh && presence.heard_node(node).is_some_and(|view| view.live && view.mac == mac)
}

pub(crate) struct RulesClusterBridge {
    pub info: Arc<dyn ClusterInfoHttpState>,
    pub lamps: Arc<dyn ClusterLampsHttpState>,
    pub lamp_cache: Arc<dyn ClusterLampsReadPort>,
    pub input_cache: Arc<dyn ClusterInputsReadPort>,
    pub presence: Arc<dyn ClusterPresenceReadPort>,
}

const fn reads_channels(mode: dali2rust_cluster_runtime::presence::OwnMode) -> bool {
    mode.bound()
}

const fn rules_record_ref(record: &ClusterRecordDto) -> ClusterRecordRef {
    let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
    ClusterRecordRef { number: record.number, mark }
}

fn rules_lamp_reading(view: &CachedLampView) -> Option<ClusterLampReading> {
    let state = view.state.filter(|state| !state.absent)?;
    let is_on = match state.power {
        PowerState::On => true,
        PowerState::Off => false,
        PowerState::Unknown => return None,
    };
    Some(ClusterLampReading { is_on, level: state.level, kelvin: state.colour.kelvin })
}

fn rules_input_reading(held: &CachedInstance) -> ClusterInputReading {
    let value = held.last.and_then(|last| last.value);
    let reading_of = |kind| (held.instance_type == Some(kind)).then_some(value).flatten();
    ClusterInputReading {
        occupied: reading_of(instance_type::OCCUPANCY).and_then(OccupancyEvent::from_info).map(|event| event.occupied),
        light: reading_of(instance_type::LIGHT_SENSOR),
    }
}

impl RulesClusterBridge {
    fn refusal_of(&self, channel: ClusterChannelKind) -> Option<RulesPartialCause> {
        let named = command_refusal(self.presence.own_status().mode, ClusterSourceClass::Rules, channel)?;
        Some(RulesPartialCause::from_name(named).unwrap_or(RulesPartialCause::ClusterSendFailed))
    }

    fn live(&self, node: u8) -> ClusterRead<()> {
        let heard = self.presence.heard_node(node).is_some_and(|view| view.live);
        heard.then_some(()).ok_or(RulesPartialCause::ClusterNodeSilent)
    }

    fn record(&self, kind: ClusterRecordKind, number: u8) -> ClusterRead<ClusterRecordDto> {
        ClusterView::read(self.info.as_ref()).record(kind, number).ok_or(RulesPartialCause::ClusterTargetUnknown)
    }

    fn cached_instance(&self, node: u8, input: InputRef) -> Option<CachedInstance> {
        let device = (0..DEVICE_SLOTS).find(|index| {
            self.input_cache.cached_input_device(node, *index).is_some_and(|held| {
                held.adapter == input.adapter_id && held.device == input.device_short_address
            })
        })?;
        (0..INSTANCE_SLOTS)
            .filter_map(|index| self.input_cache.cached_input_instance(node, device, index))
            .find(|held| held.instance == input.instance_number)
    }
}

impl RulesClusterPort for RulesClusterBridge {
    fn own_node(&self) -> u8 {
        self.lamps.own_node()
    }

    fn refusal(&self) -> Option<RulesPartialCause> {
        self.refusal_of(ClusterChannelKind::Lamps)
    }

    fn channel_refusal(&self, number: u8) -> Option<RulesPartialCause> {
        self.refusal_of(ClusterView::read(self.info.as_ref()).channel_kind(number))
    }

    fn lamp(&self, node: u8, adapter: u8, lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
        self.live(node)?;
        let view = self.lamp_cache.cached_lamp(node, adapter, lamp).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let fresh = heard_fresh(self.presence.as_ref(), node, view.mac, view.fresh);
        Ok(rules_lamp_reading(&view).filter(|_| fresh))
    }

    fn lamp_shared(&self, node: u8, adapter: u8, lamp: u8) -> Option<bool> {
        Some(self.lamp_cache.cached_lamp(node, adapter, lamp)?.info?.shared)
    }

    fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]) {
        let view = ClusterView::read(self.info.as_ref());
        for (slot, &(number, reads)) in out.iter_mut().zip(wanted) {
            *slot = channel_reading(&view, number, reads);
        }
    }

    fn scene(&self, number: u8) -> ClusterRead<ClusterRecordRef> {
        self.record(ClusterRecordKind::Scene, number).map(|record| rules_record_ref(&record))
    }

    fn input(&self, node: u8, input: InputRef) -> ClusterRead<ClusterInputReading> {
        self.live(node)?;
        let held = self.input_cache.inputs_held(node).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let instance = self.cached_instance(node, input).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let fresh = heard_fresh(self.presence.as_ref(), node, held.mac, held.fresh);
        Ok(if fresh { rules_input_reading(&instance) } else { ClusterInputReading::default() })
    }

    fn own_parts(&self, kind: ClusterRecordKind, number: u8) -> OwnParts {
        let mut parts = [None; MAX_OWN_PARTS];
        let view = ClusterView::read(self.info.as_ref());
        let own = view.node_parts(self.own_node(), kind).filter(|held| held.part.record.number == number);
        let local = own.filter_map(|held| Some(OwnPart { adapter: held.part.adapter, local: held.part.group.or(held.part.scene)? }));
        for (slot, part) in parts.iter_mut().zip(local) {
            *slot = Some(part);
        }
        parts
    }

    fn part_nodes(&self, kind: ClusterRecordKind, number: u8) -> u8 {
        ClusterView::read(self.info.as_ref()).part_nodes(kind, number)
    }

    fn linked_groups(&self) -> LinkedGroups {
        let mut linked = LinkedGroups::default();
        if reads_channels(self.presence.own_status().mode) {
            for (adapter, group, channel) in ClusterView::read(self.info.as_ref()).own_group_channels() {
                linked.link(adapter, group, channel);
            }
        }
        linked
    }
}

pub(super) fn channel_reading(view: &ClusterView<'_>, number: u8, reads: ReadScope) -> ClusterRead<ClusterChannelReading> {
    let Some(record) = view.record(ClusterRecordKind::Channel, number) else {
        let held = view.switch(number).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        return Ok(ClusterChannelReading { record: held.record, on: held.on });
    };
    let on = view.lamps_on(&record, reads == ReadScope::Reachable);
    Ok(ClusterChannelReading { record: rules_record_ref(&record), on })
}

#[cfg(test)]
mod tests {
    use dali2rust_cluster_runtime::presence::OwnMode;
    use dali2rust_contracts::msg::PowerState;

    use super::{reads_channels, rules_lamp_reading};

    fn cached_lamp(power: PowerState) -> dali2rust_cluster_runtime::lamps::CachedLampView {
        let state = dali2rust_cluster_runtime::frame::LampState {
            lamp: 0,
            power,
            level: Some(0),
            colour: dali2rust_cluster_runtime::frame::LampColour::default(),
            age_ms: None,
            source: None,
            absent: false,
        };
        dali2rust_cluster_runtime::lamps::CachedLampView {
            node: 1,
            adapter: 0,
            lamp: 0,
            mac: [0; 6],
            state: Some(state),
            info: None,
            fresh: true,
        }
    }

    #[test]
    fn a_neighbour_lamp_whose_power_is_unknown_reads_as_unknown_to_the_rules() {
        assert_eq!(rules_lamp_reading(&cached_lamp(PowerState::Unknown)), None);
        assert_eq!(rules_lamp_reading(&cached_lamp(PowerState::Off)).map(|reading| reading.is_on), Some(false));
        assert_eq!(rules_lamp_reading(&cached_lamp(PowerState::On)).map(|reading| reading.is_on), Some(true));
    }

    #[test]
    fn a_linked_group_reads_its_channel_only_while_the_cluster_socket_is_bound() {
        for mode in [OwnMode::Off, OwnMode::NoAddress, OwnMode::BindFailed] {
            assert!(!reads_channels(mode), "{mode:?} hears no neighbour: the group reads its own wire");
        }
        for mode in [OwnMode::Standby, OwnMode::Listening, OwnMode::Waiting, OwnMode::Running] {
            assert!(reads_channels(mode), "{mode:?} hears or will hear the neighbours");
        }
    }
}
