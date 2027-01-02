use super::*;

use std::cell::RefCell;
use std::collections::BTreeMap;

use dali2rust_contracts::msg::{
    BusEventPayload, Dali103ApplicationControllerSetCommand, Dali103ButtonSettingsChunkEvent, Dali103ButtonSettingsReadCommand, Dali103ButtonSettingsReadEvent,
    Dali103ButtonSettingsStageCommand, Dali103ButtonSettingsWriteCommand, Dali103DeviceConfiguredEvent, Dali103KnobRecentreCommand,
};
use dali2rust_domain::dali::db4b::record::PortMode;
use dali2rust_domain::dali::db4b::{crc16, settings_chunks, ButtonSerial, Settings, SettingsAssembly, SettingsHeader, SETTINGS_CHUNKS};
use dali2rust_domain::dali::dev103::bus_unit::STATUS_APPLICATION_ACTIVE;
use dali2rust_domain::key_actions::save::{ask, events_of_the_record};
use dali2rust_domain::registry::ButtonSettingsCopy;

use super::button_status::end_unanswered;
use super::dev103::{
    configured_event_base, confirm_request, publish_device_configured, publish_verdict, put_the_probe, set_application_controller_and_tell,
};
use super::event_setup::{open_key_events, set_up_events, EVENTS_NOT_SET_UP};
use crate::runtime::executor::dev103_button::{answers_as, recognise_buttons};
use crate::runtime::executor::dev103_button_status::read_device_status;
use crate::runtime::executor::dev103_feedback::probe_feedback;
use crate::runtime::executor::dev103_button_settings::{
    read_button_settings, recentre_knob, settings_generation, write_button_settings, SettingsWrite, LOCK_NOT_RESTORED, NOT_A_BUTTON,
    RESULT_UNKNOWN, SETTINGS_CHANGED,
};

const BUTTON_SETTINGS_LOST: &str = "button_settings_event_lost";
const RECORD_INCOMPLETE: &str = "button_settings_incomplete";
pub(super) const ANOTHER_BUTTON: &str = "button_replaced";
pub(super) const LOST: (ErrorCode, &str) = (ErrorCode::CommandsIngressOverload, BUTTON_SETTINGS_LOST);
const SETTINGS_FACT: &str = "button-settings";

#[derive(Default)]
pub(super) struct SettingsStage {
    staged: RefCell<(u64, SettingsAssembly)>,
    unjudged: RefCell<BTreeMap<(u8, u8), u16>>,
}

impl SettingsStage {
    pub(super) fn put(&self, correlation_id: u64, chunk: &Dali103ButtonSettingsStageCommand) {
        let mut held = self.staged.borrow_mut();
        if held.0 != correlation_id {
            *held = (correlation_id, SettingsAssembly::default());
        }
        held.1.put(chunk.chunk_index, &chunk.bytes);
    }

    fn take(&self, correlation_id: u64) -> Option<Settings> {
        let (staged_by, record) = self.staged.take();
        record.whole().filter(|_| staged_by == correlation_id).and_then(|record| Settings::parse(record).ok())
    }

    fn is_unjudged(&self, button: (u8, u8), checksum: u16) {
        self.unjudged.borrow_mut().insert(button, checksum);
    }

    fn is_judged(&self, button: (u8, u8)) {
        self.unjudged.borrow_mut().remove(&button);
    }

    fn judges(&self, button: (u8, u8), checksum: u16) -> bool {
        self.unjudged.borrow_mut().remove(&button) == Some(checksum)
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
    let recorded = if origin == Origin::Poller { job.read(controller) } else { job.read_for_a_person(controller) };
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
    let recorded = job.write(controller, cmd);
    if recorded == Err(SemanticDaliError::Conflict(SETTINGS_CHANGED)) {
        let _ = job.read_anew(controller);
    }
    job.close(recorded);
}

pub(super) fn handle_knob_recentre(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103KnobRecentreCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    confirm_request(env.publisher, correlation_id, env.counters, job.recentre(controller));
}

pub(super) struct Recorded {
    told: bool,
    events_set_up: bool,
    indicators_unread: Option<PortMode>,
    locked: bool,
    asked: Vec<(u8, u8)>,
}

impl Recorded {
    pub(super) fn with_events(
        self,
        controller: &mut impl DaliApplicationController,
        job: &ButtonJob<'_>,
        also: &[(u8, u8)],
    ) -> Result<bool, SemanticDaliError> {
        let set_up = self.events_set_up || set_up_events(controller, job).map_err(as_events_not_set_up)?;
        let probed = job.probe_indicators(controller, self.indicators_unread.filter(|_| self.events_set_up));
        let set_up = probed.map_err(as_events_not_set_up)? && set_up;
        let mut asked = if self.events_set_up { job.still_closed(self.asked) } else { self.asked };
        for (instance, opens) in also {
            ask(&mut asked, *instance, *opens);
        }
        let opened = open_key_events(controller, job, &asked).map_err(as_events_not_set_up)?;
        if self.locked { Ok(self.told && set_up && opened) } else { Err(SemanticDaliError::OperationFailed(LOCK_NOT_RESTORED)) }
    }
}

pub(super) fn as_events_not_set_up(error: SemanticDaliError) -> SemanticDaliError {
    if error.is_preempted() {
        return error;
    }
    log::warn!("DALI worker: the settings are in force, their events are not set up: {}", error.message());
    SemanticDaliError::OperationFailed(EVENTS_NOT_SET_UP)
}

impl ButtonJob<'_> {
    pub(super) fn read(&self, controller: &mut impl DaliApplicationController) -> Result<bool, SemanticDaliError> {
        let known = self.env.read_port.button_settings(self.registry_adapter_id, self.short_address);
        let read = read_button_settings(controller, self.short_address, known.as_ref())?;
        if read.changed.is_some() {
            self.prove_the_button(controller)?;
        }
        let is_ours = read.changed.is_some() && self.env.settings_stage.judges(self.button(), read.header.checksum);
        let told = self.tell(read.header, read.changed.as_ref(), is_ours);
        let held = known.filter(|_| self.origin != Origin::Poller).map(|known| known.settings);
        let unread = read.changed.or(held).and_then(|now| self.unread_indicators(&now));
        Ok(self.probe_indicators(controller, unread)? && told)
    }

    // DiiA SW098bp §11.6.1
    fn probe_indicators(
        &self,
        controller: &mut impl DaliApplicationController,
        unread: Option<PortMode>,
    ) -> Result<bool, SemanticDaliError> {
        let mut told = true;
        for number in 0..unread.map_or(0, |mode| mode.instances() as u8) {
            controller.step_boundary();
            let mut body = configured_event_base(self.registry_adapter_id, self.short_address, number);
            put_the_probe(&mut body, &probe_feedback(controller, self.short_address, number)?);
            told &= self.publish(body.into());
        }
        Ok(told)
    }

    fn read_for_a_person(&self, controller: &mut impl DaliApplicationController) -> Result<bool, SemanticDaliError> {
        self.prove_the_button(controller)?;
        self.read_anew(controller)
    }

    pub(super) fn read_anew(&self, controller: &mut impl DaliApplicationController) -> Result<bool, SemanticDaliError> {
        let told = self.read(controller)?;
        let device_status = Some(read_device_status(controller, self.short_address)?);
        let (registry_adapter_id, short_address) = (self.registry_adapter_id, self.short_address);
        let body = Dali103DeviceConfiguredEvent { registry_adapter_id, short_address, device_status, written: false };
        let WorkerEnv { publisher, adapter_id, counters, .. } = *self.env;
        Ok(publish_device_configured(publisher, adapter_id, self.correlation_id, body, counters) && told)
    }

    // IEC 62386-103 Table 15
    pub(super) fn prove_the_mode(
        &self,
        controller: &mut impl DaliApplicationController,
        application_controller: Option<bool>,
    ) -> Result<(), SemanticDaliError> {
        let Some(seen) = application_controller else { return Ok(()) };
        let acts = read_device_status(controller, self.short_address)? & STATUS_APPLICATION_ACTIVE != 0;
        if acts == seen { Ok(()) } else { Err(SemanticDaliError::Conflict(SETTINGS_CHANGED)) }
    }

    pub(super) fn prove_the_generation(
        &self,
        controller: &mut impl DaliApplicationController,
        base_generation: u16,
    ) -> Result<(), SemanticDaliError> {
        let held = settings_generation(controller, self.short_address)?;
        if held == base_generation { Ok(()) } else { Err(SemanticDaliError::Conflict(SETTINGS_CHANGED)) }
    }

    fn identify_again(&self, controller: &mut impl DaliApplicationController) -> Result<(), SemanticDaliError> {
        let WorkerEnv { publisher, adapter_id, counters, read_port, .. } = *self.env;
        let known = |short_address| read_port.known_button(self.registry_adapter_id, short_address);
        recognise_buttons(controller, &[self.short_address], &known, &mut |short_address, verdict| {
            let device = (self.registry_adapter_id, short_address);
            publish_verdict(publisher, (adapter_id, self.correlation_id), device, verdict, counters);
        })
    }

    fn write(
        &self,
        controller: &mut impl DaliApplicationController,
        cmd: &Dali103ButtonSettingsWriteCommand,
    ) -> Result<bool, SemanticDaliError> {
        let recorded = self.record(controller, cmd.base_generation)?;
        let switched = cmd.application_controller.map(|enabled| self.switch_application_controller(controller, enabled));
        let told = switched.transpose()?.unwrap_or(true);
        Ok(recorded.with_events(controller, self, &[])? && told)
    }

    pub(super) fn switch_application_controller(
        &self,
        controller: &mut impl DaliApplicationController,
        enabled: bool,
    ) -> Result<bool, SemanticDaliError> {
        let (registry_adapter_id, short_address) = (self.registry_adapter_id, self.short_address);
        let set = Dali103ApplicationControllerSetCommand { registry_adapter_id, short_address, enabled };
        let WorkerEnv { publisher, adapter_id, counters, .. } = *self.env;
        set_application_controller_and_tell(controller, publisher, adapter_id, self.correlation_id, &set, counters)
    }

    #[inline(never)]
    pub(super) fn record(
        &self,
        controller: &mut impl DaliApplicationController,
        base_generation: u16,
    ) -> Result<Recorded, SemanticDaliError> {
        let staged = self.env.settings_stage.take(self.correlation_id);
        let wanted = &staged.ok_or(SemanticDaliError::Conflict(RECORD_INCOMPLETE))?;
        self.prove_the_button(controller)?;
        self.write_over(controller, base_generation, wanted)
    }

    fn recentre(&self, controller: &mut impl DaliApplicationController) -> Result<(), SemanticDaliError> {
        let known = self.env.read_port.known_button(self.registry_adapter_id, self.short_address);
        self.prove_the_serial(controller, known.ok_or(SemanticDaliError::Conflict(NOT_A_BUTTON))?.serial)?;
        recentre_knob(controller, self.short_address)
    }

    pub(super) fn prove_the_button(&self, controller: &mut impl DaliApplicationController) -> Result<(), SemanticDaliError> {
        let known = self.env.read_port.known_button(self.registry_adapter_id, self.short_address);
        known.map_or(Ok(()), |known| self.prove_the_serial(controller, known.serial))
    }

    pub(super) fn prove_the_serial(
        &self,
        controller: &mut impl DaliApplicationController,
        serial: ButtonSerial,
    ) -> Result<(), SemanticDaliError> {
        if answers_as(controller, self.short_address, serial)? {
            return Ok(());
        }
        self.identify_again(controller)?;
        Err(SemanticDaliError::Conflict(ANOTHER_BUTTON))
    }

    #[inline(never)]
    pub(super) fn put(
        &self,
        controller: &mut impl DaliApplicationController,
        wanted: &Settings,
    ) -> Result<bool, SemanticDaliError> {
        let base_generation = settings_generation(controller, self.short_address)?;
        let recorded = self.write_over(controller, base_generation, wanted)?;
        if recorded.locked { Ok(recorded.told) } else { Err(SemanticDaliError::OperationFailed(LOCK_NOT_RESTORED)) }
    }

    fn write_over(
        &self,
        controller: &mut impl DaliApplicationController,
        base_generation: u16,
        wanted: &Settings,
    ) -> Result<Recorded, SemanticDaliError> {
        let known = self.env.read_port.button_settings(self.registry_adapter_id, self.short_address);
        let write = SettingsWrite { base_generation, wanted, known: known.as_ref() };
        let written = write_button_settings(controller, self.short_address, &write);
        match &written {
            Err(SemanticDaliError::OperationFailed(RESULT_UNKNOWN)) => {
                self.env.settings_stage.is_unjudged(self.button(), crc16(wanted.bytes()));
            }
            Ok(_) => self.env.settings_stage.is_judged(self.button()),
            Err(_) => {}
        }
        let written = written?;
        Ok(Recorded {
            told: self.tell(written.header, Some(wanted), true),
            events_set_up: self.events_are_set_up(known.as_ref(), wanted.port_mode()),
            indicators_unread: self.unread_indicators(wanted),
            locked: written.locked,
            asked: events_of_the_record(wanted),
        })
    }

    const fn button(&self) -> (u8, u8) {
        (self.registry_adapter_id, self.short_address)
    }

    fn still_closed(&self, asked: Vec<(u8, u8)>) -> Vec<(u8, u8)> {
        let keys = self.env.read_port.listening_keys(self.registry_adapter_id, self.short_address);
        let open = |(number, bits): &(u8, u8)| keys.iter().any(|key| key.instance_number == *number && key.events.carry(*bits));
        asked.into_iter().filter(|asked| !open(asked)).collect()
    }

    fn unread_indicators(&self, now: &Settings) -> Option<PortMode> {
        let (adapter_id, short_address) = self.button();
        let are_read = self.env.read_port.indicators_are_read(adapter_id, short_address, now.indicators_fitted());
        (!are_read).then_some(now.port_mode())
    }

    fn events_are_set_up(&self, known: Option<&ButtonSettingsCopy>, mode: PortMode) -> bool {
        let same_keys = known.is_some_and(|known| known.settings.port_mode() == mode);
        let (adapter_id, short_address) = (self.registry_adapter_id, self.short_address);
        same_keys && self.env.read_port.events_are_set_up(adapter_id, short_address, mode.instances() as u8)
    }

    pub(super) fn tell(&self, header: SettingsHeader, settings: Option<&Settings>, written_here: bool) -> bool {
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
            written_here,
        };
        carried && self.publish(read.into())
    }

    pub(super) fn publish(&self, payload: BusEventPayload) -> bool {
        self.publish_as(SETTINGS_FACT, payload)
    }

    pub(super) fn publish_as(&self, fact: &str, payload: BusEventPayload) -> bool {
        let WorkerEnv { publisher, adapter_id, counters, .. } = *self.env;
        let ev = dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            self.correlation_id,
            adapter_id.0,
            Some(self.origin),
            payload,
        );
        publish_event_required(publisher, ev, counters, PublishKind::Series, fact)
    }

    pub(super) fn close(&self, recorded: Result<bool, SemanticDaliError>) {
        self.close_over(recorded, BUTTON_SETTINGS_LOST);
    }

    pub(super) fn close_over(&self, recorded: Result<bool, SemanticDaliError>, lost: &str) {
        let WorkerEnv { publisher, adapter_id, counters, .. } = *self.env;
        let (id, origin) = (self.correlation_id, self.origin);
        match (recorded, origin) {
            (Ok(true), Origin::Poller) => {}
            (Ok(true), _) => publish_worker_succeeded(publisher, adapter_id, id, origin, counters),
            (Ok(false), Origin::Poller) => answer_each_failed(publisher, &[id], counters, (LOST.0, lost)),
            (Ok(false), _) => {
                publish::fail_operation_over_lost_fact(publisher, adapter_id, id, origin, lost, counters)
            }
            (Err(error), Origin::Poller) => end_unanswered(publisher, id, error, counters),
            (Err(error), _) => {
                publish_worker_failed(publisher, adapter_id, id, origin, error.code(), error.message(), counters);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SettingsStage;

    #[test]
    fn a_write_without_a_verdict_is_forgotten_only_by_a_verdict_of_its_own_button() {
        let (stage, one, other) = (SettingsStage::default(), (0, 5), (0, 6));
        assert!(!stage.judges(one, 0x1234));
        stage.is_unjudged(one, 0x1234);
        stage.is_unjudged(other, 0x5678);
        stage.is_judged(other);
        assert!(!stage.judges(other, 0x5678), "its write got a verdict");
        assert!(stage.judges(one, 0x1234));
        assert!(!stage.judges(one, 0x1234), "told once");
        stage.is_unjudged(one, 0x1234);
        assert!(!stage.judges(one, 0x1235), "somebody else wrote after us");
        assert!(!stage.judges(one, 0x1234));
    }
}
