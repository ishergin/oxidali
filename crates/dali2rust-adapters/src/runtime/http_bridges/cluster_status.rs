use std::sync::Arc;

use dali2rust_cluster_runtime::{BlockState, ClusterPresenceReadPort, IgnoredView, NodeView, OwnStatus};
use dali2rust_cluster_runtime::presence::{IgnoredReason, MAX_HEARD_BOARDS, OwnMode, WireOwner};
use dali2rust_platform::net::{ipv4_text, node_name};
use dali2rust_views::http::cluster_status_state::{
    ClusterIgnoredDto, ClusterNodeDto, ClusterOwnDto, ClusterStatusHttpState, ClusterWireOwnerDto,
    MAX_CLUSTER_STATUS_IGNORED,
};

const _: () = assert!(MAX_CLUSTER_STATUS_IGNORED == MAX_HEARD_BOARDS);

pub(crate) struct ClusterStatusBridge {
    port: Arc<dyn ClusterPresenceReadPort>,
}

impl ClusterStatusBridge {
    pub(crate) fn new(port: Arc<dyn ClusterPresenceReadPort>) -> Self {
        Self { port }
    }
}

impl ClusterStatusHttpState for ClusterStatusBridge {
    fn own(&self) -> ClusterOwnDto {
        own_dto(&self.port.own_status())
    }

    fn node(&self, node: u8) -> Option<ClusterNodeDto> {
        self.port.heard_node(node).map(|view| node_dto(&view))
    }

    fn ignored(&self, index: usize) -> Option<ClusterIgnoredDto> {
        self.port.ignored_board(index).map(|view| ignored_dto(&view))
    }

    fn neighbour_names_wire(&self, node: u8, wire: u8) -> bool {
        self.port.neighbour_names_wire(node, wire)
    }
}

fn own_dto(status: &OwnStatus) -> ClusterOwnDto {
    ClusterOwnDto {
        state: mode_name(status.mode),
        node_number: status.node,
        wire: status.wire,
        board: status.mac.map(node_name),
        boot_epoch: status.boot_epoch,
        wire_owner: wire_owner_dto(status),
        split_pair: status.faults.split_pair,
        wire_chain: status.faults.wire_chain,
        unprotected_wire: status.faults.unprotected_wire,
        number_held_by: status.number.holder().map(node_name),
        yields_number: status.number.yields(),
        block: block_name(status.block),
        home_assistant_face: status.face.into(),
    }
}

const fn block_name(block: BlockState) -> &'static str {
    match block {
        BlockState::Off => "off",
        BlockState::Passive => "passive",
        BlockState::Listening => "listening",
        BlockState::Contested => "contested",
        BlockState::Settled => "settled",
    }
}

fn wire_owner_dto(status: &OwnStatus) -> Option<ClusterWireOwnerDto> {
    match status.wire_owner {
        WireOwner::Nobody => None,
        WireOwner::ThisNode => Some(ClusterWireOwnerDto {
            node: status.node,
            board: status.mac.map(node_name).unwrap_or_default(),
            this_node: true,
        }),
        WireOwner::Board { node, mac } => {
            Some(ClusterWireOwnerDto { node, board: node_name(mac), this_node: false })
        }
    }
}

fn node_dto(view: &NodeView) -> ClusterNodeDto {
    ClusterNodeDto {
        node: view.node,
        board: node_name(view.mac),
        address: ipv4_text(view.source),
        installation: view.installation.as_str().to_owned(),
        wire: view.wire,
        wire_protection: view.wire_protection,
        home_assistant_face: view.ha_face,
        cluster_lamps: view.flags.map(|flags| flags.cluster_lamps),
        share_input_events: view.flags.map(|flags| flags.share_input_events),
        heard: view.live,
        age_ms: view.age_ms,
        sequence_gaps: view.sequence_gaps,
        split: view.split,
    }
}

fn ignored_dto(view: &IgnoredView) -> ClusterIgnoredDto {
    let other_cluster = view.reason == IgnoredReason::OtherCluster;
    ClusterIgnoredDto {
        board: node_name(view.mac),
        address: ipv4_text(view.source),
        node: view.node,
        reason: reason_name(view.reason),
        cluster_name: other_cluster.then(|| view.cluster_name.as_str().to_owned()),
        age_ms: view.age_ms,
    }
}

const fn mode_name(mode: OwnMode) -> &'static str {
    match mode {
        OwnMode::Off => "off",
        OwnMode::NoAddress => "no_address",
        OwnMode::BindFailed => "bind_failed",
        OwnMode::Standby => "standby",
        OwnMode::Listening => "listening",
        OwnMode::Waiting => "waiting",
        OwnMode::Running => "running",
    }
}

const fn reason_name(reason: IgnoredReason) -> &'static str {
    match reason {
        IgnoredReason::OtherCluster => "other_cluster",
        IgnoredReason::Waiting => "waiting",
        IgnoredReason::NumberHeld => "number_held",
    }
}
