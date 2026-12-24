use dali2rust_contracts::msg::{DaliRecallSceneCommand, DaliTargetScope, HclOverrideTarget};
use dali2rust_rules_model::LightTarget;

use crate::runtime::engine::{LampState, WorldSnapshot};

pub(super) fn lamp_of<'a>(
    target: &LightTarget,
    snapshot: &'a WorldSnapshot,
) -> Option<&'a LampState> {
    match target {
        LightTarget::Lamp(lamp) => snapshot.lamp(lamp.adapter_id, lamp.id),
        _ => None,
    }
}

pub(super) fn lamp_bound(target: &LightTarget, snapshot: &WorldSnapshot) -> bool {
    match target {
        LightTarget::Lamp(_) => lamp_of(target, snapshot).is_some_and(|lamp| lamp.bound),
        LightTarget::Group(_) | LightTarget::Broadcast { .. } => true,
    }
}

pub(super) fn scope_of(target: &LightTarget) -> Option<(DaliTargetScope, u8, u8, u8)> {
    Some(match target {
        LightTarget::Lamp(lamp) => (
            DaliTargetScope::VirtualLamp,
            u8::try_from(lamp.id).ok()?,
            0,
            lamp.adapter_id,
        ),
        LightTarget::Group(group) => {
            (DaliTargetScope::Group, 0, u8::try_from(group.id).ok()?, group.adapter_id)
        }
        LightTarget::Broadcast { adapter_id } => (DaliTargetScope::Broadcast, 0, 0, *adapter_id),
    })
}

pub(super) fn recall_command(scene: u8, target: &Option<LightTarget>) -> Option<DaliRecallSceneCommand> {
    Some(match target {
        Some(LightTarget::Group(group)) => {
            DaliRecallSceneCommand::for_group(group.adapter_id, u8::try_from(group.id).ok()?, scene)
        }
        Some(LightTarget::Lamp(lamp)) => DaliRecallSceneCommand::for_virtual_lamp(
            lamp.adapter_id,
            u8::try_from(lamp.id).ok()?,
            scene,
        ),
        Some(LightTarget::Broadcast { adapter_id }) => {
            DaliRecallSceneCommand::broadcast(*adapter_id, scene)
        }
        None => DaliRecallSceneCommand::broadcast(0, scene),
    })
}

pub(super) fn override_target_of(target: &LightTarget) -> Option<(u8, HclOverrideTarget)> {
    Some(match target {
        LightTarget::Lamp(lamp) => (
            lamp.adapter_id,
            HclOverrideTarget::VirtualLamp { virtual_lamp_id: u8::try_from(lamp.id).ok()? },
        ),
        LightTarget::Group(group) => (
            group.adapter_id,
            HclOverrideTarget::Group { group_id: u8::try_from(group.id).ok()? },
        ),
        LightTarget::Broadcast { adapter_id } => (*adapter_id, HclOverrideTarget::Broadcast),
    })
}
