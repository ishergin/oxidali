use std::sync::Arc;

use dali2rust_api::http::handlers::channel_group_guard::{ChannelGroupsHttpState, ChannelGroupsHttpStateBridge};
use dali2rust_bsp::rust_heap::small_objects_in_psram;
use dali2rust_domain::registry::{HaPlacementReadPort, RegistryReadPort};
use dali2rust_registry_runtime::{RegistryApplyWatch, RegistryStore, RegistryWorkerCounters};
use dali2rust_views::http::{
    AdapterHttpState, AdapterHttpStateBridge, AdapterSettingsApplyWatch, AdapterSettingsApplyWatchBridge,
    GroupHttpState, GroupHttpStateBridge, GroupMetadataApplyWatch, GroupMetadataApplyWatchBridge,
    HclScheduleHttpState, HclScheduleHttpStateBridge, PhysicalDeviceHttpStateBridge, PhysicalDevicePatchWatch,
    PhysicalDevicePatchWatchBridge, SceneHttpState, SceneHttpStateBridge, SceneMetadataApplyWatch,
    SceneMetadataApplyWatchBridge, VirtualLampBindingApplyWatch, VirtualLampBindingApplyWatchBridge,
    VirtualLampHttpState, VirtualLampHttpStateBridge, VirtualLampPatchWatch, VirtualLampPatchWatchBridge,
};
use dali2rust_views::http::cluster_parts_state::{ClusterPartsHttpState, ClusterPartsHttpStateBridge};
use dali2rust_views::http::cluster_records_state::{ClusterRecordsHttpState, ClusterRecordsHttpStateBridge};
use dali2rust_views::http::cluster_settings_state::{
    ClusterSettingsApplyWatch, ClusterSettingsApplyWatchBridge, ClusterSettingsHttpState,
    ClusterSettingsHttpStateBridge,
};
use dali2rust_views::http::dali_settings_state::{
    DaliSettingsApplyWatch, DaliSettingsApplyWatchBridge, DaliSettingsHttpState, DaliSettingsHttpStateBridge,
};
use dali2rust_views::http::display_settings_state::{
    DisplaySettingsApplyWatch, DisplaySettingsApplyWatchBridge, DisplaySettingsHttpState,
    DisplaySettingsHttpStateBridge,
};
use dali2rust_views::http::home_assistant_settings_state::{
    HomeAssistantPlacementHttpStateBridge, HomeAssistantSettingsApplyWatch, HomeAssistantSettingsApplyWatchBridge,
    HomeAssistantSettingsHttpState,
};
use dali2rust_views::http::physical_device_state::PhysicalDeviceHttpState;
use dali2rust_views::http::policies_state::{
    PoliciesApplyWatch, PoliciesApplyWatchBridge, PoliciesHttpState, PoliciesHttpStateBridge,
};
use dali2rust_views::http::poller_settings_state::{
    PollerSettingsApplyWatch, PollerSettingsApplyWatchBridge, PollerSettingsHttpState, PollerSettingsHttpStateBridge,
};
use dali2rust_views::http::redundancy_settings_state::{
    RedundancySettingsApplyWatch, RedundancySettingsApplyWatchBridge, RedundancySettingsHttpState,
    RedundancySettingsHttpStateBridge,
};

use crate::runtime::registry_init::RegistryHttpReadPorts;
use super::config_transfer::{SliceTransferBridge, TransferSeams};
use super::input_devices::InputDeviceHttpStateBridge;
use super::redundancy::RoleBridge;

pub(crate) struct RegistryHttpPorts {
    pub read_port: Arc<dyn RegistryReadPort>,
    pub input_device_state: Arc<dyn dali2rust_views::http::input_device_state::InputDeviceHttpState>,
    pub adapter_state: Arc<dyn AdapterHttpState>,
    pub group_state: Arc<dyn GroupHttpState>,
    pub physical_state: Arc<dyn PhysicalDeviceHttpState>,
    pub vl_state: Arc<dyn VirtualLampHttpState>,
    pub scene_state: Arc<dyn SceneHttpState>,
    pub hcl_state: Arc<dyn HclScheduleHttpState>,
    pub poller_state: Arc<dyn PollerSettingsHttpState>,
    pub dali_settings_state: Arc<dyn DaliSettingsHttpState>,
    pub home_assistant_state: Arc<dyn HomeAssistantSettingsHttpState>,
    pub adapter_apply_watch: Arc<dyn AdapterSettingsApplyWatch>,
    pub group_metadata_watch: Arc<dyn GroupMetadataApplyWatch>,
    pub scene_metadata_watch: Arc<dyn SceneMetadataApplyWatch>,
    pub pd_apply_watch: Arc<dyn PhysicalDevicePatchWatch>,
    pub vl_patch_watch: Arc<dyn VirtualLampPatchWatch>,
    pub vl_binding_watch: Arc<dyn VirtualLampBindingApplyWatch>,
    pub poller_apply_watch: Arc<dyn PollerSettingsApplyWatch>,
    pub dali_settings_apply_watch: Arc<dyn DaliSettingsApplyWatch>,
    pub redundancy_settings_state: Arc<dyn RedundancySettingsHttpState>,
    pub role_port: Arc<dyn dali2rust_views::http::role::ControllerRolePort>,
    pub redundancy_settings_apply_watch: Arc<dyn RedundancySettingsApplyWatch>,
    pub policies_state: Arc<dyn PoliciesHttpState>,
    pub policies_apply_watch: Arc<dyn PoliciesApplyWatch>,
    pub config_transfer: Arc<dyn dali2rust_views::http::config_transfer::ConfigTransferPort>,
    pub home_assistant_apply_watch: Arc<dyn HomeAssistantSettingsApplyWatch>,
    pub home_assistant_settings_port:
        Arc<dyn dali2rust_domain::registry::HomeAssistantSettingsReadPort>,
    pub display: DisplayHttpPorts,
    pub cluster: ClusterHttpPorts,
}

pub(crate) struct ClusterHttpPorts {
    pub state: Arc<dyn ClusterSettingsHttpState>,
    pub apply_watch: Arc<dyn ClusterSettingsApplyWatch>,
    pub read: Arc<dyn dali2rust_domain::registry::ClusterSettingsReadPort>,
    pub records: Arc<dyn ClusterRecordsHttpState>,
    pub parts: Arc<dyn ClusterPartsHttpState>,
    pub lamps: Arc<dyn dali2rust_domain::registry::ClusterLampsApplyReadPort>,
    pub channel_groups: Arc<dyn ChannelGroupsHttpState>,
}

fn role_and_cluster(
    read: &RegistryHttpReadPorts,
    counters: &Arc<RegistryWorkerCounters>,
) -> (Arc<dyn dali2rust_views::http::role::ControllerRolePort>, ClusterHttpPorts) {
    let role: Arc<dyn dali2rust_views::http::role::ControllerRolePort> =
        Arc::new(RoleBridge::new(Arc::clone(&read.dali_settings_role), Arc::clone(&read.redundancy)));
    let settings = Arc::clone(&read.cluster);
    let cluster = ClusterHttpPorts {
        state: Arc::new(ClusterSettingsHttpStateBridge::new(Arc::clone(&settings), Arc::clone(&role))),
        apply_watch: Arc::new(ClusterSettingsApplyWatchBridge::new(apply_watch(counters))),
        read: settings,
        records: Arc::new(ClusterRecordsHttpStateBridge::new(Arc::clone(&read.cluster_records))),
        parts: Arc::new(ClusterPartsHttpStateBridge::new(Arc::clone(&read.cluster_parts))),
        lamps: Arc::clone(&read.cluster_lamps),
        channel_groups: Arc::new(ChannelGroupsHttpStateBridge::new(Arc::clone(&read.cluster_parts), Arc::clone(&read.group))),
    };
    (role, cluster)
}

pub(crate) struct DisplayHttpPorts {
    pub state: Arc<dyn DisplaySettingsHttpState>,
    pub apply_watch: Arc<dyn DisplaySettingsApplyWatch>,
}

fn display_http_ports(
    read: Arc<dyn dali2rust_domain::registry::DisplaySettingsReadPort>,
    counters: &Arc<RegistryWorkerCounters>,
) -> DisplayHttpPorts {
    DisplayHttpPorts {
        state: Arc::new(DisplaySettingsHttpStateBridge::new(read)),
        apply_watch: Arc::new(DisplaySettingsApplyWatchBridge::new(apply_watch(counters))),
    }
}

fn transfer_port(
    store: &Arc<RegistryStore>,
    transfer: TransferSeams,
) -> Arc<dyn dali2rust_views::http::config_transfer::ConfigTransferPort> {
    Arc::new(SliceTransferBridge::new(Arc::clone(store), transfer))
}

fn apply_watch(counters: &Arc<RegistryWorkerCounters>) -> Arc<RegistryApplyWatch> {
    Arc::new(RegistryApplyWatch::new(Arc::clone(counters)))
}

pub(crate) fn wire_registry_http_ports(
    worker_read_port: Arc<dyn RegistryReadPort>,
    store: Arc<RegistryStore>,
    http_read: RegistryHttpReadPorts,
    c: &Arc<RegistryWorkerCounters>,
    transfer: TransferSeams,
) -> RegistryHttpPorts {
    let _http_side = small_objects_in_psram();
    let (role_port, cluster) = role_and_cluster(&http_read, c);
    let placement: Arc<dyn HaPlacementReadPort> = Arc::clone(&store) as _;
    RegistryHttpPorts {
        read_port: worker_read_port,
        config_transfer: transfer_port(&store, transfer),
        home_assistant_settings_port: Arc::clone(&http_read.home_assistant),
        input_device_state: Arc::new(InputDeviceHttpStateBridge::new(store)),
        adapter_state: Arc::new(AdapterHttpStateBridge::new(http_read.adapter)),
        group_state: Arc::new(GroupHttpStateBridge::new(http_read.group)),
        physical_state: Arc::new(PhysicalDeviceHttpStateBridge::new(http_read.physical)),
        vl_state: Arc::new(VirtualLampHttpStateBridge::new(http_read.vl)),
        scene_state: Arc::new(SceneHttpStateBridge::new(http_read.scene)),
        hcl_state: Arc::new(HclScheduleHttpStateBridge::new(http_read.hcl)),
        poller_state: Arc::new(PollerSettingsHttpStateBridge::new(http_read.poller)),
        dali_settings_state: Arc::new(DaliSettingsHttpStateBridge::new(http_read.dali_settings)),
        home_assistant_state: Arc::new(HomeAssistantPlacementHttpStateBridge::new(http_read.home_assistant, placement)),
        adapter_apply_watch: Arc::new(AdapterSettingsApplyWatchBridge::new(apply_watch(c))),
        group_metadata_watch: Arc::new(GroupMetadataApplyWatchBridge::new(apply_watch(c))),
        scene_metadata_watch: Arc::new(SceneMetadataApplyWatchBridge::new(apply_watch(c))),
        pd_apply_watch: Arc::new(PhysicalDevicePatchWatchBridge::new(apply_watch(c))),
        vl_patch_watch: Arc::new(VirtualLampPatchWatchBridge::new(apply_watch(c))),
        vl_binding_watch: Arc::new(VirtualLampBindingApplyWatchBridge::new(apply_watch(c))),
        poller_apply_watch: Arc::new(PollerSettingsApplyWatchBridge::new(apply_watch(c))),
        dali_settings_apply_watch: Arc::new(DaliSettingsApplyWatchBridge::new(apply_watch(c))),
        redundancy_settings_state: Arc::new(RedundancySettingsHttpStateBridge::new(
            http_read.redundancy,
        )),
        cluster,
        role_port,
        redundancy_settings_apply_watch: Arc::new(RedundancySettingsApplyWatchBridge::new(
            apply_watch(c),
        )),
        policies_state: Arc::new(PoliciesHttpStateBridge::new(http_read.policies)),
        policies_apply_watch: Arc::new(PoliciesApplyWatchBridge::new(apply_watch(c))),
        home_assistant_apply_watch: Arc::new(HomeAssistantSettingsApplyWatchBridge::new(
            apply_watch(c),
        )),
        display: display_http_ports(http_read.display, c),
    }
}
