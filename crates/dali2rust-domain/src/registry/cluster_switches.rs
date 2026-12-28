use dali2rust_contracts::msg::ClusterRecordRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClusterSwitchView {
    pub record: ClusterRecordRef,
    pub on: Option<bool>,
}

pub trait ClusterSwitchReadPort: Send + Sync {
    fn cluster_switch(&self, number: u8) -> Option<ClusterSwitchView>;
}
