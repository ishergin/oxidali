use serde::{Deserialize, Serialize};

use super::bounded::FixedText64;
use super::kinds::LevelTransition;
use super::state::LightSetpoint;

pub const CHAIN_ROOT_DEPTH: u8 = 0;

pub const CONTROLLER_PASSIVE: &str = "controller_passive";
pub const CLUSTER_OFF: &str = "cluster_off";
pub const CLUSTER_NO_ADDRESS: &str = "cluster_no_address";
pub const CLUSTER_NOT_RUNNING: &str = "cluster_not_running";
pub const CLUSTER_BUSY: &str = "cluster_busy";
pub const CLUSTER_COMMAND_UNSUPPORTED: &str = "cluster_command_unsupported";
pub const CLUSTER_SEND_FAILED: &str = "cluster_send_failed";
pub const LAMP_NOT_SHARED: &str = "lamp_not_shared";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterForwarding {
    pub operator: bool,
    pub home_assistant: bool,
    pub hcl: bool,
    pub foreign_master: bool,
    pub rules: bool,
}

impl ClusterForwarding {
    pub const FACTORY: Self = Self {
        operator: true,
        home_assistant: true,
        hcl: false,
        foreign_master: false,
        rules: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterTextField {
    ClusterName,
    RecordName,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterBirthMark {
    pub generation: u32,
    pub nonce: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterRecordRef {
    pub number: u8,
    pub mark: ClusterBirthMark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterPartLink {
    pub record: ClusterRecordRef,
    pub send: bool,
    pub accept: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClusterRecordKind {
    Channel,
    Scene,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClusterChannelKind {
    #[default]
    Lamps,
    Switch,
}

impl ClusterChannelKind {
    pub const ALL: [Self; 2] = [Self::Lamps, Self::Switch];

    #[must_use]
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Lamps => "lamps",
            Self::Switch => "switch",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.rest_name() == name)
    }

    #[must_use]
    pub const fn is_switch(self) -> bool {
        matches!(self, Self::Switch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterRecordAction {
    Create { number: Option<u8>, nonce: u32, node: u8, holds: ClusterChannelKind },
    Rename { number: u8, revision: u32 },
    Delete { number: u8, revision: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterLampAddress {
    pub node: u8,
    pub adapter: u8,
    pub lamp: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterTarget {
    Channel(ClusterRecordRef),
    All,
    Lamp(ClusterLampAddress),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterRecallScope {
    Node,
    Channel(ClusterRecordRef),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterLightVerb {
    Setpoint(LightSetpoint),
    Transition(LevelTransition),
    StopFade,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterAction {
    Light { target: ClusterTarget, verb: ClusterLightVerb },
    RecallScene { scene: ClusterRecordRef, scope: ClusterRecallScope },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterSourceClass {
    Operator,
    HomeAssistant,
    Hcl,
    Rules,
    ForeignMaster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterHintTarget {
    Channel(u8),
    All,
    Lamp(ClusterLampAddress),
    Scene { scene: u8, channel: Option<u8> },
}

impl ClusterHintTarget {
    #[must_use]
    pub const fn of(action: &ClusterAction) -> Self {
        match action {
            ClusterAction::Light { target: ClusterTarget::Channel(channel), .. } => Self::Channel(channel.number),
            ClusterAction::Light { target: ClusterTarget::All, .. } => Self::All,
            ClusterAction::Light { target: ClusterTarget::Lamp(lamp), .. } => Self::Lamp(*lamp),
            ClusterAction::RecallScene { scene, scope: ClusterRecallScope::Node } => {
                Self::Scene { scene: scene.number, channel: None }
            }
            ClusterAction::RecallScene { scene, scope: ClusterRecallScope::Channel(channel) } => {
                Self::Scene { scene: scene.number, channel: Some(channel.number) }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterRelayOutcome {
    Sent,
    Applied,
    Refused,
    Unreachable,
    Unknown,
    NotApplied,
}

impl ClusterRelayOutcome {
    #[must_use]
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Applied => "applied",
            Self::Refused => "refused",
            Self::Unreachable => "unreachable",
            Self::Unknown => "unknown",
            Self::NotApplied => "not_applied",
        }
    }

    #[must_use]
    pub const fn ends(self) -> bool {
        !matches!(self, Self::Sent | Self::Unknown)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterSubject {
    Status,
    Info,
    Lamps,
    Inputs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterCopyAction {
    Store { revision: u32, name: FixedText64 },
    Drop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterTakenRecord {
    pub mark: ClusterBirthMark,
    pub revision: u32,
    pub name: FixedText64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterLampsRequest {
    pub adapter: u8,
    pub record: ClusterRecordRef,
    pub lamps: u64,
    pub release: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterPlacementEntity {
    Lamp(u8),
    Group(u8),
    SceneSelect,
    InputDevice(u8),
    NewEntities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterPlacementSetting {
    ClusterLamp,
    HaDevice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HaHome {
    Controller,
    Cluster { tag: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterLampsAction {
    Take { probed: bool },
    Compose,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterLampsEntry {
    pub adapter: u8,
    pub group: u8,
    pub record: ClusterRecordRef,
    pub lamps: u64,
    pub action: ClusterLampsAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterLampsStage {
    Checking,
    Occupied,
    Taken,
    Reused,
    Composed,
    Released,
    Unknown,
    NoFreeGroup,
}

impl ClusterLampsStage {
    #[must_use]
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Occupied => "occupied",
            Self::Taken => "taken",
            Self::Reused => "reused",
            Self::Composed => "composed",
            Self::Released => "released",
            Self::Unknown => "unknown",
            Self::NoFreeGroup => "no_free_group",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupPresence {
    Occupied,
    Empty,
    ControlSilent,
    Preempted,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_field_order_is_the_wire_discriminant() {
        assert_eq!(postcard::to_allocvec(&ClusterTextField::ClusterName).expect("encodes"), [0]);
    }

    #[test]
    fn the_record_kinds_and_actions_keep_their_wire_discriminants() {
        let encode = |value: &dyn erased::Encode| value.encode();
        assert_eq!(encode(&ClusterTextField::RecordName), [1]);
        assert_eq!(encode(&ClusterRecordKind::Channel), [0]);
        assert_eq!(encode(&ClusterRecordKind::Scene), [1]);
        let create = |holds| ClusterRecordAction::Create { number: None, nonce: 0, node: 2, holds };
        assert_eq!(encode(&create(ClusterChannelKind::Lamps)), [0, 0, 0, 2, 0]);
        assert_eq!(encode(&create(ClusterChannelKind::Switch)), [0, 0, 0, 2, 1]);
        assert_eq!(encode(&ClusterRecordAction::Rename { number: 3, revision: 2 }), [1, 3, 2]);
        assert_eq!(encode(&ClusterRecordAction::Delete { number: 3, revision: 2 }), [2, 3, 2]);
    }

    #[test]
    fn the_birth_mark_is_the_generation_then_the_nonce() {
        let mark = ClusterBirthMark { generation: 1, nonce: 2 };
        assert_eq!(postcard::to_allocvec(&mark).expect("encodes"), [1, 2]);
    }

    #[test]
    fn a_part_link_is_the_record_then_send_then_accept() {
        let record = ClusterRecordRef { number: 20, mark: ClusterBirthMark { generation: 1, nonce: 2 } };
        let link = ClusterPartLink { record, send: true, accept: false };
        assert_eq!(postcard::to_allocvec(&link).expect("encodes"), [20, 1, 2, 1, 0]);
    }

    mod erased {
        pub trait Encode {
            fn encode(&self) -> Vec<u8>;
        }

        impl<T: serde::Serialize> Encode for T {
            fn encode(&self) -> Vec<u8> {
                postcard::to_allocvec(self).expect("encodes")
            }
        }
    }

    #[test]
    fn the_hcl_tick_that_came_over_the_cluster_is_appended_to_both_origin_tables() {
        let origin = postcard::to_allocvec(&crate::msg::Origin::ClusterHcl).expect("encodes");
        let source = postcard::to_allocvec(&crate::msg::RuntimeSource::ClusterHcl).expect("encodes");
        assert_eq!((origin, source), (vec![10], vec![9]));
        let provenance = crate::msg::RuntimeSource::from_origin(crate::msg::Origin::ClusterHcl);
        assert_eq!(provenance, Some(crate::msg::RuntimeSource::ClusterHcl));
        assert!(crate::msg::RuntimeSource::ClusterHcl.is_hcl());
    }

    #[test]
    fn the_forwarding_fields_keep_their_wire_order() {
        let only_hcl = ClusterForwarding { hcl: true, ..ClusterForwarding::default() };
        assert_eq!(postcard::to_allocvec(&only_hcl).expect("encodes"), [0, 0, 1, 0, 0]);
        let only_rules = ClusterForwarding { rules: true, ..ClusterForwarding::default() };
        assert_eq!(postcard::to_allocvec(&only_rules).expect("encodes"), [0, 0, 0, 0, 1]);
    }
}
