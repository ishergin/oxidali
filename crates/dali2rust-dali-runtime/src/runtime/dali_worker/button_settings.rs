use super::*;

use dali2rust_contracts::msg::{
    BusEventPayload, Dali103ButtonSettingsChunkEvent, Dali103ButtonSettingsReadCommand, Dali103ButtonSettingsReadEvent,
};
use dali2rust_domain::dali::db4b::{settings_chunks, Settings, SettingsHeader, SETTINGS_CHUNKS};

use super::button_status::end_unanswered;
use crate::runtime::executor::dev103_button_settings::read_button_settings;

const BUTTON_SETTINGS_LOST: &str = "button_settings_event_lost";
const LOST: (ErrorCode, &str) = (ErrorCode::CommandsIngressOverload, BUTTON_SETTINGS_LOST);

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
    let known = env.read_port.button_settings(registry_adapter_id, short_address);
    let read = read_button_settings(controller, short_address, known.as_ref());
    let recorded = read.map(|read| job.tell(read.header, read.changed.as_ref()));
    job.close(recorded);
}

impl ButtonJob<'_> {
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

    fn publish(&self, payload: BusEventPayload) -> bool {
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

    fn close(&self, recorded: Result<bool, SemanticDaliError>) {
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
