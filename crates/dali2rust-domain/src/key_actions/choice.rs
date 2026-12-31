use dali2rust_contracts::msg::{DaliInputEventObservedEvent, InputEventKind};

use super::indicator::KeyPlace;
use crate::dali::dev103::ButtonEvent;

const LONGEST_HOLD_MS: u64 = 60_000;
const LONGEST_PAUSE_MS: u64 = 2_000;

#[derive(Debug)]
struct Hushed {
    place: KeyPlace,
    made: ButtonEvent,
    until_ms: u64,
}

#[derive(Debug, Default)]
pub struct HushedKeys(Vec<Hushed>);

impl HushedKeys {
    pub fn takes(&mut self, is_choosing: bool, event: &DaliInputEventObservedEvent, now_ms: u64) -> bool {
        let Some((place, made)) = pressed_at(event) else { return false };
        self.0.retain(|press| press.until_ms > now_ms);
        let before = self.0.iter().position(|press| press.place == place).map(|at| self.0.swap_remove(at).made);
        let is_hushed = is_choosing || before.is_some_and(|before| is_of_the_same_press(before, made));
        if is_hushed {
            self.0.push(Hushed { place, made, until_ms: now_ms + longest_wait_ms(made) });
        }
        is_hushed
    }
}

const fn longest_wait_ms(made: ButtonEvent) -> u64 {
    match made {
        ButtonEvent::Press | ButtonEvent::LongPressStart | ButtonEvent::LongPressRepeat | ButtonEvent::ButtonStuck => LONGEST_HOLD_MS,
        _ => LONGEST_PAUSE_MS,
    }
}

// IEC 62386-301 §9.4
const fn is_of_the_same_press(before: ButtonEvent, made: ButtonEvent) -> bool {
    match before {
        ButtonEvent::Press => !matches!(made, ButtonEvent::Press),
        ButtonEvent::LongPressStart | ButtonEvent::LongPressRepeat | ButtonEvent::ButtonStuck => {
            matches!(made, ButtonEvent::LongPressRepeat | ButtonEvent::ButtonStuck) || ends_a_hold(made)
        }
        ButtonEvent::LongPressStop | ButtonEvent::ButtonFree => ends_a_hold(made),
        ButtonEvent::Release => {
            matches!(made, ButtonEvent::ShortPress | ButtonEvent::DoublePress | ButtonEvent::LongPressStop | ButtonEvent::ButtonFree)
        }
        ButtonEvent::ShortPress | ButtonEvent::DoublePress => matches!(made, ButtonEvent::Release),
    }
}

const fn ends_a_hold(made: ButtonEvent) -> bool {
    matches!(made, ButtonEvent::LongPressStop | ButtonEvent::Release | ButtonEvent::ButtonFree)
}

fn pressed_at(event: &DaliInputEventObservedEvent) -> Option<(KeyPlace, ButtonEvent)> {
    if event.typed != InputEventKind::Button {
        return None;
    }
    let registry_adapter_id = event.registry_adapter_id;
    let place = KeyPlace { registry_adapter_id, short_address: event.short_address?, instance_number: event.instance_number? };
    Some((place, ButtonEvent::from_info(event.typed_value)?))
}

#[cfg(test)]
mod tests {
    use crate::dali::dev103::ButtonEvent as Made;

    use super::*;

    fn made(instance_number: u8, made: ButtonEvent) -> DaliInputEventObservedEvent {
        DaliInputEventObservedEvent { typed_value: made.code(), ..heard(instance_number, InputEventKind::Button) }
    }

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

    fn heard_after_the_choice(chosen_by: ButtonEvent, then: &[ButtonEvent]) -> Vec<bool> {
        let mut hushed = HushedKeys::default();
        assert!(hushed.takes(true, &made(1, chosen_by), 0));
        then.iter().map(|event| hushed.takes(false, &made(1, *event), 1)).collect()
    }

    #[test]
    fn a_choice_takes_the_whole_press_and_nothing_of_the_next_one() {
        let presses: [(Made, &[Made], &[bool]); 8] = [
            (Made::ShortPress, &[Made::ShortPress], &[false]),
            (Made::Press, &[Made::Release, Made::ShortPress, Made::Press], &[true, true, false]),
            (Made::Press, &[Made::ShortPress, Made::Release, Made::Release], &[true, true, false]),
            (Made::Press, &[Made::Press], &[false]),
            (Made::LongPressStart, &[Made::LongPressRepeat, Made::LongPressStop, Made::Release, Made::LongPressStart], &[true, true, true, false]),
            (Made::LongPressStart, &[Made::ShortPress], &[false]),
            (Made::Press, &[Made::Release, Made::DoublePress, Made::DoublePress], &[true, true, false]),
            (Made::ButtonStuck, &[Made::ButtonFree, Made::Release, Made::ShortPress], &[true, true, true]),
        ];
        for (chosen_by, then, hushed) in presses {
            assert_eq!(heard_after_the_choice(chosen_by, then), hushed, "{chosen_by:?} then {then:?}");
        }
    }

    #[test]
    fn the_end_of_a_press_that_was_never_heard_does_not_hush_the_key_for_good() {
        let mut hushed = HushedKeys::default();
        let (start, repeat) = (made(1, ButtonEvent::LongPressStart), made(1, ButtonEvent::LongPressRepeat));
        assert!(hushed.takes(true, &start, 0));
        assert!(!hushed.takes(false, &made(2, ButtonEvent::ShortPress), 1), "another key acts at once");
        assert!(hushed.takes(false, &repeat, LONGEST_HOLD_MS - 1));
        assert!(!hushed.takes(false, &repeat, 2 * LONGEST_HOLD_MS - 1));
        assert!(hushed.takes(true, &made(1, ButtonEvent::Release), 0));
        assert!(!hushed.takes(false, &made(1, ButtonEvent::ShortPress), LONGEST_PAUSE_MS));
        assert!(hushed.takes(true, &start, 5) && hushed.takes(true, &start, 6), "a choice hushes every press");
    }

    #[test]
    fn a_sensor_is_never_taken_for_a_key() {
        let mut hushed = HushedKeys::default();
        assert!(!hushed.takes(true, &heard(1, InputEventKind::Occupancy), 0));
        let nameless = DaliInputEventObservedEvent { short_address: None, ..heard(1, InputEventKind::Button) };
        assert!(!hushed.takes(true, &nameless, 0));
    }
}
