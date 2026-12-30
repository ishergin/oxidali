use std::sync::atomic::{AtomicU32, Ordering};

use dali2rust_platform::slice_store::SliceKey;

use super::store::MAX_DIRTY_ADAPTERS;

pub(crate) const ADAPTERS: u32 = 1 << 0;
pub(crate) const HCL_SCHEDULES: u32 = 1 << 1;
pub(crate) const POLLER_SETTINGS: u32 = 1 << 2;
pub(crate) const DALI_SETTINGS: u32 = 1 << 3;
pub(crate) const REDUNDANCY_SETTINGS: u32 = 1 << 4;
pub(crate) const POLICIES: u32 = 1 << 5;
pub(crate) const HOME_ASSISTANT_SETTINGS: u32 = 1 << 6;
pub(crate) const DISPLAY_SETTINGS: u32 = 1 << 7;
const FIRST_INPUT_DEVICE_BANK: u32 = 8;
const ALL_INPUT_DEVICE_BANKS: u8 = (1 << SliceKey::INPUT_DEVICE_BANKS) - 1;
pub(crate) const INPUT_DEVICES: u32 = (ALL_INPUT_DEVICE_BANKS as u32) << FIRST_INPUT_DEVICE_BANK;
pub(crate) const CLUSTER_SETTINGS: u32 = 1 << (FIRST_INPUT_DEVICE_BANK + SliceKey::INPUT_DEVICE_BANKS as u32);
pub(crate) const CLUSTER_CHANNEL_PARTS: u32 = CLUSTER_SETTINGS << 1;
pub(crate) const CLUSTER_SCENE_PARTS: u32 = CLUSTER_SETTINGS << 2;
pub(crate) const CLUSTER_CHANNEL_COPIES: u32 = CLUSTER_SETTINGS << 3;
pub(crate) const CLUSTER_SCENE_COPIES: u32 = CLUSTER_SETTINGS << 4;
pub(crate) const CLUSTER_PLACEMENT: u32 = CLUSTER_SETTINGS << 5;
pub(crate) const HA_DELIVERED: u32 = CLUSTER_SETTINGS << 6;
pub(crate) const BUTTONS: u32 = CLUSTER_SETTINGS << 7;
pub(crate) const KEY_ACTIONS: u32 = CLUSTER_SETTINGS << 8;
pub(crate) const EVERY_DEVICE_BANK: u16 = u16::MAX;
const CLUSTER_SETTINGS_AND_ITS_READERS: u32 =
    CLUSTER_SETTINGS | CLUSTER_PLACEMENT | CLUSTER_CHANNEL_COPIES | CLUSTER_SCENE_COPIES;

const GLOBALS: [(u32, SliceKey); 17] = [
    (ADAPTERS, SliceKey::Adapters),
    (HCL_SCHEDULES, SliceKey::HclSchedules),
    (POLLER_SETTINGS, SliceKey::PollerSettings),
    (DALI_SETTINGS, SliceKey::DaliSettings),
    (REDUNDANCY_SETTINGS, SliceKey::RedundancySettings),
    (POLICIES, SliceKey::Policies),
    (HOME_ASSISTANT_SETTINGS, SliceKey::HomeAssistantSettings),
    (DISPLAY_SETTINGS, SliceKey::DisplaySettings),
    (CLUSTER_SETTINGS, SliceKey::ClusterSettings),
    (CLUSTER_CHANNEL_PARTS, SliceKey::ClusterChannelParts),
    (CLUSTER_SCENE_PARTS, SliceKey::ClusterSceneParts),
    (CLUSTER_CHANNEL_COPIES, SliceKey::ClusterChannelCopies),
    (CLUSTER_SCENE_COPIES, SliceKey::ClusterSceneCopies),
    (CLUSTER_PLACEMENT, SliceKey::ClusterPlacement),
    (HA_DELIVERED, SliceKey::HaDelivered),
    (BUTTONS, SliceKey::Buttons),
    (KEY_ACTIONS, SliceKey::KeyActions),
];

pub(crate) fn global_key(mask: u32) -> SliceKey {
    let named = GLOBALS.iter().find(|(global, _)| *global == mask);
    named.map_or(SliceKey::InputDevices { bank: 0 }, |(_, key)| *key)
}

pub(crate) fn global_mask(key: SliceKey) -> Option<u32> {
    match place(key)? {
        (Word::Global, mask) => Some(mask),
        _ => None,
    }
}

fn bit(index: u8) -> u32 {
    1u32.checked_shl(u32::from(index)).unwrap_or(0)
}

#[derive(Clone, Copy)]
enum Word {
    Global,
    Groups,
    VirtualLamps,
    Scenes(u8),
}

fn place(key: SliceKey) -> Option<(Word, u32)> {
    let global = |mask| Some((Word::Global, mask));
    match key {
        SliceKey::Groups { adapter_id } => Some((Word::Groups, bit(adapter_id))),
        SliceKey::VirtualLamps { adapter_id } => Some((Word::VirtualLamps, bit(adapter_id))),
        SliceKey::Scene { adapter_id, scene_id } => Some((Word::Scenes(adapter_id), bit(scene_id))),
        SliceKey::InputDevices { bank } => {
            global(bit(bank).checked_shl(FIRST_INPUT_DEVICE_BANK).unwrap_or(0))
        }
        SliceKey::Adapters => global(ADAPTERS),
        SliceKey::HclSchedules => global(HCL_SCHEDULES),
        SliceKey::PollerSettings => global(POLLER_SETTINGS),
        SliceKey::DaliSettings => global(DALI_SETTINGS),
        SliceKey::RedundancySettings => global(REDUNDANCY_SETTINGS),
        SliceKey::Policies => global(POLICIES),
        SliceKey::HomeAssistantSettings => global(HOME_ASSISTANT_SETTINGS),
        SliceKey::DisplaySettings => global(DISPLAY_SETTINGS),
        SliceKey::ClusterSettings => global(CLUSTER_SETTINGS),
        SliceKey::ClusterChannelParts => global(CLUSTER_CHANNEL_PARTS),
        SliceKey::ClusterSceneParts => global(CLUSTER_SCENE_PARTS),
        SliceKey::ClusterChannelCopies => global(CLUSTER_CHANNEL_COPIES),
        SliceKey::ClusterSceneCopies => global(CLUSTER_SCENE_COPIES),
        SliceKey::ClusterPlacement => global(CLUSTER_PLACEMENT),
        SliceKey::HaDelivered => global(HA_DELIVERED),
        SliceKey::Buttons => global(BUTTONS),
        SliceKey::KeyActions => global(KEY_ACTIONS),
        SliceKey::PhysicalDevices { .. }
        | SliceKey::PhysicalDeviceBank { .. }
        | SliceKey::ControllerSettings
        | SliceKey::PairEdits
        | SliceKey::Rooms
        | SliceKey::Rules { .. } => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeldSlices {
    global: u32,
    groups: u32,
    virtual_lamps: u32,
    scenes: [u32; MAX_DIRTY_ADAPTERS],
    device_banks: [u16; MAX_DIRTY_ADAPTERS],
}

impl HeldSlices {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn reads(&self, key: SliceKey) -> bool {
        match key {
            SliceKey::InputDevices { .. } => self.global & INPUT_DEVICES != 0,
            SliceKey::PhysicalDevices { adapter_id } => self.device_banks(adapter_id) != 0,
            SliceKey::PhysicalDeviceBank { adapter_id, bank } => {
                let bank = 1u16.checked_shl(u32::from(bank)).unwrap_or(0);
                self.device_banks(adapter_id) & bank != 0
            }
            other => place(other).is_some_and(|(word, mask)| self.word(word) & mask != 0),
        }
    }

    pub(crate) fn holds(&self, key: SliceKey) -> bool {
        match key {
            SliceKey::InputDevices { .. } => {
                place(key).is_some_and(|(word, mask)| self.word(word) & mask != 0)
            }
            other => self.reads(other),
        }
    }

    pub(crate) fn device_banks(&self, adapter_id: u8) -> u16 {
        self.device_banks.get(usize::from(adapter_id)).copied().unwrap_or(0)
    }

    pub(crate) fn read_after_writing(written: &[SliceKey]) -> Self {
        let mut reading = Self::default();
        for key in written {
            reading.add(*key);
        }
        reading
    }

    pub(crate) fn with(self, other: Self) -> Self {
        let mut both = self;
        both.global |= other.global;
        both.groups |= other.groups;
        both.virtual_lamps |= other.virtual_lamps;
        for (mine, theirs) in both.scenes.iter_mut().zip(other.scenes) {
            *mine |= theirs;
        }
        for (mine, theirs) in both.device_banks.iter_mut().zip(other.device_banks) {
            *mine |= theirs;
        }
        both
    }

    fn add(&mut self, key: SliceKey) {
        match key {
            SliceKey::PhysicalDevices { adapter_id } => self.add_device_banks(adapter_id, EVERY_DEVICE_BANK),
            SliceKey::PhysicalDeviceBank { adapter_id, bank } => {
                self.add_device_banks(adapter_id, 1u16.checked_shl(u32::from(bank)).unwrap_or(0));
            }
            SliceKey::InputDevices { .. } => self.global |= INPUT_DEVICES,
            SliceKey::ClusterSettings | SliceKey::ClusterPlacement => self.global |= CLUSTER_SETTINGS_AND_ITS_READERS,
            SliceKey::ClusterChannelParts => self.global |= CLUSTER_CHANNEL_PARTS | CLUSTER_CHANNEL_COPIES,
            SliceKey::ClusterSceneParts => self.global |= CLUSTER_SCENE_PARTS | CLUSTER_SCENE_COPIES,
            other => {
                if let Some((word, mask)) = place(other) {
                    self.word_mut(word).into_iter().for_each(|bits| *bits |= mask);
                }
            }
        }
    }

    fn add_device_banks(&mut self, adapter_id: u8, banks: u16) {
        if let Some(held) = self.device_banks.get_mut(usize::from(adapter_id)) {
            *held |= banks;
        }
        self.add(SliceKey::VirtualLamps { adapter_id });
    }

    fn word_mut(&mut self, word: Word) -> Option<&mut u32> {
        match word {
            Word::Global => Some(&mut self.global),
            Word::Groups => Some(&mut self.groups),
            Word::VirtualLamps => Some(&mut self.virtual_lamps),
            Word::Scenes(adapter_id) => self.scenes.get_mut(usize::from(adapter_id)),
        }
    }

    pub(crate) fn keys(self, adapter_count: u8) -> impl Iterator<Item = SliceKey> {
        SliceKey::every(adapter_count).filter(move |key| self.reads(*key))
    }

    fn word(&self, word: Word) -> u32 {
        match word {
            Word::Global => self.global,
            Word::Groups => self.groups,
            Word::VirtualLamps => self.virtual_lamps,
            Word::Scenes(adapter_id) => {
                self.scenes.get(usize::from(adapter_id)).copied().unwrap_or(0)
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct WithheldSlices {
    global: AtomicU32,
    groups: AtomicU32,
    virtual_lamps: AtomicU32,
    scenes: [AtomicU32; MAX_DIRTY_ADAPTERS],
}

impl WithheldSlices {
    pub(crate) fn settle(&self, key: SliceKey, unread: bool) {
        let Some((cell, mask)) = self.cell(key) else {
            return;
        };
        if unread {
            cell.fetch_or(mask, Ordering::AcqRel);
        } else {
            cell.fetch_and(!mask, Ordering::AcqRel);
        }
    }

    fn cell(&self, key: SliceKey) -> Option<(&AtomicU32, u32)> {
        let (word, mask) = place(key)?;
        let cell = match word {
            Word::Global => &self.global,
            Word::Groups => &self.groups,
            Word::VirtualLamps => &self.virtual_lamps,
            Word::Scenes(adapter_id) => self.scenes.get(usize::from(adapter_id))?,
        };
        Some((cell, mask))
    }

    pub(crate) fn held(&self, device_banks: [u16; MAX_DIRTY_ADAPTERS]) -> HeldSlices {
        let load = |cell: &AtomicU32| cell.load(Ordering::Acquire);
        HeldSlices {
            global: load(&self.global),
            groups: load(&self.groups),
            virtual_lamps: load(&self.virtual_lamps),
            scenes: self.scenes.each_ref().map(load),
            device_banks,
        }
    }

    pub(crate) fn global(&self, mask: u32) -> bool {
        self.global.load(Ordering::Acquire) & mask != 0
    }

    pub(crate) fn input_device_banks(&self) -> u8 {
        let banks = self.global.load(Ordering::Acquire) >> FIRST_INPUT_DEVICE_BANK;
        u8::try_from(banks & u32::from(ALL_INPUT_DEVICE_BANKS)).unwrap_or(ALL_INPUT_DEVICE_BANKS)
    }

    pub(crate) fn groups(&self) -> u32 {
        self.groups.load(Ordering::Acquire)
    }

    pub(crate) fn virtual_lamps(&self) -> u32 {
        self.virtual_lamps.load(Ordering::Acquire)
    }

    pub(crate) fn scenes(&self, adapter_id: u8) -> u16 {
        let cell = self.scenes.get(usize::from(adapter_id));
        let mask = cell.map_or(0, |mask| mask.load(Ordering::Acquire));
        u16::try_from(mask).unwrap_or(u16::MAX)
    }

    pub(crate) fn count(&self) -> u32 {
        let cells = [&self.global, &self.groups, &self.virtual_lamps];
        cells
            .into_iter()
            .chain(self.scenes.iter())
            .map(|cell| cell.load(Ordering::Acquire).count_ones())
            .sum()
    }

    pub(crate) fn global_keys(&self, pending: u32) -> impl Iterator<Item = SliceKey> + '_ {
        let withheld = self.global.load(Ordering::Acquire) & pending;
        GLOBALS.into_iter().filter(move |(mask, _)| withheld & mask != 0).map(|(_, key)| key)
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_platform::slice_store::SliceKey;

    use super::{HeldSlices, WithheldSlices, ADAPTERS, GLOBALS, MAX_DIRTY_ADAPTERS, POLICIES};
    use crate::runtime::registry::slice_table::{keys_where, labels, Owner, Shape, TABLE_ADAPTER_COUNT};

    #[test]
    fn every_single_registry_slice_has_a_withheld_bit() {
        assert_eq!(
            labels(GLOBALS.map(|(_, key)| key)),
            keys_where(TABLE_ADAPTER_COUNT, |facts| facts.owner == Owner::Registry && facts.shape == Shape::Single),
        );
    }

    #[test]
    fn a_slice_is_withheld_until_a_read_settles_it() {
        let withheld = WithheldSlices::default();
        withheld.settle(SliceKey::Policies, true);
        withheld.settle(SliceKey::Groups { adapter_id: 1 }, true);
        withheld.settle(SliceKey::Scene { adapter_id: 0, scene_id: 15 }, true);
        withheld.settle(SliceKey::InputDevices { bank: 2 }, true);
        withheld.settle(SliceKey::PhysicalDeviceBank { adapter_id: 0, bank: 0 }, true);
        assert!(withheld.global(POLICIES) && !withheld.global(ADAPTERS));
        assert_eq!(withheld.groups(), 0b10);
        assert_eq!(withheld.scenes(0), 1 << 15);
        assert_eq!(withheld.input_device_banks(), 0b100);
        assert_eq!(withheld.count(), 4);

        withheld.settle(SliceKey::Policies, false);
        withheld.settle(SliceKey::Groups { adapter_id: 1 }, false);
        assert!(!withheld.global(POLICIES));
        assert_eq!(withheld.groups(), 0);
        assert_eq!(withheld.count(), 2);
    }

    #[test]
    fn a_reload_after_writing_reads_what_it_wrote_and_the_slices_that_depend_on_it() {
        let reading = HeldSlices::read_after_writing(&[
            SliceKey::PollerSettings,
            SliceKey::InputDevices { bank: 1 },
            SliceKey::PhysicalDevices { adapter_id: 1 },
            SliceKey::PhysicalDeviceBank { adapter_id: 0, bank: 3 },
            SliceKey::Scene { adapter_id: 0, scene_id: 4 },
            SliceKey::Rules { bank: 0 },
        ]);
        let keys: Vec<SliceKey> = reading.keys(2).collect();
        assert!(keys.contains(&SliceKey::PollerSettings));
        assert!((0..SliceKey::INPUT_DEVICE_BANKS).all(|bank| keys.contains(&SliceKey::InputDevices { bank })));
        assert_eq!(reading.device_banks(1), u16::MAX, "the whole-adapter slot reads every bank");
        assert_eq!(reading.device_banks(0), 1 << 3);
        assert!(keys.contains(&SliceKey::Scene { adapter_id: 0, scene_id: 4 }));
        assert!(!keys.contains(&SliceKey::Scene { adapter_id: 0, scene_id: 5 }));
        assert!(keys.contains(&SliceKey::VirtualLamps { adapter_id: 0 }), "a bank's devices decide its lamps' bindings");
        let settings = HeldSlices::read_after_writing(&[SliceKey::ClusterSettings]);
        assert!(settings.reads(SliceKey::ClusterPlacement), "the placement decides what the settings' old flag does");
        assert!(HeldSlices::read_after_writing(&[SliceKey::ClusterPlacement]).reads(SliceKey::ClusterSettings));
        let copies = [SliceKey::ClusterChannelCopies, SliceKey::ClusterSceneCopies];
        assert!(copies.iter().all(|copies| settings.reads(*copies)), "the node number prunes the copies");
        let channel_parts = HeldSlices::read_after_writing(&[SliceKey::ClusterChannelParts]);
        assert!(channel_parts.reads(SliceKey::ClusterChannelCopies), "the parts prune the copies");
        assert!(!channel_parts.reads(SliceKey::ClusterSceneCopies));
        let scene_parts = HeldSlices::read_after_writing(&[SliceKey::ClusterSceneParts]);
        assert!(scene_parts.reads(SliceKey::ClusterSceneCopies) && !scene_parts.reads(SliceKey::ClusterChannelCopies));
        assert!(keys.contains(&SliceKey::VirtualLamps { adapter_id: 1 }));
        assert!(!keys.contains(&SliceKey::Policies) && !keys.contains(&SliceKey::Groups { adapter_id: 0 }));
        assert!(!keys.iter().any(|key| matches!(key, SliceKey::Rules { .. })), "the rules runtime owns its banks");
    }

    #[test]
    fn a_reload_also_reads_the_slices_still_waiting_for_a_read() {
        let withheld = WithheldSlices::default();
        withheld.settle(SliceKey::Policies, true);
        let mut device_banks = [0; MAX_DIRTY_ADAPTERS];
        device_banks[0] = 1 << 2;
        let reading = HeldSlices::read_after_writing(&[SliceKey::PollerSettings]).with(withheld.held(device_banks));
        assert!(reading.reads(SliceKey::PollerSettings) && reading.reads(SliceKey::Policies));
        assert_eq!(reading.device_banks(0), 1 << 2);
        assert!(!reading.reads(SliceKey::HclSchedules));
    }
}
