use std::sync::Arc;

use dali2rust_api::http::cluster_info_state::{ClusterInfoHttpState, ClusterInfoNodeDto};
use dali2rust_api::http::cluster_inputs_state::{
    ClusterInputDeviceDto, ClusterInputInstanceDto, ClusterInputOwnerDto, ClusterInputsHttpState, ClusterInputsNodeDto,
};
use dali2rust_api::http::cluster_parts_state::ClusterPartDto;
use dali2rust_api::http::cluster_lamps_state::{ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto};
use dali2rust_api::http::cluster_records_state::ClusterRecordDto;
use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::{
    ChannelPartLit, ClusterInputReadPort, ClusterPartKeys, ClusterRecordNumbers, ClusterSettingsReadPort, ClusterSettingsView,
    InputDeviceKeys, InputDeviceView, InputInstanceView, NoClusterFace, INPUT_INSTANCE_GROUPS,
};

use super::ClusterHaPorts;

const DETACHED: &str = "cluster_not_running";

struct Detached;

impl ClusterLampsHttpState for Detached {
    fn lamps_node(&self, _node: u8) -> Option<ClusterLampsNodeDto> {
        None
    }

    fn lamp_ids(&self, _node: u8) -> u64 {
        0
    }

    fn lamp(&self, _node: u8, _lamp: u8) -> Option<ClusterLampDto> {
        None
    }

    fn part_lit(&self, _node: u8, _adapter: u8, _group: u8, _channel: ClusterRecordRef) -> ChannelPartLit {
        ChannelPartLit::UNHEARD
    }

    fn own_node(&self) -> u8 {
        0
    }

    fn command_refusal(&self) -> Option<&'static str> {
        Some(DETACHED)
    }
}

impl ClusterInfoHttpState for Detached {
    fn node_info(&self, _node: u8) -> Option<ClusterInfoNodeDto> {
        None
    }

    fn record(&self, _node: u8, _kind: ClusterRecordKind, _number: u8) -> Option<ClusterRecordDto> {
        None
    }

    fn record_numbers(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterRecordNumbers {
        ClusterRecordNumbers::default()
    }

    fn part(&self, _node: u8, _kind: ClusterRecordKind, _adapter: u8, _local: u8) -> Option<ClusterPartDto> {
        None
    }

    fn part_keys(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterPartKeys {
        ClusterPartKeys::default()
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        Err(DETACHED)
    }

    fn own_number(&self) -> u8 {
        0
    }

    fn relay_home(&self) -> Option<u8> {
        None
    }
}

impl ClusterInputsHttpState for Detached {
    fn inputs_node(&self, _node: u8) -> Option<ClusterInputsNodeDto> {
        None
    }

    fn input_owner(&self, _node: u8) -> Option<ClusterInputOwnerDto> {
        None
    }

    fn input_device(&self, _node: u8, _index: usize) -> Option<ClusterInputDeviceDto> {
        None
    }

    fn input_instance(&self, _node: u8, _device_index: usize, _index: usize) -> Option<ClusterInputInstanceDto> {
        None
    }
}

impl ClusterSettingsReadPort for Detached {
    fn cluster_settings_view(&self) -> ClusterSettingsView {
        ClusterSettingsView::default()
    }
}

impl ClusterInputReadPort for Detached {
    fn input_device_keys(&self) -> InputDeviceKeys {
        InputDeviceKeys::default()
    }

    fn input_device_view(&self, _adapter_id: u8, _short_address: u8) -> Option<InputDeviceView> {
        None
    }

    fn input_instance_view(&self, _adapter_id: u8, _short_address: u8, _index: usize) -> Option<InputInstanceView> {
        None
    }

    fn input_instance_groups(&self, _adapter_id: u8, _short_address: u8, _instance_number: u8) -> [Option<u8>; INPUT_INSTANCE_GROUPS] {
        [None; INPUT_INSTANCE_GROUPS]
    }
}

pub(super) fn ports() -> ClusterHaPorts {
    let detached = Arc::new(Detached);
    ClusterHaPorts {
        face: Arc::new(NoClusterFace),
        lamps: Arc::clone(&detached) as _,
        info: Arc::clone(&detached) as _,
        inputs: Arc::clone(&detached) as _,
        settings: Arc::clone(&detached) as _,
        own_inputs: detached,
    }
}
