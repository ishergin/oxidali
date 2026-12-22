use super::*;

use std::cell::RefCell;

use dali2rust_contracts::msg::{
    BusEventPayload, Dali103ButtonSettingsChunkEvent, Dali103ButtonSettingsReadCommand, Dali103ButtonSettingsReadEvent,
    Dali103ButtonSettingsStageCommand, Dali103ButtonSettingsWriteCommand,
};
use dali2rust_domain::dali::db4b::{settings_chunks, Settings, SettingsAssembly, SettingsHeader, SETTINGS_CHUNKS};

use super::button_status::end_unanswered;
use super::event_setup::set_up_events;
use crate::runtime::executor::dev103_button_settings::{
    read_button_settings, write_button_settings, SettingsWrite, LOCK_NOT_RESTORED, SETTINGS_CHANGED,
};

const BUTTON_SETTINGS_LOST: &str = "button_settings_event_lost";
const RECORD_INCOMPLETE: &str = "button_settings_incomplete";
const LOST: (ErrorCode, &str) = (ErrorCode::CommandsIngressOverload, BUTTON_SETTINGS_LOST);

#[derive(Default)]
pub(super) struct SettingsStage(RefCell<(u64, SettingsAssembly)>);

impl SettingsStage {
    pub(super) fn put(&self, correlation_id: u64, chunk: &Dali103ButtonSettingsStageCommand) {
        let mut held = self.0.borrow_mut();
        if held.0 != correlation_id {
            *held = (correlation_id, SettingsAssembly::default());
        }
        held.1.put(chunk.chunk_index, &chunk.bytes);
    }

    fn take(&self, correlation_id: u64) -> Option<Settings> {
        let (staged_by, record) = self.0.take();
        record.whole().filter(|_| staged_by == correlation_id).and_then(|record| Settings::parse(record).ok())
    }
}

pub(super) struct ButtonJob<'a> {
    pub(super) env: &'a WorkerEnv<'a>,
    pub(super) correlation_id: u64,
    pub(super) origin: Origin,
    pub(super) registry_adapter_id: u8,
    pub(super) short_address: u8,
}

pub(super) fn handle_button_settings_read(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103ButtonSettingsReadCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let recorded = job.read(controller);
    job.close(recorded);
}

pub(super) fn handle_button_settings_write(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103ButtonSettingsWriteCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let recorded = job.write(controller, cmd.base_generation);
    if recorded == Err(SemanticDaliError::Conflict(SETTINGS_CHANGED)) {
        let _ = job.read(controller);
    }
    job.close(recorded);
}

impl ButtonJob<'_> {
    fn read(&self, controller: &mut impl DaliApplicationController) -> Result<bool, SemanticDaliError> {
        let known = self.env.read_port.button_settings(self.registry_adapter_id, self.short_address);
        let read = read_button_settings(controller, self.short_address, known.as_ref())?;
        Ok(self.tell(read.header, read.changed.as_ref()))
    }

    #[inline(never)]
    fn write(
        &self,
        controller: &mut impl DaliApplicationController,
        base_generation: u16,
    ) -> Result<bool, SemanticDaliError> {
        let staged = self.env.settings_stage.take(self.correlation_id);
        let wanted = &staged.ok_or(SemanticDaliError::Conflict(RECORD_INCOMPLETE))?;
        let known = self.env.read_port.button_settings(self.registry_adapter_id, self.short_address);
        let write = SettingsWrite { base_generation, wanted, known: known.as_ref() };
        let written = write_button_settings(controller, self.short_address, &write)?;
        let mut recorded = self.tell(written.header, Some(wanted));
        if known.is_none_or(|known| known.settings.port_mode() != wanted.port_mode()) {
            recorded &= set_up_events(controller, self)?;
        }
        if written.locked { Ok(recorded) } else { Err(SemanticDaliError::OperationFailed(LOCK_NOT_RESTORED)) }
    }

    pub(super) fn tell(&self, header: SettingsHeader, settings: Option<&Settings>) -> bool {
        let (registry_adapter_id, short_address) = (self.registry_adapter_id, self.short_address);
        let mut chunks = settings.into_iter().flat_map(settings_chunks);
        let carried = chunks.all(|(chunk_index, bytes)| {
            let chunk = Dali103ButtonSettingsChunkEvent { registry_adapter_id, short_address, chunk_index, bytes };
            self.publish(chunk.into())
        });
        let read = Dali103ButtonSettingsReadEvent {
            registry_adapter_id,
            short_address,
            generation: header.generation,
            checksum: header.checksum,
            chunk_count: settings.map_or(0, |_| SETTINGS_CHUNKS),
        };
        carried && self.publish(read.into())
    }

    pub(super) fn publish(&self, payload: BusEventPayload) -> bool {
        let WorkerEnv { publisher, adapter_id, counters, .. } = *self.env;
        let ev = dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            self.correlation_id,
            adapter_id.0,
            Some(self.origin),
            payload,
        );
        publish_event_required(publisher, ev, counters, PublishKind::Series, "button-settings")
    }

    pub(super) fn close(&self, recorded: Result<bool, SemanticDaliError>) {
        let WorkerEnv { publisher, adapter_id, counters, .. } = *self.env;
        let (id, origin) = (self.correlation_id, self.origin);
        match (recorded, origin) {
            (Ok(true), Origin::Poller) => {}
            (Ok(true), _) => publish_worker_succeeded(publisher, adapter_id, id, origin, counters),
            (Ok(false), Origin::Poller) => answer_each_failed(publisher, &[id], counters, LOST),
            (Ok(false), _) => {
                publish::fail_operation_over_lost_fact(publisher, adapter_id, id, origin, BUTTON_SETTINGS_LOST, counters)
            }
            (Err(error), Origin::Poller) => end_unanswered(publisher, id, error, counters),
            (Err(error), _) => {
                publish_worker_failed(publisher, adapter_id, id, origin, error.code(), error.message(), counters);
            }
        }
    }
}
