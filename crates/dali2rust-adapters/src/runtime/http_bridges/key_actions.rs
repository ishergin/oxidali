use std::sync::Arc;

use dali2rust_contracts::msg::{KeyAddress, KeyRoom};
use dali2rust_domain::key_actions::{KeyAction, KeyGesture};
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::mode::may_act_itself;
use dali2rust_domain::key_actions::save::{ButtonCopy, ButtonNow, KeyEvents, KeyNow, push_of};
use dali2rust_domain::key_actions::standin::{Standin, standin_in, standin_of};
use dali2rust_domain::registry::{AdapterReadPort, ClusterSettingsReadPort};
use dali2rust_domain::rooms::{NoOrdinaryAction, RoomsReadPort, RoomsTrouble};
use dali2rust_registry_runtime::{InstanceView, KeyRow, RegistryStore};
use dali2rust_rules_model::{InputRef, KeyOrigin, key_rules, rule_text};
use dali2rust_rules_runtime::{KeySource, RulesStore};
use dali2rust_views::http::key_actions::{KeyActionsHttpState, KeyDetailDto, KeyDto, NoRoomAction};
use dali2rust_views::http::key_indicators::KeyIndicatorDto;
use dali2rust_views::http::rooms_state::ButtonCopiesHttpState;

const PRIMARY_ADAPTER: u8 = 0;

const DOUBLE_TIMER_SLOT: usize = 1;

pub(crate) struct KeyActionsBridge {
    pub(crate) store: Arc<RegistryStore>,
    pub(crate) rules: Arc<RulesStore>,
    pub(crate) rooms: Arc<dyn RoomsReadPort>,
}

impl KeyActionsBridge {

    fn instances(&self, adapter_id: u8, short_address: u8) -> Vec<InstanceView> {
        let detail = self.store.input_device_detail(adapter_id, short_address);
        let instances = detail.map(|detail| detail.instances).unwrap_or_default();
        instances.into_iter().filter(|instance| instance.instance_type.is_some_and(KeyGesture::is_made_at)).collect()
    }

    fn followed(&self, row: &KeyRow, acts_itself: bool) -> KeyAction {
        let led = row.room.filter(|_| !acts_itself);
        let renewed = led.and_then(|room| self.rooms.rooms_table().rooms.renewed_action(&room));
        renewed.unwrap_or_else(|| row.action.clone())
    }

    fn button(&self, key: &KeyAddress, gesture: KeyGesture, row: Option<&KeyRow>) -> Option<ButtonNow> {
        let (adapter_id, short_address) = key.device();
        let copy = self.store.input_device_button_settings(adapter_id, short_address)?;
        let presence = self.store.button_presence(adapter_id, short_address)?;
        let standin = standin_in(&copy.settings, key.instance_number, gesture);
        let lost = |target| self.store.wire_target(adapter_id, target).is_none();
        let unknown = |target| !self.store.has_a_lamp_for(adapter_id, target);
        let acts_itself = may_act_itself(presence.fallback_armed, &copy.settings);
        let action = row.map(|row| self.followed(row, acts_itself));
        Some(ButtonNow {
            generation: copy.generation,
            settings: copy.settings,
            controllers_group: presence.controllers_group.or(copy.settings.controllers_group()),
            names_an_unknown_lamp: standin.as_ref().is_some_and(|standin| standin.targets().any(unknown)),
            application_controller: presence.fallback_armed,
            standin,
            follower: action.as_ref().and_then(|action| self.standin_of(adapter_id, action)),
            loses_targets: action.is_some_and(|action| action.every_target().any(lost)),
        })
    }

    fn now_of(&self, key: &KeyAddress, gesture: KeyGesture, instances: &[InstanceView]) -> KeyNow {
        let events_at = |number: u8| instances.iter().find(|at| at.instance_number == number).map(events_of).unwrap_or_default();
        let row = self.store.key_row(key);
        let button = self.button(key, gesture, row.as_ref());
        let own_standin = row.as_ref().is_some_and(|row| row.own_standin);
        let (action, room) = row.map(|row| (row.action, row.room)).unzip();
        let push_events = if gesture.is_a_turn() { events_at(push_of(key.instance_number)) } else { KeyEvents::default() };
        KeyNow { events: events_at(key.instance_number), push_events, button, own_standin, action, room: room.flatten() }
    }

    fn row(&self, key: &KeyAddress, gesture: KeyGesture, (instance, all): (&InstanceView, &[InstanceView])) -> KeyDto {
        let source = KeySource {
            key: input_of(key),
            instance_groups: instance.instance_groups.map(|group| group.value.flatten()),
            own_node: Some(self.own_node()),
        };
        let rules = self.rules.rules_started_by(&source, gesture);
        KeyDto::new(key, gesture, &self.now_of(key, gesture, all), rules)
    }

    fn has_push(&self, adapter_id: u8, short_address: u8) -> bool {
        let copy = self.store.input_device_button_settings(adapter_id, short_address);
        copy.is_some_and(|copy| copy.settings.port_mode().has_push())
    }

    fn rule_text(&self, key: &KeyAddress, gesture: KeyGesture) -> Option<String> {
        let KeyRow { action, room, .. } = self.store.key_row(key)?;
        if room.is_some() {
            return None;
        }
        text_of(key, gesture, &action, self.store.adapter_count())
    }
}

fn text_of(key: &KeyAddress, gesture: KeyGesture, action: &KeyAction, adapter_count: u8) -> Option<String> {
    let event = gesture.button()?;
    let KeyAddress { short_address, instance_number, .. } = *key;
    let name = format!("key s{short_address}-i{instance_number} {}", event.name());
    let adapters: Vec<u8> = (0..adapter_count).collect();
    let origin = KeyOrigin { key: input_of(key), event, name: &name, adapters: &adapters, clock_is_set: true };
    rule_text(&key_rules(&origin, action), PRIMARY_ADAPTER)
}

impl KeyActionsHttpState for KeyActionsBridge {
    fn each_key(&self, adapter_id: u8, short_address: u8, tell: &mut dyn FnMut(KeyDto)) {
        let instances = self.instances(adapter_id, short_address);
        let has_push = self.has_push(adapter_id, short_address);
        for instance in &instances {
            let made = |gesture: &KeyGesture| {
                instance.instance_type == Some(gesture.instance_type()) && (has_push || *gesture != KeyGesture::PushAndTurn)
            };
            for gesture in KeyGesture::all().filter(made) {
                let key = address(adapter_id, short_address, instance.instance_number, gesture);
                tell(self.row(&key, gesture, (instance, &instances)));
            }
        }
    }

    fn key(&self, key: &KeyAddress, gesture: KeyGesture) -> Option<KeyDetailDto> {
        let (adapter_id, short_address) = key.device();
        let instances = self.instances(adapter_id, short_address);
        let instance = instances.iter().find(|instance| instance.instance_number == key.instance_number)?;
        Some(KeyDetailDto { key: self.row(key, gesture, (instance, &instances)), rule_text: self.rule_text(key, gesture) })
    }

    fn now(&self, key: &KeyAddress, gesture: KeyGesture) -> KeyNow {
        let (adapter_id, short_address) = key.device();
        self.now_of(key, gesture, &self.instances(adapter_id, short_address))
    }

    fn standin_of(&self, adapter_id: u8, action: &KeyAction) -> Option<Standin> {
        standin_of(action, &|target| self.store.wire_target(adapter_id, target))
    }

    fn room_action(&self, led: &KeyRoom) -> Result<KeyAction, NoRoomAction> {
        let table = self.rooms.rooms_table();
        if table.trouble == Some(RoomsTrouble::Unreadable) {
            return Err(NoRoomAction::Unreadable);
        }
        table.rooms.ordinary_action(led).map_err(|none| match none {
            NoOrdinaryAction::NoSuchRoom => NoRoomAction::Unknown,
            NoOrdinaryAction::NothingToDo => NoRoomAction::NothingToDo,
        })
    }

    fn own_node(&self) -> u8 {
        self.store.cluster_settings_view().node_number
    }

    fn indicators(&self, adapter_id: u8, short_address: u8) -> Vec<KeyIndicatorDto> {
        let shown = |(place, indicator): (KeyPlace, KeyIndicator)| {
            let key = InputRef { adapter_id, device_short_address: short_address, instance_number: place.instance_number };
            KeyIndicatorDto::new(place.instance_number, &indicator, self.rules.indicator_lit(&key, &indicator))
        };
        self.store.key_indicators_of((adapter_id, short_address)).into_iter().map(shown).collect()
    }
}

impl KeyActionsBridge {
    fn held_by_the_button(&self, key: &KeyAddress) -> Option<KeyNow> {
        let gesture = KeyGesture::from_code(key.gesture)?;
        let row = self.store.key_row(key)?;
        let button = self.button(key, gesture, Some(&row))?;
        let KeyRow { action, own_standin, room } = row;
        Some(KeyNow { action: Some(action), own_standin, room, button: Some(button), ..KeyNow::default() })
    }
}

impl ButtonCopiesHttpState for KeyActionsBridge {
    fn copy_in_the_button(&self, key: &KeyAddress) -> Option<ButtonCopy> {
        self.held_by_the_button(key)?.copy_in_the_button()
    }

    fn is_left_in_the_button(&self, key: &KeyAddress) -> bool {
        self.held_by_the_button(key).is_some_and(|now| now.is_left_in_the_button())
    }
}

pub(super) fn address(registry_adapter_id: u8, short_address: u8, instance_number: u8, gesture: KeyGesture) -> KeyAddress {
    KeyAddress { registry_adapter_id, short_address, instance_number, gesture: gesture.code() }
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

#[cfg(test)]
mod tests {
    use dali2rust_domain::dali::dev103::ButtonEvent;
    use dali2rust_domain::key_actions::{KeyAction, KeyEffect};

    use super::{address, text_of};

    const SHORT: u8 = 4;

    #[test]
    fn leaving_home_has_a_rule_only_where_one_line_is_all_there_is() {
        let key = address(0, SHORT, 1, ButtonEvent::ShortPress.into());
        let leaving = KeyAction { targets: Vec::new(), effect: KeyEffect::AllOff };
        let text = |adapters| text_of(&key, ButtonEvent::ShortPress.into(), &leaving, adapters);
        assert!(text(1).is_some_and(|text| text.contains("broadcast.off()")), "{:?}", text(1));
        assert_eq!(text(2), None, "a rule cannot name the second line, and half of the action is another action");
    }
}
