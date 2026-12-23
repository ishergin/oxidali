use super::*;

use dali2rust_contracts::msg::{Dali103ManualConfigReadEvent, Dali103ManualConfigSetCommand};

use crate::runtime::executor::dev103::ScannedDevice;
use crate::runtime::executor::dev103_manual::{
    set_manual_config_verified, ManualConfigBytes, ManualConfigScope,
};

const MANUAL_CONFIG_READ_LOST: &str = "manual_config_event_lost";
const NOTHING_WRITTEN: u8 = 0;

pub(super) fn handle_103_manual_config_set(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    cmd: &Dali103ManualConfigSetCommand,
    counters: &DaliWorkerCounters,
) {
    let wanted = ManualConfigBytes { part_103: cmd.part_103, part_3xx: cmd.part_3xx, feature: cmd.feature };
    let scope = ManualConfigScope::of(cmd.instance_number);
    let proof = set_manual_config_verified(controller, cmd.short_address, scope, wanted);
    let target = ManualConfigTarget {
        registry_adapter_id: cmd.registry_adapter_id,
        short_address: cmd.short_address,
        instance_number: cmd.instance_number,
    };
    let body = target.event(proof.seen, proof.touched);
    let recorded = proof.touched != NOTHING_WRITTEN
        && publish_manual_config(publisher, adapter_id, correlation_id, body, counters);
    super::dev103::close_configuration(
        publisher,
        adapter_id,
        correlation_id,
        proof.outcome.map(|()| recorded),
        MANUAL_CONFIG_READ_LOST,
        counters,
    );
}

#[derive(Clone, Copy)]
struct ManualConfigTarget {
    registry_adapter_id: u8,
    short_address: u8,
    instance_number: Option<u8>,
}

impl ManualConfigTarget {
    const fn event(self, bytes: ManualConfigBytes, written: u8) -> Dali103ManualConfigReadEvent {
        Dali103ManualConfigReadEvent {
            registry_adapter_id: self.registry_adapter_id,
            short_address: self.short_address,
            instance_number: self.instance_number,
            part_103: bytes.part_103,
            part_3xx: bytes.part_3xx,
            feature: bytes.feature,
            written,
        }
    }
}

fn publish_manual_config(
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    body: Dali103ManualConfigReadEvent,
    counters: &DaliWorkerCounters,
) -> bool {
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Api),
        body,
    );
    publish_event_required(publisher, ev, counters, PublishKind::Series, "input-manual-config")
}

pub(super) fn publish_scan_manual_config(
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    registry_adapter_id: u8,
    device: &ScannedDevice,
    counters: &DaliWorkerCounters,
) {
    let short_address = device.short_address;
    let of_device = std::iter::once((None, device.declarations.manual_config));
    let of_instances = device
        .instances
        .iter()
        .zip(&device.instance_facts)
        .map(|((number, _), facts)| (Some(*number), facts.manual_config));
    for (instance_number, bytes) in of_device.chain(of_instances) {
        if bytes.part_103.is_none() {
            continue;
        }
        let target = ManualConfigTarget { registry_adapter_id, short_address, instance_number };
        let body = target.event(bytes, NOTHING_WRITTEN);
        publish_manual_config(publisher, adapter_id, correlation_id, body, counters);
    }
}
