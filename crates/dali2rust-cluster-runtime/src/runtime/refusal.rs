use dali2rust_contracts::msg::{
    ClusterChannelKind, ClusterSourceClass, CLUSTER_NOT_RUNNING, CLUSTER_NO_ADDRESS, CLUSTER_OFF, CONTROLLER_PASSIVE,
};

use crate::presence::OwnMode;

pub const fn command_refusal(mode: OwnMode, source: ClusterSourceClass, channel: ClusterChannelKind) -> Option<&'static str> {
    match (mode, source, channel) {
        (OwnMode::Off, _, _) => Some(CLUSTER_OFF),
        (OwnMode::Standby, _, _) => Some(CONTROLLER_PASSIVE),
        (OwnMode::Running, _, _) | (_, _, ClusterChannelKind::Switch) | (OwnMode::Listening, ClusterSourceClass::Rules, _) => None,
        (OwnMode::NoAddress, _, _) => Some(CLUSTER_NO_ADDRESS),
        (OwnMode::BindFailed | OwnMode::Listening | OwnMode::Waiting, _, _) => Some(CLUSTER_NOT_RUNNING),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAMPS: ClusterChannelKind = ClusterChannelKind::Lamps;
    const SWITCH: ClusterChannelKind = ClusterChannelKind::Switch;
    const EVERY_SOURCE: [ClusterSourceClass; 3] = [ClusterSourceClass::Operator, ClusterSourceClass::HomeAssistant, ClusterSourceClass::Rules];

    #[test]
    fn a_switch_is_turned_by_any_source_wherever_the_cluster_is_on_and_lamps_need_a_node_that_runs() {
        for (mode, lamps, switch) in [
            (OwnMode::Off, Some(CLUSTER_OFF), Some(CLUSTER_OFF)),
            (OwnMode::Standby, Some(CONTROLLER_PASSIVE), Some(CONTROLLER_PASSIVE)),
            (OwnMode::NoAddress, Some(CLUSTER_NO_ADDRESS), None),
            (OwnMode::BindFailed, Some(CLUSTER_NOT_RUNNING), None),
            (OwnMode::Waiting, Some(CLUSTER_NOT_RUNNING), None),
            (OwnMode::Running, None, None),
        ] {
            for source in EVERY_SOURCE {
                assert_eq!(command_refusal(mode, source, LAMPS), lamps, "{mode:?} {source:?}");
                assert_eq!(command_refusal(mode, source, SWITCH), switch, "{mode:?} {source:?}");
            }
        }
    }

    #[test]
    fn a_node_that_still_listens_takes_the_lamps_of_a_rule_alone() {
        for source in EVERY_SOURCE {
            let refused = (source != ClusterSourceClass::Rules).then_some(CLUSTER_NOT_RUNNING);
            assert_eq!(command_refusal(OwnMode::Listening, source, LAMPS), refused, "{source:?}");
            assert_eq!(command_refusal(OwnMode::Listening, source, SWITCH), None, "{source:?}");
        }
    }
}
