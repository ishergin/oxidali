use dali2rust_contracts::msg::{ClusterPlacementEntity, ColorMode, LightSetpoint, PowerState};
use dali2rust_domain::dali::device::MAX_ARC_POWER_LEVEL;
use dali2rust_domain::key_actions::indicator::KeyPlace;
use dali2rust_domain::registry::{
    ColorTemperatureRangeView, HaGroupStateView, HaGroupView, HaInputReading, HaInputView, HaLampView,
    HaPlacementView, HaPublishReadPort, HaSceneView,
};
use dali2rust_platform::small_sort::insertion_sort_by;

use super::groups::{
    applied_member_devices, group_capabilities, group_record, GROUP_COUNT,
    VIRTUAL_LAMP_COUNT,
};
use super::input_devices::InputDeviceRecord;
use super::physical_devices::light_setpoint_from_physical_record;
use super::scenes::{scene_record, SCENE_COUNT};
use super::runtime_fields::RuntimeObservationData;
use super::store::{Inner, RegistryStore};
use super::virtual_lamps::{lamp_ids, VlRecord};

fn input_view(inner: &Inner, record: &InputDeviceRecord) -> HaInputView {
    let (registry_adapter_id, short_address) = (record.adapter_id, record.short_address);
    let follows_us = !inner.button_acts_itself((registry_adapter_id, short_address));
    let mut instances = record.instance_views();
    for instance in &mut instances {
        let place = KeyPlace { registry_adapter_id, short_address, instance_number: instance.instance_number };
        instance.own_switch = follows_us && inner.key_actions.holds_an_own_switch(&place);
    }
    HaInputView { short_address: record.short_address, name: record.name.clone(), ha_expose: record.ha_expose, instances }
}

fn group_view(inner: &Inner, adapter_id: u8, group_id: u8) -> Option<HaGroupView> {
    let record = group_record(inner, adapter_id, group_id);
    let taken = super::cluster_channel_lamps::taken_groups(inner, adapter_id) & (1 << group_id) != 0;
    if taken || !record.ha_entity_enabled {
        return None;
    }
    let capabilities = group_capabilities(inner, adapter_id, group_id)?;
    Some(HaGroupView {
        group_id,
        name: record.name.as_str().to_string(),
        ha_entity_enabled: true,
        capabilities,
        state: group_state(inner, adapter_id, group_id),
    })
}

fn exposed_lamp(inner: &Inner, adapter_id: u8, lamp_id: u8) -> Option<&VlRecord> {
    inner.lamps.get(&(adapter_id, lamp_id)).filter(|lamp| lamp.ha_entity_enabled)
}

fn lamp_view(inner: &Inner, adapter_id: u8, virtual_lamp_id: u8) -> Option<HaLampView> {
    let lamp = exposed_lamp(inner, adapter_id, virtual_lamp_id)?;
    let caps = inner.vl_capability_view(adapter_id, virtual_lamp_id);
    let range = caps.binding_short.and_then(|short| {
        inner
            .physical_devices
            .get(&(adapter_id, short))
            .and_then(|pd| {
                ColorTemperatureRangeView::from_mirek(pd.tc_coolest_mirek, pd.tc_warmest_mirek)
            })
    });
    let unreachable = caps.binding_short.is_some_and(|short| {
        inner
            .physical_devices
            .get(&(adapter_id, short))
            .is_some_and(|pd| pd.runtime.reports_absence())
    });
    Some(HaLampView {
        virtual_lamp_id,
        name: lamp.name.as_str().to_string(),
        ha_entity_enabled: true,
        capabilities: caps.capabilities,
        color_temperature_range: range,
        unreachable,
    })
}

pub(crate) fn group_state_for_rules(inner: &Inner, adapter_id: u8, group_id: u8) -> (bool, u64, bool) {
    let mut members = 0u64;
    let mut any_on = false;
    let mut all_known = true;
    for (lamp, device) in applied_member_devices(inner, adapter_id, group_id) {
        members |= 1 << lamp;
        any_on |= device.runtime.power == PowerState::On;
        all_known &= device.runtime.power != PowerState::Unknown;
    }
    (any_on, members, all_known && members != 0)
}

fn group_state(inner: &Inner, adapter_id: u8, group_id: u8) -> HaGroupStateView {
    let mut on = 0u32;
    let mut level_known = 0u32;
    let mut level_sum = 0u32;
    let mut colours = ColourAgreement::default();
    for (_, pd) in applied_member_devices(inner, adapter_id, group_id) {
        if pd.runtime.power != PowerState::On {
            continue;
        }
        on += 1;
        if let Some(level) = pd.runtime_level {
            level_known += 1;
            level_sum += u32::from(level);
        }
        colours.note(&pd.runtime);
    }
    let (mode, kelvin, xy, rgb) = colours.resolve();
    HaGroupStateView {
        commanded: inner.group_commanded.contains(&(adapter_id, group_id)),
        any_on: on > 0,
        brightness: (level_known > 0)
            .then(|| (level_sum / level_known).min(u32::from(MAX_ARC_POWER_LEVEL)) as u8),
        color_mode: mode,
        color_temperature_kelvin: kelvin,
        rgb,
        xy,
    }
}

#[derive(Default)]
struct ColourAgreement {
    kelvin: Option<Option<u16>>,
    xy: Option<Option<(f64, f64)>>,
    rgb: Option<Option<(u8, u8, u8)>>,
}

impl ColourAgreement {
    fn note(&mut self, runtime: &RuntimeObservationData) {
        match runtime.color_mode {
            ColorMode::Cct => Self::agree(&mut self.kelvin, runtime.kelvin),
            ColorMode::Xy => Self::agree(&mut self.xy, runtime.xy),
            ColorMode::Rgb | ColorMode::Rgbwaf => Self::agree(&mut self.rgb, runtime.rgb),
            _ => {}
        }
    }

    fn agree<T: PartialEq + Copy>(slot: &mut Option<Option<T>>, seen: Option<T>) {
        *slot = Some(match *slot {
            None => seen,
            Some(prior) if prior == seen => prior,
            Some(_) => None,
        });
    }

    #[allow(clippy::type_complexity, reason = "one tuple, consumed on the next line")]
    fn resolve(
        self,
    ) -> (
        Option<ColorMode>,
        Option<u16>,
        Option<(f64, f64)>,
        Option<(u8, u8, u8)>,
    ) {
        if let Some(triple) = self.rgb.flatten() {
            (Some(ColorMode::Rgb), None, None, Some(triple))
        } else if let Some(pair) = self.xy.flatten() {
            (Some(ColorMode::Xy), None, Some(pair), None)
        } else if let Some(k) = self.kelvin.flatten() {
            (Some(ColorMode::Cct), Some(k), None, None)
        } else {
            (None, None, None, None)
        }
    }
}

impl HaPublishReadPort for RegistryStore {
    fn ha_input_view(&self, adapter_id: u8, short_address: u8) -> Option<HaInputView> {
        let g = self.read_inner();
        g.input_devices.get(&(adapter_id, short_address)).map(|record| input_view(&g, record))
    }

    fn ha_input_views(&self, adapter_id: u8) -> Vec<HaInputView> {
        let g = self.read_inner();
        let mut out: Vec<_> = g
            .input_devices
            .values()
            .filter(|record| record.adapter_id == adapter_id)
            .map(|record| input_view(&g, record))
            .collect();
        insertion_sort_by(&mut out, |a, b| a.short_address > b.short_address);
        out
    }

    fn ha_lamp_views(&self, adapter_id: u8) -> Vec<HaLampView> {
        let g = self.read_inner();
        lamp_ids(&g, adapter_id)
            .into_iter()
            .filter_map(|id| lamp_view(&g, adapter_id, id))
            .collect()
    }

    fn ha_lamp_view(&self, adapter_id: u8, virtual_lamp_id: u8) -> Option<HaLampView> {
        lamp_view(&self.read_inner(), adapter_id, virtual_lamp_id)
    }

    fn ha_lamp_state(&self, adapter_id: u8, virtual_lamp_id: u8) -> Option<LightSetpoint> {
        let g = self.read_inner();
        let lamp = exposed_lamp(&g, adapter_id, virtual_lamp_id)?;
        let short = lamp.binding_short?;
        g.physical_devices.get(&(adapter_id, short)).map(|rec| light_setpoint_from_physical_record(rec))
    }

    fn ha_input_state(&self, adapter_id: u8, short_address: u8, instance_number: u8) -> Option<HaInputReading> {
        let g = self.read_inner();
        let record = g.input_devices.get(&(adapter_id, short_address))?;
        let instance = record.instances.iter().find(|instance| instance.instance_number == instance_number)?;
        Some(HaInputReading { value: instance.input_value?, at_mono_ms: instance.input_value_mono_ms? })
    }

    fn ha_lamp_ids_for_short(&self, adapter_id: u8, short_address: u8) -> Vec<u8> {
        let g = self.read_inner();
        let mut ids: Vec<u8> = g
            .lamps
            .iter()
            .filter(|((a, _), lamp)| {
                *a == adapter_id && lamp.binding_short == Some(short_address)
            })
            .map(|((_, vlid), _)| *vlid)
            .collect();
        ids.sort_unstable();
        ids
    }

    fn ha_group_views(&self, adapter_id: u8) -> Vec<HaGroupView> {
        let g = self.read_inner();
        (0..GROUP_COUNT)
            .filter_map(|group_id| group_view(&g, adapter_id, group_id))
            .collect()
    }

    fn ha_group_view(&self, adapter_id: u8, group_id: u8) -> Option<HaGroupView> {
        group_view(&self.read_inner(), adapter_id, group_id)
    }

    fn ha_retracted_lamp_ids(&self, adapter_id: u8) -> Vec<u8> {
        let g = self.read_inner();
        (0..VIRTUAL_LAMP_COUNT)
            .filter(|id| exposed_lamp(&g, adapter_id, *id).is_none())
            .collect()
    }

    fn ha_retracted_group_ids(&self, adapter_id: u8) -> Vec<u8> {
        let exposed: Vec<u8> = self
            .ha_group_views(adapter_id)
            .into_iter()
            .map(|v| v.group_id)
            .collect();
        (0..GROUP_COUNT).filter(|id| !exposed.contains(id)).collect()
    }

    fn ha_retracted_input_views(&self, adapter_id: u8) -> Vec<HaInputView> {
        let g = self.read_inner();
        let mut out: Vec<HaInputView> = g
            .retracted_inputs
            .iter()
            .filter(|(key, _)| key.0 == adapter_id && !g.input_devices.contains_key(key))
            .map(|(&(_, short_address), instances)| HaInputView {
                short_address,
                name: None,
                ha_expose: false,
                instances: instances.clone(),
            })
            .collect();
        insertion_sort_by(&mut out, |a, b| a.short_address > b.short_address);
        out
    }

    fn ha_placement(&self, adapter_id: u8, entity: ClusterPlacementEntity) -> HaPlacementView {
        self.ha_placement_view(adapter_id, entity)
    }

    fn ha_active_scene(&self, adapter_id: u8) -> Option<u8> {
        self.read_inner().active_scene.get(&adapter_id).copied()
    }

    fn ha_scene_views(&self, adapter_id: u8) -> Vec<HaSceneView> {
        let g = self.read_inner();
        (0..SCENE_COUNT)
            .filter_map(|scene_id| {
                let record = scene_record(&g, adapter_id, scene_id);
                record.ha_select_enabled.then(|| HaSceneView {
                    scene_id,
                    name: record.name.as_str().to_string(),
                    ha_select_enabled: true,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{HaPublishReadPort, RegistryStore};
    use crate::test_support::scan_input_device;

    #[test]
    fn individual_input_matches_its_adapter_list_entry() {
        let store = RegistryStore::with_adapter_count(2);
        assert!(scan_input_device(&store, 8));
        assert!(scan_input_device(&store, 3));
        let inputs = store.ha_input_views(0);
        assert_eq!(inputs.len(), 2);
        assert_eq!(store.ha_input_view(0, 8).as_ref(), inputs.get(1));
        assert_eq!(store.ha_input_view(0, 3).as_ref(), inputs.first());
        assert!(store.ha_input_view(1, 8).is_none());
    }
}
