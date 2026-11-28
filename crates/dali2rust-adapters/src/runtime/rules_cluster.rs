use std::sync::Arc;

use dali2rust_api::http::cluster_info_state::{ClusterInfoHttpState, ClusterView};
use dali2rust_api::http::cluster_lamps_state::ClusterLampsHttpState;
use dali2rust_api::http::cluster_records_state::ClusterRecordDto;
use dali2rust_cluster_runtime::inputs::{CachedInstance, ClusterInputsReadPort, DEVICE_SLOTS, INSTANCE_SLOTS};
use dali2rust_cluster_runtime::lamps::{CachedLampView, ClusterLampsReadPort};
use dali2rust_cluster_runtime::ClusterPresenceReadPort;
use dali2rust_contracts::msg::{
    ClusterBirthMark, ClusterRecordKind, ClusterRecordRef, PowerState, RulesPartialCause,
};
use dali2rust_domain::dali::dev103::{instance_type, OccupancyEvent};
use dali2rust_rules_model::InputRef;
use dali2rust_rules_runtime::{
    ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, OwnPart, OwnParts, RulesClusterPort,
    MAX_OWN_PARTS,
};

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

const fn record_ref(record: &ClusterRecordDto) -> ClusterRecordRef {
    let mark = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
    ClusterRecordRef { number: record.number, mark }
}

fn lamp_reading(view: &CachedLampView) -> Option<ClusterLampReading> {
    let state = view.state.filter(|state| !state.absent)?;
    Some(ClusterLampReading { is_on: state.power == PowerState::On, level: state.level, kelvin: state.colour.kelvin })
}

fn input_reading(held: &CachedInstance) -> ClusterInputReading {
    let value = held.last.and_then(|last| last.value);
    let reading_of = |kind| (held.instance_type == Some(kind)).then_some(value).flatten();
    ClusterInputReading {
        occupied: reading_of(instance_type::OCCUPANCY).and_then(OccupancyEvent::from_info).map(|event| event.occupied),
        light: reading_of(instance_type::LIGHT_SENSOR),
    }
}

impl RulesClusterBridge {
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
        let named = self.lamps.command_refusal()?;
        Some(RulesPartialCause::from_name(named).unwrap_or(RulesPartialCause::ClusterNotRunning))
    }

    fn lamp(&self, node: u8, adapter: u8, lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
        self.live(node)?;
        let view = self.lamp_cache.cached_lamp(node, adapter, lamp).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let fresh = heard_fresh(self.presence.as_ref(), node, view.mac, view.fresh);
        Ok(lamp_reading(&view).filter(|_| fresh))
    }

    fn channel(&self, number: u8) -> ClusterRead<ClusterChannelReading> {
        let view = ClusterView::read(self.info.as_ref());
        let record = view.record(ClusterRecordKind::Channel, number).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let any_on = view.channel_state(&record).on;
        Ok(ClusterChannelReading { record: record_ref(&record), any_on })
    }

    fn scene(&self, number: u8) -> ClusterRead<ClusterRecordRef> {
        self.record(ClusterRecordKind::Scene, number).map(|record| record_ref(&record))
    }

    fn input(&self, node: u8, input: InputRef) -> ClusterRead<ClusterInputReading> {
        self.live(node)?;
        let held = self.input_cache.inputs_held(node).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let instance = self.cached_instance(node, input).ok_or(RulesPartialCause::ClusterTargetUnknown)?;
        let fresh = heard_fresh(self.presence.as_ref(), node, held.mac, held.fresh);
        Ok(if fresh { input_reading(&instance) } else { ClusterInputReading::default() })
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
}
