use std::sync::Arc;

use dali2rust_domain::registry::{GROUP_COUNT, RegistryReadPort, VIRTUAL_LAMP_COUNT};
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_rules_model::{DeviceRef, GroupRef, InputDeviceRef, InputRef, LampRef, NameResolver, SceneRef};
use dali2rust_rules_model::limits::{MAX_GROUP_ID, MAX_LAMP_ID};

pub(crate) struct RulesHttpBridge {
    store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>,
}

impl RulesHttpBridge {
    pub fn new(store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>) -> Self {
        Self { store }
    }
}

impl dali2rust_views::http::rules_state::RulesHttpState for RulesHttpBridge {
    fn document(&self) -> dali2rust_views::http::rules_state::RulesDocumentView {
        let doc = self.store.document();
        dali2rust_views::http::rules_state::RulesDocumentView {
            source: doc.source,
            lang_id: doc.lang_id,
            revision: doc.revision,
            compiled: doc.compiled,
            diagnostic: doc.diagnostic,
        }
    }

    fn revision(&self) -> u32 {
        self.store.revision()
    }

    fn has_rule(&self, name: &str) -> bool {
        self.store.has_rule(name)
    }

    fn does_not_compile(&self) -> bool {
        self.store.does_not_compile()
    }

    fn rule_runtime(&self) -> Vec<dali2rust_views::http::rules_state::RuleRuntimeView> {
        self.store
            .rule_runtime()
            .into_iter()
            .map(|row| dali2rust_views::http::rules_state::RuleRuntimeView {
                name: row.name,
                fire_count: row.fire_count,
                last_fired_at_ms: row.last_fired_at_ms,
                last_latency_ms: row.last_latency_ms,
                last_outcome: row.last_outcome.as_str(),
                last_error: row.last_error,
            })
            .collect()
    }
}

pub(crate) struct RulesMqttBridge {
    store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>,
}

impl RulesMqttBridge {
    pub(crate) fn new(store: std::sync::Arc<dali2rust_rules_runtime::RulesStore>) -> Self {
        Self { store }
    }
}

impl dali2rust_mqtt_runtime::RuleTopicsReadPort for RulesMqttBridge {
    fn rule_topics_generation(&self) -> u32 {
        self.store.generation()
    }

    fn rule_topics(&self) -> Vec<String> {
        self.store.mqtt_topics()
    }
}

impl dali2rust_mqtt_runtime::KeyLightsReadPort for RulesMqttBridge {
    fn key_is_lit(&self, adapter_id: u8, short_address: u8, instance_number: u8) -> Option<bool> {
        self.store.own_state_of(&InputRef { adapter_id, device_short_address: short_address, instance_number })
    }
}

const _: () = assert!(MAX_LAMP_ID as u16 + 1 == VIRTUAL_LAMP_COUNT as u16);

const _: () = assert!(MAX_GROUP_ID as u16 + 1 == GROUP_COUNT as u16);

pub struct RegistryNameResolver {
    store: Arc<RegistryStore>,
    primary_adapter: u8,
}

impl RegistryNameResolver {
    #[must_use]
    pub fn new(store: Arc<RegistryStore>, primary_adapter: u8) -> Self {
        Self { store, primary_adapter }
    }
}

impl NameResolver for RegistryNameResolver {
    fn primary_adapter(&self) -> u8 {
        self.primary_adapter
    }

    fn adapter_exists(&self, adapter_id: u8) -> bool {
        self.store.adapter_id_exists(adapter_id)
    }

    fn resolve_lamp(&self, name: &str) -> Vec<LampRef> {
        self.store
            .virtual_lamps_named(name)
            .into_iter()
            .map(|(adapter_id, id)| LampRef { adapter_id, id: u16::from(id) })
            .collect()
    }

    fn resolve_group(&self, name: &str) -> Vec<GroupRef> {
        self.store
            .groups_named(name)
            .into_iter()
            .map(|(adapter_id, id)| GroupRef { adapter_id, id: u16::from(id) })
            .collect()
    }

    fn resolve_device(&self, name: &str) -> Vec<DeviceRef> {
        self.store
            .physical_devices_named(name)
            .into_iter()
            .map(|(adapter_id, short_address)| DeviceRef { adapter_id, short_address })
            .collect()
    }

    fn resolve_input_device(&self, name: &str) -> Vec<InputDeviceRef> {
        self.store
            .input_devices_named(name)
            .into_iter()
            .map(|(adapter_id, device_short_address)| InputDeviceRef {
                adapter_id,
                device_short_address,
            })
            .collect()
    }

    fn resolve_scene(&self, name: &str) -> Vec<SceneRef> {
        self.store
            .scenes_named(name)
            .into_iter()
            .map(|(adapter_id, id)| SceneRef { adapter_id, id })
            .collect()
    }
}

pub(crate) struct RulesWorldBridge {
    store: Arc<dali2rust_registry_runtime::RegistryStore>,
    wall: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
    hcl: dali2rust_hcl_runtime::HclRulesView,
}

impl RulesWorldBridge {
    pub(crate) fn new(
        store: Arc<dali2rust_registry_runtime::RegistryStore>,
        wall: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
        hcl: dali2rust_hcl_runtime::HclRulesView,
    ) -> Self {
        Self { store, wall, hcl }
    }
}

fn rules_hcl_target(key: dali2rust_hcl_runtime::TargetKey) -> dali2rust_rules_model::LightTarget {
    match key.scope {
        dali2rust_contracts::msg::HclTargetScope::Broadcast => {
            dali2rust_rules_model::LightTarget::Broadcast { adapter_id: key.adapter_id }
        }
        dali2rust_contracts::msg::HclTargetScope::Group => {
            dali2rust_rules_model::LightTarget::Group(dali2rust_rules_model::GroupRef {
                adapter_id: key.adapter_id,
                id: u16::from(key.group_id),
            })
        }
    }
}

impl dali2rust_rules_runtime::RulesWorldPort for RulesWorldBridge {
    fn now_ms(&self) -> u64 {
        dali2rust_bsp::monotonic_clock::monotonic_millis()
    }

    fn unix_ms(&self) -> u64 {
        dali2rust_platform::clock::UnixTimeMs::unix_millis(&dali2rust_bsp::unix_clock::StdUnixTimeMs)
    }

    fn wall(&self) -> Option<dali2rust_rules_runtime::runtime::engine::WallTime> {
        self.wall.local().map(Into::into)
    }

    fn sun(&self) -> Option<dali2rust_rules_runtime::runtime::engine::SunTimes> {
        let sun = self.hcl.sun(self.wall.local()?)?;
        Some(dali2rust_rules_runtime::runtime::engine::SunTimes {
            sunrise_min: sun.sunrise,
            sunset_min: sun.sunset,
        })
    }

    fn controller_active(&self) -> bool {
        self.store.application_controller_active()
    }

    fn lamps(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::LampState> {
        self.store
            .rules_lamp_rows()
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::LampState {
                adapter_id: row.adapter_id,
                id: row.id,
                is_on: row.is_on,
                level: row.level,
                cct_kelvin: row.cct_kelvin,
                last_level: row.last_level,
                bound: row.bound,
                power_known: row.power_known,
                limits: row.limits,
            })
            .collect()
    }

    fn groups(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::GroupState> {
        self.store
            .rules_group_rows()
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::GroupState {
                adapter_id: row.adapter_id,
                id: row.id,
                any_on: row.any_on,
                all_off: row.all_off(),
                members: row.members,
                power_known: row.power_known,
            })
            .collect()
    }

    fn devices(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::DeviceState> {
        let now = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
        self.store
            .rules_device_rows(now)
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::DeviceState {
                adapter_id: row.adapter_id,
                short_address: row.short_address,
                online: row.online,
            })
            .collect()
    }

    fn inputs(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::InputState> {
        let now = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
        self.store
            .rules_input_rows(now)
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::InputState {
                adapter_id: row.adapter_id,
                short_address: row.short_address,
                instance_number: row.instance_number,
                instance_type: row.instance_type,
                occupied: row.occupied,
                light: row.light,
                position: row.position,
                last_event_age_ms: row.last_event_age_ms,
                counts_detents: row.counts_detents,
                has_push: row.has_push,
                is_absent: row.is_absent,
                acts_itself: row.acts_itself,
            })
            .collect()
    }

    fn hcl(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::HclTargetState> {
        self.hcl
            .target_statuses()
            .into_iter()
            .map(|row| dali2rust_rules_runtime::runtime::engine::HclTargetState {
                target: rules_hcl_target(row.target),
                enabled: row.enabled,
                overridden: row.overridden,
            })
            .collect()
    }

    fn hcl_schedules(&self) -> Vec<String> {
        self.store.hcl_schedule_ids()
    }

    fn input_instance_groups(
        &self,
        adapter_id: u8,
        short_address: u8,
        instance_number: u8,
    ) -> [Option<u8>; 3] {
        self.store.input_instance_groups(adapter_id, short_address, instance_number)
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::HclTargetScope;
    use dali2rust_rules_model::{GroupRef, LightTarget};

    use super::rules_hcl_target;

    #[test]
    fn a_held_broadcast_and_group_zero_reach_the_rules_world_as_different_targets() {
        let key = |scope, group_id| dali2rust_hcl_runtime::TargetKey { adapter_id: 1, scope, group_id };
        assert_eq!(
            rules_hcl_target(key(HclTargetScope::Broadcast, 0)),
            LightTarget::Broadcast { adapter_id: 1 }
        );
        assert_eq!(
            rules_hcl_target(key(HclTargetScope::Group, 0)),
            LightTarget::Group(GroupRef { adapter_id: 1, id: 0 })
        );
        assert_eq!(
            rules_hcl_target(key(HclTargetScope::Group, 9)),
            LightTarget::Group(GroupRef { adapter_id: 1, id: 9 })
        );
    }
}
