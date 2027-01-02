mod bucket;
mod command;
mod detached;
mod reconcile;
mod retire;
mod role;

use std::sync::Arc;

use dali2rust_views::http::cluster_info_state::ClusterInfoHttpState;
use dali2rust_contracts::msg::ClusterChannelKind;
use dali2rust_domain::registry::ClusterFaceReadPort;

pub use bucket::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
pub(in crate::runtime) use command::handle_face_command;
pub use command::FACE_TARGET_UNKNOWN;
pub use reconcile::{FACE_FIRST_PASS_HOLD_MS, FACE_READS_PER_TURN, FACE_RECHECK_MS};
pub(in crate::runtime) use reconcile::{
    advance_face, announce_face, wake_face, wake_face_records, wake_face_restate, FaceMemory, FaceSync,
};
pub(in crate::runtime) use retire::{advance_retirement, enqueue_move, leave_face, Leaving, Retirement};
pub(in crate::runtime) use role::Role;

pub trait ClusterCommandGate: Send + Sync {
    fn command_refusal(&self, channel: ClusterChannelKind) -> Option<&'static str>;
}

pub struct ClusterHaPorts {
    pub face: Arc<dyn ClusterFaceReadPort>,
    pub commands: Arc<dyn ClusterCommandGate>,
    pub info: Arc<dyn ClusterInfoHttpState>,
}

impl ClusterHaPorts {
    #[must_use]
    pub fn detached() -> Self {
        detached::ports()
    }
}
