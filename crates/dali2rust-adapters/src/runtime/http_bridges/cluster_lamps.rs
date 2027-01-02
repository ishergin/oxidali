use std::sync::Arc;

use dali2rust_cluster_runtime::{ClusterPresenceReadPort, command_refusal};
use dali2rust_cluster_runtime::frame::{LampCapabilities, LampState};
use dali2rust_cluster_runtime::info::ClusterInfoReadPort;
use dali2rust_cluster_runtime::lamps::{CachedLampView, ClusterLampsReadPort, HeldLampInfo, observation_age_ms};
use dali2rust_contracts::msg::{
    ClusterChannelKind, ClusterRecordKind, ClusterRecordRef, ClusterSourceClass, ErrorCode,
};
use dali2rust_domain::registry::{
    CapabilityFlagsView, ChannelPartLit, ClusterGroupLitView, ClusterLampReadPort, ClusterPartReadPort,
    ClusterSettingsReadPort, ColorTemperatureRangeView, LastDapcSourceView, PhysicalDeviceStateView, RuntimeErrorView,
    VirtualLampReadPort, VirtualLampView, lamp_device_type_name, override_source_name,
};
use dali2rust_platform::liveness::monotonic_ms;
use dali2rust_views::http::cluster_info_state::ClusterInfoSource;
use dali2rust_views::http::cluster_lamps_state::{
    ClusterLampAddressDto, ClusterLampChannelDto, ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto,
    ha_identity_dto, lamp_channels,
};
use dali2rust_views::http::physical_device_state::XY_FULL_SCALE;
use dali2rust_views::http::virtual_lamp_state::{VirtualLampDto, virtual_lamp_view_to_dto};

use super::cluster_rules::heard_fresh;

const LAMP_ADAPTER: u8 = dali2rust_cluster_runtime::lamps::LAMP_ADAPTERS - 1;

const UNKNOWN_LAMP_TEXT: &str = "unknown";

pub(crate) struct OwnLampPorts {
    pub settings: Arc<dyn ClusterSettingsReadPort>,
    pub lamps: Arc<dyn ClusterLampReadPort>,
    pub virtual_lamps: Arc<dyn VirtualLampReadPort>,
    pub parts: Arc<dyn ClusterPartReadPort>,
}

pub(crate) struct ClusterLampsBridge {
    own: OwnLampPorts,
    cache: Arc<dyn ClusterLampsReadPort>,
    info: Arc<dyn ClusterInfoReadPort>,
    presence: Arc<dyn ClusterPresenceReadPort>,
}

impl ClusterLampsBridge {
    pub(crate) fn new(
        own: OwnLampPorts,
        (cache, info): (Arc<dyn ClusterLampsReadPort>, Arc<dyn ClusterInfoReadPort>),
        presence: Arc<dyn ClusterPresenceReadPort>,
    ) -> Self {
        Self { own, cache, info, presence }
    }

    fn channels(&self, node: u8, lamp: u8) -> Vec<ClusterLampChannelDto> {
        let kind = ClusterRecordKind::Channel;
        if node == self.own_node() {
            let keys = self.own.parts.cluster_part_keys(kind);
            let parts = keys.iter().filter_map(|(adapter, local)| self.own.parts.cluster_part(kind, adapter, local));
            return lamp_channels(parts, LAMP_ADAPTER, lamp);
        }
        let keys = self.info.info_part_keys(node, kind);
        let parts = keys.iter().filter_map(|(adapter, local)| self.info.info_part(node, kind, adapter, local));
        lamp_channels(parts, LAMP_ADAPTER, lamp)
    }

    fn source(&self, node: u8, mac: [u8; 6], fresh: bool) -> ClusterInfoSource {
        if heard_fresh(self.presence.as_ref(), node, mac, fresh) {
            ClusterInfoSource::Cached
        } else {
            ClusterInfoSource::Stale
        }
    }

    fn own_lamp(&self, node: u8, lamp: u8) -> Option<ClusterLampDto> {
        let state = self.own.lamps.cluster_lamp_state(LAMP_ADAPTER, lamp)?;
        let mut dto = virtual_lamp_view_to_dto(self.own.virtual_lamps.virtual_lamp_view(LAMP_ADAPTER, lamp));
        let shared = dto.cluster_lamp.take().unwrap_or(false);
        let identity = self.own.lamps.cluster_ha_identity();
        let home_assistant = dto.ha_entity_enabled.then(|| {
            ha_identity_dto(&identity.controller_id, &identity.discovery_prefix, LAMP_ADAPTER, lamp)
        });
        Some(ClusterLampDto {
            cluster_address: ClusterLampAddressDto { node, adapter: LAMP_ADAPTER, lamp },
            source: ClusterInfoSource::Own,
            bound: dto.binding.is_some(),
            shared,
            observation_age_ms: state.observed_at_ms.map(|at_ms| observation_age_ms(monotonic_ms(), at_ms)),
            home_assistant,
            lamp: dto,
            channels: self.channels(node, lamp),
        })
    }

    fn cached_lamp(&self, view: CachedLampView) -> Option<ClusterLampDto> {
        let source = self.source(view.node, view.mac, view.fresh);
        let shown = view.state.filter(|_| source == ClusterInfoSource::Cached);
        let info = view.info.as_ref()?;
        let identity = self.cache.cached_identity(view.node).filter(|_| info.ha_entity);
        let home_assistant = identity.map(|identity| {
            ha_identity_dto(&identity.controller_id, &identity.discovery_prefix, view.adapter, view.lamp)
        });
        Some(ClusterLampDto {
            cluster_address: ClusterLampAddressDto { node: view.node, adapter: view.adapter, lamp: view.lamp },
            source,
            lamp: VirtualLampDto { cluster_lamp: None, ha_device: None, ..virtual_lamp_view_to_dto(cached_virtual_lamp(&view, info, shown)) },
            bound: info.bound,
            shared: info.shared,
            observation_age_ms: shown.and_then(|state| state.age_ms),
            home_assistant,
            channels: self.channels(view.node, view.lamp),
        })
    }

    fn cached_node(&self, node: u8) -> Option<ClusterLampsNodeDto> {
        let held = self.cache.lamps_held(node)?;
        let heard = self.presence.heard_node(node);
        Some(ClusterLampsNodeDto {
            node,
            source: self.source(node, held.mac, held.fresh),
            lamps: held.lamps,
            state_set: held.state_set,
            info_set: held.info_set,
            age_ms: held.state_heard_ms_ago,
            sequence_gaps: heard.filter(|view| view.mac == held.mac).map(|view| view.sequence_gaps),
        })
    }
}

fn cached_virtual_lamp(view: &CachedLampView, info: &HeldLampInfo, shown: Option<LampState>) -> VirtualLampView {
    VirtualLampView {
        adapter_id: view.adapter,
        virtual_lamp_id: view.lamp,
        name: info.name.as_str().to_owned(),
        device_type_effective: lamp_device_type_name(info.device_type).to_owned(),
        device_type_source: override_source_name(info.device_type_overridden).to_owned(),
        color_mode_effective: info.color_mode.rest_name().to_owned(),
        color_mode_source: override_source_name(info.color_mode_overridden).to_owned(),
        binding_short: None,
        ha_entity_enabled: info.ha_entity,
        cluster_lamp: info.shared,
        ha_on_cluster: false,
        state: shown.map_or_else(unknown_lamp_state, cached_state_view),
        capabilities: cached_capabilities(info.capabilities),
        color_temperature_range: cached_kelvin_range(info),
    }
}

fn unknown_lamp_state() -> PhysicalDeviceStateView {
    PhysicalDeviceStateView { power: UNKNOWN_LAMP_TEXT.to_owned(), color_mode: UNKNOWN_LAMP_TEXT.to_owned(), ..PhysicalDeviceStateView::default() }
}

fn cached_state_view(state: LampState) -> PhysicalDeviceStateView {
    let colour = state.colour;
    PhysicalDeviceStateView {
        power: state.power.rest_name().to_owned(),
        level: state.level,
        color_mode: colour.mode.rest_name().to_owned(),
        color_temperature_kelvin: colour.kelvin,
        xy: colour.xy.map(|[x, y]| (f64::from(x) / XY_FULL_SCALE, f64::from(y) / XY_FULL_SCALE)),
        rgb: colour.rgb.map(|[r, g, b]| (r, g, b)),
        waf: colour.waf.map(|[w, a, f]| (w, a, f)),
        status: None,
        failure_status: None,
        value_source: state.source,
        last_seen_ms: None,
        last_dapc_source: LastDapcSourceView::Unknown,
        error: state.absent.then_some(RuntimeErrorView { code: ErrorCode::DeviceAbsent }),
    }
}

const fn cached_capabilities(caps: LampCapabilities) -> CapabilityFlagsView {
    let LampCapabilities { brightness, cct, xy, rgb, rgbwaf, scenes, groups } = caps;
    CapabilityFlagsView { brightness, cct, xy, rgb, rgbwaf, scenes, groups }
}

fn cached_kelvin_range(info: &HeldLampInfo) -> Option<ColorTemperatureRangeView> {
    info.kelvin_range.map(|range| ColorTemperatureRangeView { min_kelvin: range.min, max_kelvin: range.max })
}

impl ClusterLampsHttpState for ClusterLampsBridge {
    fn lamps_node(&self, node: u8) -> Option<ClusterLampsNodeDto> {
        if node != self.own_node() {
            return self.cached_node(node);
        }
        let lamps = u8::try_from(self.own.lamps.cluster_lamp_ids(LAMP_ADAPTER).count_ones()).unwrap_or(u8::MAX);
        let source = ClusterInfoSource::Own;
        Some(ClusterLampsNodeDto { node, source, lamps, state_set: None, info_set: None, age_ms: None, sequence_gaps: None })
    }

    fn lamp_ids(&self, node: u8) -> u64 {
        if node == self.own_node() {
            self.own.lamps.cluster_lamp_ids(LAMP_ADAPTER)
        } else {
            self.cache.cached_lamp_ids(node, LAMP_ADAPTER)
        }
    }

    fn lamp(&self, node: u8, lamp: u8) -> Option<ClusterLampDto> {
        if node == self.own_node() {
            return self.own_lamp(node, lamp);
        }
        self.cache.cached_lamp(node, LAMP_ADAPTER, lamp).and_then(|view| self.cached_lamp(view))
    }

    fn part_lit(&self, node: u8, adapter: u8, group: u8, channel: ClusterRecordRef) -> ChannelPartLit {
        if node == self.own_node() {
            return ChannelPartLit::own(self.own.lamps.cluster_group_lit(adapter, group));
        }
        let Some(part) = self.cache.cached_part(node, adapter, group).filter(|part| part.state.channel == channel) else {
            return ChannelPartLit::UNHEARD;
        };
        let state = part.state;
        let lit = ClusterGroupLitView { commanded: state.commanded, lit: state.lit, known: state.known, members: state.members };
        ChannelPartLit { lit: Some(lit), fresh: self.source(node, part.mac, part.fresh) == ClusterInfoSource::Cached }
    }

    fn own_node(&self) -> u8 {
        self.own.settings.cluster_settings_view().node_number
    }

    fn command_refusal(&self) -> Option<&'static str> {
        command_refusal(self.presence.own_status().mode, ClusterSourceClass::Operator, ClusterChannelKind::Lamps)
    }
}
