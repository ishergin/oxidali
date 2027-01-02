use dali2rust_contracts::msg::{ClusterHintTarget, ClusterRecallScope, ClusterTarget};
use dali2rust_rules_model::LightTarget;

use super::outcome::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moves<'e> {
    Light(LightTarget),
    Scene { scene: u8, target: Option<LightTarget> },
    Cluster(ClusterHintTarget),
    Rooms,
    Hcl(LightTarget),
    Topic(&'e str),
    Night,
    Nothing,
}

impl Effect {
    pub(crate) fn moves(&self) -> Moves<'_> {
        match self {
            Self::Light { target, .. } => Moves::Light(*target),
            Self::SceneRecall { scene, target, .. } => Moves::Scene { scene: *scene, target: *target },
            Self::ClusterLight { target, .. } => Moves::Cluster(lit_by(target)),
            Self::ClusterScene { scene, scope, .. } => Moves::Cluster(recalled_by(scene.number, scope)),
            Self::RoomLight { .. } | Self::MasterSwitch { .. } => Moves::Rooms,
            Self::HclResume { target } | Self::HclHold { target } => Moves::Hcl(*target),
            Self::MqttPublish { topic, .. } => Moves::Topic(topic),
            Self::NightTurn { .. } => Moves::Night,
            Self::SceneApply { .. }
            | Self::HclSchedule { .. }
            | Self::InputFeedback { .. }
            | Self::PanelSelect { .. }
            | Self::CancelHold { .. }
            | Self::CatchMovement { .. }
            | Self::KnobRecentre { .. }
            | Self::Log { .. } => Moves::Nothing,
        }
    }
}

const fn lit_by(target: &ClusterTarget) -> ClusterHintTarget {
    match target {
        ClusterTarget::Channel(record) => ClusterHintTarget::Channel(record.number),
        ClusterTarget::All => ClusterHintTarget::All,
        ClusterTarget::Lamp(lamp) => ClusterHintTarget::Lamp(*lamp),
    }
}

const fn recalled_by(scene: u8, scope: &ClusterRecallScope) -> ClusterHintTarget {
    let channel = match scope {
        ClusterRecallScope::Node => None,
        ClusterRecallScope::Channel(channel) => Some(channel.number),
    };
    ClusterHintTarget::Scene { scene, channel }
}
