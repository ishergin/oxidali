use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use dali2rust_bus::{BusChannel, BusFrame};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{
    CompactErrorPayload, ErrorCode, FadeWrite, Origin, RoomFadeExecuteCommand, RoomFadeExtended, RoomFadeLight,
    RoomFadeOutcomeEvent,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::rooms::{LampFade, RoomFade};

use super::apply_orchestrator_worker::ApplyWorker;
use super::apply_pacing::{
    pace_one_cell, publish_terminal_signal, publish_with_backoff, pump_events_until, AbortCause, CellWait, Failure, PacedCell,
    RunState, WaitStep, OUTCOME_TIMEOUT, SKIP_BATCH,
};
use super::attribute_cells::FadeCell;

pub(crate) const ROOM_UNKNOWN: &str = "room_unknown";
pub(crate) const CLUSTER_CHANNEL: &str = "cluster_channel";
const OUTCOME_INGRESS_OVERLOAD: &str = "outcome_ingress_overload";
const REST_AFTER_A_BATCH: Duration = Duration::from_millis(10);

pub(crate) fn write_the_fade_of_a_room(cx: &ApplyWorker<'_>, workflow: u64, body: &RoomFadeExecuteCommand) {
    cx.counters.runs_started.fetch_add(1, Ordering::Relaxed);
    while cx.ev_rx.try_recv().is_ok() {}
    let run = RunState::begin(cx, workflow, 0, body.operation_key.as_str());
    if run.operation_is_terminal() {
        return run.counters.note_aborted(AbortCause::Ended);
    }
    let Some(room) = cx.fades.room_fade(body.room_id) else {
        return publish_terminal_signal(&run, Some((ErrorCode::NotFound, ROOM_UNKNOWN.to_string())));
    };
    let mut writing = Writing { run: &run, fade: body.fade, told_in_a_row: 0, first_failure: None };
    match writing.go_through(&room) {
        Ok(()) => publish_terminal_signal(&run, writing.first_failure),
        Err(cause) => run.counters.note_aborted(cause),
    }
}

struct Writing<'r, 'a> {
    run: &'r RunState<'a>,
    fade: FadeWrite,
    told_in_a_row: usize,
    first_failure: Failure,
}

impl Writing<'_, '_> {
    fn go_through(&mut self, room: &RoomFade) -> Result<(), AbortCause> {
        for number in &room.channels {
            self.tell(RoomFadeLight::Channel(*number), left_out(CLUSTER_CHANNEL), RoomFadeExtended::Settled)?;
        }
        room.lamps.iter().try_for_each(|lamp| self.write(lamp))
    }

    fn write(&mut self, lamp: &LampFade) -> Result<(), AbortCause> {
        let (registry_adapter_id, fade) = (lamp.lamp.adapter_id, self.fade);
        let light = RoomFadeLight::Lamp { registry_adapter_id, virtual_lamp_id: lamp.lamp.id, short_address: lamp.short_address };
        let Some(short_address) = lamp.short_address else {
            return self.tell(light, left_out(ErrorCode::VlUnbound.rest_name()), RoomFadeExtended::Settled);
        };
        let cell = FadeCell { registry_adapter_id, short_address, fade };
        let refusal = match pace_one_cell(&self.run.for_adapter(registry_adapter_id), cell) {
            CellWait::Done { hard_error } => hard_error,
            CellWait::TimedOut => Some((ErrorCode::ExecutionFailed, OUTCOME_TIMEOUT.to_string())),
            CellWait::Aborted(cause) => return Err(cause),
        };
        self.told_in_a_row = 0;
        match refusal {
            Some((FadeCell::SKIP, _)) if takes_the_rest(fade) => self.tell(light, None, RoomFadeExtended::Absent),
            None => self.tell(light, None, extended_of(lamp, fade)),
            refused => self.tell(light, refused, RoomFadeExtended::Settled),
        }
    }

    fn tell(&mut self, light: RoomFadeLight, refusal: Failure, extended: RoomFadeExtended) -> Result<(), AbortCause> {
        let error = refusal.as_ref().map(|(code, message)| CompactErrorPayload::new(*code, message));
        let event = RoomFadeOutcomeEvent { light, extended, error };
        let run = self.run;
        let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, run.workflow, run.bus_id.0, Some(Origin::Internal), event);
        let is_told = publish_with_backoff(run, BusChannel::Events, BusFrame::event(envelope));
        let untold = (!is_told).then(|| (ErrorCode::CommandsIngressOverload, OUTCOME_INGRESS_OVERLOAD.to_string()));
        let failure = untold.or(refusal.filter(|(code, _)| *code != FadeCell::SKIP));
        self.first_failure = self.first_failure.take().or(failure);
        self.rest()
    }

    fn rest(&mut self) -> Result<(), AbortCause> {
        self.told_in_a_row += 1;
        if self.told_in_a_row < SKIP_BATCH {
            return Ok(());
        }
        self.told_in_a_row = 0;
        match pump_events_until(self.run, Instant::now() + REST_AFTER_A_BATCH, |_| WaitStep::Continue) {
            CellWait::Aborted(cause) => Err(cause),
            _ => Ok(()),
        }
    }
}

fn takes_the_rest(fade: FadeWrite) -> bool {
    fade.fade_rate.is_some() || fade.fade_time_ms.is_some_and(|ms| ms > 0)
}

// IEC 62386-102 §9.5.4
fn extended_of(lamp: &LampFade, fade: FadeWrite) -> RoomFadeExtended {
    let is_chosen = fade.extended_fade_time_ms.is_some_and(|ms| ms > 0);
    let waits = is_chosen && fade.fade_time_ms.or(lamp.fade_time_ms).is_some_and(|ms| ms > 0);
    if waits { RoomFadeExtended::Waits } else { RoomFadeExtended::Settled }
}

fn left_out(why: &str) -> Failure {
    Some((FadeCell::SKIP, why.to_string()))
}
