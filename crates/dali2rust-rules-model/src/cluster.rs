use crate::action::{ActionKind, LightOp};
use crate::limits::{
    MAX_CLUSTER_ADAPTER, MAX_CLUSTER_NODE, MAX_CLUSTER_RECORD_NUMBER, MAX_INSTANCE_GROUP,
    MAX_INSTANCE_NUMBER, MAX_LAMP_ID, MAX_SHORT_ADDRESS,
};
use crate::refs::{InputGroupSelector, InputRef, InputSelector, LampRef};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ClusterLampRef {
    node: u8,
    #[serde(flatten)]
    lamp: LampRef,
}

impl ClusterLampRef {
    #[must_use]
    pub fn new(node: u8, adapter_id: u8, lamp: u8) -> Option<ClusterLampRef> {
        let fits = node <= MAX_CLUSTER_NODE && adapter_id <= MAX_CLUSTER_ADAPTER && lamp <= MAX_LAMP_ID;
        fits.then_some(ClusterLampRef { node, lamp: LampRef { adapter_id, id: u16::from(lamp) } })
    }

    #[must_use]
    pub const fn node(self) -> u8 {
        self.node
    }

    #[must_use]
    pub const fn lamp(self) -> LampRef {
        self.lamp
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ClusterChannelRef {
    channel: u8,
}

impl ClusterChannelRef {
    #[must_use]
    pub fn new(channel: u8) -> Option<ClusterChannelRef> {
        (channel <= MAX_CLUSTER_RECORD_NUMBER).then_some(ClusterChannelRef { channel })
    }

    #[must_use]
    pub const fn number(self) -> u8 {
        self.channel
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ClusterSceneRef {
    scene: u8,
}

impl ClusterSceneRef {
    #[must_use]
    pub fn new(scene: u8) -> Option<ClusterSceneRef> {
        (scene <= MAX_CLUSTER_RECORD_NUMBER).then_some(ClusterSceneRef { scene })
    }

    #[must_use]
    pub const fn number(self) -> u8 {
        self.scene
    }
}

fn input_fits(input: &InputRef) -> bool {
    input.adapter_id <= MAX_CLUSTER_ADAPTER
        && input.device_short_address <= MAX_SHORT_ADDRESS
        && input.instance_number <= MAX_INSTANCE_NUMBER
}

fn group_fits(group: &InputGroupSelector) -> bool {
    group.adapter_id <= MAX_CLUSTER_ADAPTER && group.instance_group <= MAX_INSTANCE_GROUP
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ClusterInputRef {
    node: u8,
    #[serde(flatten)]
    input: InputRef,
}

impl ClusterInputRef {
    #[must_use]
    pub fn new(node: u8, input: InputRef) -> Option<ClusterInputRef> {
        (node <= MAX_CLUSTER_NODE && input_fits(&input)).then_some(ClusterInputRef { node, input })
    }

    #[must_use]
    pub const fn node(self) -> u8 {
        self.node
    }

    #[must_use]
    pub const fn input(self) -> InputRef {
        self.input
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ClusterInputSelector {
    node: u8,
    #[serde(flatten)]
    source: InputSelector,
}

impl ClusterInputSelector {
    #[must_use]
    pub fn new(node: u8, source: InputSelector) -> Option<ClusterInputSelector> {
        let fits = match &source {
            InputSelector::Instance(input) => input_fits(input),
            InputSelector::Group(group) => group_fits(group),
        };
        (node <= MAX_CLUSTER_NODE && fits).then_some(ClusterInputSelector { node, source })
    }

    #[must_use]
    pub const fn node(self) -> u8 {
        self.node
    }

    #[must_use]
    pub const fn source(self) -> InputSelector {
        self.source
    }

    #[must_use]
    pub fn instance(self) -> Option<ClusterInputRef> {
        match self.source {
            InputSelector::Instance(input) => Some(ClusterInputRef { node: self.node, input }),
            InputSelector::Group(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum ClusterLightTarget {
    #[serde(rename = "cluster_lamp")]
    Lamp(ClusterLampRef),
    #[serde(rename = "cluster_channel")]
    Channel(ClusterChannelRef),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClusterLightAction {
    #[serde(flatten)]
    pub op: LightOp,
    pub target: ClusterLightTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_hcl: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind")]
pub enum ClusterSceneAction {
    #[serde(rename = "cluster_scene_recall")]
    Recall {
        scene: ClusterSceneRef,
        #[serde(skip_serializing_if = "Option::is_none")]
        channel: Option<ClusterChannelRef>,
    },
}

impl ClusterSceneAction {
    pub(crate) fn kind(&self) -> ActionKind {
        match self {
            ClusterSceneAction::Recall { .. } => ActionKind::ClusterSceneRecall,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cluster_address_holds_only_numbers_within_the_cluster_limits() {
        assert!(ClusterLampRef::new(MAX_CLUSTER_NODE, MAX_CLUSTER_ADAPTER, MAX_LAMP_ID).is_some());
        assert_eq!(ClusterLampRef::new(MAX_CLUSTER_NODE + 1, 0, 0), None);
        assert_eq!(ClusterLampRef::new(0, MAX_CLUSTER_ADAPTER + 1, 0), None);
        assert_eq!(ClusterLampRef::new(0, 0, MAX_LAMP_ID + 1), None);
        assert!(ClusterChannelRef::new(MAX_CLUSTER_RECORD_NUMBER).is_some());
        assert_eq!(ClusterChannelRef::new(MAX_CLUSTER_RECORD_NUMBER + 1), None);
        assert!(ClusterSceneRef::new(MAX_CLUSTER_RECORD_NUMBER).is_some());
        assert_eq!(ClusterSceneRef::new(MAX_CLUSTER_RECORD_NUMBER + 1), None);
    }

    #[test]
    fn a_cluster_input_holds_only_an_address_within_the_cluster_limits() {
        let input = |adapter_id, device_short_address, instance_number| InputRef {
            adapter_id,
            device_short_address,
            instance_number,
        };
        let top = input(MAX_CLUSTER_ADAPTER, MAX_SHORT_ADDRESS, MAX_INSTANCE_NUMBER);
        assert!(ClusterInputRef::new(MAX_CLUSTER_NODE, top).is_some());
        assert_eq!(ClusterInputRef::new(MAX_CLUSTER_NODE + 1, top), None);
        assert_eq!(ClusterInputRef::new(0, input(MAX_CLUSTER_ADAPTER + 1, 0, 0)), None);
        assert_eq!(ClusterInputRef::new(0, input(0, MAX_SHORT_ADDRESS + 1, 0)), None);
        assert_eq!(ClusterInputRef::new(0, input(0, 0, MAX_INSTANCE_NUMBER + 1)), None);
        let group = |instance_group| {
            InputSelector::Group(InputGroupSelector { adapter_id: 0, instance_group, instance_type: None })
        };
        assert!(ClusterInputSelector::new(0, group(MAX_INSTANCE_GROUP)).is_some());
        assert_eq!(ClusterInputSelector::new(0, group(MAX_INSTANCE_GROUP + 1)), None);
        assert_eq!(ClusterInputSelector::new(MAX_CLUSTER_NODE + 1, group(0)), None);
    }

    #[test]
    fn the_cluster_limits_are_the_registry_s_own() {
        use dali2rust_domain::registry::{
            is_cluster_node, is_cluster_record_number, MAX_ADAPTERS, VIRTUAL_LAMP_COUNT,
        };
        assert!(is_cluster_node(MAX_CLUSTER_NODE) && !is_cluster_node(MAX_CLUSTER_NODE + 1));
        assert!(is_cluster_record_number(MAX_CLUSTER_RECORD_NUMBER));
        assert!(!is_cluster_record_number(MAX_CLUSTER_RECORD_NUMBER + 1));
        assert_eq!(u16::from(MAX_CLUSTER_ADAPTER) + 1, u16::from(MAX_ADAPTERS));
        assert_eq!(u16::from(MAX_LAMP_ID) + 1, u16::from(VIRTUAL_LAMP_COUNT));
    }
}
