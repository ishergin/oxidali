use dali2rust_bus::{publish_required, BusChannel, BusFrame, BusId, BusPublisher, REQUIRED_PUBLISH_BACKOFF_MS};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{ClusterCommandHintEvent, ClusterHintTarget, Origin, CHAIN_ROOT_DEPTH};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};

use crate::frame::Command;

pub const CLUSTER_TX_REQUIRED_EVENTS: &[&str] = &["ClusterCommandHintEvent"];

const HINT_PUBLISH_BUDGET_MS: u32 = 25;

pub(crate) const fn hint(node: u8, outgoing: bool, command: &Command) -> ClusterCommandHintEvent {
    let chain_depth = if command.carries_chain_depth() { command.chain_depth } else { CHAIN_ROOT_DEPTH };
    let target = ClusterHintTarget::of(&command.action);
    ClusterCommandHintEvent { node, outgoing, source: command.source, chain_depth, target }
}

pub(crate) fn publish_hint(publisher: &BusPublisher, bus_id: BusId, hint: ClusterCommandHintEvent) {
    let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, bus_id.0, Some(Origin::Cluster), hint);
    publish_required(
        publisher,
        BusChannel::Events,
        BusFrame::event(envelope),
        &REQUIRED_PUBLISH_BACKOFF_MS,
        HINT_PUBLISH_BUDGET_MS,
        "cluster-hint",
    );
}
