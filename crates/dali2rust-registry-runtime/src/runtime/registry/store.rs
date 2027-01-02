use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use dali2rust_bsp::psram::PsramBox;
use dali2rust_bsp::unix_clock::unix_wall_clock_millis;
use dali2rust_contracts::msg::{fixed_text_64, DeviceType};
use dali2rust_domain::dali::banks::IdentityRead;
use dali2rust_domain::dali::db4b::{ButtonSerial, KnownButton};
use dali2rust_domain::dali::dev103::bus_unit::STATUS_APPLICATION_ACTIVE;
use dali2rust_domain::key_actions::save::ListeningKey;
use dali2rust_domain::registry::{
    device_type_fits_declared, ButtonSettingsCopy, HaInputInstanceView, InputInstanceCopy, RegistryReadPort,
};
use dali2rust_platform::arbitration::AnswerInputs;

use super::adapters::AdapterRow;
use super::groups::{GroupMembershipRowRecord, GroupRecord};
use super::hcl_schedules::HclScheduleMap;
use super::memory_banks::MemoryBankStaging;
use super::physical_devices::{registered_identity, PhysicalDeviceRecord};
use super::scenes::{SceneDesiredRowRecord, SceneRecord};
use super::virtual_lamps::VlRecord;
use super::withheld_slices::{self as withheld, HeldSlices, WithheldSlices};
use dali2rust_platform::slice_store::SliceKey;
use dali2rust_platform::wall_clock::WallClock;
use dali2rust_contracts::msg::DaliSceneTargetState;

pub(crate) use dali2rust_domain::registry::MAX_SHORT_ADDRESSES;
pub(crate) const MAX_DIRTY_ADAPTERS: usize = dali2rust_domain::registry::MAX_ADAPTERS as usize;

const _: () = assert!(
    dali2rust_bsp::slice_layout::MAX_ADAPTERS == dali2rust_domain::registry::MAX_ADAPTERS as u32,
    "the flash layout reserves slots for exactly the adapters the registry and the cluster codec know"
);

pub fn registry_unix_ms() -> u64 {
    unix_wall_clock_millis()
}

pub(crate) trait Staged {
    fn staged_at_ms(&self) -> u64;
}

pub(crate) const STAGE_MAX_AGE_MS: u64 = 15_000;

pub(crate) fn evict_stale<K, V: Staged>(
    map: &mut std::collections::HashMap<K, V>,
    now_ms: u64,
    max_age_ms: u64,
) where
    K: std::hash::Hash + Eq,
{
    map.retain(|_, staged| now_ms.saturating_sub(staged.staged_at_ms()) <= max_age_ms);
}

macro_rules! global_dirty_flag {
    ($mark:ident, $take:ident, $field:ident, $withheld:path) => {
        pub fn $mark(&self) {
            self.edits.note(withheld::global_key($withheld));
            self.$field.store(true, Ordering::Release);
        }

        pub fn $take(&self) -> bool {
            !self.withheld.global($withheld) && self.$field.swap(false, Ordering::AcqRel)
        }
    };
}

pub(crate) struct DirtyFlags {
    pub adapters: AtomicBool,
    pub groups: AtomicU32,
    physical_device_banks: [std::sync::atomic::AtomicU16; MAX_DIRTY_ADAPTERS],
    withheld_physical_device_banks: [std::sync::atomic::AtomicU16; MAX_DIRTY_ADAPTERS],
    pub virtual_lamps: AtomicU32,
    pub scenes: [std::sync::atomic::AtomicU16; MAX_DIRTY_ADAPTERS],
    pub hcl_schedules: AtomicBool,
    hcl_switches_waiting_since: Mutex<Option<Instant>>,
    pub poller_settings: AtomicBool,
    pub dali_settings: AtomicBool,
    pub redundancy_settings: AtomicBool,
    pub display_settings: AtomicBool,
    pub cluster_settings: AtomicBool,
    pub cluster_channel_parts: AtomicBool,
    pub cluster_scene_parts: AtomicBool,
    pub cluster_channel_copies: AtomicBool,
    pub cluster_scene_copies: AtomicBool,
    pub cluster_placement: AtomicBool,
    pub ha_delivered: AtomicBool,
    pub buttons: AtomicBool,
    pub key_actions: AtomicBool,
    pub policies: AtomicBool,
    pub home_assistant_settings: AtomicBool,
    pub input_devices: AtomicBool,
    pub(crate) withheld: WithheldSlices,
    pub(crate) edits: super::edit_marks::EditMarks,
}

impl DirtyFlags {
    pub fn new() -> Self {
        Self {
            adapters: AtomicBool::new(false),
            groups: AtomicU32::new(0),
            physical_device_banks: std::array::from_fn(|_| std::sync::atomic::AtomicU16::new(0)),
            withheld_physical_device_banks: std::array::from_fn(|_| {
                std::sync::atomic::AtomicU16::new(0)
            }),
            virtual_lamps: AtomicU32::new(0),
            scenes: std::array::from_fn(|_| std::sync::atomic::AtomicU16::new(0)),
            hcl_schedules: AtomicBool::new(false),
            hcl_switches_waiting_since: Mutex::new(None),
            poller_settings: AtomicBool::new(false),
            dali_settings: AtomicBool::new(false),
            redundancy_settings: AtomicBool::new(false),
            display_settings: AtomicBool::new(false),
            cluster_settings: AtomicBool::new(false),
            cluster_channel_parts: AtomicBool::new(false),
            cluster_scene_parts: AtomicBool::new(false),
            cluster_channel_copies: AtomicBool::new(false),
            cluster_scene_copies: AtomicBool::new(false),
            cluster_placement: AtomicBool::new(false),
            ha_delivered: AtomicBool::new(false),
            buttons: AtomicBool::new(false),
            key_actions: AtomicBool::new(false),
            policies: AtomicBool::new(false),
            home_assistant_settings: AtomicBool::new(false),
            input_devices: AtomicBool::new(false),
            withheld: WithheldSlices::default(),
            edits: super::edit_marks::EditMarks::default(),
        }
    }

    pub fn any_dirty(&self) -> bool {
        (0..MAX_DIRTY_ADAPTERS as u8).any(|adapter_id| self.writable_banks(adapter_id) != 0)
            || self.groups.load(Ordering::Acquire) & !self.withheld.groups() != 0
            || self.virtual_lamps.load(Ordering::Acquire) & !self.withheld.virtual_lamps() != 0
            || (0..MAX_DIRTY_ADAPTERS as u8).any(|adapter_id| self.writable_scenes(adapter_id) != 0)
            || self.global_flags().any(|(flag, mask)| self.writable(flag, mask))
    }

    fn global_flags(&self) -> impl Iterator<Item = (&AtomicBool, u32)> {
        [
            (&self.adapters, withheld::ADAPTERS),
            (&self.hcl_schedules, withheld::HCL_SCHEDULES),
            (&self.poller_settings, withheld::POLLER_SETTINGS),
            (&self.dali_settings, withheld::DALI_SETTINGS),
            (&self.redundancy_settings, withheld::REDUNDANCY_SETTINGS),
            (&self.display_settings, withheld::DISPLAY_SETTINGS),
            (&self.cluster_settings, withheld::CLUSTER_SETTINGS),
            (&self.cluster_channel_parts, withheld::CLUSTER_CHANNEL_PARTS),
            (&self.cluster_scene_parts, withheld::CLUSTER_SCENE_PARTS),
            (&self.cluster_channel_copies, withheld::CLUSTER_CHANNEL_COPIES),
            (&self.cluster_scene_copies, withheld::CLUSTER_SCENE_COPIES),
            (&self.cluster_placement, withheld::CLUSTER_PLACEMENT),
            (&self.ha_delivered, withheld::HA_DELIVERED),
            (&self.buttons, withheld::BUTTONS),
            (&self.key_actions, withheld::KEY_ACTIONS),
            (&self.policies, withheld::POLICIES),
            (&self.home_assistant_settings, withheld::HOME_ASSISTANT_SETTINGS),
            (&self.input_devices, withheld::INPUT_DEVICES),
        ]
        .into_iter()
    }

    fn writable(&self, flag: &AtomicBool, mask: u32) -> bool {
        flag.load(Ordering::Acquire) && !self.withheld.global(mask)
    }

    pub fn adapters_writable(&self) -> bool {
        self.writable(&self.adapters, withheld::ADAPTERS)
    }

    pub fn deliberate_config_write(&self) -> bool {
        self.adapters_writable()
            || self.writable(&self.hcl_schedules, withheld::HCL_SCHEDULES)
            || self.writable(&self.poller_settings, withheld::POLLER_SETTINGS)
            || self.writable(&self.home_assistant_settings, withheld::HOME_ASSISTANT_SETTINGS)
    }

    pub(crate) fn unflushed(&self, key: SliceKey) -> bool {
        let word_bit = |index: u8| 1u32.checked_shl(u32::from(index)).unwrap_or(0);
        let bank_bit = |index: u8| 1u16.checked_shl(u32::from(index)).unwrap_or(0);
        let pending = |dirty: &AtomicU32, withheld: u32, adapter_id: u8| {
            dirty.load(Ordering::Acquire) & !withheld & word_bit(adapter_id) != 0
        };
        match key {
            SliceKey::PhysicalDevices { adapter_id } => self.writable_banks(adapter_id) != 0,
            SliceKey::PhysicalDeviceBank { adapter_id, bank } => self.writable_banks(adapter_id) & bank_bit(bank) != 0,
            SliceKey::Groups { adapter_id } => pending(&self.groups, self.withheld.groups(), adapter_id),
            SliceKey::VirtualLamps { adapter_id } => pending(&self.virtual_lamps, self.withheld.virtual_lamps(), adapter_id),
            SliceKey::Scene { adapter_id, scene_id } => self.writable_scenes(adapter_id) & bank_bit(scene_id) != 0,
            SliceKey::InputDevices { .. } => self.writable(&self.input_devices, withheld::INPUT_DEVICES),
            other => withheld::global_mask(other).is_some_and(|mask| {
                self.global_flags().any(|(flag, flag_mask)| flag_mask == mask && self.writable(flag, mask))
            }),
        }
    }

    fn writable_scenes(&self, adapter_id: u8) -> u16 {
        self.scenes
            .get(adapter_id as usize)
            .map_or(0, |mask| mask.load(Ordering::Acquire) & !self.withheld.scenes(adapter_id))
    }

    pub fn held_back(&self, adapter_count: u8) -> Vec<SliceKey> {
        let pending_globals = self
            .global_flags()
            .filter(|(flag, _)| flag.load(Ordering::Acquire))
            .fold(0, |pending, (_, mask)| pending | mask);
        let pending_input = self.input_devices.load(Ordering::Acquire);
        let input = if pending_input { self.withheld.input_device_banks() } else { 0 };
        let held_input = (0..SliceKey::INPUT_DEVICE_BANKS)
            .filter(move |bank| input & (1 << bank) != 0)
            .map(|bank| SliceKey::InputDevices { bank });
        let per_adapter = (0..adapter_count).flat_map(|adapter_id| self.held_back_of(adapter_id));
        self.withheld.global_keys(pending_globals).chain(held_input).chain(per_adapter).collect()
    }

    fn held_back_of(&self, adapter_id: u8) -> impl Iterator<Item = SliceKey> + '_ {
        let bit = 1u32.checked_shl(u32::from(adapter_id)).unwrap_or(0);
        let held = |dirty: &AtomicU32, withheld: u32| {
            dirty.load(Ordering::Acquire) & withheld & bit != 0
        };
        let groups = held(&self.groups, self.withheld.groups())
            .then_some(SliceKey::Groups { adapter_id });
        let lamps = held(&self.virtual_lamps, self.withheld.virtual_lamps())
            .then_some(SliceKey::VirtualLamps { adapter_id });
        let scenes = self
            .scenes
            .get(usize::from(adapter_id))
            .map_or(0, |mask| mask.load(Ordering::Acquire))
            & self.withheld.scenes(adapter_id);
        let held_scenes = (0..SliceKey::SCENES_PER_ADAPTER)
            .filter(move |scene_id| scenes & (1 << scene_id) != 0)
            .map(move |scene_id| SliceKey::Scene { adapter_id, scene_id });
        groups.into_iter().chain(lamps).chain(held_scenes)
    }

    pub(crate) fn settle_edits(&self, adapter_count: u8) {
        if self.edits.is_empty() {
            return;
        }
        let held_back = self.held_back(adapter_count);
        let waits = |key: &SliceKey| *key == SliceKey::HclSchedules && self.hcl_switches_waiting();
        self.edits.keep(|key| self.unflushed(key) || held_back.contains(&key) || waits(&key));
    }

    pub fn mark_scene_dirty(&self, adapter_id: u8, scene_id: u8) {
        self.edits.note(SliceKey::Scene { adapter_id, scene_id });
        if let Some(mask) = self.scenes.get(adapter_id as usize) {
            mask.fetch_or(1u16 << scene_id, Ordering::Release);
        }
    }

    pub fn take_scenes_dirty(&self, adapter_id: u8) -> u16 {
        let withheld = self.withheld.scenes(adapter_id);
        self.scenes
            .get(adapter_id as usize)
            .map_or(0, |mask| mask.fetch_and(withheld, Ordering::AcqRel) & !withheld)
    }

    pub fn mark_adapters_dirty(&self) {
        self.edits.note(SliceKey::Adapters);
        self.adapters.store(true, Ordering::Release);
    }

    global_dirty_flag!(
        mark_hcl_schedules_dirty,
        take_hcl_schedules_dirty,
        hcl_schedules,
        withheld::HCL_SCHEDULES
    );

    pub fn note_hcl_switch(&self) -> bool {
        self.edits.note(SliceKey::HclSchedules);
        let mut since = self.hcl_switches_since();
        let waiting = since.is_some();
        since.get_or_insert_with(Instant::now);
        waiting
    }

    pub fn hcl_switches_due(&self, interval: Duration) -> bool {
        self.hcl_switches_since().is_some_and(|since| since.elapsed() >= interval)
    }

    pub fn hcl_switches_waiting(&self) -> bool {
        self.hcl_switches_since().is_some()
    }

    pub fn take_hcl_switches_waiting(&self) -> bool {
        self.hcl_switches_since().take().is_some()
    }

    fn hcl_switches_since(&self) -> MutexGuard<'_, Option<Instant>> {
        self.hcl_switches_waiting_since.lock().unwrap_or_else(PoisonError::into_inner)
    }
    global_dirty_flag!(
        mark_dali_settings_dirty,
        take_dali_settings_dirty,
        dali_settings,
        withheld::DALI_SETTINGS
    );
    global_dirty_flag!(
        mark_redundancy_settings_dirty,
        take_redundancy_settings_dirty,
        redundancy_settings,
        withheld::REDUNDANCY_SETTINGS
    );
    global_dirty_flag!(
        mark_display_settings_dirty,
        take_display_settings_dirty,
        display_settings,
        withheld::DISPLAY_SETTINGS
    );
    global_dirty_flag!(
        mark_cluster_settings_dirty,
        take_cluster_settings_dirty,
        cluster_settings,
        withheld::CLUSTER_SETTINGS
    );
    global_dirty_flag!(
        mark_cluster_channel_parts_dirty,
        take_cluster_channel_parts_dirty,
        cluster_channel_parts,
        withheld::CLUSTER_CHANNEL_PARTS
    );
    global_dirty_flag!(
        mark_cluster_scene_parts_dirty,
        take_cluster_scene_parts_dirty,
        cluster_scene_parts,
        withheld::CLUSTER_SCENE_PARTS
    );
    global_dirty_flag!(
        mark_cluster_channel_copies_dirty,
        take_cluster_channel_copies_dirty,
        cluster_channel_copies,
        withheld::CLUSTER_CHANNEL_COPIES
    );
    global_dirty_flag!(
        mark_cluster_scene_copies_dirty,
        take_cluster_scene_copies_dirty,
        cluster_scene_copies,
        withheld::CLUSTER_SCENE_COPIES
    );
    global_dirty_flag!(
        mark_cluster_placement_dirty,
        take_cluster_placement_dirty,
        cluster_placement,
        withheld::CLUSTER_PLACEMENT
    );
    global_dirty_flag!(mark_ha_delivered_dirty, take_ha_delivered_dirty, ha_delivered, withheld::HA_DELIVERED);
    global_dirty_flag!(mark_buttons_dirty, take_buttons_dirty, buttons, withheld::BUTTONS);
    global_dirty_flag!(mark_key_actions_dirty, take_key_actions_dirty, key_actions, withheld::KEY_ACTIONS);
    global_dirty_flag!(mark_policies_dirty, take_policies_dirty, policies, withheld::POLICIES);
    global_dirty_flag!(
        mark_poller_settings_dirty,
        take_poller_settings_dirty,
        poller_settings,
        withheld::POLLER_SETTINGS
    );
    global_dirty_flag!(
        mark_home_assistant_settings_dirty,
        take_home_assistant_settings_dirty,
        home_assistant_settings,
        withheld::HOME_ASSISTANT_SETTINGS
    );
    global_dirty_flag!(
        mark_input_devices_dirty,
        take_input_devices_dirty,
        input_devices,
        withheld::INPUT_DEVICES
    );

    pub fn mark_groups_dirty(&self, adapter_id: u8) {
        self.edits.note(SliceKey::Groups { adapter_id });
        self.groups.fetch_or(1u32 << adapter_id, Ordering::Release);
    }

    pub fn mark_physical_device_dirty(&self, adapter_id: u8, short_address: u8) {
        let Some(mask) = self.physical_device_banks.get(adapter_id as usize) else {
            return;
        };
        let bank = short_address / dali2rust_platform::slice_store::SliceKey::DEVICES_PER_BANK;
        if bank < dali2rust_platform::slice_store::SliceKey::PHYSICAL_DEVICE_BANKS {
            self.edits.note(SliceKey::PhysicalDeviceBank { adapter_id, bank });
            mask.fetch_or(1u16 << bank, Ordering::Release);
        }
    }

    #[cfg(test)]
    pub fn mark_all_physical_devices_dirty(&self, adapter_id: u8) {
        self.mark_physical_device_banks_dirty(adapter_id, u16::MAX);
    }

    pub fn mark_physical_device_banks_dirty(&self, adapter_id: u8, banks: u16) {
        (0..SliceKey::PHYSICAL_DEVICE_BANKS)
            .filter(|bank| banks & (1 << bank) != 0)
            .for_each(|bank| self.edits.note(SliceKey::PhysicalDeviceBank { adapter_id, bank }));
        if let Some(mask) = self.physical_device_banks.get(adapter_id as usize) {
            mask.fetch_or(banks, Ordering::Release);
        }
    }

    pub fn mark_virtual_lamps_dirty(&self, adapter_id: u8) {
        self.edits.note(SliceKey::VirtualLamps { adapter_id });
        self.virtual_lamps
            .fetch_or(1u32 << adapter_id, Ordering::Release);
    }

    #[cfg(test)]
    pub fn take_physical_devices_dirty_for(&self, adapter_id: u8) -> bool {
        self.take_physical_device_banks_dirty(adapter_id) != 0
    }

    pub fn take_physical_device_banks_dirty(&self, adapter_id: u8) -> u16 {
        let withheld = self.withheld_physical_device_banks(adapter_id);
        self.physical_device_banks
            .get(adapter_id as usize)
            .map(|mask| mask.fetch_and(withheld, Ordering::AcqRel) & !withheld)
            .unwrap_or(0)
    }

    pub fn pending_physical_device_banks(&self, adapter_id: u8) -> u16 {
        self.physical_device_banks
            .get(adapter_id as usize)
            .map_or(0, |mask| mask.load(Ordering::Acquire))
    }

    pub fn withheld_physical_device_banks(&self, adapter_id: u8) -> u16 {
        self.withheld_physical_device_banks
            .get(adapter_id as usize)
            .map_or(0, |mask| mask.load(Ordering::Acquire))
    }

    pub(crate) fn held(&self) -> HeldSlices {
        let banks = self.withheld_physical_device_banks.each_ref();
        self.withheld.held(banks.map(|mask| mask.load(Ordering::Acquire)))
    }

    pub fn settle_physical_device_banks(&self, adapter_id: u8, settled: u16, waiting: u16) {
        if let Some(mask) = self.withheld_physical_device_banks.get(adapter_id as usize) {
            let withheld = (mask.load(Ordering::Acquire) & !settled) | waiting;
            mask.store(withheld, Ordering::Release);
        }
    }

    fn writable_banks(&self, adapter_id: u8) -> u16 {
        self.pending_physical_device_banks(adapter_id)
            & !self.withheld_physical_device_banks(adapter_id)
    }

    pub fn take_groups_dirty(&self) -> u32 {
        let withheld = self.withheld.groups();
        self.groups.fetch_and(withheld, Ordering::AcqRel) & !withheld
    }

    pub fn take_virtual_lamps_dirty(&self) -> u32 {
        let withheld = self.withheld.virtual_lamps();
        self.virtual_lamps.fetch_and(withheld, Ordering::AcqRel) & !withheld
    }
}

#[derive(Default)]
pub(crate) struct Inner {
    pub(crate) adapters: Vec<AdapterRow>,
    pub(crate) groups: HashMap<(u8, u8), GroupRecord>,
    pub(crate) group_matrix: HashMap<(u8, u8), GroupMembershipRowRecord>,
    pub(crate) scenes: HashMap<(u8, u8), SceneRecord>,
    pub(crate) scene_matrix: HashMap<(u8, u8, u8), SceneDesiredRowRecord>,
    pub(crate) scene_applied_echo: HashMap<(u8, u8, u8), DaliSceneTargetState>,
    pub(crate) physical_devices: HashMap<(u8, u8), PsramBox<PhysicalDeviceRecord>>,
    pub(crate) lamps: HashMap<(u8, u8), VlRecord>,
    pub(crate) memory_bank_stage: HashMap<u64, MemoryBankStaging>,
    pub(crate) hcl_schedules: HclScheduleMap,
    pub(crate) hcl_schedule_stage: super::hcl_schedules::HclScheduleStageMap,
    pub(crate) hcl_schedule_refused: super::hcl_schedules::HclScheduleRefusalMap,
    pub(crate) config_write_stage: HashMap<
        super::config_write_stage::ConfigWriteStageKey,
        super::config_write_stage::ConfigWriteStage,
    >,
    pub(crate) input_devices:
        HashMap<(u8, u8), super::input_devices::InputDeviceRecord>,
    pub(crate) buttons: super::buttons::Buttons,
    pub(crate) key_actions: super::key_actions::KeyActions,
    pub(crate) button_settings_stage: [Option<Box<super::buttons::ButtonSettingsStage>>; MAX_DIRTY_ADAPTERS],
    pub(crate) retracted_inputs: HashMap<(u8, u8), Vec<HaInputInstanceView>>,
    pub(crate) poller_settings: super::poller_settings::PollerSettingsRecord,
    pub(crate) dali_settings: super::dali_settings::DaliSettingsRecord,
    pub(crate) redundancy_settings: super::redundancy_settings::RedundancySettingsRecord,
    pub(crate) display_settings: super::display_settings::DisplaySettingsRecord,
    pub(crate) cluster_settings: super::cluster_settings::ClusterSettingsRecord,
    pub(crate) cluster_stage: Option<super::cluster_settings::ClusterStage>,
    pub(crate) cluster_lamps_stage: Option<super::cluster_channel_lamps::LampsStage>,
    pub(crate) cluster_records: super::cluster_records::ClusterRecords,
    pub(crate) cluster_parts: super::cluster_parts::ClusterParts,
    pub(crate) cluster_copies: super::cluster_copies::ClusterCopies,
    pub(crate) cluster_placement: super::cluster_placement::ClusterPlacement,
    pub(crate) ha_delivered: super::ha_delivered::HaDelivered,
    pub(crate) cluster_legacy_accept_single_lamps: bool,
    pub(crate) policies: super::policies::PoliciesRecord,
    pub(crate) home_assistant_settings:
        super::home_assistant_settings::HomeAssistantSettingsRecord,
    pub(crate) home_assistant_stage: Option<super::home_assistant_settings::HomeAssistantStage>,
    pub(crate) active_scene: HashMap<u8, u8>,
    pub(crate) group_commanded: std::collections::HashSet<(u8, u8)>,
    pub(crate) adapters_revision: u32,
    pub(crate) groups_metadata_revision: u32,
    pub(crate) group_matrix_revision: u32,
    pub(crate) scenes_metadata_revision: u32,
    pub(crate) scenes_matrix_desired_revision: u32,
    pub(crate) virtual_lamps_metadata_revision: u32,
    pub(crate) physical_devices_revision: u32,
    pub(crate) hcl_schedules_revision: u32,
    pub(crate) input_devices_revision: u32,
}

mod psram_capacity {
    pub(super) const BY_ADAPTER_AND_ID: usize = 256;
    pub(super) const SCENE_ROWS: usize = 1024;
    pub(super) const SMALL_ROWS: usize = 4096;
    pub(super) const SCHEDULES: usize = 32;
    pub(super) const STAGING: usize = 512;
}

// IEC 62386-102 §11.5.12
fn declares_no_colour(record: &PhysicalDeviceRecord) -> bool {
    !device_type_fits_declared(record.supported_device_types, DeviceType::Dt8Color)
}

impl Inner {
    pub(crate) fn preallocated() -> Self {
        Self {
            groups: HashMap::with_capacity(psram_capacity::BY_ADAPTER_AND_ID),
            group_matrix: HashMap::with_capacity(psram_capacity::SMALL_ROWS),
            scenes: HashMap::with_capacity(psram_capacity::BY_ADAPTER_AND_ID),
            scene_matrix: HashMap::with_capacity(psram_capacity::SCENE_ROWS),
            scene_applied_echo: HashMap::with_capacity(psram_capacity::SCENE_ROWS),
            physical_devices: HashMap::with_capacity(psram_capacity::SMALL_ROWS),
            lamps: HashMap::with_capacity(psram_capacity::BY_ADAPTER_AND_ID),
            memory_bank_stage: HashMap::with_capacity(psram_capacity::STAGING),
            hcl_schedules: HashMap::with_capacity(psram_capacity::SCHEDULES),
            hcl_schedule_stage: HashMap::with_capacity(psram_capacity::SCHEDULES),
            hcl_schedule_refused: HashMap::with_capacity(psram_capacity::SCHEDULES),
            input_devices: HashMap::with_capacity(psram_capacity::SMALL_ROWS),
            cluster_records: super::cluster_records::ClusterRecords::preallocated(),
            cluster_parts: super::cluster_parts::ClusterParts::preallocated(),
            cluster_copies: super::cluster_copies::ClusterCopies::preallocated(),
            config_write_stage: HashMap::with_capacity(
                super::config_write_stage::MAX_CONFIG_WRITE_STAGES,
            ),
            ..Default::default()
        }
    }

    pub(crate) fn adapter_exists(&self, adapter_id: u8) -> bool {
        self.adapters.get(adapter_id as usize).is_some()
    }

    pub(crate) fn vl_capability_view(
        &self,
        adapter_id: u8,
        virtual_lamp_id: u8,
    ) -> dali2rust_domain::registry::VirtualLampCapabilityView {
        let binding_short = self
            .lamps
            .get(&(adapter_id, virtual_lamp_id))
            .and_then(|lamp| lamp.binding_short);
        let device = binding_short.and_then(|short| self.physical_devices.get(&(adapter_id, short)));
        let capabilities = device.map_or_else(super::conversions::unbound_capabilities_view, |boxed| {
            let rec = boxed.as_ref();
            super::views::effective_capabilities_view(rec, rec.effective_color_mode())
        });
        dali2rust_domain::registry::VirtualLampCapabilityView {
            virtual_lamp_id,
            binding_short,
            capabilities,
            colourless: !capabilities.any_colour() && device.is_some_and(|boxed| declares_no_colour(boxed.as_ref())),
        }
    }

    pub(crate) fn vl_capabilities(
        &self,
        adapter_id: u8,
        virtual_lamp_id: u8,
    ) -> dali2rust_domain::registry::CapabilityFlagsView {
        self.vl_capability_view(adapter_id, virtual_lamp_id)
            .capabilities
    }
}

pub struct RegistryStore {
    pub(crate) inner: RwLock<Inner>,
    pub(crate) dirty: DirtyFlags,
    pub(crate) persist_counters: PersistenceCounters,
    pub(crate) flush_buf: std::sync::Mutex<Vec<u8>>,
    pub(crate) import_stage: super::import_stage::ImportStage,
    pub(crate) refused_copies: super::import_stage::RefusedCopies,
    pub(crate) own_writes: super::own_writes::OwnWrites,
    pub(crate) announcements: super::replaced_slices::PendingAnnouncements,
    pub(crate) bus_unit_sink: std::sync::OnceLock<std::sync::Arc<AnswerInputs>>,
    pub(crate) wall_clock: std::sync::OnceLock<std::sync::Arc<dyn WallClock>>,
}

impl RegistryStore {
    pub fn persistence_counters(&self) -> &PersistenceCounters {
        &self.persist_counters
    }

    pub fn display_sample_parts(&self, adapter_id: u8) -> DisplaySampleParts {
        let g = self.read_inner();
        DisplaySampleParts {
            counts: count_for_display(&g, adapter_id),
            poller_enabled: g.poller_settings.enabled,
            poller_interval_ms: g.poller_settings.interval_ms,
            adapter_enabled: g
                .adapters
                .get(adapter_id as usize)
                .is_some_and(|r| r.enabled),
            redundancy_enabled: g.redundancy_settings.enabled,
            controller_active: g.dali_settings.application_active,
            controller_quiescent: g.dali_settings.quiescent_remaining_ms(Instant::now()).is_some(),
            controller_identifying: g.dali_settings.identify_remaining_ms(Instant::now()).is_some(),
            display: g.display_settings.0,
        }
    }

    pub fn display_counts(&self, adapter_id: u8) -> DisplayCounts {
        count_for_display(&self.read_inner(), adapter_id)
    }
}

fn count_for_display(g: &Inner, adapter_id: u8) -> DisplayCounts {
    {
        let mut counts = DisplayCounts::default();
        for ((aid, _), rec) in g.physical_devices.iter() {
            if *aid != adapter_id {
                continue;
            }
            counts.gear_known = counts.gear_known.saturating_add(1);
            if rec.runtime.reports_absence() {
                counts.gear_unreachable = counts.gear_unreachable.saturating_add(1);
            }
            if rec
                .runtime
                .status_flags
                .as_ref()
                .is_some_and(|f| f.lamp_failure || f.gear_failure)
            {
                counts.gear_faulted = counts.gear_faulted.saturating_add(1);
            }
        }
        for ((aid, _), rec) in g.input_devices.iter() {
            if *aid != adapter_id {
                continue;
            }
            counts.input_known = counts.input_known.saturating_add(1);
            if rec.present {
                counts.input_present = counts.input_present.saturating_add(1);
            }
        }
        counts
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DisplaySampleParts {
    pub counts: DisplayCounts,
    pub poller_enabled: bool,
    pub poller_interval_ms: u32,
    pub adapter_enabled: bool,
    pub redundancy_enabled: bool,
    pub controller_active: bool,
    pub controller_quiescent: bool,
    pub controller_identifying: bool,
    pub display: dali2rust_domain::registry::DisplaySettingsView,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DisplayCounts {
    pub gear_known: u8,
    pub gear_unreachable: u8,
    pub gear_faulted: u8,
    pub input_known: u8,
    pub input_present: u8,
}

pub struct PersistenceCounters {
    pub flush_success_total: std::sync::atomic::AtomicU32,
    pub flush_error_total: std::sync::atomic::AtomicU32,
    pub no_space_total: std::sync::atomic::AtomicU32,
    pub hydrate_loaded_total: std::sync::atomic::AtomicU32,
    pub hydrate_default_total: std::sync::atomic::AtomicU32,
    pub hydrate_error_total: std::sync::atomic::AtomicU32,
    pub unread_slices: std::sync::atomic::AtomicU32,
}

impl PersistenceCounters {
    pub fn new() -> Self {
        Self {
            flush_success_total: std::sync::atomic::AtomicU32::new(0),
            flush_error_total: std::sync::atomic::AtomicU32::new(0),
            no_space_total: std::sync::atomic::AtomicU32::new(0),
            hydrate_loaded_total: std::sync::atomic::AtomicU32::new(0),
            hydrate_default_total: std::sync::atomic::AtomicU32::new(0),
            hydrate_error_total: std::sync::atomic::AtomicU32::new(0),
            unread_slices: std::sync::atomic::AtomicU32::new(0),
        }
    }
}

impl Default for PersistenceCounters {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistryStore {
    pub fn new() -> Self {
        Self::with_adapter_count(1)
    }

    pub fn with_adapter_count(adapter_count: u8) -> Self {
        let n = adapter_count.max(1) as usize;
        let mut adapters = Vec::with_capacity(n);
        for i in 0..n {
            let name = if i == 0 {
                fixed_text_64("Main DALI")
            } else if i == 1 {
                fixed_text_64("Aux DALI")
            } else {
                fixed_text_64(&format!("Adapter {i}"))
            };
            adapters.push(AdapterRow {
                name,
                enabled: true,
            });
        }
        Self {
            inner: RwLock::new(Inner {
                adapters,
                ..Inner::preallocated()
            }),
            dirty: DirtyFlags::new(),
            persist_counters: PersistenceCounters::new(),
            flush_buf: std::sync::Mutex::new(Vec::with_capacity(
                super::persistence_stream::FLUSH_CHUNK_BYTES,
            )),
            import_stage: super::import_stage::ImportStage::default(),
            refused_copies: super::import_stage::RefusedCopies::default(),
            own_writes: super::own_writes::OwnWrites::default(),
            announcements: super::replaced_slices::PendingAnnouncements::default(),
            bus_unit_sink: std::sync::OnceLock::new(),
            wall_clock: std::sync::OnceLock::new(),
        }
    }

    pub(crate) fn read_inner(&self) -> std::sync::RwLockReadGuard<'_, Inner> {
        self.inner.read().unwrap_or_else(|e| {
            log::error!("registry lock poisoned by a previous panic; recovering");
            self.inner.clear_poison();
            e.into_inner()
        })
    }

    pub(crate) fn write_inner(&self) -> std::sync::RwLockWriteGuard<'_, Inner> {
        self.inner.write().unwrap_or_else(|e| {
            log::error!("registry lock poisoned by a previous panic; recovering");
            self.inner.clear_poison();
            e.into_inner()
        })
    }

    pub fn adapters_revision(&self) -> u32 {
        self.read_inner().adapters_revision
    }

    pub fn groups_metadata_revision(&self) -> u32 {
        self.read_inner()
            .groups_metadata_revision
    }

    pub fn scenes_metadata_revision(&self) -> u32 {
        self.read_inner()
            .scenes_metadata_revision
    }

    pub fn scenes_matrix_desired_revision(&self) -> u32 {
        self.read_inner()
            .scenes_matrix_desired_revision
    }

    pub fn group_matrix_revision(&self) -> u32 {
        self.read_inner().group_matrix_revision
    }

    pub fn virtual_lamps_metadata_revision(&self) -> u32 {
        self.read_inner()
            .virtual_lamps_metadata_revision
    }

    pub fn physical_devices_revision(&self) -> u32 {
        self.read_inner()
            .physical_devices_revision
    }
}

impl Default for RegistryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistryReadPort for RegistryStore {
    fn application_controller_active(&self) -> bool {
        self.read_inner().dali_settings.application_active
    }

    fn controller_quiescent(&self) -> bool {
        self.quiescent_remaining_at(Instant::now()).is_some()
    }

    fn virtual_lamp_snapshot(
        &self,
        adapter_id: u8,
        virtual_lamp_id: u8,
    ) -> dali2rust_domain::registry::VirtualLampSnapshot {
        self.internal_virtual_lamp_snapshot(adapter_id, virtual_lamp_id)
    }

    fn virtual_lamp_binding_short(&self, adapter_id: u8, virtual_lamp_id: u8) -> Option<u8> {
        self.internal_virtual_lamp_binding_short(adapter_id, virtual_lamp_id)
    }

    fn adapter_snapshot(&self, adapter_id: u8) -> dali2rust_domain::registry::AdapterSnapshot {
        self.internal_adapter_snapshot(adapter_id)
    }

    fn known_physical_short_addresses(&self, adapter_id: u8) -> Vec<u8> {
        self.internal_known_physical_short_addresses(adapter_id)
    }

    fn first_free_short_address(&self, adapter_id: u8) -> Option<u8> {
        let g = self.read_inner();
        g.adapters.get(adapter_id as usize)?;

        let mut used = [false; MAX_SHORT_ADDRESSES];
        for (aid, sa) in g.physical_devices.keys() {
            if *aid == adapter_id && (*sa as usize) < MAX_SHORT_ADDRESSES {
                used[*sa as usize] = true;
            }
        }

        used.iter().position(|taken| !*taken).map(|idx| idx as u8)
    }

    fn physical_dt8_gear_features(&self, adapter_id: u8, short_address: u8) -> Option<u8> {
        self.read_inner()
            .physical_devices
            .get(&(adapter_id, short_address))?
            .attributes
            .dt8_color
            .gear_features
            .as_ref()
            .map(|observed| observed.value)
    }

    fn physical_dt8_auto_activation_repair_allowed(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> bool {
        self.dt8_permission_allowed(
            adapter_id,
            short_address,
            |s| s.dt8_auto_activation_repair,
            |rec| rec.dt8_auto_activation_repair,
        )
    }

    fn apply_on_discovery_armed(&self, _adapter_id: u8) -> bool {
        let view = <Self as dali2rust_domain::registry::PoliciesReadPort>::policies_view(self);
        view.apply_on_discovery && view.manages_anything()
    }

    fn physical_dt8_rgbwaf_control_assert_allowed(&self, adapter_id: u8, short_address: u8) -> bool {
        self.dt8_permission_allowed(
            adapter_id,
            short_address,
            |s| s.dt8_rgbwaf_control_assert,
            |rec| rec.dt8_rgbwaf_control_assert,
        )
    }

    fn button_settings(&self, adapter_id: u8, short_address: u8) -> Option<ButtonSettingsCopy> {
        self.input_device_button_settings(adapter_id, short_address)
    }

    fn known_button(&self, adapter_id: u8, short_address: u8) -> Option<KnownButton> {
        let button = self.input_device_button(adapter_id, short_address)?;
        Some(KnownButton { serial: button.identity.serial, port_mode: button.port_mode })
    }

    fn button_replacing(&self, adapter_id: u8, short_address: u8, new_short_address: u8) -> Option<ButtonSerial> {
        self.newcomer_replacing((adapter_id, short_address), (adapter_id, new_short_address))
    }

    fn listening_keys(&self, adapter_id: u8, short_address: u8) -> Vec<ListeningKey> {
        self.keys_that_listen((adapter_id, short_address))
    }

    fn events_are_set_up(&self, adapter_id: u8, short_address: u8, instances: u8) -> bool {
        let inner = self.read_inner();
        inner.input_devices.get(&(adapter_id, short_address)).is_some_and(|device| device.reports_events_of(instances))
    }

    fn indicators_are_read(&self, adapter_id: u8, short_address: u8, fitted: bool) -> bool {
        let inner = self.read_inner();
        inner.input_devices.get(&(adapter_id, short_address)).is_none_or(|device| device.shows_indicators(fitted))
    }

    fn known_input_short_addresses(&self, adapter_id: u8) -> u64 {
        let inner = self.read_inner();
        let shorts = inner.input_devices.keys().filter(|key| key.0 == adapter_id).map(|key| key.1);
        shorts.fold(0, |mask, short| mask | 1u64.checked_shl(u32::from(short)).unwrap_or(0))
    }

    fn application_controller_on(&self, adapter_id: u8, short_address: u8) -> Option<bool> {
        let inner = self.read_inner();
        let status = inner.input_devices.get(&(adapter_id, short_address))?.device_status?;
        Some(status & STATUS_APPLICATION_ACTIVE != 0)
    }

    fn input_instance_copy(&self, from: (u8, u8), to_short: u8, instance_number: u8) -> Option<InputInstanceCopy> {
        let inner = self.read_inner();
        let held = inner.input_devices.get(&from)?.instances.iter().find(|held| held.instance_number == instance_number)?;
        Some(super::buttons::copy_for(held, from.0, to_short))
    }

    fn physical_device_identity(&self, adapter_id: u8, short_address: u8) -> IdentityRead {
        let g = self.read_inner();
        g.physical_devices.get(&(adapter_id, short_address)).map_or(IdentityRead::Unread, |rec| registered_identity(rec))
    }
}

impl RegistryStore {
    fn dt8_permission_allowed(
        &self,
        adapter_id: u8,
        short_address: u8,
        global: impl FnOnce(&super::dali_settings::DaliSettingsRecord) -> bool,
        per_device: impl FnOnce(&super::physical_devices::PhysicalDeviceRecord) -> Option<bool>,
    ) -> bool {
        let g = self.read_inner();
        if !global(&g.dali_settings) {
            return false;
        }
        g.physical_devices
            .get(&(adapter_id, short_address))
            .and_then(|rec| per_device(rec))
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn read_inner_recovers_and_clears_poison() {
        let store = Arc::new(RegistryStore::new());
        let bumped = {
            let mut g = store.write_inner();
            g.adapters_revision += 1;
            g.adapters_revision
        };

        let poisoner = Arc::clone(&store);
        let handle = std::thread::spawn(move || {
            let _g = poisoner.inner.write().expect("registry lock");
            panic!("poison the registry lock");
        });
        assert!(handle.join().is_err(), "writer thread must panic");
        assert!(store.inner.read().is_err(), "lock must be poisoned");

        assert_eq!(store.read_inner().adapters_revision, bumped);
        assert!(store.inner.read().is_ok(), "clear_poison must heal the lock");
    }
}

