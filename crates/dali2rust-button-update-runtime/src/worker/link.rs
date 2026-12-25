use dali2rust_bus::BusFrame;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ButtonAnswer, ConfirmationEnvelope, Dali103ButtonIdentityReadCommand,
    Dali103ButtonStatusReadCommand, Dali105FirmwareBlockCommand, Dali105FirmwareStepCommand, DeliveryStatus,
    DeviceFirmwareAnswer, DeviceFirmwareStep, FirmwareBlockOutcome,
};
use dali2rust_domain::dali::frame::HoldCause;

use super::{ButtonUpdateWorker, TICK};
use crate::record::UpdateRecord;
use crate::shared::Progress;
use crate::transfer::{Found, Pace, Passive, Reading, UpdateLink};

const REPLY_PATIENCE_MS: u32 = 30_000;

fn refused_as_passive(confirmation: &ConfirmationEnvelope) -> bool {
    let error = confirmation.confirmation.error.as_ref();
    error.is_some_and(|error| error.message.as_str() == HoldCause::Passive.message())
}

impl ButtonUpdateWorker {
    fn ask(&mut self, payload: impl Into<BusCommandPayload>) -> Result<Option<BusEventPayload>, Passive> {
        let correlation_id = self.correlation.next_id();
        self.publish_command(correlation_id, payload);
        let begun = self.now_ms();
        while self.now_ms().wrapping_sub(begun) < REPLY_PATIENCE_MS {
            match self.hear(Some(TICK)) {
                Some(BusFrame::Event(event)) if event.meta.correlation_id == correlation_id => return Ok(Some(event.payload.clone())),
                Some(BusFrame::Confirmation(refusal))
                    if refusal.meta.correlation_id == correlation_id && refusal.status != DeliveryStatus::Ok =>
                {
                    return if refused_as_passive(&refusal) { Err(Passive) } else { Ok(None) };
                }
                Some(BusFrame::Command(command)) => self.obey(&command),
                _ => {}
            }
            if self.stopped {
                return Err(Passive);
            }
        }
        Ok(None)
    }
}

impl UpdateLink for ButtonUpdateWorker {
    fn step(&mut self, step: DeviceFirmwareStep) -> Result<Option<DeviceFirmwareAnswer>, Passive> {
        let registry_adapter_id = self.adapter_id;
        Ok(match self.ask(Dali105FirmwareStepCommand { registry_adapter_id, step })? {
            Some(BusEventPayload::Dali105FirmwareStepEvent(fact)) => Some(fact.answer),
            _ => None,
        })
    }

    fn block(&mut self, block: u32, from_frame: u8) -> Result<Option<FirmwareBlockOutcome>, Passive> {
        let registry_adapter_id = self.adapter_id;
        Ok(match self.ask(Dali105FirmwareBlockCommand { registry_adapter_id, block, from_frame })? {
            Some(BusEventPayload::Dali105FirmwareBlockEvent(fact)) => Some(fact.outcome),
            _ => None,
        })
    }

    fn presence(&mut self, short_address: u8) -> Result<Reading<()>, Passive> {
        let registry_adapter_id = self.adapter_id;
        let read = Dali103ButtonStatusReadCommand { registry_adapter_id, short_address, find_controllers_group: false };
        Ok(match self.ask(read)? {
            Some(BusEventPayload::Dali103ButtonStatusReadEvent(fact)) if fact.answer == ButtonAnswer::Silence => Reading::Silence,
            Some(BusEventPayload::Dali103ButtonStatusReadEvent(_)) => Reading::Got(()),
            _ => Reading::NotAsked,
        })
    }

    fn identity(&mut self, short_address: u8) -> Result<Reading<Found>, Passive> {
        let registry_adapter_id = self.adapter_id;
        Ok(match self.ask(Dali103ButtonIdentityReadCommand { registry_adapter_id, short_address })? {
            Some(BusEventPayload::Dali103ButtonReadEvent(fact)) => fact.button.map_or(Reading::Silence, |button| {
                let serial = button.identity.serial;
                button.identity.firmware.map_or(Reading::NotAsked, |version| Reading::Got(Found { serial, version }))
            }),
            _ => Reading::NotAsked,
        })
    }

    fn now_ms(&self) -> u32 {
        Self::now_ms(self)
    }

    fn wait(&mut self, ms: u32) -> Result<(), Passive> {
        self.sit(ms)
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn keep(&mut self, record: &UpdateRecord) {
        if !self.stopped {
            self.shared.keep(record);
        }
    }

    fn show(&mut self, record: &UpdateRecord, pace: Pace) {
        if self.shared.show(Progress { record: record.clone(), pace }) {
            self.publish_changed(record.adapter_id);
        }
    }
}
