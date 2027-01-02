use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{
    ButtonSettingsChunk, ErrorCode, KeyActionCommitCommand, KeyAddress, KeyIndicatorCommitCommand, KeyRoom, RoomVerb, BUTTON_SETTINGS_CHUNK_BYTES,
    OPERATION_TTL_MS,
};
use dali2rust_domain::dali::db4b::record::{PortMode, Target};
use dali2rust_domain::dali::db4b::{ButtonSerial, Settings};
use dali2rust_domain::dali::dev103::MAX_INSTANCE_INDEX;
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace, MAX_KEY_INDICATORS};
use dali2rust_domain::key_actions::room::takes_a_room;
use dali2rust_domain::key_actions::save::{ask, opened_at, opens, KeyEvents, ListeningKey};
use dali2rust_domain::key_actions::standin::{adopted, gesture_of, standin_in, standin_of, Standin};
use dali2rust_domain::key_actions::{action_from, KeyAction, KeyActionsReadPort, KeyEffect, KeyGesture, KeyRoomsReadPort, KeyTarget, MAX_KEY_ACTIONS};
use dali2rust_domain::registry::MAX_ADAPTERS;
use dali2rust_domain::rooms::masters::is_a_master_id;
use dali2rust_platform::slice_store::StoreError;

use super::buttons::{DeviceKey, Homecoming};
use super::persistence_slices::{
    decode_versioned_slice, KeyActionsBeforeIndicatorsSlice, KeyActionsBeforeRoomsSlice, PersistableKeyAction,
    PersistableKeyActionsSlice, PersistableKeyIndicator, PersistableKeyRoom, SliceDecodeError, KEY_ACTIONS_SLICE_VERSION,
};
use super::store::{Inner, RegistryStore, STAGE_MAX_AGE_MS};

const LAST_SHORT_ADDRESS: u8 = 63;
const DOUBLE_TIMER_SLOT: usize = 1;
const MAX_KEY_ACTION_CHUNKS: usize = 3;
const MAX_KEY_ACTION_BYTES: usize = MAX_KEY_ACTION_CHUNKS * BUTTON_SETTINGS_CHUNK_BYTES;
const MAX_SAVES_AT_ONCE: usize = 4;
const STAGED_MAX_AGE: Duration = Duration::from_millis(STAGE_MAX_AGE_MS);
const HELD_MAX_AGE: Duration = Duration::from_millis(OPERATION_TTL_MS as u64);

pub(crate) const KEY_ACTIONS_FULL: &str = "key_actions_full";
const SAVE_INCOMPLETE: &str = "key_action_incomplete";
const SAVES_BUSY: &str = "key_saves_busy";
const SAVE_IN_PROGRESS: &str = "key_save_in_progress";
pub(crate) const SAVE_DROPPED: &str = "key_save_dropped";
const KEY_ACTION_REFUSED: &str = "key_action_refused";
pub(crate) const KEY_INDICATORS_FULL: &str = "key_indicators_full";
const KEY_INDICATOR_REFUSED: &str = "key_indicator_refused";
const STORED_VERBS_OF_MASTERS: u8 = 64;

type Rows = BTreeMap<KeyAddress, KeyRow>;
type Indicators = BTreeMap<KeyPlace, KeyIndicator>;
type Refusal = (ErrorCode, &'static str);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub action: KeyAction,
    pub own_standin: bool,
    pub room: Option<KeyRoom>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Keys {
    rows: Rows,
    indicators: Indicators,
}

impl Keys {
    fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.indicators.is_empty()
    }

    fn take(&mut self, device: DeviceKey) -> Self {
        let (rows, held) = std::mem::take(&mut self.rows).into_iter().partition(|(key, _)| key.device() == device);
        self.rows = held;
        let (indicators, held) = std::mem::take(&mut self.indicators).into_iter().partition(|(place, _)| place.device() == device);
        self.indicators = held;
        Self { rows, indicators }
    }

    fn put_at(&mut self, (registry_adapter_id, short_address): DeviceKey, brought: Self) {
        let rows = brought.rows.into_iter();
        self.rows.extend(rows.map(|(key, row)| (KeyAddress { registry_adapter_id, short_address, ..key }, row)));
        let indicators = brought.indicators.into_iter();
        self.indicators.extend(indicators.map(|(place, held)| (KeyPlace { registry_adapter_id, short_address, ..place }, held)));
    }

    fn join(&mut self, other: Self) {
        self.rows.extend(other.rows);
        self.indicators.extend(other.indicators);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Awaited {
    Action(Option<KeyRow>),
    Indicator(Option<KeyIndicator>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyActions {
    held: Keys,
    displaced: BTreeMap<ButtonSerial, Keys>,
    saves: HashMap<u64, KeySave>,
    revision: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dropped;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeySave {
    bytes: Vec<u8>,
    ready: Option<(KeyAddress, Awaited)>,
    since: Instant,
}

impl KeySave {
    fn new() -> Self {
        Self { bytes: Vec::new(), ready: None, since: Instant::now() }
    }

    fn is_stale(&self, now: Instant) -> bool {
        let age = now.saturating_duration_since(self.since);
        age > if self.ready.is_some() { HELD_MAX_AGE } else { STAGED_MAX_AGE }
    }

    fn action_for(&self, key: &KeyAddress) -> Option<Option<&KeyAction>> {
        match self.ready.as_ref()? {
            (at, Awaited::Action(row)) if at == key => Some(row.as_ref().map(|row| &row.action)),
            _ => None,
        }
    }

    fn is_held_for(&self, fits: impl Fn(&KeyAddress) -> bool) -> bool {
        self.ready.as_ref().is_some_and(|(key, _)| fits(key))
    }

    fn row(&self, commit: &KeyActionCommitCommand) -> Result<Option<KeyRow>, Refusal> {
        if self.bytes.len() != usize::from(commit.total_len) {
            return Err((ErrorCode::Conflict, SAVE_INCOMPLETE));
        }
        if self.bytes.is_empty() {
            return Ok(None);
        }
        let action = action_from(&self.bytes);
        let possible = |action: &KeyAction| is_possible(&commit.key, action) && commit.room.is_none_or(|room| fits(&commit.key, &room));
        let row = action.filter(possible).map(|action| KeyRow { action, own_standin: commit.own_standin, room: commit.room });
        row.map(Some).ok_or((ErrorCode::InvalidValue, KEY_ACTION_REFUSED))
    }
}

const fn is_addressed(key: &KeyAddress) -> bool {
    key.registry_adapter_id < MAX_ADAPTERS
        && key.short_address <= LAST_SHORT_ADDRESS
        && key.instance_number <= MAX_INSTANCE_INDEX
}

fn is_possible(key: &KeyAddress, action: &KeyAction) -> bool {
    is_addressed(key) && KeyGesture::from_code(key.gesture).is_some_and(|gesture| action.check(gesture).is_ok())
}

fn fits(key: &KeyAddress, room: &KeyRoom) -> bool {
    KeyGesture::from_code(key.gesture).is_some_and(|gesture| takes_a_room(gesture, room))
}

impl KeyActions {
    pub(crate) fn holds_an_own_switch(&self, place: &KeyPlace) -> bool {
        self.held.indicators.get(place).is_some_and(|held| held.counts_presses() && held.channel().is_none())
    }

    pub(crate) fn devices(&self) -> impl Iterator<Item = DeviceKey> + '_ {
        self.held.rows.keys().map(KeyAddress::device).chain(self.held.indicators.keys().map(KeyPlace::device))
    }

    fn take(&mut self, device: DeviceKey) -> Keys {
        self.saves.retain(|_, save| !save.is_held_for(|key| key.device() == device));
        self.held.take(device)
    }

    fn forget(&mut self, device: DeviceKey) -> bool {
        !self.take(device).is_empty()
    }

    fn keep(&mut self, serial: ButtonSerial, keys: Keys) {
        let kept = |count: fn(&Keys) -> usize| self.displaced.values().chain([&keys]).map(count).sum::<usize>();
        if kept(|keys| keys.rows.len()) > MAX_KEY_ACTIONS || kept(|keys| keys.indicators.len()) > MAX_KEY_INDICATORS {
            let (rows, indicators) = (keys.rows.len(), keys.indicators.len());
            log::warn!("registry: no room for the {rows} key actions and {indicators} indicators of button {serial:02X?} while it is away, they are gone");
        } else if !keys.is_empty() {
            self.displaced.insert(serial, keys);
        }
    }

    pub(crate) fn forget_the_displaced(&mut self, serial: ButtonSerial) {
        self.displaced.remove(&serial);
    }

    pub(crate) fn follow(&mut self, home: DeviceKey, arrival: &Homecoming) -> bool {
        let before = self.held.clone();
        if let Some(gone) = arrival.displaced {
            let keys = self.take(home);
            self.keep(gone, keys);
        }
        let returning = self.displaced.remove(&arrival.serial).unwrap_or_default();
        if !returning.is_empty() {
            self.take(home);
        }
        let mut brought = self.if_they_fit(arrival.serial, returning);
        for left in &arrival.left {
            brought.join(self.take(*left));
        }
        if !brought.is_empty() {
            self.take(home);
            self.held.put_at(home, brought);
        }
        self.held != before
    }

    fn if_they_fit(&self, serial: ButtonSerial, keys: Keys) -> Keys {
        let (rows, indicators) = (keys.rows.len(), keys.indicators.len());
        if rows <= self.rows_left() && indicators <= self.indicators_left() {
            return keys;
        }
        log::warn!("registry: no room for the {rows} key actions and {indicators} indicators of button {serial:02X?} that came back, they are gone");
        Keys::default()
    }

    fn awaited_action<'a>(&'a self, key: &KeyAddress, row: &'a KeyRow) -> Option<&'a KeyAction> {
        self.saves.values().find_map(|save| save.action_for(key)).unwrap_or(Some(&row.action))
    }

    fn rows_left(&self) -> usize {
        let is_new = |save: &KeySave| match save.ready.as_ref() {
            Some((at, Awaited::Action(Some(_)))) => !self.held.rows.contains_key(at),
            _ => false,
        };
        let coming = self.saves.values().filter(|save| is_new(save)).count();
        MAX_KEY_ACTIONS.saturating_sub(self.held.rows.len() + coming)
    }

    fn indicators_left(&self) -> usize {
        let is_new = |save: &KeySave| match save.ready.as_ref() {
            Some((at, Awaited::Indicator(Some(_)))) => !self.held.indicators.contains_key(&at.into()),
            _ => false,
        };
        let coming = self.saves.values().filter(|save| is_new(save)).count();
        MAX_KEY_INDICATORS.saturating_sub(self.held.indicators.len() + coming)
    }

    fn has_room_for(&self, key: &KeyAddress) -> bool {
        self.held.rows.contains_key(key) || self.rows_left() > 0
    }

    fn has_room_for_an_indicator(&self, place: &KeyPlace) -> bool {
        self.held.indicators.contains_key(place) || self.indicators_left() > 0
    }

    fn is_open_to(&self, key: &KeyAddress) -> Result<(), Refusal> {
        if self.saves.len() >= MAX_SAVES_AT_ONCE {
            return Err((ErrorCode::Conflict, SAVES_BUSY));
        }
        let is_taken = self.saves.values().any(|save| save.is_held_for(|at| at == key));
        if is_taken { Err((ErrorCode::Conflict, SAVE_IN_PROGRESS)) } else { Ok(()) }
    }

    fn hold(&mut self, corr: u64, commit: &KeyActionCommitCommand) -> Result<(), Refusal> {
        let staged = self.saves.remove(&corr);
        if commit.total_len != 0 && staged.is_none() {
            return Err((ErrorCode::Conflict, SAVES_BUSY));
        }
        self.is_open_to(&commit.key)?;
        let mut save = staged.unwrap_or_else(KeySave::new);
        let row = save.row(commit)?;
        if row.is_some() && !self.has_room_for(&commit.key) {
            return Err((ErrorCode::Conflict, KEY_ACTIONS_FULL));
        }
        save.ready = Some((commit.key, Awaited::Action(row)));
        self.saves.insert(corr, save);
        Ok(())
    }

    fn hold_indicator(&mut self, corr: u64, commit: &KeyIndicatorCommitCommand) -> Result<(), Refusal> {
        self.is_open_to(&commit.key)?;
        let refused = (ErrorCode::InvalidValue, KEY_INDICATOR_REFUSED);
        let shown = |shows| KeyGesture::from_code(commit.key.gesture).and_then(|gesture| KeyIndicator::of(gesture, shows)).ok_or(refused);
        let indicator = commit.shows.map(shown).transpose()?;
        if !is_addressed(&commit.key) {
            return Err(refused);
        }
        if indicator.is_some() && !self.has_room_for_an_indicator(&(&commit.key).into()) {
            return Err((ErrorCode::Conflict, KEY_INDICATORS_FULL));
        }
        self.saves.insert(corr, KeySave { ready: Some((commit.key, Awaited::Indicator(indicator))), ..KeySave::new() });
        Ok(())
    }

    fn forget_the_room(&mut self, room_id: u8) -> BTreeSet<DeviceKey> {
        let leads = |row: &KeyRow| row.room.is_some_and(|room| room.room_id == room_id);
        self.saves.retain(|_, save| !matches!(&save.ready, Some((_, Awaited::Action(Some(row)))) if leads(row)));
        for keys in self.displaced.values_mut() {
            keys.rows.retain(|_, row| !leads(row));
        }
        let mut left = BTreeSet::new();
        self.held.rows.retain(|key, row| {
            let stays = !leads(row);
            if !stays {
                left.insert(key.device());
            }
            stays
        });
        left
    }

    fn settle(&mut self, corr: u64) -> Result<Option<DeviceKey>, Dropped> {
        let (key, awaited) = self.saves.remove(&corr).and_then(|save| save.ready).ok_or(Dropped)?;
        let moved = match awaited {
            Awaited::Action(row) => put(&mut self.held.rows, key, row),
            Awaited::Indicator(indicator) => put(&mut self.held.indicators, (&key).into(), indicator),
        };
        Ok(moved.then_some(key.device()))
    }

    fn adopt(&mut self, rows: Rows) -> bool {
        let before = self.held.rows.len();
        for (key, row) in rows {
            if self.has_room_for(&key) {
                self.held.rows.entry(key).or_insert(row);
            } else {
                log::warn!("registry: no room for what {key:?} did by itself, its button keeps it");
            }
        }
        self.held.rows.len() != before
    }
}

fn put<K: Ord, V: Clone + PartialEq>(held: &mut BTreeMap<K, V>, key: K, value: Option<V>) -> bool {
    let before = match value.clone() {
        Some(value) => held.insert(key, value),
        None => held.remove(&key),
    };
    before != value
}

fn wire_target(inner: &Inner, adapter_id: u8, target: KeyTarget) -> Option<Target> {
    if target.adapter_id() != Some(adapter_id) {
        return None;
    }
    match target {
        KeyTarget::Lamp { id, .. } => inner.lamps.get(&(adapter_id, id))?.binding_short.map(Target::Short),
        KeyTarget::Group { id, .. } => Some(Target::Group(id)),
        KeyTarget::All { .. } => Some(Target::Broadcast),
        KeyTarget::Channel(_) => None,
    }
}

fn lamps_place(inner: &Inner, adapter_id: u8, target: Target) -> Option<KeyTarget> {
    match target {
        Target::Broadcast => Some(KeyTarget::All { adapter_id }),
        Target::Group(id) => Some(KeyTarget::Group { adapter_id, id }),
        Target::Short(short) => {
            let bound = inner.lamps.iter().filter(|((at, _), lamp)| *at == adapter_id && lamp.binding_short == Some(short));
            bound.map(|((_, id), _)| KeyTarget::Lamp { adapter_id, id: *id }).next()
        }
    }
}

impl Inner {
    fn events_asked_of(&self, device: DeviceKey) -> Vec<(u8, u8)> {
        let has_push = self.port_mode_of(device).is_some_and(PortMode::has_push);
        let mut asked = Vec::new();
        for (key, row) in self.key_actions.held.rows.iter().filter(|(key, _)| key.device() == device) {
            let Some(gesture) = KeyGesture::from_code(key.gesture) else { continue };
            let opens = opens(gesture, row.action.repeats(), has_push);
            for (instance, bits) in opened_at((key.instance_number, gesture), opens) {
                ask(&mut asked, instance, bits);
            }
        }
        let counting = self.key_actions.held.indicators.iter().filter(|(place, held)| place.device() == device && held.counts_presses());
        for (place, indicator) in counting {
            ask(&mut asked, place.instance_number, opens(indicator.gesture, false, has_push));
        }
        asked
    }

    pub(crate) fn note_key_actions(&mut self) {
        self.key_actions.revision = self.key_actions.revision.wrapping_add(1);
    }

    pub(crate) fn adopt_what_the_button_did(&mut self, device: DeviceKey, settings: &Settings) -> bool {
        let (registry_adapter_id, short_address) = device;
        let place = |target| lamps_place(self, registry_adapter_id, target);
        let mut rows = Rows::new();
        for (_, held) in settings.actions() {
            let Some(gesture) = gesture_of(held.source) else { continue };
            let (instance_number, code) = (held.instance, gesture.code());
            let key = KeyAddress { registry_adapter_id, short_address, instance_number, gesture: code };
            let Some(standin) = standin_in(settings, instance_number, gesture).filter(|_| !rows.contains_key(&key)) else {
                continue;
            };
            let Some(action) = adopted(&standin, gesture, &place) else {
                log::warn!("registry: what {key:?} does by itself has no action here, its button keeps it");
                continue;
            };
            let own_standin = self.follower(registry_adapter_id, &action).as_ref() != Some(&standin);
            rows.insert(key, KeyRow { action, own_standin, room: None });
        }
        let moved = self.key_actions.adopt(rows);
        if moved {
            self.note_key_actions();
        }
        moved
    }

    fn follower(&self, adapter_id: u8, action: &KeyAction) -> Option<Standin> {
        standin_of(action, &|target| wire_target(self, adapter_id, target))
    }

    pub(crate) fn note_what_the_button_changed(&mut self, device: DeviceKey, before: &Settings, now: &Settings) -> bool {
        let mut own = Vec::new();
        for (key, row) in self.key_actions.held.rows.iter().filter(|(key, _)| key.device() == device) {
            let gesture = KeyGesture::from_code(key.gesture);
            let part = |settings| gesture.and_then(|gesture| standin_in(settings, key.instance_number, gesture));
            let held = part(now);
            if part(before) != held {
                let action = self.key_actions.awaited_action(key, row);
                own.push((*key, held != action.and_then(|action| self.follower(device.0, action))));
            }
        }
        let mut moved = false;
        for (key, own_standin) in own {
            if let Some(row) = self.key_actions.held.rows.get_mut(&key) {
                moved |= row.own_standin != own_standin;
                row.own_standin = own_standin;
            }
        }
        if moved {
            self.note_key_actions();
        }
        moved
    }

    pub(crate) fn forget_key_actions(&mut self, device: DeviceKey) -> bool {
        let moved = self.key_actions.forget(device);
        if moved {
            self.note_key_actions();
        }
        moved
    }
}

impl RegistryStore {
    pub(crate) fn stage_key_action(&self, corr: u64, index: u8, chunk: &ButtonSettingsChunk) {
        let saves = &mut self.write_inner().key_actions.saves;
        if index == 0 && saves.len() < MAX_SAVES_AT_ONCE {
            saves.insert(corr, KeySave::new());
        }
        let Some(save) = saves.get_mut(&corr) else { return };
        let in_order = save.bytes.len() == usize::from(index) * BUTTON_SETTINGS_CHUNK_BYTES;
        if in_order && save.bytes.len() + chunk.len() <= MAX_KEY_ACTION_BYTES {
            save.bytes.extend_from_slice(chunk);
        }
    }

    pub(crate) fn hold_key_action(&self, corr: u64, commit: &KeyActionCommitCommand) -> Result<(), Refusal> {
        let mut inner = self.write_inner();
        if !inner.input_devices.contains_key(&commit.key.device()) {
            inner.key_actions.saves.remove(&corr);
            return Err((ErrorCode::NotFound, "input_device_not_found"));
        }
        inner.key_actions.hold(corr, commit)
    }

    pub(crate) fn hold_key_indicator(&self, corr: u64, commit: &KeyIndicatorCommitCommand) -> Result<(), Refusal> {
        let mut inner = self.write_inner();
        if !inner.input_devices.contains_key(&commit.key.device()) {
            return Err((ErrorCode::NotFound, "input_device_not_found"));
        }
        inner.key_actions.hold_indicator(corr, commit)
    }

    pub(crate) fn forget_room_keys(&self, room_id: u8) -> BTreeSet<DeviceKey> {
        let mut inner = self.write_inner();
        let left = inner.key_actions.forget_the_room(room_id);
        if !left.is_empty() {
            inner.note_key_actions();
        }
        drop(inner);
        for device in &left {
            self.mark_moved_key_actions(*device);
        }
        left
    }

    pub(crate) fn drop_key_save(&self, corr: u64) {
        self.write_inner().key_actions.saves.remove(&corr);
    }

    pub(crate) fn settle_key_action(&self, corr: u64) -> Result<Option<DeviceKey>, Dropped> {
        let mut inner = self.write_inner();
        let held = inner.key_actions.saves.get(&corr).and_then(|save| save.ready.as_ref());
        if held.is_none_or(|(key, _)| !inner.input_devices.contains_key(&key.device())) {
            inner.key_actions.saves.remove(&corr);
            return Err(Dropped);
        }
        let changed = inner.key_actions.settle(corr)?;
        if changed.is_some() {
            inner.note_key_actions();
            self.dirty.mark_key_actions_dirty();
        }
        Ok(changed)
    }

    pub(crate) fn evict_stale_key_saves(&self, now: Instant) {
        let saves = &mut self.write_inner().key_actions.saves;
        saves.retain(|corr, save| {
            let stale = save.is_stale(now);
            if stale {
                log::warn!("registry: the key save {corr} was never finished and is dropped");
            }
            !stale
        });
    }
}

impl RegistryStore {
    #[must_use]
    pub fn key_row(&self, key: &KeyAddress) -> Option<KeyRow> {
        self.read_inner().key_actions.held.rows.get(key).cloned()
    }

    #[must_use]
    pub fn key_indicators_of(&self, device: DeviceKey) -> Vec<(KeyPlace, KeyIndicator)> {
        let inner = self.read_inner();
        let held = inner.key_actions.held.indicators.iter().filter(|(place, _)| place.device() == device);
        held.map(|(place, indicator)| (*place, *indicator)).collect()
    }

    #[must_use]
    pub fn wire_target(&self, adapter_id: u8, target: KeyTarget) -> Option<Target> {
        wire_target(&self.read_inner(), adapter_id, target)
    }

    #[must_use]
    pub fn has_a_lamp_for(&self, adapter_id: u8, target: Target) -> bool {
        lamps_place(&self.read_inner(), adapter_id, target).is_some()
    }

    pub(crate) fn keys_that_listen(&self, device: DeviceKey) -> Vec<ListeningKey> {
        let inner = self.read_inner();
        let Some(held) = inner.input_devices.get(&device) else { return Vec::new() };
        let keys = held.instances.iter().filter(|instance| instance.instance_type.is_some_and(KeyGesture::is_made_at));
        let events = inner.events_asked_of(device);
        let asked = |number: u8| events.iter().find(|(at, _)| *at == number).map_or(0, |(_, bits)| *bits);
        keys.map(|instance| ListeningKey {
            instance_number: instance.instance_number,
            asked: asked(instance.instance_number),
            events: KeyEvents {
                scheme: instance.event_scheme.value,
                filter: instance.event_filter.value.map(|[buttons, ..]| buttons),
                double_timer: instance.timers[DOUBLE_TIMER_SLOT].value,
            },
        })
        .collect()
    }
}

impl KeyRoomsReadPort for RegistryStore {
    fn key_rooms(&self) -> Vec<(KeyAddress, KeyRoom)> {
        rooms_of(&self.read_inner().key_actions.held.rows).collect()
    }

    fn all_off_keys(&self) -> Vec<KeyAddress> {
        let inner = self.read_inner();
        let leaving = inner.key_actions.held.rows.iter().filter(|(_, row)| row.room.is_none() && row.action.effect == KeyEffect::AllOff);
        leaving.map(|(key, _)| *key).collect()
    }
}

impl KeyActionsReadPort for RegistryStore {
    fn key_actions_revision(&self) -> u32 {
        self.read_inner().key_actions.revision
    }

    fn key_actions(&self) -> Vec<(KeyAddress, KeyAction)> {
        self.read_inner().key_actions.held.rows.iter().map(|(key, row)| (*key, row.action.clone())).collect()
    }

    fn key_action(&self, key: &KeyAddress) -> Option<KeyAction> {
        self.read_inner().key_actions.held.rows.get(key).map(|row| row.action.clone())
    }

    fn key_indicators(&self) -> Vec<(KeyPlace, KeyIndicator)> {
        self.read_inner().key_actions.held.indicators.iter().map(|(place, indicator)| (*place, *indicator)).collect()
    }
}

fn rooms_of(rows: &Rows) -> impl Iterator<Item = (KeyAddress, KeyRoom)> + '_ {
    rows.iter().filter_map(|(key, row)| Some((*key, row.room?)))
}

fn stored_row(key: &KeyAddress, row: &KeyRow) -> PersistableKeyAction {
    PersistableKeyAction { key: *key, action: row.action.clone(), own_standin: row.own_standin }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableKeyActionsSlice {
    let Keys { rows, indicators } = &inner.key_actions.held;
    PersistableKeyActionsSlice {
        keys: rows.iter().map(|(key, row)| stored_row(key, row)).collect(),
        indicators: indicators.iter().map(|(place, indicator)| stored_indicator(place, indicator)).collect(),
        rooms: rooms_of(rows).map(|(key, room)| PersistableKeyRoom { key, room_id: room.room_id, verb: stored_verb(&room) }).collect(),
    }
}

const fn stored_indicator(place: &KeyPlace, indicator: &KeyIndicator) -> PersistableKeyIndicator {
    let KeyPlace { registry_adapter_id, short_address, instance_number } = *place;
    let key = KeyAddress { registry_adapter_id, short_address, instance_number, gesture: indicator.gesture.code() };
    PersistableKeyIndicator { key, shows: indicator.shows }
}

fn indicator_of(stored: &PersistableKeyIndicator) -> Option<(KeyPlace, KeyIndicator)> {
    let gesture = KeyGesture::from_code(stored.key.gesture).filter(|_| is_addressed(&stored.key))?;
    Some(((&stored.key).into(), KeyIndicator::of(gesture, stored.shows)?))
}

fn without_rooms(before: KeyActionsBeforeRoomsSlice) -> PersistableKeyActionsSlice {
    PersistableKeyActionsSlice { keys: before.keys, indicators: before.indicators, rooms: Vec::new() }
}

fn without_indicators(before: KeyActionsBeforeIndicatorsSlice) -> PersistableKeyActionsSlice {
    without_rooms(KeyActionsBeforeRoomsSlice { keys: before.keys, indicators: Vec::new() })
}

fn decode_what_is_known(bytes: &[u8]) -> Result<PersistableKeyActionsSlice, SliceDecodeError> {
    let version = KEY_ACTIONS_SLICE_VERSION;
    decode_versioned_slice(bytes, version)
        .or_else(|whole| decode_versioned_slice(bytes, version).map(without_rooms).map_err(|_| whole))
        .or_else(|whole| decode_versioned_slice(bytes, version).map(without_indicators).map_err(|_| whole))
}

const fn stored_verb(room: &KeyRoom) -> u8 {
    let from = if is_a_master_id(room.room_id) { STORED_VERBS_OF_MASTERS } else { 0 };
    from + room.verb.code()
}

fn room_of(stored: &PersistableKeyRoom) -> Option<KeyRoom> {
    let code = if is_a_master_id(stored.room_id) { stored.verb.checked_sub(STORED_VERBS_OF_MASTERS)? } else { stored.verb };
    Some(KeyRoom { room_id: stored.room_id, verb: RoomVerb::from_code(code)? })
}

fn are_possible(rooms: &[PersistableKeyRoom], keys: &[PersistableKeyAction]) -> bool {
    let ordered = rooms.windows(2).all(|pair| matches!(pair, [one, next] if one.key < next.key));
    let known = |key: &KeyAddress| keys.binary_search_by_key(key, |row| row.key).is_ok();
    ordered && rooms.iter().all(|row| room_of(row).is_none_or(|room| fits(&row.key, &room)) && known(&row.key))
}

pub(crate) fn decode_key_actions(bytes: &[u8]) -> Result<PersistableKeyActionsSlice, StoreError> {
    let slice = decode_what_is_known(bytes).map_err(|e| StoreError::Backend(e.to_string()))?;
    let possible = slice.keys.iter().all(|row| is_possible(&row.key, &row.action));
    let ordered = slice.keys.windows(2).all(|pair| matches!(pair, [one, next] if one.key < next.key));
    let indicators = slice.indicators.iter().map(indicator_of).collect::<Option<Indicators>>();
    let distinct = indicators.is_some_and(|held| held.len() == slice.indicators.len() && held.len() <= MAX_KEY_INDICATORS);
    let kept = slice.keys.len() <= MAX_KEY_ACTIONS && are_possible(&slice.rooms, &slice.keys);
    if possible && ordered && distinct && kept {
        Ok(slice)
    } else {
        Err(StoreError::Backend("key actions refused: an impossible row".to_string()))
    }
}

pub(crate) fn hydrate_key_actions_inner(inner: &mut Inner, slice: &PersistableKeyActionsSlice) {
    let rows = slice.keys.iter();
    let row = |row: &PersistableKeyAction| KeyRow { action: row.action.clone(), own_standin: row.own_standin, room: None };
    let mut rows: Rows = rows.map(|held| (held.key, row(held))).collect();
    for led in &slice.rooms {
        rows.entry(led.key).and_modify(|row| row.room = room_of(led));
    }
    let indicators = slice.indicators.iter().filter_map(indicator_of).collect();
    inner.key_actions.held = Keys { rows, indicators };
    inner.note_key_actions();
}

#[cfg(test)]
pub(super) mod tests;
