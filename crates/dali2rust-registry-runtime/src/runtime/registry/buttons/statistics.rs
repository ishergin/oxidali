use dali2rust_contracts::msg::{ButtonReadout, Dali103ButtonStatisticsReadEvent};
use dali2rust_domain::registry::ButtonStatisticsCopy;

use super::super::store::RegistryStore;
use super::HeldButton;

impl HeldButton {
    pub(super) fn statistics_if_same(&mut self, readout: &ButtonReadout) -> Option<Box<ButtonStatisticsCopy>> {
        self.statistics.take().filter(|_| self.readout.identity.serial == readout.identity.serial)
    }
}

impl RegistryStore {
    pub(crate) fn apply_button_statistics(&self, read: &Dali103ButtonStatisticsReadEvent, now_ms: u64) -> bool {
        let mut inner = self.write_inner();
        let button = inner.buttons.held.get_mut(&(read.registry_adapter_id, read.short_address));
        let copy = ButtonStatisticsCopy { read_at_ms: now_ms, counters: read.counters };
        button.map(|button| button.statistics = Some(Box::new(copy))).is_some()
    }

    pub fn button_statistics(&self, adapter_id: u8, short_address: u8) -> Option<ButtonStatisticsCopy> {
        let inner = self.read_inner();
        inner.buttons.held.get(&(adapter_id, short_address))?.statistics.as_deref().copied()
    }
}

#[cfg(test)]
mod tests;
