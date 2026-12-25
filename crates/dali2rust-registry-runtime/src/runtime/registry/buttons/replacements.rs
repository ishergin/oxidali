use std::collections::BTreeMap;

use dali2rust_contracts::msg::{ButtonReplacementIntentCommand, ErrorCode};
use dali2rust_domain::dali::db4b::ButtonSerial;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};

use super::super::persistence_slices::{PersistableButtonReplacement, ReplacementStage};
use super::super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};
use super::super::withheld_slices::BUTTONS;
use super::{DeviceKey, LAST_SHORT_ADDRESS};

const NOT_A_KNOWN_BUTTON: &str = "replacement_not_a_button";
const NOT_STORED: &str = "replacement_not_stored";

type Refusal = (ErrorCode, &'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Replacement {
    home: DeviceKey,
    left: u8,
    stage: ReplacementStage,
}

impl Replacement {
    fn left(&self) -> DeviceKey {
        (self.home.0, self.left)
    }

    fn is_awaited(&self) -> bool {
        self.stage == ReplacementStage::Awaited
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Replacements(BTreeMap<ButtonSerial, Replacement>);

impl Replacements {
    fn keep(&mut self, stays: impl Fn(&ButtonSerial, &Replacement) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|serial, replacement| stays(serial, replacement));
        self.0.len() != before
    }

    fn intend(&mut self, home: DeviceKey, left: u8, serial: ButtonSerial) -> bool {
        let wanted = Replacement { home, left, stage: ReplacementStage::Awaited };
        let over = self.keep(|at, known| known.home != home || known.is_awaited() && (known.left != left || *at == serial));
        self.0.insert(serial, wanted) != Some(wanted) || over
    }

    pub(super) fn finish(&mut self, home: DeviceKey, serial: ButtonSerial, stage: ReplacementStage) {
        self.keep(|known, replacement| replacement.home != home || *known == serial);
        if let Some(replacement) = self.0.get_mut(&serial) {
            replacement.stage = stage;
        }
    }

    pub(super) fn met(&mut self, at: DeviceKey, serial: ButtonSerial) -> bool {
        self.keep(|known, replacement| {
            let found = *known == serial;
            let in_place = replacement.home == at || replacement.left() == at && replacement.is_awaited();
            if found { in_place } else { replacement.home != at }
        })
    }

    pub(super) fn forget(&mut self, device: DeviceKey) -> bool {
        self.keep(|_, replacement| replacement.home != device && replacement.left() != device)
    }

    pub(super) fn leaving_a_device(&self) -> impl Iterator<Item = (DeviceKey, DeviceKey)> + '_ {
        let leaving = self.0.values().filter(|replacement| replacement.stage == ReplacementStage::LeavesItsDevice);
        leaving.map(|replacement| (replacement.home, replacement.left()))
    }

    pub(super) fn leave_nothing(&mut self) -> bool {
        let mut left_one = false;
        for replacement in self.0.values_mut().filter(|replacement| replacement.stage == ReplacementStage::LeavesItsDevice) {
            replacement.stage = ReplacementStage::Finished;
            left_one = true;
        }
        left_one
    }

    pub(super) fn forget_finished_from(&mut self, left: DeviceKey) -> bool {
        self.keep(|_, replacement| replacement.is_awaited() || replacement.left() != left)
    }

    fn abandon(&mut self, home: DeviceKey, left: DeviceKey) -> bool {
        self.keep(|_, replacement| !replacement.is_awaited() || (replacement.home, replacement.left()) != (home, left))
    }

    pub(super) fn awaited_at(&self, home: DeviceKey, serial: ButtonSerial) -> Option<DeviceKey> {
        let awaited = self.0.get(&serial).filter(|replacement| replacement.home == home && replacement.is_awaited());
        awaited.map(Replacement::left)
    }

    pub(super) fn between(&self, home: DeviceKey, left: DeviceKey) -> Option<(ButtonSerial, Replacement)> {
        let mut known = self.0.iter().filter(|(_, replacement)| (replacement.home, replacement.left()) == (home, left));
        known.next().map(|(serial, replacement)| (*serial, *replacement))
    }

    pub(super) fn stored(&self) -> impl Iterator<Item = PersistableButtonReplacement> + '_ {
        self.0.iter().map(|(serial, replacement)| PersistableButtonReplacement {
            serial: *serial,
            adapter_id: replacement.home.0,
            short_address: replacement.home.1,
            left_short_address: replacement.left,
            stage: replacement.stage,
        })
    }

    pub(super) fn restored(rows: &[PersistableButtonReplacement]) -> Option<Self> {
        let mut known = BTreeMap::new();
        for row in rows {
            let PersistableButtonReplacement { serial, adapter_id, short_address, left_short_address: left, stage } = *row;
            let addressed = usize::from(adapter_id) < MAX_DIRTY_ADAPTERS && short_address.max(left) <= LAST_SHORT_ADDRESS;
            let replacement = Replacement { home: (adapter_id, short_address), left, stage };
            if !addressed || known.insert(serial, replacement).is_some() {
                return None;
            }
        }
        Some(Self(known))
    }
}

impl Inner {
    fn newcomer_at(&self, home: DeviceKey, left: DeviceKey) -> Option<ButtonSerial> {
        let listed = self.buttons.at(left).filter(|_| self.input_devices.contains_key(&left));
        let recorded = || self.buttons.replacements.between(home, left).map(|(serial, _)| serial);
        match listed {
            Some(button) => Some(button.identity.serial),
            None if self.input_devices.contains_key(&left) => None,
            None => recorded(),
        }
    }
}

impl RegistryStore {
    pub(crate) fn intend_replacement(
        &self,
        intent: &ButtonReplacementIntentCommand,
        slices: Option<&dyn SliceStore>,
    ) -> Result<(), Refusal> {
        let [home, left] = [intent.short_address, intent.new_short_address].map(|short| (intent.registry_adapter_id, short));
        let mut inner = self.write_inner();
        let known = home != left && inner.buttons.at(home).is_some() && inner.input_devices.contains_key(&home);
        let serial = known.then(|| inner.newcomer_at(home, left)).flatten();
        let serial = serial.ok_or((ErrorCode::Conflict, NOT_A_KNOWN_BUTTON))?;
        let settled = inner.buttons.at(home).is_some_and(|button| button.identity.serial == serial);
        if settled || !inner.buttons.replacements.intend(home, left.1, serial) {
            return Ok(());
        }
        drop(inner);
        self.dirty.mark_buttons_dirty();
        if slices.is_none_or(|slices| self.stores_buttons_now(slices)) {
            return Ok(());
        }
        self.write_inner().buttons.replacements.abandon(home, left);
        Err((ErrorCode::Conflict, NOT_STORED))
    }

    fn stores_buttons_now(&self, slices: &dyn SliceStore) -> bool {
        if dali2rust_platform::flash_gate::firmware_write_open() || self.dirty.withheld.global(BUTTONS) {
            return false;
        }
        self.flush_buttons_if_dirty(slices);
        !self.dirty.unflushed(SliceKey::Buttons)
    }

    pub(crate) fn abandon_replacement(&self, home: DeviceKey, left: DeviceKey) {
        if self.write_inner().buttons.replacements.abandon(home, left) {
            self.dirty.mark_buttons_dirty();
        }
    }

    pub(crate) fn newcomer_replacing(&self, home: DeviceKey, left: DeviceKey) -> Option<ButtonSerial> {
        let inner = self.read_inner();
        let listed = inner.buttons.at(left).map(|button| button.identity.serial);
        let coming = listed.filter(|serial| inner.buttons.replacements.awaited_at(home, *serial) == Some(left));
        coming.or_else(|| inner.buttons.replacements.between(home, left).map(|(serial, _)| serial))
    }
}

#[cfg(test)]
pub(super) mod tests;
