use super::*;
use dali2rust_contracts::msg::{DaliLampPowerReadCommand, DaliLampPowerReadEvent};

use crate::runtime::executor::lamp_power::read_lamp_power;

pub(super) fn handle_lamp_power_read(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    command: &DaliLampPowerReadCommand,
) {
    let DaliLampPowerReadCommand { registry_adapter_id, scope, virtual_lamp_id, group_id } = *command;
    let address = target_address::scoped_address(env.read_port, registry_adapter_id, scope, virtual_lamp_id, 0, group_id);
    let lit = address.ok().and_then(|address| read_lamp_power(controller, address));
    let event = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        env.adapter_id.0,
        Some(Origin::Rules),
        DaliLampPowerReadEvent { registry_adapter_id, scope, virtual_lamp_id, group_id, lit },
    );
    publish_event_typed(env.publisher, event);
}
