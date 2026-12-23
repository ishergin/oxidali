use std::sync::Arc;

use dali2rust_contracts::msg::KeyAddress;
use dali2rust_domain::dali::db4b::record::Target;
use dali2rust_domain::dali::dev103::{instance_type, ButtonEvent};
use dali2rust_domain::key_actions::save::{ButtonNow, KeyEvents, KeyNow};
use dali2rust_domain::key_actions::standin::{source_of, standin_of, Standin};
use dali2rust_domain::key_actions::{KeyAction, KeyActionsReadPort, KeyTarget};
use dali2rust_domain::registry::{ClusterSettingsReadPort, RegistryReadPort};
use dali2rust_registry_runtime::{InstanceView, RegistryStore};
use dali2rust_rules_model::{key_rules, rule_text, InputRef, KeyOrigin};
use dali2rust_rules_runtime::{KeySource, RulesStore};
use dali2rust_views::http::key_actions::{KeyActionsHttpState, KeyDetailDto, KeyDto, KeysDto};

const PRIMARY_ADAPTER: u8 = 0;
const DOUBLE_TIMER_SLOT: usize = 1;

pub(crate) struct KeyActionsBridge {
    store: Arc<RegistryStore>,
    rules: Arc<RulesStore>,
}

impl KeyActionsBridge {
    pub(crate) fn new(store: Arc<RegistryStore>, rules: Arc<RulesStore>) -> Self {
        Self { store, rules }
    }

    fn place(&self, adapter_id: u8, target: KeyTarget) -> Option<Target> {
        if target.adapter_id() != Some(adapter_id) {
            return None;
        }
        match target {
            KeyTarget::Lamp { id, .. } => self.store.virtual_lamp_binding_short(adapter_id, id).map(Target::Short),
            KeyTarget::Group { id, .. } => Some(Target::Group(id)),
            KeyTarget::All { .. } => Some(Target::Broadcast),
            KeyTarget::Channel(_) => None,
        }
    }

    fn instances(&self, adapter_id: u8, short_address: u8) -> Vec<InstanceView> {
        let detail = self.store.input_device_detail(adapter_id, short_address);
        let instances = detail.map(|detail| detail.instances).unwrap_or_default();
        instances.into_iter().filter(|instance| instance.instance_type == Some(instance_type::PUSH_BUTTON)).collect()
    }

    fn button(&self, key: &KeyAddress, event: ButtonEvent, action: Option<&KeyAction>) -> Option<ButtonNow> {
        let (adapter_id, short_address) = key.device();
        let copy = self.store.input_device_button_settings(adapter_id, short_address)?;
        let presence = self.store.button_presence(adapter_id, short_address)?;
        let source = source_of(event);
        let mut held = copy.settings.actions().map(|(_, held)| held);
        let standin = held.find(|held| (held.instance, held.source) == (key.instance_number, source));
        let standin = standin.map(|held| Standin::from(&held));
        let follower = action.and_then(|action| self.standin_of(adapter_id, action));
        let lost = |target| self.place(adapter_id, target).is_none();
        Some(ButtonNow {
            generation: copy.generation,
            settings: copy.settings,
            controllers_group: presence.controllers_group.or(copy.settings.controllers_group()),
            follows: standin == follower,
            standin,
            loses_targets: action.is_some_and(|action| action.every_target().any(lost)),
        })
    }

    fn now_of(&self, key: &KeyAddress, event: ButtonEvent, instance: Option<&InstanceView>) -> KeyNow {
        let action = self.store.key_action(key);
        let button = self.button(key, event, action.as_ref());
        KeyNow { events: instance.map(events_of).unwrap_or_default(), button, action }
    }

    fn row(&self, key: &KeyAddress, event: ButtonEvent, instance: &InstanceView) -> KeyDto {
        let source = KeySource {
            key: input_of(key),
            instance_groups: instance.instance_groups.map(|group| group.value.flatten()),
            own_node: Some(self.store.cluster_settings_view().node_number),
        };
        let rules = self.rules.rules_started_by(&source, event);
        KeyDto::new(key, event, &self.now_of(key, event, Some(instance)), rules)
    }

    fn rule_text(&self, key: &KeyAddress, event: ButtonEvent) -> Option<String> {
        let action = self.store.key_action(key)?;
        let KeyAddress { short_address, instance_number, .. } = *key;
        let name = format!("key s{short_address}-i{instance_number} {}", event.name());
        let adapters = [PRIMARY_ADAPTER];
        let origin = KeyOrigin { key: input_of(key), event, name: &name, adapters: &adapters, clock_is_set: true };
        rule_text(&key_rules(&origin, &action), PRIMARY_ADAPTER)
    }
}

impl KeyActionsHttpState for KeyActionsBridge {
    fn keys(&self, adapter_id: u8, short_address: u8) -> KeysDto {
        let mut keys = Vec::new();
        for instance in self.instances(adapter_id, short_address) {
            for event in ButtonEvent::ALL {
                let key = address(adapter_id, short_address, instance.instance_number, event);
                let row = self.row(&key, event, &instance);
                keys.extend(row.says_something().then_some(row));
            }
        }
        KeysDto { keys }
    }

    fn key(&self, key: &KeyAddress, event: ButtonEvent) -> Option<KeyDetailDto> {
        let (adapter_id, short_address) = key.device();
        let instances = self.instances(adapter_id, short_address);
        let instance = instances.iter().find(|instance| instance.instance_number == key.instance_number)?;
        Some(KeyDetailDto { key: self.row(key, event, instance), rule_text: self.rule_text(key, event) })
    }

    fn now(&self, key: &KeyAddress, event: ButtonEvent) -> KeyNow {
        let (adapter_id, short_address) = key.device();
        let instances = self.instances(adapter_id, short_address);
        self.now_of(key, event, instances.iter().find(|instance| instance.instance_number == key.instance_number))
    }

    fn standin_of(&self, adapter_id: u8, action: &KeyAction) -> Option<Standin> {
        standin_of(action, &|target| self.place(adapter_id, target))
    }
}

fn address(registry_adapter_id: u8, short_address: u8, instance_number: u8, event: ButtonEvent) -> KeyAddress {
    let gesture = u8::try_from(event.code()).unwrap_or(u8::MAX);
    KeyAddress { registry_adapter_id, short_address, instance_number, gesture }
}

const fn input_of(key: &KeyAddress) -> InputRef {
    InputRef {
        adapter_id: key.registry_adapter_id,
        device_short_address: key.short_address,
        instance_number: key.instance_number,
    }
}

fn events_of(instance: &InstanceView) -> KeyEvents {
    KeyEvents {
        scheme: instance.event_scheme.value,
        filter: instance.event_filter.value.map(|[buttons, ..]| buttons),
        double_timer: instance.timers[DOUBLE_TIMER_SLOT].value,
    }
}
