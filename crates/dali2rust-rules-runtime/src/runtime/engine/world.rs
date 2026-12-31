use std::cell::OnceCell;
use std::sync::Arc;

use dali2rust_domain::registry::LevelLimits;
use dali2rust_rules_model::{LampRef, LightTarget, ReadScope};

use super::group_read::channel_read;
use super::night::NightHere;

use crate::runtime::cluster_port::{ClusterReader, LinkedGroups, RulesClusterPort};
use crate::runtime::world_port::RulesWorldPort;

pub type HclTargetKey = LightTarget;

pub(crate) const INPUT_VALUE_MASK_10BIT: u16 = 0x3FF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallTime {
    pub minutes_of_day: u16,
    pub weekday: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SunTimes {
    pub sunrise_min: u16,
    pub sunset_min: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LampState {
    pub adapter_id: u8,
    pub id: u16,
    pub is_on: bool,
    pub level: Option<u8>,
    pub cct_kelvin: Option<u16>,
    pub last_level: Option<u8>,
    pub bound: bool,
    pub power_known: bool,
    pub limits: LevelLimits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupState {
    pub adapter_id: u8,
    pub id: u16,
    pub any_on: bool,
    pub all_off: bool,
    pub members: u64,
    pub power_known: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceState {
    pub adapter_id: u8,
    pub short_address: u8,
    pub online: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputState {
    pub adapter_id: u8,
    pub short_address: u8,
    pub instance_number: u8,
    pub instance_type: Option<u8>,
    pub occupied: Option<bool>,
    pub light: Option<u16>,
    pub position: Option<u16>,
    pub last_event_age_ms: Option<u32>,
    pub counts_detents: bool,
    pub has_push: bool,
    pub is_absent: bool,
    pub acts_itself: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HclTargetState {
    pub target: HclTargetKey,
    pub enabled: bool,
    pub overridden: bool,
}

pub fn hcl_per_target(rows: Vec<HclTargetState>) -> Vec<HclTargetState> {
    let mut merged: Vec<HclTargetState> = Vec::with_capacity(rows.len());
    for row in rows {
        match merged.iter_mut().find(|m| m.target == row.target) {
            Some(target) => {
                target.enabled |= row.enabled;
                target.overridden |= row.overridden;
            }
            None => merged.push(row),
        }
    }
    merged
}

#[derive(Debug, Clone, Default)]
pub struct WorldSnapshot {
    pub now_ms: u64,
    pub wall: Option<WallTime>,
    pub sun: Option<SunTimes>,
    pub controller_active: bool,
    pub cluster: Option<ClusterReader>,
    pub linked: LinkedCache,
    pub night: NightHere,
    pub view: ViewCache,
}

#[derive(Debug, Clone, Default)]
pub struct WorldView {
    pub lamps: Vec<LampState>,
    pub groups: Vec<GroupState>,
    pub devices: Vec<DeviceState>,
    pub inputs: Vec<InputState>,
    pub hcl: Vec<HclTargetState>,
    pub hcl_schedules: Vec<String>,
}

impl WorldView {
    #[inline(never)]
    fn read(port: &dyn RulesWorldPort) -> WorldView {
        WorldView {
            lamps: port.lamps(),
            groups: port.groups(),
            devices: port.devices(),
            inputs: port.inputs(),
            hcl: hcl_per_target(port.hcl()),
            hcl_schedules: port.hcl_schedules(),
        }
    }
}

#[derive(Clone, Default)]
pub struct ViewCache {
    view: OnceCell<WorldView>,
    port: Option<Arc<dyn RulesWorldPort>>,
}

impl ViewCache {
    #[must_use]
    pub fn reading(port: Arc<dyn RulesWorldPort>) -> ViewCache {
        ViewCache { view: OnceCell::new(), port: Some(port) }
    }

    #[must_use]
    pub fn ready(view: WorldView) -> ViewCache {
        ViewCache { view: OnceCell::from(view), port: None }
    }

    fn get(&self) -> &WorldView {
        self.view.get_or_init(|| self.load())
    }

    fn load(&self) -> WorldView {
        self.port.as_deref().map_or_else(WorldView::default, WorldView::read)
    }
}

impl core::fmt::Debug for ViewCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewCache").field("view", &self.view.get()).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default)]
pub struct LinkedCache(OnceCell<LinkedGroups>);

pub(crate) fn known_lit(lit: bool, all_known: bool) -> Option<bool> {
    (lit || all_known).then_some(lit)
}

impl WorldSnapshot {
    #[must_use]
    pub fn empty(now_ms: u64) -> WorldSnapshot {
        WorldSnapshot {
            now_ms,
            controller_active: true,
            ..WorldSnapshot::default()
        }
    }

    #[must_use]
    pub fn view(&self) -> &WorldView {
        self.view.get()
    }

    pub fn load_view(&self) {
        self.view.get();
    }

    #[must_use]
    pub fn with_view(mut self, edit: impl FnOnce(&mut WorldView)) -> WorldSnapshot {
        let mut view = self.view.view.take().unwrap_or_else(|| self.view.load());
        edit(&mut view);
        self.view = ViewCache::ready(view);
        self
    }

    pub(crate) fn lamp_at(&self, lamp: LampRef) -> Option<&LampState> {
        self.lamp(lamp.adapter_id, lamp.id)
    }

    pub(crate) fn lamp(&self, adapter_id: u8, id: u16) -> Option<&LampState> {
        self.view()
            .lamps
            .iter()
            .find(|l| l.adapter_id == adapter_id && l.id == id)
    }

    pub(crate) fn group(&self, adapter_id: u8, id: u16) -> Option<&GroupState> {
        self.view()
            .groups
            .iter()
            .find(|g| g.adapter_id == adapter_id && g.id == id)
    }

    pub(crate) fn device(&self, adapter_id: u8, short_address: u8) -> Option<&DeviceState> {
        self.view()
            .devices
            .iter()
            .find(|d| d.adapter_id == adapter_id && d.short_address == short_address)
    }

    pub(crate) fn input(&self, adapter_id: u8, sa: u8, inst: u8) -> Option<&InputState> {
        self.view().inputs.iter().find(|i| {
            i.adapter_id == adapter_id && i.short_address == sa && i.instance_number == inst
        })
    }

    pub(crate) fn hcl_target(&self, target: &HclTargetKey) -> Option<&HclTargetState> {
        self.view().hcl.iter().find(|h| h.target == *target)
    }

    pub(crate) fn cluster(&self) -> Option<&dyn RulesClusterPort> {
        self.cluster.as_ref().map(|reader| &*reader.0)
    }

    pub(crate) fn linked_channel(&self, adapter_id: u8, group: u16) -> Option<u8> {
        let port = self.cluster()?;
        self.linked.0.get_or_init(|| port.linked_groups()).channel(adapter_id, group)
    }

    pub(crate) fn own_node(&self) -> Option<u8> {
        self.cluster().map(RulesClusterPort::own_node)
    }

    pub(crate) fn known_to_be_lit(&self, target: &LightTarget) -> Option<bool> {
        let of_the_channel = match target {
            LightTarget::Group(at) => channel_read(self, at, ReadScope::default()),
            LightTarget::Lamp(_) | LightTarget::Broadcast { .. } => None,
        };
        of_the_channel.map_or_else(|| self.own_lamps_lit(target), Result::ok)
    }

    pub(crate) fn own_lamps_lit(&self, target: &LightTarget) -> Option<bool> {
        match target {
            LightTarget::Lamp(at) => self.lamp(at.adapter_id, at.id).and_then(|lamp| known_lit(lamp.is_on, lamp.power_known)),
            LightTarget::Group(at) => self.group(at.adapter_id, at.id).and_then(|group| known_lit(group.any_on, group.power_known)),
            LightTarget::Broadcast { adapter_id } => {
                let mut line = self.view().lamps.iter().filter(|lamp| lamp.adapter_id == *adapter_id && lamp.bound).peekable();
                line.peek()?;
                known_lit(self.any_lamp_on(*adapter_id), line.all(|lamp| lamp.power_known))
            }
        }
    }

    pub(crate) fn any_lamp_on(&self, adapter_id: u8) -> bool {
        self.view().lamps.iter().any(|l| l.adapter_id == adapter_id && l.is_on)
    }
}
