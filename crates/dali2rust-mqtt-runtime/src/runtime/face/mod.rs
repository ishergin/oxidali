mod bucket;
mod command;
mod detached;
mod reconcile;
mod retire;
mod role;

use std::sync::Arc;

use dali2rust_api::http::cluster_info_state::ClusterInfoHttpState;
use dali2rust_api::http::cluster_inputs_state::ClusterInputsHttpState;
use dali2rust_api::http::cluster_lamps_state::ClusterLampsHttpState;
use dali2rust_domain::registry::{ClusterFaceReadPort, ClusterInputReadPort, ClusterSettingsReadPort};

pub use bucket::{FACE_PUBLISH_BURST, FACE_PUBLISH_RATE_PER_S};
pub(in crate::runtime) use command::handle_face_command;
pub use command::FACE_TARGET_UNKNOWN;
pub use reconcile::{FACE_FIRST_PASS_HOLD_MS, FACE_READS_PER_TURN, FACE_RECHECK_MS};
pub(in crate::runtime) use reconcile::{
    advance_face, announce_face, face_covers_own_input, FaceInputEvent, note_face_event, note_face_inputs, publish_face_input, wake_face, FaceSync,
};
pub(in crate::runtime) use retire::{advance_retirement, leave_face, Leaving, Retirement};
pub(in crate::runtime) use role::Role;

pub struct ClusterHaPorts {
    pub face: Arc<dyn ClusterFaceReadPort>,
    pub lamps: Arc<dyn ClusterLampsHttpState>,
    pub info: Arc<dyn ClusterInfoHttpState>,
    pub inputs: Arc<dyn ClusterInputsHttpState>,
    pub settings: Arc<dyn ClusterSettingsReadPort>,
    pub own_inputs: Arc<dyn ClusterInputReadPort>,
}

impl ClusterHaPorts {
    #[must_use]
    pub fn detached() -> Self {
        detached::ports()
    }
}
