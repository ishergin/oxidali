use dali2rust_contracts::msg::{observation_supersedes, PowerState};
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::registry::MAX_SHORT_ADDRESSES;
use dali2rust_domain::rooms::{
    AdapterLamps, LampFade, LampFadesReadPort, LampSet, ReachedGear, RoomLamp, RoomLamps, RoomLampsReadPort, Sight, ToldAs, ToldLight,
};

use super::groups::{group_row, mask_has_group, membership, GROUP_COUNT};
use super::physical_devices::PhysicalDeviceRecord;
use super::scenes::scene_level_evidence;
use super::store::{Inner, RegistryStore};
use super::virtual_lamps::lamp_ids;

fn adapter_lamps(inner: &Inner, adapter_id: u8) -> AdapterLamps {
    let mut lamps = AdapterLamps::default();
    for id in lamp_ids(inner, adapter_id) {
        let bit = 1u64 << id;
        lamps.known |= bit;
        let wanted = group_row(inner, adapter_id, id).desired_groups_mask;
        join(&mut lamps.groups, wanted, bit);
        join(&mut lamps.in_effect, on_the_wire(inner, (adapter_id, id)).unwrap_or(wanted), bit);
    }
    lamps
}

fn join(groups: &mut [u64], mask: u16, lamp: u64) {
    for (group, members) in (0..GROUP_COUNT).zip(groups) {
        if mask_has_group(mask, group) {
            *members |= lamp;
        }
    }
}

fn on_the_wire(inner: &Inner, (adapter_id, id): (u8, u8)) -> Option<u16> {
    let short = inner.lamps.get(&(adapter_id, id))?.binding_short?;
    Some(inner.physical_devices.get(&(adapter_id, short)).map_or(0, |device| membership(device)))
}

fn lamps_by_short_address(inner: &Inner, adapter_id: u8) -> [Option<u8>; MAX_SHORT_ADDRESSES] {
    let mut lamps = [None; MAX_SHORT_ADDRESSES];
    for ((_, id), lamp) in inner.lamps.iter().filter(|((adapter, _), _)| *adapter == adapter_id) {
        if let Some(slot) = lamp.binding_short.and_then(|short| lamps.get_mut(usize::from(short))) {
            *slot = Some(*id);
        }
    }
    lamps
}

struct Addressed {
    adapter_id: u8,
    short_address: u8,
    virtual_lamp: Option<u8>,
    groups: u16,
    power: PowerState,
    level: Option<u8>,
    observed_at_mono_ms: Option<u32>,
}

impl Addressed {
    fn all_of(inner: &Inner, adapter_id: u8) -> Vec<Self> {
        let addressed = |(short_address, virtual_lamp): (u8, Option<u8>)| {
            let device = inner.physical_devices.get(&(adapter_id, short_address));
            let is_known = virtual_lamp.is_some() || device.is_some();
            is_known.then(|| Self {
                adapter_id,
                short_address,
                virtual_lamp,
                groups: device.map_or(0, |device| membership(device)),
                power: device.map_or(PowerState::Unknown, |device| device.runtime.power),
                level: device.and_then(|device| device.runtime_level),
                observed_at_mono_ms: device.and_then(|device| device.runtime.observed_at_mono_ms),
            })
        };
        (0..).zip(lamps_by_short_address(inner, adapter_id)).filter_map(addressed).collect()
    }

    fn answers_to(&self, address: DaliAddress) -> bool {
        match address {
            DaliAddress::Short(short_address) => self.short_address == short_address,
            DaliAddress::Group(group) => mask_has_group(self.groups, group),
            DaliAddress::Broadcast => true,
            DaliAddress::BroadcastUnaddressed => false,
        }
    }

    fn lit_by(&self, inner: &Inner, told: ToldAs) -> Option<bool> {
        match told {
            ToldAs::Lit => Some(true),
            ToldAs::Dark => Some(false),
            ToldAs::Moved => None,
            ToldAs::Scene(scene_id) => {
                let level = scene_level_evidence(inner, self.adapter_id, scene_id, self.virtual_lamp?).flatten();
                level.map(|level| PowerState::for_level(level) == PowerState::On)
            }
        }
    }

    fn is_lit(&self, inner: &Inner, just_told: &[ToldLight]) -> Option<bool> {
        let is_newer = |told: &ToldLight| observation_supersedes(Some(told.at_mono_ms), self.observed_at_mono_ms);
        let mut to_it = just_told.iter().rev().filter(|told| told.adapter_id == self.adapter_id && self.answers_to(told.address));
        let last_word = to_it.find_map(|told| self.lit_by(inner, told.told).map(|is_lit| (told, is_lit)));
        let of_the_registry = match self.power {
            PowerState::On => Some(true),
            PowerState::Off => Some(false),
            PowerState::Unknown => None,
        };
        last_word.filter(|(told, _)| is_newer(told)).map_or(of_the_registry, |(_, is_lit)| Some(is_lit))
    }
}

fn fade_ms(device: &PhysicalDeviceRecord) -> u32 {
    let known = &device.attributes;
    let own = known.common102.fade_time_ms.as_ref().map_or(0, |fade| fade.value);
    if own > 0 { own } else { known.extended.fade_time_ms.as_ref().map_or(0, |fade| fade.value) }
}

impl RegistryStore {
    pub fn room_sight(&self) -> Sight {
        let inner = self.read_inner();
        let mut sight = Sight::default();
        for ((adapter_id, id), lamp) in &inner.lamps {
            let Some(device) = lamp.binding_short.and_then(|short| inner.physical_devices.get(&(*adapter_id, short))) else { continue };
            let lamps = LampSet::one(RoomLamp { adapter_id: *adapter_id, id: *id });
            match device.runtime.power {
                PowerState::On => sight.lit = sight.lit.or(&lamps),
                PowerState::Unknown => sight.unknown = sight.unknown.or(&lamps),
                PowerState::Off => {}
            }
            if device.runtime.error.is_some() {
                sight.silent = sight.silent.or(&lamps);
            }
        }
        sight
    }

    pub fn gear_reached_by(&self, (adapter_id, address): (u8, DaliAddress), just_told: &[ToldLight]) -> Vec<ReachedGear> {
        let inner = self.read_inner();
        let gear = Addressed::all_of(&inner, adapter_id);
        let reached = gear.iter().filter(|gear| gear.answers_to(address));
        let of_the_room = |gear: &Addressed| ReachedGear {
            short_address: gear.short_address,
            virtual_lamp: gear.virtual_lamp,
            is_lit: gear.is_lit(&inner, just_told),
        };
        reached.map(of_the_room).collect()
    }

    pub fn is_left_at(&self, level: u8, (adapter_id, address): (u8, DaliAddress), just_told: &[ToldLight]) -> bool {
        let inner = self.read_inner();
        let gear = Addressed::all_of(&inner, adapter_id);
        let is_told = |gear: &Addressed| just_told.iter().any(|told| told.adapter_id == adapter_id && gear.answers_to(told.address));
        let mut reached = gear.iter().filter(|gear| gear.answers_to(address));
        reached.any(|gear| gear.power == PowerState::On && gear.level == Some(level) && !is_told(gear))
    }

    pub fn slowest_fade_ms(&self, lamps: &LampSet) -> u32 {
        let inner = self.read_inner();
        lamps.iter().filter_map(|lamp| device_of(&inner, lamp)).map(fade_ms).max().unwrap_or(0)
    }

    pub fn lit_levels(&self, lamps: &LampSet) -> Vec<(RoomLamp, u8)> {
        let inner = self.read_inner();
        let lit = |lamp: RoomLamp| device_of(&inner, lamp).filter(|device| device.runtime.power == PowerState::On);
        let level = |lamp: RoomLamp| lit(lamp)?.runtime_level.filter(|level| *level > 0).map(|level| (lamp, level));
        lamps.iter().filter_map(level).collect()
    }
}

impl RoomLampsReadPort for RegistryStore {
    fn room_lamps(&self) -> RoomLamps {
        let inner = self.read_inner();
        let adapters = (0..).zip(&inner.adapters).map(|(adapter_id, _)| adapter_lamps(&inner, adapter_id));
        RoomLamps { adapters: adapters.collect() }
    }
}

fn device_of(inner: &Inner, lamp: RoomLamp) -> Option<&PhysicalDeviceRecord> {
    let short = inner.lamps.get(&(lamp.adapter_id, lamp.id))?.binding_short?;
    inner.physical_devices.get(&(lamp.adapter_id, short)).map(|device| &**device)
}

fn lamp_fade(inner: &Inner, lamp: RoomLamp) -> LampFade {
    let short_address = inner.lamps.get(&(lamp.adapter_id, lamp.id)).and_then(|lamp| lamp.binding_short);
    let device = device_of(inner, lamp);
    let common = device.map(|device| device.attributes.common102).unwrap_or_default();
    let extended = device.and_then(|device| device.attributes.extended.fade_time_ms);
    LampFade {
        lamp,
        short_address,
        fade_time_ms: common.fade_time_ms.map(|held| held.value),
        extended_fade_time_ms: extended.map(|held| held.value),
        version: common.version.map(|held| held.value),
        fade_rate: common.fade_rate.map(|held| held.value),
    }
}

impl LampFadesReadPort for RegistryStore {
    fn lamp_fades(&self, lamps: &[RoomLamp]) -> Vec<LampFade> {
        let inner = self.read_inner();
        lamps.iter().map(|lamp| lamp_fade(&inner, *lamp)).collect()
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{Dt7SwitchingWrite, GroupMatrixDesiredRow, PowerState};
    use dali2rust_bsp::psram::PsramBox;
    use dali2rust_domain::dali::types::DaliAddress;
    use dali2rust_domain::registry::{AttributeSource, ObservedValue};
    use dali2rust_domain::rooms::{
        LampFade, LampFadesReadPort, LampSet, ReachedGear, RoomLamp, RoomLampsReadPort, RoomTarget, ToldAs, ToldLight,
    };

    use super::super::physical_devices::{write_groups_membership_read, PhysicalDeviceRecord};
    use super::RegistryStore;

    const GROUP: u8 = 3;
    const IN_THE_GROUP: u16 = 1 << GROUP;
    const TOLD_AT: u32 = 1_000;
    const SCENE: u8 = 1;
    const AT: u8 = 150;

    fn gear(store: &RegistryStore, at: (u8, u8), lamp: Option<u8>, groups: u16, power: PowerState) {
        let mut inner = store.write_inner();
        let device = inner.physical_devices.entry(at).or_insert_with(|| PsramBox::new(PhysicalDeviceRecord::empty(at.1)));
        write_groups_membership_read(&mut device.attributes, groups, 0);
        device.runtime.power = power;
        if let Some(lamp) = lamp {
            inner.lamps.entry((at.0, lamp)).or_default().binding_short = Some(at.1);
        }
    }

    const fn told(address: DaliAddress, told: ToldAs) -> ToldLight {
        ToldLight { adapter_id: 1, address, told, at_mono_ms: TOLD_AT }
    }

    const fn reached(short_address: u8, virtual_lamp: Option<u8>, is_lit: Option<bool>) -> ReachedGear {
        ReachedGear { short_address, virtual_lamp, is_lit }
    }

    fn a_line() -> RegistryStore {
        let store = RegistryStore::with_adapter_count(2);
        gear(&store, (1, 20), Some(2), IN_THE_GROUP, PowerState::Off);
        gear(&store, (1, 21), Some(5), IN_THE_GROUP | 1, PowerState::On);
        gear(&store, (1, 22), None, IN_THE_GROUP, PowerState::Unknown);
        gear(&store, (1, 23), Some(7), 1, PowerState::Off);
        gear(&store, (0, 20), Some(2), IN_THE_GROUP, PowerState::On);
        store.write_inner().lamps.entry((1, 9)).or_default();
        store
    }

    fn lit_in_the_group(store: &RegistryStore, lately: &[ToldLight]) -> Vec<Option<bool>> {
        store.gear_reached_by((1, DaliAddress::Group(GROUP)), lately).iter().map(|gear| gear.is_lit).collect()
    }

    #[test]
    fn a_command_reaches_the_gear_it_names_on_its_own_adapter_and_no_other() {
        let store = a_line();
        let gear_at = |address| store.gear_reached_by((1, address), &[]);
        let (dark, lit) = (Some(false), Some(true));
        let group = [reached(20, Some(2), dark), reached(21, Some(5), lit), reached(22, None, None)];
        assert_eq!(gear_at(DaliAddress::Group(GROUP)), group);
        assert_eq!(gear_at(DaliAddress::Group(0)), [reached(21, Some(5), lit), reached(23, Some(7), dark)]);
        let everyone: Vec<ReachedGear> = group.into_iter().chain([reached(23, Some(7), dark)]).collect();
        assert_eq!(gear_at(DaliAddress::Broadcast), everyone);
        assert_eq!(gear_at(DaliAddress::Short(23)), [reached(23, Some(7), dark)]);
        assert_eq!(gear_at(DaliAddress::BroadcastUnaddressed), []);
    }

    #[test]
    fn a_lamp_is_left_at_its_level_when_it_burns_there_and_the_wire_told_it_nothing_since() {
        let store = a_line();
        for short in 20..=23 {
            store.write_inner().physical_devices.get_mut(&(1, short)).expect("the gear").runtime_level = Some(AT);
        }
        let is_left = |lamp: u8, lately: &[ToldLight]| store.is_left_at(AT, (1, DaliAddress::Short(lamp)), lately);
        assert!(is_left(21, &[]));
        assert!(!store.is_left_at(AT + 1, (1, DaliAddress::Short(21)), &[]), "somebody moved it");
        assert!(!is_left(20, &[]), "it is dark");
        assert!(!is_left(22, &[]), "nobody knows");
        assert!(!is_left(30, &[]), "nobody has it");
        for address in [DaliAddress::Short(21), DaliAddress::Group(GROUP), DaliAddress::Broadcast] {
            assert!(!is_left(21, &[told(address, ToldAs::Dark)]), "{address:?}");
            assert!(!is_left(21, &[told(address, ToldAs::Lit)]), "a brightness of another is not run over: {address:?}");
            assert!(!is_left(21, &[told(address, ToldAs::Moved)]), "nor a dim: {address:?}");
        }
        assert!(is_left(21, &[told(DaliAddress::Short(20), ToldAs::Dark), told(DaliAddress::Group(7), ToldAs::Dark)]));
        assert!(is_left(21, &[ToldLight { adapter_id: 0, ..told(DaliAddress::Broadcast, ToldAs::Dark) }]));
    }

    #[test]
    fn what_the_wire_was_just_told_stands_over_what_the_registry_still_holds() {
        let store = a_line();
        let after = |lately: &[ToldLight]| lit_in_the_group(&store, lately);
        let all_off = told(DaliAddress::Broadcast, ToldAs::Dark);
        let one_on = told(DaliAddress::Short(20), ToldAs::Lit);
        let elsewhere = ToldLight { adapter_id: 0, ..one_on };
        assert_eq!(after(&[all_off]), [Some(false); 3]);
        assert_eq!(after(&[all_off, one_on]), [Some(true), Some(false), Some(false)], "the last word counts");
        assert_eq!(after(&[one_on, all_off]), [Some(false); 3]);
        assert_eq!(after(&[one_on, told(DaliAddress::Broadcast, ToldAs::Moved)]), [Some(true), Some(true), None], "a dim lights nobody");
        assert_eq!(after(&[elsewhere]), [Some(false), Some(true), None], "another adapter's lamp of the same number");
    }

    #[test]
    fn a_fact_the_registry_learned_later_stands_over_what_the_wire_was_told_before_it() {
        let store = a_line();
        let observed_at = |short, at| {
            let mut inner = store.write_inner();
            inner.physical_devices.get_mut(&(1, short)).expect("the gear").runtime.observed_at_mono_ms = Some(at);
        };
        observed_at(20, TOLD_AT - 1);
        observed_at(21, TOLD_AT + 1);
        observed_at(22, TOLD_AT);
        let all_off = told(DaliAddress::Broadcast, ToldAs::Dark);
        assert_eq!(lit_in_the_group(&store, &[all_off]), [Some(false), Some(true), Some(false)]);
        let before = ToldLight { at_mono_ms: TOLD_AT - 1, ..told(DaliAddress::Group(GROUP), ToldAs::Lit) };
        assert_eq!(lit_in_the_group(&store, &[before, all_off])[1], Some(true), "an older word is not asked after a newer fact");
    }

    #[test]
    fn a_scene_says_nothing_of_a_lamp_that_is_not_in_it() {
        let store = a_line();
        gear(&store, (1, 24), Some(8), IN_THE_GROUP, PowerState::Off);
        let keeps = |short, level| {
            let mut inner = store.write_inner();
            let device = inner.physical_devices.get_mut(&(1, short)).expect("the gear");
            device.attributes.scenes.levels[usize::from(SCENE)] = Some(ObservedValue { value: level, source: AttributeSource::Readback, last_read_ms: Some(0), last_write_confirmed_ms: None });
        };
        keeps(20, 100);
        keeps(21, 0);
        keeps(24, u8::MAX);
        let scene = told(DaliAddress::Broadcast, ToldAs::Scene(SCENE));
        assert_eq!(lit_in_the_group(&store, &[scene]), [Some(true), Some(false), None, Some(false)]);
        let all_on = told(DaliAddress::Broadcast, ToldAs::Lit);
        assert_eq!(lit_in_the_group(&store, &[all_on, scene]), [Some(true), Some(false), Some(true), Some(true)], "the word before it stands");
    }

    #[test]
    fn a_command_ends_when_the_slowest_lamp_of_it_has_faded() {
        let store = a_line();
        let fades = |short, own, extended| {
            let nothing = ((None, None), (None, None), (None, Dt7SwitchingWrite::default()));
            assert!(store.apply_attributes_written(1, short, own, None, None, None, extended, nothing.0, nothing.1, nothing.2));
        };
        fades(20, Some(700), Some(9_000));
        fades(21, Some(0), Some(2_000));
        let of = |lamps: u64| store.slowest_fade_ms(&LampSet::of_adapter(1, lamps));
        assert_eq!((of(1 << 2), of(1 << 5)), (700, 2_000), "the extended time acts only when the ordinary one is none");
        assert_eq!((of(1 << 2 | 1 << 5), of(1 << 7), of(1 << 9)), (2_000, 0, 0));
    }

    #[test]
    fn a_room_is_told_what_each_of_its_lamps_holds_of_its_fade() {
        let store = a_line();
        let mut inner = store.write_inner();
        let device = inner.physical_devices.get_mut(&(1, 20)).expect("the gear");
        let read = |value| Some(ObservedValue { value, source: AttributeSource::Readback, last_read_ms: Some(0), last_write_confirmed_ms: None });
        device.attributes.common102.version = read(8);
        device.attributes.common102.fade_rate = read(7);
        device.attributes.common102.fade_time_ms = Some(ObservedValue { value: 700, source: AttributeSource::Readback, last_read_ms: Some(0), last_write_confirmed_ms: None });
        drop(inner);
        let lamp = |id| RoomLamp { adapter_id: 1, id };
        let unknown = LampFade {
            lamp: lamp(9), short_address: None, fade_time_ms: None, extended_fade_time_ms: None, version: None, fade_rate: None,
        };
        let read_one = LampFade {
            lamp: lamp(2), short_address: Some(20), fade_time_ms: Some(700), version: Some(8), fade_rate: Some(7), ..unknown
        };
        let unread = LampFade { lamp: lamp(5), short_address: Some(21), ..unknown };
        assert_eq!(store.lamp_fades(&[lamp(9), lamp(2), lamp(5)]), [unknown, read_one, unread]);
    }

    #[test]
    fn the_rooms_are_told_which_lamps_exist_and_which_groups_want_them() {
        let store = RegistryStore::with_adapter_count(2);
        for lamp in [2, 5] {
            store.write_inner().lamps.entry((1, lamp)).or_default();
        }
        let wants = |virtual_lamp_id, desired_groups_mask| GroupMatrixDesiredRow { virtual_lamp_id, desired_groups_mask };
        store.apply_group_matrix_rows(1, &[wants(2, 0b1000), wants(5, 0b1001), wants(7, 0b1000)]);
        let told = store.room_lamps();
        assert_eq!(told.adapters.len(), 2);
        assert_eq!(told.adapters[0].known, 0);
        assert_eq!(told.adapters[1].known, 0b10_0100);
        assert_eq!(told.adapters[1].groups[3], 0b10_0100, "a lamp nobody has is in no group");
        assert_eq!(told.adapters[1].groups[0], 0b10_0000);
        assert!(told.knows(RoomTarget::Group { adapter_id: 1, id: 9 }));
        assert!(!told.knows(RoomTarget::Group { adapter_id: 2, id: 9 }));
    }

    #[test]
    fn the_rooms_are_told_apart_the_groups_wanted_and_the_groups_the_gear_is_in() {
        let store = RegistryStore::with_adapter_count(2);
        gear(&store, (1, 20), Some(2), IN_THE_GROUP, PowerState::Off);
        gear(&store, (1, 21), Some(5), 0, PowerState::Off);
        gear(&store, (1, 22), Some(6), IN_THE_GROUP | 1, PowerState::Off);
        store.write_inner().lamps.entry((1, 9)).or_default();
        let wants = |virtual_lamp_id, desired_groups_mask| GroupMatrixDesiredRow { virtual_lamp_id, desired_groups_mask };
        store.apply_group_matrix_rows(1, &[wants(2, IN_THE_GROUP), wants(5, IN_THE_GROUP), wants(9, IN_THE_GROUP)]);
        let told = store.room_lamps().adapters[1];
        let group = usize::from(GROUP);
        assert_eq!(told.groups[group], 1 << 2 | 1 << 5 | 1 << 9);
        assert_eq!(told.in_effect[group], 1 << 2 | 1 << 6 | 1 << 9, "a lamp bound to nothing says nothing against its group");
        assert_eq!((told.groups[0], told.in_effect[0]), (0, 1 << 6));
    }
}
