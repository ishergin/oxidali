use dali2rust_contracts::msg::{ClusterHintTarget, ClusterSourceClass, RuntimeSource};
use dali2rust_contracts::rule_depth_behind;
use dali2rust_rules_model::{LightTarget, ReadScope};

use super::night::NightTurned;
use super::world::HclTargetKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEventKind {
    Press,
    Release,
    ShortPress,
    DoublePress,
    LongPressStart,
    LongPressRepeat,
    LongPressStop,
    ButtonStuck,
    ButtonFree,
    BecameOccupied,
    BecameVacant,
    Movement,
    NoMovement,
    OccupancyRepeat,
    LightCrossedAbove,
    LightCrossedBelow,
    PositionChanged,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeOrigin {
    Outside,
    Broker,
    Cluster,
    Rooms,
    Rule { depth: u8 },
    Unproven,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commander {
    SomebodyElse,
    PerhapsThisRule,
}

impl Commander {
    #[must_use]
    pub const fn of(source: RuntimeSource) -> Option<Self> {
        match source {
            RuntimeSource::Api | RuntimeSource::Mqtt | RuntimeSource::Sniffer => Some(Self::SomebodyElse),
            RuntimeSource::Rules | RuntimeSource::Cluster | RuntimeSource::Rooms => Some(Self::PerhapsThisRule),
            RuntimeSource::Hcl
            | RuntimeSource::ClusterHcl
            | RuntimeSource::Readback
            | RuntimeSource::Poller
            | RuntimeSource::AdapterProxy => None,
        }
    }
}

impl From<RuntimeSource> for ChangeOrigin {
    fn from(source: RuntimeSource) -> Self {
        match source {
            RuntimeSource::Api
            | RuntimeSource::Sniffer
            | RuntimeSource::Hcl
            | RuntimeSource::ClusterHcl => Self::Outside,
            RuntimeSource::Rooms => Self::Rooms,
            RuntimeSource::Mqtt => Self::Broker,
            RuntimeSource::Cluster => Self::Cluster,
            RuntimeSource::Rules | RuntimeSource::Readback | RuntimeSource::Poller | RuntimeSource::AdapterProxy => {
                Self::Unproven
            }
        }
    }
}

impl ChangeOrigin {
    #[must_use]
    pub fn of(source: RuntimeSource, correlation_id: u64) -> Self {
        let of_a_rule = rule_depth_behind(source, correlation_id);
        of_a_rule.map_or_else(|| source.into(), |depth| Self::Rule { depth })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum EngineInput<'a> {
    InputEvent {
        adapter_id: u8,
        short_address: Option<u8>,
        instance_number: Option<u8>,
        instance_type: Option<u8>,
        instance_groups: [Option<u8>; 3],
        kind: InputEventKind,
        value: u16,
    },
    LampChanged {
        adapter_id: u8,
        lamp_id: u16,
        is_on: bool,
        level: Option<u8>,
        was_on: bool,
        previous_level: Option<u8>,
        origin: ChangeOrigin,
    },
    GroupChanged {
        adapter_id: u8,
        group_id: u16,
        any_on: bool,
        was_any_on: bool,
        origin: ChangeOrigin,
    },
    SceneRecalled {
        adapter_id: u8,
        scene_id: u8,
        origin: ChangeOrigin,
    },
    DevicePresence {
        adapter_id: u8,
        short_address: u8,
        online: bool,
    },
    HclOverride {
        started: bool,
        target: HclTargetKey,
    },
    ControllerActive {
        active: bool,
    },
    ControllerStarts,
    PowerCycled {
        adapter_id: u8,
        short_address: Option<u8>,
    },
    ManualConfigChanged {
        adapter_id: u8,
        short_address: u8,
    },
    ButtonSettingsChanged {
        adapter_id: u8,
        short_address: u8,
    },
    RunRule {
        name: &'a str,
        dry: bool,
    },
    LitAnswered {
        target: LightTarget,
        lit: Option<bool>,
    },
    LampCommanded {
        adapter_id: u8,
        lamp_id: u8,
        by: Commander,
    },
    Tick,
    RuleFailed {
        name: &'a str,
        depth: u32,
    },
    MqttMessage {
        topic: &'a str,
        payload: &'a [u8],
        truncated: bool,
    },
    ClusterLampChanged {
        node: u8,
        adapter_id: u8,
        lamp: u8,
        is_on: bool,
        level: Option<u8>,
        was_on: bool,
        previous_level: Option<u8>,
    },
    ClusterChannelChanged {
        channel: u8,
        reads: ReadScope,
        any_on: bool,
        was_any_on: bool,
    },
    LinkedGroupChanged {
        adapter_id: u8,
        group_id: u16,
        channel: u8,
        reads: ReadScope,
        any_on: bool,
        was_any_on: bool,
    },
    ClusterCommandSeen {
        node: u8,
        outgoing: bool,
        source: ClusterSourceClass,
        depth: u8,
        target: ClusterHintTarget,
    },
    ClusterInputEvent {
        node: u8,
        adapter_id: u8,
        short_address: u8,
        instance_number: Option<u8>,
        instance_type: Option<u8>,
        instance_groups: [Option<u8>; 3],
        kind: InputEventKind,
        value: u16,
    },
    NightTurned {
        turned: NightTurned,
        origin: ChangeOrigin,
    },
}

impl EngineInput<'_> {
    pub(super) const fn origin(&self) -> ChangeOrigin {
        match self {
            Self::LampChanged { origin, .. }
            | Self::GroupChanged { origin, .. }
            | Self::SceneRecalled { origin, .. }
            | Self::NightTurned { origin, .. } => *origin,
            Self::ClusterCommandSeen { source, depth, .. } => match source {
                ClusterSourceClass::Rules => ChangeOrigin::Rule { depth: *depth },
                ClusterSourceClass::HomeAssistant => ChangeOrigin::Broker,
                _ => ChangeOrigin::Outside,
            },
            _ => ChangeOrigin::Unproven,
        }
    }

    #[must_use]
    pub const fn comes_from_the_cluster(&self) -> bool {
        matches!(
            self,
            Self::ClusterLampChanged { .. }
                | Self::ClusterChannelChanged { .. }
                | Self::LinkedGroupChanged { .. }
                | Self::ClusterCommandSeen { .. }
                | Self::ClusterInputEvent { .. }
        )
    }
}
