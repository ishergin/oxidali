use crate::cluster::{ClusterChannelRef, ClusterInputRef, ClusterInputSelector, ClusterLampRef, ClusterSceneRef};
use crate::refs::{DeviceRef, GroupRef, ReadScope, InputDeviceRef, InputRef, InputSelector, LampRef, LightTarget, RoomRef};
use crate::time::{DaySet, DurationMs, SolarEvent, TimeOfDay};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    InputEvent,
    InputOccupancy,
    InputLightCross,
    InputPositionChange,
    InputDevicePowerCycled,
    InputDeviceManualConfigChanged,
    AtTime,
    AtSolar,
    Every,
    LampTurns,
    LampLevelCross,
    GroupBecomes,
    SceneRecalled,
    DeviceOnlineTransition,
    HclOverride,
    TimerFires,
    ControllerStarts,
    ControllerBecomesActive,
    RuleFails,
    HttpTrigger,
    MqttMessage,
    ClusterLampTurns,
    ClusterLampLevelCross,
    ClusterChannelBecomes,
    ClusterSceneRecalled,
    ClusterInputEvent,
    ClusterInputOccupancy,
    ClusterInputLightCross,
    ClusterInputPositionChange,
    NightTurns,
}

pub const TRIGGER_KIND_COUNT: usize = 30;

const TRIGGER_KIND_NAMES: [&str; TRIGGER_KIND_COUNT] = [
    "input_event",
    "input_occupancy",
    "input_light_cross",
    "input_position_change",
    "input_device_power_cycled",
    "input_device_manual_config_changed",
    "at_time",
    "at_solar",
    "every",
    "lamp_turns",
    "lamp_level_cross",
    "group_becomes",
    "scene_recalled",
    "device_online_transition",
    "hcl_override",
    "timer_fires",
    "controller_starts",
    "controller_becomes_active",
    "rule_fails",
    "http_trigger",
    "mqtt_message",
    "cluster_lamp_turns",
    "cluster_lamp_level_cross",
    "cluster_channel_becomes",
    "cluster_scene_recalled",
    "cluster_input_event",
    "cluster_input_occupancy",
    "cluster_input_light_cross",
    "cluster_input_position_change",
    "night_turns",
];

impl TriggerKind {
    pub const ALL: [TriggerKind; TRIGGER_KIND_COUNT] = [
        TriggerKind::InputEvent,
        TriggerKind::InputOccupancy,
        TriggerKind::InputLightCross,
        TriggerKind::InputPositionChange,
        TriggerKind::InputDevicePowerCycled,
        TriggerKind::InputDeviceManualConfigChanged,
        TriggerKind::AtTime,
        TriggerKind::AtSolar,
        TriggerKind::Every,
        TriggerKind::LampTurns,
        TriggerKind::LampLevelCross,
        TriggerKind::GroupBecomes,
        TriggerKind::SceneRecalled,
        TriggerKind::DeviceOnlineTransition,
        TriggerKind::HclOverride,
        TriggerKind::TimerFires,
        TriggerKind::ControllerStarts,
        TriggerKind::ControllerBecomesActive,
        TriggerKind::RuleFails,
        TriggerKind::HttpTrigger,
        TriggerKind::MqttMessage,
        TriggerKind::ClusterLampTurns,
        TriggerKind::ClusterLampLevelCross,
        TriggerKind::ClusterChannelBecomes,
        TriggerKind::ClusterSceneRecalled,
        TriggerKind::ClusterInputEvent,
        TriggerKind::ClusterInputOccupancy,
        TriggerKind::ClusterInputLightCross,
        TriggerKind::ClusterInputPositionChange,
        TriggerKind::NightTurns,
    ];

    pub fn name(self) -> &'static str {
        TRIGGER_KIND_NAMES[self as usize]
    }

    #[must_use]
    pub fn is_cluster(self) -> bool {
        matches!(
            self,
            TriggerKind::ClusterLampTurns
                | TriggerKind::ClusterLampLevelCross
                | TriggerKind::ClusterChannelBecomes
                | TriggerKind::ClusterSceneRecalled
                | TriggerKind::ClusterInputEvent
                | TriggerKind::ClusterInputOccupancy
                | TriggerKind::ClusterInputLightCross
                | TriggerKind::ClusterInputPositionChange
        )
    }

    pub fn is_input_class(self) -> bool {
        matches!(
            self,
            TriggerKind::InputEvent
                | TriggerKind::InputOccupancy
                | TriggerKind::InputLightCross
                | TriggerKind::InputPositionChange
                | TriggerKind::InputDevicePowerCycled
                | TriggerKind::InputDeviceManualConfigChanged
                | TriggerKind::ClusterInputEvent
                | TriggerKind::ClusterInputOccupancy
                | TriggerKind::ClusterInputLightCross
                | TriggerKind::ClusterInputPositionChange
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputEventMatch {
    Press,
    Release,
    ShortPress,
    DoublePress,
    LongPressStart,
    LongPressRepeat,
    LongPressStop,
    ButtonFree,
    ButtonStuck,
    Movement,
    NoMovement,
    AnyEvent,
    Raw { data: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OccupancyState {
    Occupied,
    Vacant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossDirection {
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerTransition {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupAggregate {
    AnyOn,
    AllOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineTransition {
    ComesOnline,
    GoesOffline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideTransition {
    Starts,
    Clears,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NightTransition {
    Starts,
    Ends,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    InputEvent {
        #[serde(flatten)]
        source: InputSelector,
        event: InputEventMatch,
    },
    InputOccupancy {
        #[serde(flatten)]
        source: InputRef,
        becomes: OccupancyState,
    },
    InputLightCross {
        #[serde(flatten)]
        source: InputRef,
        direction: CrossDirection,
        threshold: u16,
    },
    InputPositionChange {
        #[serde(flatten)]
        source: InputRef,
    },
    InputDevicePowerCycled {
        #[serde(flatten)]
        device: InputDeviceRef,
    },
    InputDeviceManualConfigChanged {
        #[serde(flatten)]
        device: InputDeviceRef,
    },
    AtTime {
        time: TimeOfDay,
        days: DaySet,
    },
    AtSolar {
        event: SolarEvent,
        offset_ms: i32,
    },
    Every {
        period_ms: DurationMs,
    },
    LampTurns {
        lamp: LampRef,
        to: PowerTransition,
    },
    LampLevelCross {
        lamp: LampRef,
        direction: CrossDirection,
        threshold: u8,
    },
    GroupBecomes {
        group: GroupRef,
        becomes: GroupAggregate,
        #[serde(skip_serializing_if = "ReadScope::is_default")]
        reads: ReadScope,
    },
    SceneRecalled {
        adapter_id: u8,
        scene: u8,
    },
    DeviceOnlineTransition {
        device: DeviceRef,
        transition: OnlineTransition,
    },
    HclOverride {
        target: LightTarget,
        transition: OverrideTransition,
    },
    TimerFires {
        timer: String,
    },
    ControllerStarts,
    ControllerBecomesActive,
    RuleFails {
        rule: String,
    },
    HttpTrigger,
    MqttMessage {
        topic: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        payload: Option<String>,
    },
    ClusterLampTurns {
        lamp: ClusterLampRef,
        to: PowerTransition,
    },
    ClusterLampLevelCross {
        lamp: ClusterLampRef,
        direction: CrossDirection,
        threshold: u8,
    },
    ClusterChannelBecomes {
        channel: ClusterChannelRef,
        becomes: GroupAggregate,
        #[serde(skip_serializing_if = "ReadScope::is_default")]
        reads: ReadScope,
    },
    ClusterSceneRecalled {
        scene: ClusterSceneRef,
    },
    ClusterInputEvent {
        #[serde(flatten)]
        source: ClusterInputSelector,
        event: InputEventMatch,
    },
    ClusterInputOccupancy {
        #[serde(flatten)]
        source: ClusterInputRef,
        becomes: OccupancyState,
    },
    ClusterInputLightCross {
        #[serde(flatten)]
        source: ClusterInputRef,
        direction: CrossDirection,
        threshold: u16,
    },
    ClusterInputPositionChange {
        #[serde(flatten)]
        source: ClusterInputRef,
    },
    NightTurns {
        transition: NightTransition,
        #[serde(skip_serializing_if = "Option::is_none")]
        room: Option<RoomRef>,
    },
}

impl Trigger {
    pub const fn instance(&self) -> Option<InputRef> {
        match self {
            Self::InputEvent { source: InputSelector::Instance(key), .. }
            | Self::InputOccupancy { source: key, .. }
            | Self::InputLightCross { source: key, .. }
            | Self::InputPositionChange { source: key } => Some(*key),
            _ => None,
        }
    }

    pub fn kind(&self) -> TriggerKind {
        match self {
            Trigger::InputEvent { .. } => TriggerKind::InputEvent,
            Trigger::InputOccupancy { .. } => TriggerKind::InputOccupancy,
            Trigger::InputLightCross { .. } => TriggerKind::InputLightCross,
            Trigger::InputPositionChange { .. } => TriggerKind::InputPositionChange,
            Trigger::InputDevicePowerCycled { .. } => TriggerKind::InputDevicePowerCycled,
            Trigger::InputDeviceManualConfigChanged { .. } => {
                TriggerKind::InputDeviceManualConfigChanged
            }
            Trigger::AtTime { .. } => TriggerKind::AtTime,
            Trigger::AtSolar { .. } => TriggerKind::AtSolar,
            Trigger::Every { .. } => TriggerKind::Every,
            Trigger::LampTurns { .. } => TriggerKind::LampTurns,
            Trigger::LampLevelCross { .. } => TriggerKind::LampLevelCross,
            Trigger::GroupBecomes { .. } => TriggerKind::GroupBecomes,
            Trigger::SceneRecalled { .. } => TriggerKind::SceneRecalled,
            Trigger::DeviceOnlineTransition { .. } => TriggerKind::DeviceOnlineTransition,
            Trigger::HclOverride { .. } => TriggerKind::HclOverride,
            Trigger::TimerFires { .. } => TriggerKind::TimerFires,
            Trigger::ControllerStarts => TriggerKind::ControllerStarts,
            Trigger::ControllerBecomesActive => TriggerKind::ControllerBecomesActive,
            Trigger::RuleFails { .. } => TriggerKind::RuleFails,
            Trigger::HttpTrigger => TriggerKind::HttpTrigger,
            Trigger::MqttMessage { .. } => TriggerKind::MqttMessage,
            Trigger::ClusterLampTurns { .. } => TriggerKind::ClusterLampTurns,
            Trigger::ClusterLampLevelCross { .. } => TriggerKind::ClusterLampLevelCross,
            Trigger::ClusterChannelBecomes { .. } => TriggerKind::ClusterChannelBecomes,
            Trigger::ClusterSceneRecalled { .. } => TriggerKind::ClusterSceneRecalled,
            Trigger::ClusterInputEvent { .. } => TriggerKind::ClusterInputEvent,
            Trigger::ClusterInputOccupancy { .. } => TriggerKind::ClusterInputOccupancy,
            Trigger::ClusterInputLightCross { .. } => TriggerKind::ClusterInputLightCross,
            Trigger::ClusterInputPositionChange { .. } => TriggerKind::ClusterInputPositionChange,
            Trigger::NightTurns { .. } => TriggerKind::NightTurns,
        }
    }

    pub fn mqtt_topic(&self) -> Option<&str> {
        match self {
            Trigger::MqttMessage { topic, .. } => Some(topic),
            _ => None,
        }
    }
}

pub fn distinct_mqtt_topics<'a>(triggers: impl IntoIterator<Item = &'a Trigger>) -> Vec<&'a str> {
    let mut topics: Vec<&str> = Vec::new();
    for topic in triggers.into_iter().filter_map(Trigger::mqtt_topic) {
        if !topics.contains(&topic) {
            topics.push(topic);
        }
    }
    topics
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_kind_names_align_with_discriminants() {
        for (i, kind) in TriggerKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, i, "ALL order must match discriminants");
            assert_eq!(kind.name(), TRIGGER_KIND_NAMES[i]);
        }
    }
}
