mod info;
mod inputs;
mod lamps;
mod status;

pub use info::{ClusterInfoBridge, ClusterRegistryPorts};
pub use inputs::ClusterInputsBridge;
pub use lamps::{ClusterLampsBridge, OwnLampPorts};
pub use status::ClusterStatusBridge;

use crate::runtime::ClusterPresenceReadPort;

pub fn heard_fresh(presence: &dyn ClusterPresenceReadPort, node: u8, mac: [u8; 6], fresh: bool) -> bool {
    fresh && presence.heard_node(node).is_some_and(|view| view.live && view.mac == mac)
}

