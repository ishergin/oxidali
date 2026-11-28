use super::cluster::{
    CLUSTER_BUSY, CLUSTER_COMMAND_UNSUPPORTED, CLUSTER_NOT_RUNNING, CLUSTER_NO_ADDRESS, CLUSTER_OFF, CLUSTER_SEND_FAILED,
    CONTROLLER_PASSIVE,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RulesPartialCause {
    ConditionUnevaluable = 1,
    EffectBudget = 2,
    ChainDepth = 3,
    ControllerPassive = 5,
    ClusterOff = 6,
    ClusterNoAddress = 7,
    ClusterNotRunning = 8,
    ClusterBusy = 9,
    ClusterCommandUnsupported = 10,
    ClusterTargetUnknown = 11,
    ClusterStateUnknown = 12,
    ClusterNodeSilent = 13,
    ClusterSendFailed = 14,
}

impl RulesPartialCause {
    pub const ALL: [Self; 13] = [
        Self::ConditionUnevaluable,
        Self::EffectBudget,
        Self::ChainDepth,
        Self::ControllerPassive,
        Self::ClusterOff,
        Self::ClusterNoAddress,
        Self::ClusterNotRunning,
        Self::ClusterBusy,
        Self::ClusterCommandUnsupported,
        Self::ClusterTargetUnknown,
        Self::ClusterStateUnknown,
        Self::ClusterNodeSilent,
        Self::ClusterSendFailed,
    ];

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.code() == code)
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.name() == name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ConditionUnevaluable => "condition_unevaluable",
            Self::EffectBudget => "effect_budget",
            Self::ChainDepth => "chain_depth_exceeded",
            Self::ControllerPassive => CONTROLLER_PASSIVE,
            Self::ClusterOff => CLUSTER_OFF,
            Self::ClusterNoAddress => CLUSTER_NO_ADDRESS,
            Self::ClusterNotRunning => CLUSTER_NOT_RUNNING,
            Self::ClusterBusy => CLUSTER_BUSY,
            Self::ClusterCommandUnsupported => CLUSTER_COMMAND_UNSUPPORTED,
            Self::ClusterTargetUnknown => "cluster_target_unknown",
            Self::ClusterStateUnknown => "cluster_state_unknown",
            Self::ClusterNodeSilent => "cluster_node_silent",
            Self::ClusterSendFailed => CLUSTER_SEND_FAILED,
        }
    }

    #[must_use]
    pub const fn names_the_cluster(self) -> bool {
        !matches!(self, Self::ConditionUnevaluable | Self::EffectBudget | Self::ChainDepth)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cause_round_trips_its_code_and_its_name() {
        for cause in RulesPartialCause::ALL {
            assert_eq!(RulesPartialCause::from_code(cause.code()), Some(cause));
            assert_eq!(RulesPartialCause::from_name(cause.name()), Some(cause));
        }
        assert_eq!(RulesPartialCause::from_code(0), None);
        assert_eq!(RulesPartialCause::from_code(4), None);
    }

    #[test]
    fn the_first_codes_keep_their_numbers() {
        let first = [RulesPartialCause::ConditionUnevaluable, RulesPartialCause::EffectBudget, RulesPartialCause::ChainDepth];
        assert_eq!(first.map(RulesPartialCause::code), [1, 2, 3]);
    }
}
