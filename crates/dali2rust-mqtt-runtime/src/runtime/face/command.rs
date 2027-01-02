use dali2rust_views::ha::face::{face_channel_action, face_scene_action, face_scene_labels, FaceCommandTarget};
use dali2rust_views::ha::SCENE_SELECT_NONE;
use dali2rust_views::http::cluster_info_state::ClusterView;
use dali2rust_bus::worker_counters::bump;
use dali2rust_contracts::msg::{ClusterAction, ClusterChannelKind, ClusterCommandCommand, ClusterRecordKind, ClusterSourceClass, CHAIN_ROOT_DEPTH};
use dali2rust_platform::mqtt::MqttIncoming;

use crate::runtime::bus_out::publish_command;
use crate::runtime::face::reconcile::{scenes_by_number, FaceSync};
use crate::runtime::inbound::was_kept_by_the_broker;
use crate::runtime::session::PAYLOAD_OFFLINE;
use crate::runtime::worker::MqttWorkerPorts;

pub const FACE_TARGET_UNKNOWN: &str = "not_found";

pub(in crate::runtime) fn handle_face_command(ports: &MqttWorkerPorts, sync: &mut FaceSync, message: &MqttIncoming) -> bool {
    let Some(target) = sync.topics.parse_command_topic(&message.topic) else {
        return false;
    };
    let payload = message.payload.as_slice();
    if matches!(target, FaceCommandTarget::Availability) {
        sync.echo_online |= payload == PAYLOAD_OFFLINE.as_bytes();
        return true;
    }
    bump(&ports.counters.commands_received_total);
    if was_kept_by_the_broker(ports, message) {
        return true;
    }
    if let Err(refusal) = carry_out(ports, target, payload) {
        log::warn!("mqtt: the cluster refused {}: {refusal}", message.topic);
        bump(&ports.counters.cluster_commands_refused_total);
    }
    true
}

fn carry_out(ports: &MqttWorkerPorts, target: FaceCommandTarget, payload: &[u8]) -> Result<(), &'static str> {
    match target {
        FaceCommandTarget::Availability => Ok(()),
        FaceCommandTarget::Channel(number) => channel(ports, number, payload),
        FaceCommandTarget::SceneSelect => scene(ports, payload),
    }
}

#[inline(never)]
fn channel(ports: &MqttWorkerPorts, number: u8, payload: &[u8]) -> Result<(), &'static str> {
    let view = ClusterView::read(ports.cluster.info.as_ref());
    ports.cluster.commands.command_refusal(view.channel_kind(number)).map_or(Ok(()), Err)?;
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
    ports.cluster.commands.command_refusal(ClusterChannelKind::Lamps).map_or(Ok(()), Err)?;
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
