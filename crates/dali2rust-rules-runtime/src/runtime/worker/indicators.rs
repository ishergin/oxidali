use dali2rust_bus::{publish_required, BusChannel, BusFrame, RequiredPublishOutcome, REQUIRED_PUBLISH_BACKOFF_MS};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{BusEventPayload, ErrorCode, KeyIndicatorChangedEvent, KeyOwnStateSetCommand, Origin};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::bus_unit::tells_a_power_cycle;
use dali2rust_rules_model::InputRef;

use super::RulesWorker;
use crate::runtime::engine::{Effect, EngineInput, Glance, Sent, WorldSnapshot};

const OF_AN_INDICATOR: &str = "key indicator";
const KEY_HAS_NO_OWN_STATE: &str = "key_has_no_own_state";
const TOLD_WITHIN_MS: u32 = 500;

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
        for target in asks {
            let asked = self.ask_about(&target);
            self.indicators.sent(Sent::Question(target), asked, now);
        }
        for (input, on) in drives {
            let driven = self.drive_the_indicator(input, on, &snapshot);
            self.indicators.sent(Sent::Led(input), driven, now);
        }
        self.tell_the_indicators(&told, now);
    }

    fn drive_the_indicator(&self, input: InputRef, on: bool, snapshot: &WorldSnapshot) -> Option<u64> {
        let correlation_id = self.chain_correlation(0);
        let report = self.executor(OF_AN_INDICATOR, 0).execute(&[Effect::InputFeedback { input, on }], snapshot, correlation_id);
        report.refused.is_empty().then_some(correlation_id)
    }

    fn tell_the_indicators(&mut self, told: &[(InputRef, Option<bool>)], now_ms: u64) {
        let mut budget_ms = TOLD_WITHIN_MS;
        for (key, lit) in told {
            let outcome = self.tell_the_indicator(*key, *lit, budget_ms);
            budget_ms = budget_ms.saturating_sub(outcome.slept_ms);
            if !outcome.queued {
                self.indicators.untold(*key, now_ms);
            }
        }
    }

    fn tell_the_indicator(&self, key: InputRef, lit: Option<bool>, budget_ms: u32) -> RequiredPublishOutcome {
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
            budget_ms,
            OF_AN_INDICATOR,
        )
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
