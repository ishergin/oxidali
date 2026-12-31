use crate::cluster::{ClusterChannelRef, ClusterInputRef, ClusterLampRef, ClusterLightTarget};
use crate::refs::{DeviceRef, GroupRef, ReadScope, InputRef, LampRef, LightTarget, RoomRef};
use crate::time::{DurationMs, TimeBound, DaySet};
use crate::trigger::GroupAggregate;
use crate::value::{ValueExpr, VarValue};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionKind {
    TimeInRange,
    DayIn,
    SunIs,
    LampIs,
    LampLevel,
    LampCct,
    GroupState,
    BroadcastState,
    InputOccupancy,
    InputLight,
    HclState,
    DeviceOnline,
    RuleEnabled,
    LastFiredOlderThan,
    TimerRunning,
    ControllerActive,
    VarCompare,
    ClusterLampIs,
    ClusterLampLevel,
    ClusterLampCct,
    ClusterChannelState,
    ClusterInputOccupied,
    ClusterInputLight,
    FirstKnownIs,
    NightIs,
}

pub const CONDITION_KIND_COUNT: usize = 25;

const CONDITION_KIND_NAMES: [&str; CONDITION_KIND_COUNT] = [
    "time_in_range",
    "day_in",
    "sun_is",
    "lamp_is",
    "lamp_level",
    "lamp_cct",
    "group_state",
    "broadcast_state",
    "input_occupancy",
    "input_light",
    "hcl_state",
    "device_online",
    "rule_enabled",
    "last_fired_older_than",
    "timer_running",
    "controller_active",
    "var_compare",
    "cluster_lamp_is",
    "cluster_lamp_level",
    "cluster_lamp_cct",
    "cluster_channel_state",
    "cluster_input_occupied",
    "cluster_input_light",
    "first_known_is",
    "night_is",
];

impl ConditionKind {
    pub const ALL: [ConditionKind; CONDITION_KIND_COUNT] = [
        ConditionKind::TimeInRange,
        ConditionKind::DayIn,
        ConditionKind::SunIs,
        ConditionKind::LampIs,
        ConditionKind::LampLevel,
        ConditionKind::LampCct,
        ConditionKind::GroupState,
        ConditionKind::BroadcastState,
        ConditionKind::InputOccupancy,
        ConditionKind::InputLight,
        ConditionKind::HclState,
        ConditionKind::DeviceOnline,
        ConditionKind::RuleEnabled,
        ConditionKind::LastFiredOlderThan,
        ConditionKind::TimerRunning,
        ConditionKind::ControllerActive,
        ConditionKind::VarCompare,
        ConditionKind::ClusterLampIs,
        ConditionKind::ClusterLampLevel,
        ConditionKind::ClusterLampCct,
        ConditionKind::ClusterChannelState,
        ConditionKind::ClusterInputOccupied,
        ConditionKind::ClusterInputLight,
        ConditionKind::FirstKnownIs,
        ConditionKind::NightIs,
    ];

    pub fn name(self) -> &'static str {
        CONDITION_KIND_NAMES[self as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cmp {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

impl Cmp {
    pub fn symbol(self) -> &'static str {
        match self {
            Cmp::Eq => "==",
            Cmp::Ne => "!=",
            Cmp::Ge => ">=",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Lt => "<",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HclState {
    Enabled,
    Overridden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum VarOperand {
    Text(String),
    Value(ValueExpr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum AskedTarget {
    Local(LightTarget),
    Cluster(ClusterLightTarget),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    TimeInRange {
        start: TimeBound,
        end: TimeBound,
    },
    DayIn {
        days: DaySet,
    },
    SunIs {
        up: bool,
    },
    LampIs {
        lamp: LampRef,
        on: bool,
    },
    LampLevel {
        lamp: LampRef,
        cmp: Cmp,
        value: ValueExpr,
    },
    LampCct {
        lamp: LampRef,
        cmp: Cmp,
        value: ValueExpr,
    },
    GroupState {
        group: GroupRef,
        state: GroupAggregate,
        #[serde(skip_serializing_if = "ReadScope::is_default")]
        reads: ReadScope,
    },
    BroadcastState {
        adapter_id: u8,
        state: GroupAggregate,
    },
    InputOccupancy {
        #[serde(flatten)]
        input: InputRef,
        occupied: bool,
    },
    InputLight {
        #[serde(flatten)]
        input: InputRef,
        above: bool,
        threshold: ValueExpr,
    },
    HclState {
        target: LightTarget,
        state: HclState,
    },
    DeviceOnline {
        device: DeviceRef,
    },
    RuleEnabled {
        rule: String,
    },
    LastFiredOlderThan {
        rule: String,
        than_ms: DurationMs,
    },
    TimerRunning {
        timer: String,
    },
    ControllerActive,
    VarCompare {
        name: String,
        cmp: Cmp,
        value: VarOperand,
    },
    ClusterLampIs {
        lamp: ClusterLampRef,
        on: bool,
    },
    ClusterLampLevel {
        lamp: ClusterLampRef,
        cmp: Cmp,
        value: ValueExpr,
    },
    ClusterLampCct {
        lamp: ClusterLampRef,
        cmp: Cmp,
        value: ValueExpr,
    },
    ClusterChannelState {
        channel: ClusterChannelRef,
        state: GroupAggregate,
        #[serde(skip_serializing_if = "ReadScope::is_default")]
        reads: ReadScope,
    },
    ClusterInputOccupied {
        #[serde(flatten)]
        input: ClusterInputRef,
        occupied: bool,
    },
    ClusterInputLight {
        #[serde(flatten)]
        input: ClusterInputRef,
        above: bool,
        threshold: ValueExpr,
    },
    FirstKnownIs {
        targets: Vec<AskedTarget>,
        on: bool,
    },
    NightIs {
        on: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        room: Option<RoomRef>,
    },
}

impl Condition {
    pub fn kind(&self) -> ConditionKind {
        match self {
            Condition::TimeInRange { .. } => ConditionKind::TimeInRange,
            Condition::DayIn { .. } => ConditionKind::DayIn,
            Condition::SunIs { .. } => ConditionKind::SunIs,
            Condition::LampIs { .. } => ConditionKind::LampIs,
            Condition::LampLevel { .. } => ConditionKind::LampLevel,
            Condition::LampCct { .. } => ConditionKind::LampCct,
            Condition::GroupState { .. } => ConditionKind::GroupState,
            Condition::BroadcastState { .. } => ConditionKind::BroadcastState,
            Condition::InputOccupancy { .. } => ConditionKind::InputOccupancy,
            Condition::InputLight { .. } => ConditionKind::InputLight,
            Condition::HclState { .. } => ConditionKind::HclState,
            Condition::DeviceOnline { .. } => ConditionKind::DeviceOnline,
            Condition::RuleEnabled { .. } => ConditionKind::RuleEnabled,
            Condition::LastFiredOlderThan { .. } => ConditionKind::LastFiredOlderThan,
            Condition::TimerRunning { .. } => ConditionKind::TimerRunning,
            Condition::ControllerActive => ConditionKind::ControllerActive,
            Condition::VarCompare { .. } => ConditionKind::VarCompare,
            Condition::ClusterLampIs { .. } => ConditionKind::ClusterLampIs,
            Condition::ClusterLampLevel { .. } => ConditionKind::ClusterLampLevel,
            Condition::ClusterLampCct { .. } => ConditionKind::ClusterLampCct,
            Condition::ClusterChannelState { .. } => ConditionKind::ClusterChannelState,
            Condition::ClusterInputOccupied { .. } => ConditionKind::ClusterInputOccupied,
            Condition::ClusterInputLight { .. } => ConditionKind::ClusterInputLight,
            Condition::FirstKnownIs { .. } => ConditionKind::FirstKnownIs,
            Condition::NightIs { .. } => ConditionKind::NightIs,
        }
    }
}

impl Condition {
    pub fn names_a_cluster_target(&self) -> bool {
        self.kind().is_cluster()
    }
}

impl ConditionKind {
    pub fn is_cluster(self) -> bool {
        matches!(
            self,
            ConditionKind::ClusterLampIs
                | ConditionKind::ClusterLampLevel
                | ConditionKind::ClusterLampCct
                | ConditionKind::ClusterChannelState
                | ConditionKind::ClusterInputOccupied
                | ConditionKind::ClusterInputLight
        )
    }
}

impl From<VarValue> for VarOperand {
    fn from(value: VarValue) -> Self {
        match value {
            VarValue::Text(s) => VarOperand::Text(s),
            VarValue::Int(i) => VarOperand::Value(ValueExpr::Literal(i)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_kind_names_align_with_discriminants() {
        for (i, kind) in ConditionKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, i, "ALL order must match discriminants");
            assert_eq!(kind.name(), CONDITION_KIND_NAMES[i]);
        }
    }
}
