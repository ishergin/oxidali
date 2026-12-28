use dali2rust_bus::{publish_required, BusChannel, BusFrame, REQUIRED_PUBLISH_BACKOFF_MS, REQUIRED_PUBLISH_UNCAPPED};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{BusEventPayload, ErrorCode, KeyIndicatorChangedEvent, KeyOwnStateSetCommand, Origin};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::bus_unit::tells_a_power_cycle;
use dali2rust_rules_model::InputRef;

use super::RulesWorker;
use crate::runtime::engine::{Effect, EngineInput, Glance, WorldSnapshot};

const OF_AN_INDICATOR: &str = "key indicator";
const KEY_HAS_NO_OWN_STATE: &str = "key_has_no_own_state";

impl RulesWorker {
    pub(super) fn follow_the_lights(&mut self, payload: &BusEventPayload) {
        if self.indicators.is_empty() {
            return;
        }
        let now = self.world.now_ms();
        match payload {
            BusEventPayload::ButtonPresenceChangedEvent(button) => {
                self.indicators.forget_shown(button.adapter_id, Some(button.short_address), now);
            }
            BusEventPayload::Dali103ButtonStatusReadEvent(read) if tells_a_power_cycle(read.answer) => {
                self.indicators.forget_shown(read.registry_adapter_id, Some(read.short_address), now);
            }
            BusEventPayload::InputDeviceChangedEvent(_) => self.indicators.look_again(now),
            payload if moves_a_light(payload) => self.indicators.look_again(now),
            _ => {}
        }
    }

    pub(super) fn light_the_keys(&mut self) {
        let now = self.world.now_ms();
        if !self.indicators.is_due(now) {
            return;
        }
        let snapshot = self.snapshot(now, &EngineInput::Tick);
        let Glance { drives, told, asks } = self.indicators.glance(&snapshot);
        self.store.hold_indicators(self.indicators.table());
        self.ask_the_wire(&asks);
        for (input, on) in drives {
            if !self.drive_the_indicator(input, on, &snapshot) {
                self.indicators.refused(input, now);
            }
        }
        for (key, lit) in told {
            self.tell_the_indicator(key, lit);
        }
    }

    fn drive_the_indicator(&self, input: InputRef, on: bool, snapshot: &WorldSnapshot) -> bool {
        let executor = self.executor(OF_AN_INDICATOR, 0);
        executor.execute(&[Effect::InputFeedback { input, on }], snapshot, self.chain_correlation(0)).refused.is_empty()
    }

    fn tell_the_indicator(&self, key: InputRef, lit: Option<bool>) {
        let changed = KeyIndicatorChangedEvent {
            registry_adapter_id: key.adapter_id,
            short_address: key.device_short_address,
            instance_number: key.instance_number,
            lit,
        };
        let event = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, self.bus_id.0, Some(Origin::Rules), changed);
        publish_required(
            &self.publisher,
            BusChannel::Events,
            BusFrame::event(event),
            &REQUIRED_PUBLISH_BACKOFF_MS,
            REQUIRED_PUBLISH_UNCAPPED,
            OF_AN_INDICATOR,
        );
    }

    pub(super) fn on_own_state(&mut self, correlation_id: u64, set: &KeyOwnStateSetCommand) {
        let key = InputRef {
            adapter_id: set.registry_adapter_id,
            device_short_address: set.short_address,
            instance_number: set.instance_number,
        };
        let is_set = self.indicators.set_own(key, set.on, self.world.now_ms());
        self.confirm(correlation_id, if is_set { Ok(()) } else { Err((ErrorCode::NotFound, KEY_HAS_NO_OWN_STATE)) });
    }
}

const fn moves_a_light(payload: &BusEventPayload) -> bool {
    matches!(
        payload,
        BusEventPayload::RuntimeStateChangedEvent(_)
            | BusEventPayload::VirtualLampChangedEvent(_)
            | BusEventPayload::GroupMatrixChangedEvent(_)
            | BusEventPayload::ClusterStateChangedEvent(_)
            | BusEventPayload::RegistrySliceReloadedEvent(_)
    )
}
