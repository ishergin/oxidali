use serde::{Deserialize, Serialize};

use super::limits::is_node;

pub use dali2rust_domain::registry::cluster_tag;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub cluster_tag: u32,
    pub sender_mac: [u8; 6],
    pub boot_epoch: u32,
    pub node_no: u8,
    pub seq: u32,
}

impl Header {
    pub(crate) const fn in_range(&self) -> bool {
        is_node(self.node_no)
    }
}
