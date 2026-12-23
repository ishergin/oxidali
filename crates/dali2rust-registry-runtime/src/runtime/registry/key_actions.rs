use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{
    ButtonSettingsChunk, ErrorCode, KeyActionCommitCommand, KeyAddress, BUTTON_SETTINGS_CHUNK_BYTES, OPERATION_TTL_MS,
};
use dali2rust_domain::dali::db4b::record::{PortMode, Target};
use dali2rust_domain::dali::db4b::{ButtonSerial, Settings};
use dali2rust_domain::dali::dev103::MAX_INSTANCE_INDEX;
use dali2rust_domain::key_actions::save::{ask, opened_at, opens, KeyEvents, ListeningKey};
use dali2rust_domain::key_actions::standin::{adopted, gesture_of, standin_in, standin_of, Standin};
use dali2rust_domain::key_actions::{action_from, KeyAction, KeyActionsReadPort, KeyGesture, KeyTarget, MAX_KEY_ACTIONS};
use dali2rust_domain::registry::MAX_ADAPTERS;
use dali2rust_platform::slice_store::StoreError;

use super::buttons::{DeviceKey, Homecoming};
use super::persistence_slices::{
    decode_versioned_slice, PersistableKeyAction, PersistableKeyActionsSlice, KEY_ACTIONS_SLICE_VERSION,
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

type Rows = BTreeMap<KeyAddress, KeyRow>;
type Refusal = (ErrorCode, &'static str);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub action: KeyAction,
    pub own_standin: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyActions {
    held: Rows,
    displaced: BTreeMap<ButtonSerial, Rows>,
    saves: HashMap<u64, KeySave>,
    revision: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dropped;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeySave {
    bytes: Vec<u8>,
    ready: Option<(KeyAddress, Option<KeyRow>)>,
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

    fn held_action(&self) -> Option<&KeyAction> {
        let (_, row) = self.ready.as_ref()?;
        row.as_ref().map(|row| &row.action)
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
        let action = action.filter(|action| is_possible(&commit.key, action));
        let row = action.map(|action| KeyRow { action, own_standin: commit.own_standin });
        row.map(Some).ok_or((ErrorCode::InvalidValue, KEY_ACTION_REFUSED))
    }
}

fn is_possible(key: &KeyAddress, action: &KeyAction) -> bool {
    let addressed = key.registry_adapter_id < MAX_ADAPTERS
        && key.short_address <= LAST_SHORT_ADDRESS
        && key.instance_number <= MAX_INSTANCE_INDEX;
    addressed && KeyGesture::from_code(key.gesture).is_some_and(|gesture| action.check(gesture).is_ok())
}

fn moved_to(rows: Rows, (registry_adapter_id, short_address): DeviceKey) -> impl Iterator<Item = (KeyAddress, KeyRow)> {
    rows.into_iter().map(move |(key, row)| (KeyAddress { registry_adapter_id, short_address, ..key }, row))
}

impl KeyActions {
    pub(crate) fn devices(&self) -> impl Iterator<Item = DeviceKey> + '_ {
        self.held.keys().map(KeyAddress::device)
    }

    fn take(&mut self, device: DeviceKey) -> Rows {
        self.saves.retain(|_, save| !save.is_held_for(|key| key.device() == device));
        let (taken, held) = std::mem::take(&mut self.held).into_iter().partition(|(key, _)| key.device() == device);
        self.held = held;
        taken
    }

    fn forget(&mut self, device: DeviceKey) -> bool {
        !self.take(device).is_empty()
    }

    fn keep(&mut self, serial: ButtonSerial, rows: Rows) {
        let kept: usize = self.displaced.values().map(Rows::len).sum();
        if kept + rows.len() > MAX_KEY_ACTIONS {
            log::warn!("registry: no room for the {} key actions of button {serial:02X?} while it is away, they are gone", rows.len());
        } else if !rows.is_empty() {
            self.displaced.insert(serial, rows);
        }
    }

    pub(crate) fn forget_the_displaced(&mut self, serial: ButtonSerial) {
        self.displaced.remove(&serial);
    }

    pub(crate) fn follow(&mut self, home: DeviceKey, arrival: &Homecoming) -> bool {
        let before = self.held.clone();
        if let Some(gone) = arrival.displaced {
            let rows = self.take(home);
            self.keep(gone, rows);
        }
        let mut brought = self.displaced.remove(&arrival.serial).unwrap_or_default();
        for left in &arrival.left {
            brought.extend(self.take(*left));
        }
        if !brought.is_empty() {
            self.take(home);
            self.held.extend(moved_to(brought, home));
        }
        self.held != before
    }

    fn awaited_action<'a>(&'a self, key: &KeyAddress, row: &'a KeyRow) -> Option<&'a KeyAction> {
        let under_way = self.saves.values().find(|save| save.is_held_for(|at| at == key));
        under_way.map_or(Some(&row.action), KeySave::held_action)
    }

    fn has_room_for(&self, key: &KeyAddress) -> bool {
        let expected = |save: &KeySave| save.ready.as_ref().is_some_and(|(at, row)| row.is_some() && !self.held.contains_key(at));
        let coming = self.saves.values().filter(|save| expected(save)).count();
        self.held.contains_key(key) || self.held.len() + coming < MAX_KEY_ACTIONS
    }

    fn hold(&mut self, corr: u64, commit: &KeyActionCommitCommand) -> Result<(), Refusal> {
        let staged = self.saves.remove(&corr);
        if commit.total_len != 0 && staged.is_none() || self.saves.len() >= MAX_SAVES_AT_ONCE {
            return Err((ErrorCode::Conflict, SAVES_BUSY));
        }
        if self.saves.values().any(|save| save.is_held_for(|key| *key == commit.key)) {
            return Err((ErrorCode::Conflict, SAVE_IN_PROGRESS));
        }
        let mut save = staged.unwrap_or_else(KeySave::new);
        let row = save.row(commit)?;
        if row.is_some() && !self.has_room_for(&commit.key) {
            return Err((ErrorCode::Conflict, KEY_ACTIONS_FULL));
        }
        save.ready = Some((commit.key, row));
        self.saves.insert(corr, save);
        Ok(())
    }

    fn settle(&mut self, corr: u64) -> Result<Option<DeviceKey>, Dropped> {
        let (key, row) = self.saves.remove(&corr).and_then(|save| save.ready).ok_or(Dropped)?;
        let before = match row.clone() {
            Some(row) => self.held.insert(key, row),
            None => self.held.remove(&key),
        };
        Ok((before != row).then_some(key.device()))
    }

    fn adopt(&mut self, rows: Rows) -> bool {
        let before = self.held.len();
        for (key, row) in rows {
            if self.has_room_for(&key) {
                self.held.entry(key).or_insert(row);
            } else {
                log::warn!("registry: no room for what {key:?} did by itself, its button keeps it");
            }
        }
        self.held.len() != before
    }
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
        for (key, row) in self.key_actions.held.iter().filter(|(key, _)| key.device() == device) {
            let Some(gesture) = KeyGesture::from_code(key.gesture) else { continue };
            let opens = opens(gesture, row.action.repeats(), has_push);
            for (instance, bits) in opened_at((key.instance_number, gesture), opens) {
                ask(&mut asked, instance, bits);
            }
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
            rows.insert(key, KeyRow { action, own_standin });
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
        for (key, row) in self.key_actions.held.iter().filter(|(key, _)| key.device() == device) {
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
            if let Some(row) = self.key_actions.held.get_mut(&key) {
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
        self.read_inner().key_actions.held.get(key).cloned()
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

impl KeyActionsReadPort for RegistryStore {
    fn key_actions_revision(&self) -> u32 {
        self.read_inner().key_actions.revision
    }

    fn key_actions(&self) -> Vec<(KeyAddress, KeyAction)> {
        self.read_inner().key_actions.held.iter().map(|(key, row)| (*key, row.action.clone())).collect()
    }

    fn key_action(&self, key: &KeyAddress) -> Option<KeyAction> {
        self.read_inner().key_actions.held.get(key).map(|row| row.action.clone())
    }
}

fn stored_row(key: &KeyAddress, row: &KeyRow) -> PersistableKeyAction {
    PersistableKeyAction { key: *key, action: row.action.clone(), own_standin: row.own_standin }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableKeyActionsSlice {
    let rows = inner.key_actions.held.iter();
    PersistableKeyActionsSlice {
        keys: rows.map(|(key, row)| stored_row(key, row)).collect(),
    }
}

pub(crate) fn decode_key_actions(bytes: &[u8]) -> Result<PersistableKeyActionsSlice, StoreError> {
    let slice = decode_versioned_slice::<PersistableKeyActionsSlice>(bytes, KEY_ACTIONS_SLICE_VERSION)
        .map_err(|e| StoreError::Backend(e.to_string()))?;
    let possible = slice.keys.iter().all(|row| is_possible(&row.key, &row.action));
    let ordered = slice.keys.windows(2).all(|pair| matches!(pair, [one, next] if one.key < next.key));
    if possible && ordered && slice.keys.len() <= MAX_KEY_ACTIONS {
        Ok(slice)
    } else {
        Err(StoreError::Backend("key actions refused: an impossible row".to_string()))
    }
}

pub(crate) fn hydrate_key_actions_inner(inner: &mut Inner, slice: &PersistableKeyActionsSlice) {
    inner.key_actions.held.clear();
    let rows = slice.keys.iter();
    let rows = rows.map(|row| (row.key, KeyRow { action: row.action.clone(), own_standin: row.own_standin }));
    inner.key_actions.held.extend(rows);
    inner.note_key_actions();
}

#[cfg(test)]
pub(super) mod tests;
