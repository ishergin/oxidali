use dali2rust_contracts::msg::{ClusterCommandCommand, ClusterSourceClass, ErrorCode};
use dali2rust_platform::liveness::monotonic_ms;

use crate::frame::{encode, Action, Command, Frame, Header, Target};
use crate::presence::OwnMode;

use super::super::counters::bump;
use super::super::execute::{is_supported, Gate};
use super::super::hint::{hint, publish_hint};
use super::super::landing::Way;
use super::super::outgoing::{is_relative, Admission, Due, Queued, Repeat, TargetKey};
use super::{confirm, ClusterWorkerPorts, NodeSender, Reading};

pub use dali2rust_contracts::msg::{
    CLUSTER_BUSY, CLUSTER_COMMAND_UNSUPPORTED, CLUSTER_NOT_RUNNING, CLUSTER_NO_ADDRESS, CLUSTER_OFF, CLUSTER_SEND_FAILED,
    CONTROLLER_PASSIVE,
};
const SUPERSEDED: &str = "superseded";

impl NodeSender<'_> {
    pub(super) fn on_command(&mut self, correlation_id: u64, request: &ClusterCommandCommand) {
        let reading = Reading::of(self.ports);
        if let Some(ask) = self.switch_asked(&request.action, reading.settings.node_number) {
            return self.answer_switch(correlation_id, &reading, ask);
        }
        if let Some(cause) = self.refusal(&reading, request) {
            return self.refuse(correlation_id, ErrorCode::Conflict, cause);
        }
        let queued = Queued { correlation_id, request: request.clone(), forwarded: false, ran_here: false, turn: 0 };
        if self.mode == OwnMode::Listening {
            self.keep_until_running(&reading, queued);
        } else {
            self.admit_request(&reading, queued);
        }
    }

    fn keep_until_running(&mut self, reading: &Reading, queued: Queued) {
        let ran_here = self.run_own_part(reading, &self.command_of(reading, &queued));
        if queued.relative() {
            count_unsent(self.ports, &queued);
            let refused = (!ran_here).then_some((ErrorCode::Conflict, CLUSTER_NOT_RUNNING));
            return confirm(&self.ports.publisher, queued.correlation_id, refused);
        }
        let now_ms = monotonic_ms();
        let kept = self.outgoing.keep(Queued { ran_here: true, turn: self.landing.ran_now(), ..queued }, now_ms);
        self.admitted(reading, kept, now_ms);
    }

    pub(super) fn admit_request(&mut self, reading: &Reading, queued: Queued) {
        let now_ms = monotonic_ms();
        let admission = self.outgoing.admit(queued, now_ms);
        self.admitted(reading, admission, now_ms);
    }

    fn admitted(&mut self, reading: &Reading, admission: Admission, now_ms: u32) {
        match admission {
            Admission::Now(queued) => self.send_command(reading, queued, now_ms),
            Admission::AfterCopy => {}
            Admission::Later { superseded } => self.delayed(superseded),
            Admission::Dropped(queued) | Admission::Full(queued) => self.dropped(&queued),
        }
    }

    fn refusal(&self, reading: &Reading, request: &ClusterCommandCommand) -> Option<&'static str> {
        let node_number = reading.settings.node_number;
        let of_mode = if request.source == ClusterSourceClass::Rules { rule_refusal } else { command_refusal };
        self.refusal_by(reading, of_mode).or_else(|| action_refusal(&request.action, node_number))
    }

    pub(super) fn mode_refusal(&self, reading: &Reading) -> Option<&'static str> {
        self.refusal_by(reading, command_refusal)
    }

    fn refusal_by(&self, reading: &Reading, of_mode: fn(OwnMode) -> Option<&'static str>) -> Option<&'static str> {
        if !reading.active {
            return Some(CONTROLLER_PASSIVE);
        }
        of_mode(self.mode)
    }

    fn delayed(&self, superseded: Option<Queued>) {
        bump(&self.ports.counters.commands_delayed_total);
        if let Some(earlier) = superseded {
            bump(&self.ports.counters.commands_superseded_total);
            self.refuse(earlier.correlation_id, ErrorCode::Superseded, SUPERSEDED);
        }
    }

    fn dropped(&self, queued: &Queued) {
        count_unsent(self.ports, queued);
        self.refuse(queued.correlation_id, ErrorCode::Conflict, CLUSTER_BUSY);
    }

    fn refuse(&self, correlation_id: u64, code: ErrorCode, cause: &str) {
        confirm(&self.ports.publisher, correlation_id, Some((code, cause)));
    }

    pub(super) fn carry_commands(&mut self, reading: &Reading, now_ms: u32) {
        if self.mode == OwnMode::Listening {
            return;
        }
        if let Some(cause) = self.mode_refusal(reading) {
            return self.abandon_commands(cause);
        }
        while let Some(due) = self.outgoing.take_due(now_ms, reading.settings.share_input_events) {
            match due {
                Due::Repeat(repeat) => self.repeat(&repeat),
                Due::Waiting(queued) => self.send_command(reading, queued, now_ms),
                Due::InputRepeat(repeat) => self.repeat_input(repeat),
                Due::Input(event) => self.send_input(reading, event, now_ms),
            }
        }
        self.outgoing.prune(now_ms);
    }

    pub(super) fn abandon_commands(&mut self, cause: &str) {
        let ports = self.ports;
        for abandoned in self.outgoing.abandon() {
            count_unsent(ports, &abandoned);
            confirm(&ports.publisher, abandoned.correlation_id, Some((ErrorCode::Conflict, cause)));
        }
    }

    fn command_of(&self, reading: &Reading, queued: &Queued) -> Command {
        let request = &queued.request;
        let executed_on_wire = self.executed_on_wire(reading, &request.action, queued.forwarded);
        let (source, hold_hcl, chain_depth) = (request.source, request.hold_hcl, request.chain_depth);
        let order = self.landing.next_order();
        Command { action: request.action.clone(), source, hold_hcl, executed_on_wire, chain_depth, order }
    }

    fn hint_at(&self, reading: &Reading, command: &Command) {
        publish_hint(&self.ports.publisher, self.ports.bus_id, hint(reading.settings.node_number, true, command));
    }

    fn run_own_part(&self, reading: &Reading, command: &Command) -> bool {
        self.hint_at(reading, command);
        let outcome = self.landing.land(reading.settings.node_number, command, Way::Here(Gate::Own));
        outcome.is_some_and(|outcome| outcome.accepted > 0)
    }

    fn land_sent(&self, reading: &Reading, queued: &Queued, command: &Command) {
        if !queued.already_ran() {
            self.run_own_part(reading, command);
            return;
        }
        if queued.forwarded {
            self.hint_at(reading, command);
        }
        self.landing.land(reading.settings.node_number, command, Way::Already(queued.turn));
    }

    fn send_command(&mut self, reading: &Reading, queued: Queued, now_ms: u32) {
        let command = self.command_of(reading, &queued);
        let correlation_id = queued.correlation_id;
        let header = self.next_header(reading);
        let key = TargetKey::of(&command.action);
        if !self.transmit_command(&header, &command) {
            if is_relative(&command.action) {
                bump(&self.ports.counters.relative_verbs_dropped_total);
            }
            return self.refuse(correlation_id, ErrorCode::ExecutionFailed, CLUSTER_SEND_FAILED);
        }
        self.land_sent(reading, &queued, &command);
        bump(&self.ports.counters.commands_sent_total);
        self.outgoing.sent(key, Repeat { header, command }, now_ms);
        confirm(&self.ports.publisher, correlation_id, None);
    }

    fn executed_on_wire(&self, reading: &Reading, action: &Action, forwarded: bool) -> Option<u8> {
        let executed_here = forwarded || self.execution.plan(action, Gate::Own).accepted > 0;
        executed_here.then_some(reading.wire())
    }

    fn repeat(&mut self, repeat: &Repeat) {
        self.transmit_command(&repeat.header, &repeat.command);
    }

    fn transmit_command(&mut self, header: &Header, command: &Command) -> bool {
        let written = encode(header, &Frame::Command(command.clone()), &mut self.buffer).ok();
        self.transmit(written)
    }
}

fn action_refusal(action: &Action, node_number: u8) -> Option<&'static str> {
    (names_own_lamp(action, node_number) || !is_supported(action)).then_some(CLUSTER_COMMAND_UNSUPPORTED)
}

const fn names_own_lamp(action: &Action, node_number: u8) -> bool {
    matches!(action, Action::Light { target: Target::Lamp(lamp), .. } if lamp.node == node_number)
}

pub const fn command_refusal(mode: OwnMode) -> Option<&'static str> {
    match mode {
        OwnMode::Off => Some(CLUSTER_OFF),
        OwnMode::NoAddress => Some(CLUSTER_NO_ADDRESS),
        OwnMode::Standby => Some(CONTROLLER_PASSIVE),
        OwnMode::Running => None,
        OwnMode::BindFailed | OwnMode::Listening | OwnMode::Waiting => Some(CLUSTER_NOT_RUNNING),
    }
}

pub const fn rule_refusal(mode: OwnMode) -> Option<&'static str> {
    match mode {
        OwnMode::Listening => None,
        settled => command_refusal(settled),
    }
}

fn count_unsent(ports: &ClusterWorkerPorts, queued: &Queued) {
    if queued.relative() {
        bump(&ports.counters.relative_verbs_dropped_total);
    }
}

#[cfg(test)]
mod tests;
