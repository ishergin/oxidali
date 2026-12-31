use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusEventPayload, CommandEnvelope, CompactErrorPayload, DaliAttributesWrittenEvent, DaliWriteAttributesCommand,
    Dt7SwitchingWrite, ErrorCode, EventEnvelope, FadeWrite, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::PolicyApplyCell;

use super::apply_orchestrator_worker::hard_error_of;
use super::apply_pacing::{Failure, PacedCell, RunState, PREEMPT_RETRIES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FadeCell {
    pub(crate) registry_adapter_id: u8,
    pub(crate) short_address: u8,
    pub(crate) fade: FadeWrite,
}

fn nothing_to_write(run: &RunState<'_>, short_address: u8) -> DaliWriteAttributesCommand {
    DaliWriteAttributesCommand {
        registry_adapter_id: run.registry_adapter_id,
        short_address,
        system_failure_level: None,
        power_on_level: None,
        fade_time_ms: None,
        fade_rate: None,
        extended_fade_time_ms: None,
        tc_coolest_mirek: None,
        tc_warmest_mirek: None,
        min_level: None,
        max_level: None,
        dimming_curve: None,
        switching: Dt7SwitchingWrite::default(),
        signals_operation: false,
        known_device_types: None,
        refusal_fails: true,
    }
}

fn written(run: &RunState<'_>, command: DaliWriteAttributesCommand) -> CommandEnvelope {
    command_envelope(SOURCE_ID_UNSPECIFIED, run.workflow, run.bus_id.0, Some(Origin::Api), command)
}

fn unwritten(run: &RunState<'_>, short_address: u8, (code, message): (ErrorCode, &str)) -> EventEnvelope {
    let outcome = DaliAttributesWrittenEvent {
        short_address,
        registry_adapter_id: run.registry_adapter_id,
        fade_time_ms: None,
        fade_rate: None,
        power_on_level: None,
        system_failure_level: None,
        extended_fade_time_ms: None,
        tc_coolest_mirek: None,
        tc_warmest_mirek: None,
        min_level: None,
        max_level: None,
        dimming_curve: None,
        switching: Dt7SwitchingWrite::default(),
        error: Some(CompactErrorPayload::new(code, message)),
    };
    event_envelope(SOURCE_ID_UNSPECIFIED, run.workflow, run.bus_id.0, Some(Origin::Internal), outcome)
}

fn outcome_of(ev: &EventEnvelope, short_address: u8) -> Option<&DaliAttributesWrittenEvent> {
    let BusEventPayload::DaliAttributesWrittenEvent(body) = &ev.payload else { return None };
    (body.short_address == short_address).then_some(body)
}

impl PacedCell for PolicyApplyCell {
    const OUTCOME_EVENT: &'static str = "DaliAttributesWrittenEvent";
    const SKIP: ErrorCode = ErrorCode::PolicyException;

    fn is_bound(&self) -> bool {
        !self.excepted
    }

    fn program_command(&self, run: &RunState<'_>) -> CommandEnvelope {
        let command = DaliWriteAttributesCommand {
            system_failure_level: self.system_failure_level,
            power_on_level: self.power_on_level,
            known_device_types: self.known_device_types,
            ..nothing_to_write(run, self.short_address)
        };
        written(run, command)
    }

    fn synthetic_outcome(&self, run: &RunState<'_>, code: ErrorCode, message: &str) -> EventEnvelope {
        unwritten(run, self.short_address, (code, message))
    }

    fn match_outcome(&self, ev: &EventEnvelope) -> Option<Failure> {
        outcome_of(ev, self.short_address).map(|body| hard_error_of(body.error.as_ref(), Self::SKIP))
    }

    fn describe(&self) -> String {
        format!("policy a{}", self.short_address)
    }
}

impl FadeCell {
    fn outcome<'e>(&self, ev: &'e EventEnvelope) -> Option<&'e DaliAttributesWrittenEvent> {
        outcome_of(ev, self.short_address).filter(|body| body.registry_adapter_id == self.registry_adapter_id)
    }
}

impl PacedCell for FadeCell {
    const OUTCOME_EVENT: &'static str = "DaliAttributesWrittenEvent";
    const SKIP: ErrorCode = ErrorCode::UnsupportedCapability;
    const YIELDS: u8 = PREEMPT_RETRIES;

    fn is_bound(&self) -> bool {
        true
    }

    fn program_command(&self, run: &RunState<'_>) -> CommandEnvelope {
        let command = DaliWriteAttributesCommand {
            fade_time_ms: self.fade.fade_time_ms,
            fade_rate: self.fade.fade_rate,
            extended_fade_time_ms: self.fade.extended_fade_time_ms,
            ..nothing_to_write(run, self.short_address)
        };
        written(run, command)
    }

    fn synthetic_outcome(&self, run: &RunState<'_>, code: ErrorCode, message: &str) -> EventEnvelope {
        unwritten(run, self.short_address, (code, message))
    }

    fn match_outcome(&self, ev: &EventEnvelope) -> Option<Failure> {
        let told = |error: &CompactErrorPayload| (error.code, error.message.as_str().to_string());
        self.outcome(ev).map(|body| body.error.as_ref().map(told))
    }

    fn left_after(&self, outcome: &EventEnvelope) -> Self {
        let Some(held) = self.outcome(outcome) else { return *self };
        let fade = FadeWrite {
            fade_time_ms: self.fade.fade_time_ms.filter(|_| held.fade_time_ms.is_none()),
            extended_fade_time_ms: self.fade.extended_fade_time_ms.filter(|_| held.extended_fade_time_ms.is_none()),
            fade_rate: self.fade.fade_rate.filter(|_| held.fade_rate.is_none()),
        };
        Self { fade, ..*self }
    }

    fn describe(&self) -> String {
        format!("fade a{}", self.short_address)
    }
}
