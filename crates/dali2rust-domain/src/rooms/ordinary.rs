use dali2rust_contracts::msg::RoomVerb;

use super::{OffOrder, Room, RoomRow};
use crate::key_actions::{KeyAction, KeyCommands, KeyEffect, KeyStep, KeyTarget, KeyVerb, MAX_KEY_STEPS, MAX_KEY_TARGETS};

const TAKES: usize = if MAX_KEY_STEPS < MAX_KEY_TARGETS { MAX_KEY_STEPS } else { MAX_KEY_TARGETS };

impl Room {
    #[must_use]
    pub fn ordinary_action(&self, verb: RoomVerb) -> Option<KeyAction> {
        let rows = self.rows_a_key_takes();
        let lights: Vec<KeyStep> = rows.iter().filter_map(|row| Some(step(row, KeyVerb::Level(row.usual?)))).collect();
        let first = rows.iter().find(|row| row.usual.is_some()).map(|row| KeyTarget::from(row.target));
        let mut goes_out: Vec<KeyStep> = rows.iter().map(|row| step(row, KeyVerb::Off)).collect();
        if self.off_order == OffOrder::Reversed {
            goes_out.reverse();
        }
        match verb {
            RoomVerb::Off => (!goes_out.is_empty()).then(|| commands(None, goes_out, Vec::new())),
            RoomVerb::DimAlternate => (!rows.is_empty()).then(|| dims(&rows)),
            RoomVerb::On | RoomVerb::UsualOn => first.map(|_| commands(None, lights, Vec::new())),
            RoomVerb::Toggle => first.map(|first| commands(Some(first), goes_out, lights)),
        }
    }

    fn rows_a_key_takes(&self) -> Vec<&RoomRow> {
        let takes_all = self.rows.len() <= TAKES || self.rows.iter().all(|row| row.usual.is_none());
        self.rows.iter().filter(|row| takes_all || row.usual.is_some()).take(TAKES).collect()
    }
}

fn step(row: &RoomRow, verb: KeyVerb) -> KeyStep {
    KeyStep::Light { target: row.target.into(), verb }
}

const fn commands(depends_on: Option<KeyTarget>, lit: Vec<KeyStep>, dark: Vec<KeyStep>) -> KeyAction {
    KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(KeyCommands { depends_on, lit, dark, repeats: false }) }
}

fn dims(rows: &[&RoomRow]) -> KeyAction {
    KeyAction { targets: rows.iter().map(|row| row.target.into()).collect(), effect: KeyEffect::Dim }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dali::dev103::ButtonEvent;
    use crate::rooms::RoomTarget;

    const VERBS: [RoomVerb; 5] = [RoomVerb::Toggle, RoomVerb::On, RoomVerb::Off, RoomVerb::UsualOn, RoomVerb::DimAlternate];

    fn room(rows: &[(u8, Option<u8>)]) -> Room {
        let row = |(id, usual): &(u8, Option<u8>)| RoomRow {
            target: RoomTarget::Lamp { adapter_id: 0, id: *id },
            usual: *usual,
            night: None,
            pause_ms: None,
        };
        Room { rows: rows.iter().map(row).collect(), ..Room::named("Hall") }
    }

    const fn lamp(id: u8) -> KeyTarget {
        KeyTarget::Lamp { adapter_id: 0, id }
    }

    const fn told(id: u8, verb: KeyVerb) -> KeyStep {
        KeyStep::Light { target: lamp(id), verb }
    }

    #[test]
    fn a_toggle_lights_the_usual_column_and_puts_every_row_out() {
        let hall = room(&[(1, None), (2, Some(200)), (3, Some(40))]);
        let lights = vec![told(2, KeyVerb::Level(200)), told(3, KeyVerb::Level(40))];
        let goes_out = vec![told(3, KeyVerb::Off), told(2, KeyVerb::Off), told(1, KeyVerb::Off)];
        assert_eq!(hall.ordinary_action(RoomVerb::Toggle), Some(commands(Some(lamp(2)), goes_out.clone(), lights.clone())));
        assert_eq!(hall.ordinary_action(RoomVerb::On), Some(commands(None, lights, Vec::new())));
        assert_eq!(hall.ordinary_action(RoomVerb::UsualOn), hall.ordinary_action(RoomVerb::On));
        assert_eq!(hall.ordinary_action(RoomVerb::Off), Some(commands(None, goes_out.clone(), Vec::new())));
        let same = Room { off_order: OffOrder::Same, ..hall };
        assert_eq!(same.ordinary_action(RoomVerb::Off), Some(commands(None, goes_out.into_iter().rev().collect(), Vec::new())));
    }

    #[test]
    fn a_large_room_gives_the_rows_it_lights_and_a_key_can_hold_them() {
        let rows: Vec<(u8, Option<u8>)> = (0..20).map(|id| (id, (id >= 10).then_some(100))).collect();
        let hall = room(&rows);
        for verb in VERBS {
            let action = hall.ordinary_action(verb).expect("an action");
            assert!(action.every_target().all(|target| matches!(target, KeyTarget::Lamp { id: 10..=17, .. })), "{action:?}");
            let gesture = if verb == RoomVerb::DimAlternate { ButtonEvent::LongPressStart } else { ButtonEvent::ShortPress };
            assert_eq!(action.check(gesture.into()), Ok(()));
        }
    }

    #[test]
    fn a_room_with_nothing_to_light_gives_a_key_nothing_to_light() {
        assert_eq!(VERBS.map(|verb| room(&[]).ordinary_action(verb)), [const { None }; VERBS.len()]);
        let dark = room(&[(1, None)]);
        assert_eq!(dark.ordinary_action(RoomVerb::Toggle), None);
        assert_eq!(dark.ordinary_action(RoomVerb::On), None);
        assert!(dark.ordinary_action(RoomVerb::Off).is_some());
        let many = room(&(0..20).map(|id| (id, None)).collect::<Vec<_>>());
        let goes_out = many.ordinary_action(RoomVerb::Off).expect("the first of them go out");
        assert_eq!(goes_out.every_target().count(), TAKES);
        assert!(many.ordinary_action(RoomVerb::DimAlternate).is_some());
    }
}
