use dali2rust_api::ha::face::{
    face_channel_action, face_lamp_action, face_scene_action, face_scene_labels, FaceCommandTarget, FACE_COMMAND_UNPARSED,
};
use dali2rust_api::ha::SCENE_SELECT_NONE;
use dali2rust_api::http::cluster_info_state::ClusterView;
use dali2rust_api::http::cluster_lamps_state::{ClusterLampAddressDto, ClusterLampDto, ClusterLampsHttpState};
use dali2rust_bus::worker_counters::bump;
use dali2rust_contracts::msg::{ClusterAction, ClusterCommandCommand, ClusterRecordKind, ClusterSourceClass, CHAIN_ROOT_DEPTH};
use dali2rust_platform::mqtt::MqttIncoming;

use crate::runtime::bus_out::publish_command;
use crate::runtime::face::reconcile::{scenes_by_number, FaceSync};
use crate::runtime::inbound::lamp_command;
use crate::runtime::session::PAYLOAD_OFFLINE;
use crate::runtime::worker::MqttWorkerPorts;

pub const FACE_TARGET_UNKNOWN: &str = "not_found";

pub(in crate::runtime) fn handle_face_command(ports: &MqttWorkerPorts, sync: &mut FaceSync, message: &MqttIncoming) -> bool {
    let Some(target) = sync.topics.parse_command_topic(&message.topic) else {
        return false;
    };
    let payload = message.payload.as_slice();
    let outcome = match target {
        FaceCommandTarget::Availability => {
            sync.echo_online |= payload == PAYLOAD_OFFLINE.as_bytes();
            return true;
        }
        FaceCommandTarget::Lamp(address) => lamp(ports, address, payload),
        FaceCommandTarget::Channel(number) => channel(ports, number, payload),
        FaceCommandTarget::SceneSelect => scene(ports, payload),
    };
    bump(&ports.counters.commands_received_total);
    if let Err(refusal) = outcome {
        log::warn!("mqtt: the cluster refused {}: {refusal}", message.topic);
        bump(&ports.counters.cluster_commands_refused_total);
    }
    true
}

fn lamp(ports: &MqttWorkerPorts, address: ClusterLampAddressDto, payload: &[u8]) -> Result<(), &'static str> {
    let lamps = ports.cluster.lamps.as_ref();
    if address.node == lamps.own_node() {
        let routed = lamp_command(ports, address.adapter, address.lamp, payload);
        return if routed { Ok(()) } else { Err(FACE_COMMAND_UNPARSED) };
    }
    neighbour_lamp(ports, address, payload)
}

#[inline(never)]
fn neighbour_lamp(ports: &MqttWorkerPorts, address: ClusterLampAddressDto, payload: &[u8]) -> Result<(), &'static str> {
    let lamps = ports.cluster.lamps.as_ref();
    let dto = boxed_lamp(lamps, address).ok_or(FACE_TARGET_UNKNOWN)?;
    let gates = (lamps.command_refusal(), lamps.accepts_single_lamps(address.node));
    send(ports, face_lamp_action(&dto, gates, payload)?)
}

#[inline(never)]
fn boxed_lamp(lamps: &dyn ClusterLampsHttpState, address: ClusterLampAddressDto) -> Option<Box<ClusterLampDto>> {
    lamps.lamp(address.node, address.lamp).map(Box::new)
}

#[inline(never)]
fn channel(ports: &MqttWorkerPorts, number: u8, payload: &[u8]) -> Result<(), &'static str> {
    ports.cluster.lamps.command_refusal().map_or(Ok(()), Err)?;
    let view = ClusterView::read(ports.cluster.info.as_ref());
    let record = view.record(ClusterRecordKind::Channel, number).ok_or(FACE_TARGET_UNKNOWN)?;
    send(ports, face_channel_action(&record, payload)?)
}

#[inline(never)]
fn scene(ports: &MqttWorkerPorts, payload: &[u8]) -> Result<(), &'static str> {
    let wanted = String::from_utf8_lossy(payload);
    let wanted = wanted.trim();
    if wanted == SCENE_SELECT_NONE {
        return Ok(());
    }
    ports.cluster.lamps.command_refusal().map_or(Ok(()), Err)?;
    let view = ClusterView::read(ports.cluster.info.as_ref());
    let scenes = scenes_by_number(&view);
    let labels = face_scene_labels(&scenes);
    let index = labels.iter().position(|label| label == wanted).ok_or(FACE_TARGET_UNKNOWN)?;
    send(ports, face_scene_action(&scenes[index]))
}

fn send(ports: &MqttWorkerPorts, action: ClusterAction) -> Result<(), &'static str> {
    publish_command(ports, ClusterCommandCommand { action, source: ClusterSourceClass::HomeAssistant, hold_hcl: true, chain_depth: CHAIN_ROOT_DEPTH });
    Ok(())
}
