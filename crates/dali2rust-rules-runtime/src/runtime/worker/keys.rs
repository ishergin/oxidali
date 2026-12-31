use dali2rust_contracts::msg::{ButtonPortModeChangedEvent, KeyAddress, KeyRoom};
use dali2rust_domain::registry::MAX_ADAPTERS;
use dali2rust_rules_model::InputDeviceRef;

use super::RulesWorker;
use crate::runtime::keys::{indicators_of, knobs_of, rules_of};

#[derive(PartialEq, Eq)]
pub(super) struct KeysLoaded {
    revision: u32,
    clock_is_set: bool,
    led_by_rooms: Vec<KeyAddress>,
}

impl RulesWorker {
    pub(super) fn reload_keys_on_a_tick(&mut self) {
        self.clock_is_set = self.world.wall().is_some();
        self.reload_keys_if_moved();
    }

    pub(super) fn reload_keys_if_moved(&mut self) {
        let wanted = KeysLoaded {
            revision: self.keys.key_actions_revision(),
            clock_is_set: self.clock_is_set,
            led_by_rooms: self.keys_led_by_rooms(),
        };
        if self.keys_loaded.as_ref() == Some(&wanted) {
            return;
        }
        let adapters: Vec<u8> = (0..MAX_ADAPTERS).filter(|id| self.resolver.adapter_exists(*id)).collect();
        let actions = self.keys.key_actions();
        let own = actions.iter().filter(|(key, _)| !wanted.led_by_rooms.contains(key));
        let rules = rules_of(own, &adapters, self.clock_is_set);
        self.engine.set_key_rules(rules, self.world.now_ms());
        self.engine.set_knobs(knobs_of(&actions));
        let indicators = indicators_of(&self.keys.key_indicators(), &actions, &adapters);
        self.indicators.set(indicators, self.world.now_ms());
        self.store_engine_cells();
        self.keys_loaded = Some(wanted);
    }

    fn keys_led_by_rooms(&self) -> Vec<KeyAddress> {
        let table = self.rooms.rooms_table();
        let stands = |(key, led): (KeyAddress, KeyRoom)| table.rooms.leads_the_key(&led).then_some(key);
        self.keys.key_rooms().into_iter().filter_map(stands).collect()
    }

    pub(super) fn switch_off_rules_of(&mut self, button: &ButtonPortModeChangedEvent) {
        let device = InputDeviceRef {
            adapter_id: button.registry_adapter_id,
            device_short_address: button.short_address,
        };
        let doc = self.store.document();
        if doc.compiled.is_none() && doc.source.is_empty() && doc.diagnostic.is_none() {
            return;
        }
        if !self.keys_listed_anew.contains(&device) {
            self.keys_listed_anew.push(device);
        }
        self.switch_off_rules_on_new_keys();
    }

    pub(super) fn switch_off_rules_on_new_keys(&mut self) {
        if self.keys_listed_anew.is_empty() {
            return;
        }
        let Some(rules) = self.store.document().compiled else {
            log::warn!("rules: the document does not compile, the rules on keys listed anew are switched off when it does");
            return;
        };
        for device in std::mem::take(&mut self.keys_listed_anew) {
            self.switch_off(device, &rules.enabled_on_keys_of(device));
        }
    }

    pub(super) fn switch_off(&mut self, device: InputDeviceRef, names: &[String]) {
        for name in names {
            match self.switch(name, false) {
                Ok(()) => log::warn!("rules: \"{name}\" is off: the keys of s{} were listed anew", device.device_short_address),
                Err((_, cause)) => log::error!("rules: \"{name}\" stays on: {cause}"),
            }
        }
        if !names.is_empty() {
            self.publish_changed();
        }
    }
}
