use dali2rust_platform::slice_store::SliceKey;

use super::buttons::decode_buttons;
use super::import_stage::{CopyRefusal, StagedSlice};
use super::input_devices::PersistableInputDevicesSlice;
use super::key_actions::decode_key_actions;
use super::persistence_slices::{
    decode_versioned_slice, PersistablePhysicalDevicesSlice, PersistableVirtualLampsSlice, INPUT_DEVICES_SLICE_VERSION,
    PHYSICAL_DEVICES_SLICE_VERSION, VIRTUAL_LAMPS_SLICE_VERSION,
};
use super::physical_device_banks::{bank_bit, bank_key};
use super::store::{Inner, RegistryStore};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    Gear(u8, u8),
    Input(u8, u8),
}

impl Device {
    pub(crate) const fn input((adapter_id, short): (u8, u8)) -> Self {
        Self::Input(adapter_id, short)
    }
}

type Refusals = Vec<(SliceKey, CopyRefusal)>;

#[derive(Debug, Default)]
struct Mentions {
    holds: Vec<Device>,
    refers: Vec<Device>,
}

#[derive(Debug, Default)]
struct Held {
    devices: Vec<(Device, SliceKey)>,
    refers: Vec<(SliceKey, Vec<Device>)>,
}

impl Held {
    fn has(&self, device: Device) -> bool {
        self.devices.iter().any(|(held, _)| *held == device)
    }

    fn lacks_already(&self, key: SliceKey, device: Device) -> bool {
        let refers = |(referrer, devices): &(SliceKey, Vec<Device>)| *referrer == key && devices.contains(&device);
        !self.has(device) && self.refers.iter().any(refers)
    }
}

struct Arriving<'a> {
    held: &'a Held,
    staged: Vec<&'a (SliceKey, Mentions)>,
}

impl Arriving<'_> {
    fn stages(&self, key: SliceKey) -> bool {
        self.staged.iter().any(|(staged, _)| *staged == key)
    }

    fn known_after(&self, device: Device) -> bool {
        let stays = |(held, home): &(Device, SliceKey)| *held == device && !self.stages(*home);
        self.staged.iter().any(|(_, mentions)| mentions.holds.contains(&device)) || self.held.devices.iter().any(stays)
    }

    fn naming_an_unknown_device(&self) -> Vec<(SliceKey, Device)> {
        let unknown = |key, device| !self.known_after(device) && !self.held.lacks_already(key, device);
        let first = |(key, mentions): &&(SliceKey, Mentions)| {
            mentions.refers.iter().find(|device| unknown(*key, **device)).map(|device| (*key, *device))
        };
        self.staged.iter().filter_map(first).collect()
    }

    fn taking_a_device_in_use(&self) -> Vec<(SliceKey, SliceKey)> {
        let holds_up = |key: &SliceKey| *key != SliceKey::Buttons && !self.stages(*key);
        let staying: Vec<_> = self.held.refers.iter().filter(|(key, _)| holds_up(key)).collect();
        let user = |device| staying.iter().find(|(_, devices)| devices.contains(device)).map(|(key, _)| *key);
        let gone = self.held.devices.iter().filter(|(device, _)| !self.known_after(*device));
        gone.filter_map(|(device, home)| Some((*home, user(device)?))).collect()
    }
}

fn reason_of(refused: &Refusals, slice: SliceKey) -> Option<CopyRefusal> {
    refused.iter().find(|(family, _)| *family == slice.family()).map(|(_, why)| *why)
}

fn dangling(held: &Held, mentions: &[(SliceKey, Mentions)]) -> Refusals {
    let mut refused = Refusals::new();
    let home_of = |device: Device| mentions.iter().find(|(_, row)| row.holds.contains(&device)).map(|(key, _)| *key);
    loop {
        let staged = mentions.iter().filter(|(key, _)| reason_of(&refused, *key).is_none()).collect();
        let arriving = Arriving { held, staged };
        let unknown = arriving.naming_an_unknown_device().into_iter();
        let mut found: Refusals = unknown
            .map(|(key, device)| (key, home_of(device).and_then(|home| reason_of(&refused, home)).unwrap_or(CopyRefusal::DeviceUnknown)))
            .collect();
        if found.is_empty() {
            let in_use = arriving.taking_a_device_in_use().into_iter();
            found = in_use.map(|(key, user)| (key, reason_of(&refused, user).unwrap_or(CopyRefusal::DeviceInUse))).collect();
        }
        if found.is_empty() {
            return refused;
        }
        refused.extend(found.into_iter().map(|(key, why)| (key.family(), why)));
    }
}

fn mentions_of(slice: &StagedSlice) -> Mentions {
    let bytes = &slice.bytes;
    let mentions = match slice.key {
        SliceKey::PhysicalDeviceBank { .. } | SliceKey::PhysicalDevices { .. } => gear_in(bytes),
        SliceKey::InputDevices { .. } => inputs_in(bytes),
        SliceKey::VirtualLamps { .. } => gear_bound_in(bytes),
        SliceKey::KeyActions => decode_key_actions(bytes).ok().map(|slice| {
            let keys = slice.keys.iter().map(|row| &row.key).chain(slice.indicators.iter().map(|row| &row.key));
            refers(keys.map(|key| Device::Input(key.registry_adapter_id, key.short_address)))
        }),
        SliceKey::Buttons => decode_buttons(bytes).ok().map(|slice| {
            refers(slice.buttons.iter().map(|button| Device::Input(button.adapter_id, button.short_address)))
        }),
        _ => None,
    };
    mentions.unwrap_or_default()
}

fn refers(devices: impl Iterator<Item = Device>) -> Mentions {
    Mentions { refers: devices.collect(), ..Mentions::default() }
}

fn holds(devices: impl Iterator<Item = Device>) -> Mentions {
    Mentions { holds: devices.collect(), ..Mentions::default() }
}

fn gear_in(bytes: &[u8]) -> Option<Mentions> {
    let slice = decode_versioned_slice::<PersistablePhysicalDevicesSlice>(bytes, PHYSICAL_DEVICES_SLICE_VERSION).ok()?;
    Some(holds(slice.devices.iter().map(|device| Device::Gear(slice.adapter_id, device.short_address))))
}

fn inputs_in(bytes: &[u8]) -> Option<Mentions> {
    let slice = decode_versioned_slice::<PersistableInputDevicesSlice>(bytes, INPUT_DEVICES_SLICE_VERSION).ok()?;
    Some(holds(slice.devices.iter().map(|device| Device::Input(device.adapter_id, device.short_address))))
}

fn gear_bound_in(bytes: &[u8]) -> Option<Mentions> {
    let slice = decode_versioned_slice::<PersistableVirtualLampsSlice>(bytes, VIRTUAL_LAMPS_SLICE_VERSION).ok()?;
    let bound = slice.lamps.iter().filter_map(|lamp| lamp.binding_short);
    Some(refers(bound.map(|short| Device::Gear(slice.adapter_id, short))))
}

fn held_by(inner: &Inner) -> Held {
    let gear = inner.physical_devices.keys();
    let gear = gear.map(|(adapter_id, short)| (Device::Gear(*adapter_id, *short), bank_key(*adapter_id, *short)));
    let inputs = inner.input_devices.iter().map(|((adapter_id, short), device)| {
        (Device::Input(*adapter_id, *short), SliceKey::InputDevices { bank: device.bank })
    });
    let input = |(adapter_id, short): (u8, u8)| Device::Input(adapter_id, short);
    let mut refers = vec![
        (SliceKey::KeyActions, inner.key_actions.devices().map(input).collect()),
        (SliceKey::Buttons, inner.buttons.devices().map(input).collect()),
    ];
    for ((adapter_id, _), lamp) in &inner.lamps {
        let bound = lamp.binding_short.map(|short| Device::Gear(*adapter_id, short));
        refers.push((SliceKey::VirtualLamps { adapter_id: *adapter_id }, bound.into_iter().collect()));
    }
    Held { devices: gear.chain(inputs).collect(), refers }
}

pub(crate) fn devices_named_in(slice: &StagedSlice) -> Vec<Device> {
    let Mentions { holds, refers } = mentions_of(slice);
    holds.into_iter().chain(refers).collect()
}

impl RegistryStore {
    pub(crate) fn note_a_moved_record(&self, slice: SliceKey, device: Device) {
        if !self.refused_copies.bring(slice, device) {
            self.dirty.edits.add(slice);
        }
    }

    pub(crate) fn copies_that_would_dangle(&self, staged: &[StagedSlice]) -> Refusals {
        let mut mentions: Vec<(SliceKey, Mentions)> =
            staged.iter().map(|slice| (slice.key, mentions_of(slice))).collect();
        let held = held_by(&self.read_inner());
        for (_, mentions) in &mut mentions {
            mentions.refers.retain(|device| !self.may_hold_unread(*device));
        }
        dangling(&held, &mentions)
    }

    fn may_hold_unread(&self, device: Device) -> bool {
        match device {
            Device::Gear(adapter_id, short) => self.dirty.withheld_physical_device_banks(adapter_id) & bank_bit(short) != 0,
            Device::Input(..) => self.input_devices_held(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CopyRefusal::{DeviceInUse, DeviceUnknown};
    use super::*;

    const LAMPS: SliceKey = SliceKey::VirtualLamps { adapter_id: 0 };
    const KEYS: SliceKey = SliceKey::KeyActions;
    const GEAR: Device = Device::Gear(0, 20);
    const PANEL: Device = Device::Input(0, 5);

    fn bank_of(device: Device) -> SliceKey {
        match device {
            Device::Gear(adapter_id, short) => bank_key(adapter_id, short),
            Device::Input(..) => SliceKey::InputDevices { bank: 0 },
        }
    }

    fn held(devices: &[Device], refers: &[(SliceKey, Device)]) -> Held {
        Held {
            devices: devices.iter().map(|device| (*device, bank_of(*device))).collect(),
            refers: refers.iter().map(|(key, device)| (*key, vec![*device])).collect(),
        }
    }

    fn naming(key: SliceKey, device: Device) -> (SliceKey, Mentions) {
        (key, refers([device].into_iter()))
    }

    fn holding(key: SliceKey, devices: &[Device]) -> (SliceKey, Mentions) {
        (key, holds(devices.iter().copied()))
    }

    #[test]
    fn a_copy_naming_a_device_waits_until_the_device_is_known_or_comes_with_it() {
        for (key, device) in [(LAMPS, GEAR), (KEYS, PANEL), (SliceKey::Buttons, PANEL)] {
            let copy = || naming(key, device);
            assert_eq!(dangling(&Held::default(), &[copy()]), [(key, DeviceUnknown)]);
            assert_eq!(dangling(&held(&[device], &[]), &[copy()]), []);
            assert_eq!(dangling(&Held::default(), &[copy(), holding(bank_of(device), &[device])]), []);
        }
    }

    #[test]
    fn a_device_missing_already_does_not_hold_up_the_slice_that_names_it() {
        let missing_here_too = held(&[], &[(KEYS, PANEL)]);
        assert_eq!(dangling(&missing_here_too, &[naming(KEYS, PANEL)]), []);
        assert_eq!(dangling(&missing_here_too, &[naming(KEYS, Device::Input(0, 6))]), [(KEYS, DeviceUnknown)]);
        assert_eq!(dangling(&missing_here_too, &[naming(SliceKey::Buttons, PANEL)]), [(SliceKey::Buttons, DeviceUnknown)]);
    }

    #[test]
    fn a_copy_without_a_device_in_use_waits_until_nothing_here_names_it() {
        let bound = held(&[GEAR], &[(LAMPS, GEAR)]);
        let without = || holding(bank_of(GEAR), &[]);
        assert_eq!(dangling(&bound, &[without()]), [(bank_of(GEAR), DeviceInUse)]);
        assert_eq!(dangling(&bound, &[without(), holding(LAMPS, &[])]), [], "the lamps come unbound with it");
        assert_eq!(dangling(&held(&[GEAR], &[]), &[without()]), [], "nobody names it");
        assert_eq!(dangling(&bound, &[holding(bank_of(Device::Gear(0, 40)), &[])]), [], "another bank");
    }

    #[test]
    fn a_refused_lamp_slice_takes_with_it_the_bank_its_older_copy_still_needs() {
        let bound = held(&[GEAR], &[(LAMPS, GEAR)]);
        let copies = [naming(LAMPS, Device::Gear(0, 40)), holding(bank_of(GEAR), &[])];
        assert_eq!(dangling(&bound, &copies), [(LAMPS, DeviceUnknown), (bank_of(GEAR), DeviceUnknown)]);
    }

    #[test]
    fn a_lamp_bound_to_a_device_of_a_refused_bank_waits_for_what_the_bank_waits_for() {
        let bound = held(&[PANEL], &[(KEYS, PANEL)]);
        let found = Device::Input(0, 6);
        let copies = [holding(bank_of(PANEL), &[found]), naming(SliceKey::Buttons, found)];
        assert_eq!(dangling(&bound, &copies), [(bank_of(PANEL), DeviceInUse), (SliceKey::Buttons, DeviceInUse)]);
    }

    #[test]
    fn the_record_of_a_button_does_not_hold_up_its_removal() {
        let known = held(&[PANEL], &[(SliceKey::Buttons, PANEL)]);
        assert_eq!(dangling(&known, &[holding(bank_of(PANEL), &[])]), []);
    }

    #[test]
    fn a_lamp_moved_to_a_device_that_leaves_with_the_same_copy_is_refused() {
        let known = held(&[GEAR], &[]);
        let copies = [naming(LAMPS, GEAR), holding(bank_of(GEAR), &[])];
        assert_eq!(dangling(&known, &copies), [(LAMPS, DeviceUnknown)]);
        let both = [(LAMPS, DeviceUnknown), (bank_of(GEAR), DeviceUnknown)];
        assert_eq!(dangling(&held(&[GEAR], &[(LAMPS, GEAR)]), &copies), both, "bound here already");
    }

    #[test]
    fn a_bank_not_read_yet_may_hold_the_device() {
        let source = RegistryStore::with_adapter_count(1);
        source.seed_discovered_dt8(20, None);
        source.write_inner().lamps.entry((0, 1)).or_default().binding_short = Some(20);
        source.dirty.mark_virtual_lamps_dirty(0);
        let slices = dali2rust_bsp::slice_store_files::InMemorySliceStore::new();
        source.flush_dirty_slices(&slices);
        let copy = [StagedSlice { key: LAMPS, bytes: source.export_slice(&slices, LAMPS).expect("lamps") }];
        let target = RegistryStore::with_adapter_count(1);
        assert_eq!(target.copies_that_would_dangle(&copy), [(LAMPS, DeviceUnknown)]);
        target.dirty.settle_physical_device_banks(0, 0, bank_bit(40));
        assert_eq!(target.copies_that_would_dangle(&copy), [(LAMPS, DeviceUnknown)]);
        target.dirty.settle_physical_device_banks(0, 0, bank_bit(20));
        assert_eq!(target.copies_that_would_dangle(&copy), []);
    }

    #[test]
    fn a_list_of_input_devices_not_read_yet_may_hold_the_one_a_key_names() {
        let store = RegistryStore::with_adapter_count(1);
        assert!(!store.may_hold_unread(PANEL));
        store.dirty.withheld.settle(SliceKey::InputDevices { bank: 1 }, true);
        assert!(store.may_hold_unread(PANEL));
    }
}
