use dali2rust_contracts::msg::{ClusterHintTarget, ClusterSourceClass};
use dali2rust_rules_model::ReadScope;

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
    },
    GroupChanged {
        adapter_id: u8,
        group_id: u16,
        any_on: bool,
        was_any_on: bool,
    },
    SceneRecalled {
        adapter_id: u8,
        scene_id: u8,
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
}

impl EngineInput<'_> {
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
