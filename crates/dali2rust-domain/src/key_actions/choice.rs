use dali2rust_contracts::msg::{DaliInputEventObservedEvent, InputEventKind};

use super::indicator::KeyPlace;

const LET_GO_MS: u64 = 1_000;

#[derive(Debug, Default)]
pub struct HushedKeys(Vec<(KeyPlace, u64)>);

impl HushedKeys {
    pub fn takes(&mut self, is_choosing: bool, event: &DaliInputEventObservedEvent, now_ms: u64) -> bool {
        self.0.retain(|(_, heard_ms)| now_ms.saturating_sub(*heard_ms) < LET_GO_MS);
        let Some(place) = pressed_at(event) else { return false };
        let held = self.0.iter().position(|(at, _)| *at == place).map(|at| self.0.swap_remove(at));
        let is_hushed = is_choosing || held.is_some();
        if is_hushed {
            self.0.push((place, now_ms));
        }
        is_hushed
    }
}

fn pressed_at(event: &DaliInputEventObservedEvent) -> Option<KeyPlace> {
    if event.typed != InputEventKind::Button {
        return None;
    }
    let registry_adapter_id = event.registry_adapter_id;
    Some(KeyPlace { registry_adapter_id, short_address: event.short_address?, instance_number: event.instance_number? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(instance_number: u8, typed: InputEventKind) -> DaliInputEventObservedEvent {
        DaliInputEventObservedEvent {
            registry_adapter_id: 0,
            scheme: 1,
            short_address: Some(5),
            device_group: None,
            instance_group: None,
            instance_number: Some(instance_number),
            instance_type: Some(1),
            event_info: 0,
            typed,
            typed_value: 0,
            observed_at_ms: 0,
            observed_at_mono_ms: 0,
            heard_passive: false,
        }
    }

    #[test]
    fn the_key_that_was_chosen_is_hushed_until_it_is_let_go() {
        let (mut hushed, key, other) = (HushedKeys::default(), heard(1, InputEventKind::Button), heard(2, InputEventKind::Button));
        assert!(!hushed.takes(false, &key, 0));
        assert!(hushed.takes(true, &key, 100));
        assert!(!hushed.takes(false, &other, 200), "another key acts at once");
        assert!(hushed.takes(false, &key, 1_099), "the rest of the same press");
        assert!(hushed.takes(false, &key, 2_098), "and it is still held");
        assert!(!hushed.takes(false, &key, 3_098));
        assert!(!hushed.takes(false, &key, 3_099));
    }

    #[test]
    fn a_sensor_is_never_taken_for_a_key() {
        let mut hushed = HushedKeys::default();
        assert!(!hushed.takes(true, &heard(1, InputEventKind::Occupancy), 0));
        let nameless = DaliInputEventObservedEvent { short_address: None, ..heard(1, InputEventKind::Button) };
        assert!(!hushed.takes(true, &nameless, 0));
    }
}
