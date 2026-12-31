use dali2rust_contracts::msg::{KeyAddress, KeyRoom, RoomVerb};

use super::KeyGesture;
use crate::dali::dev103::ButtonEvent;
use crate::rooms::{is_a_room_id, WHOLE_HOUSE};

const fn is_for_a_hold(verb: RoomVerb) -> bool {
    matches!(verb, RoomVerb::DimAlternate)
}

#[must_use]
pub fn takes_a_room(gesture: KeyGesture, room: &KeyRoom) -> bool {
    let fits = |event| !is_for_a_hold(room.verb) || event == ButtonEvent::LongPressStart;
    names_a_place(room) && gesture.button().is_some_and(fits)
}

#[must_use]
pub const fn names_a_place(room: &KeyRoom) -> bool {
    is_a_room_id(room.room_id) || room.room_id == WHOLE_HOUSE && room.verb.is_of_the_night()
}

#[must_use]
pub fn is_pressed_by((key, room): (&KeyAddress, &KeyRoom), device: (u8, u8), instance_number: u8, event: ButtonEvent) -> bool {
    let is_held = is_for_a_hold(room.verb);
    let gesture = KeyGesture::from_code(key.gesture);
    let here = key.device() == device && key.instance_number == instance_number;
    let is_made = |gesture: KeyGesture| gesture.made_by(is_held).any(|made| made == event) || is_held && event == ButtonEvent::LongPressStop;
    here && gesture.is_some_and(is_made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms::{FIRST_ROOM_ID, LAST_ROOM_ID};

    const DEVICE: (u8, u8) = (0, 5);

    fn key(event: ButtonEvent) -> KeyAddress {
        let gesture = KeyGesture::Button(event).code();
        KeyAddress { registry_adapter_id: DEVICE.0, short_address: DEVICE.1, instance_number: 1, gesture }
    }

    const fn room(verb: RoomVerb) -> KeyRoom {
        KeyRoom { room_id: FIRST_ROOM_ID, verb }
    }

    #[test]
    fn a_room_fits_a_press_and_its_dimming_only_a_hold() {
        let takes = |event, verb| takes_a_room(KeyGesture::Button(event), &room(verb));
        assert!(takes(ButtonEvent::ShortPress, RoomVerb::Toggle) && takes(ButtonEvent::LongPressStart, RoomVerb::Off));
        assert!(takes(ButtonEvent::LongPressStart, RoomVerb::DimAlternate));
        assert!(!takes(ButtonEvent::ShortPress, RoomVerb::DimAlternate));
        assert!(!takes_a_room(KeyGesture::Turn, &room(RoomVerb::Toggle)));
        let of_no_room = KeyRoom { room_id: LAST_ROOM_ID + 1, verb: RoomVerb::On };
        assert!(!takes_a_room(KeyGesture::Button(ButtonEvent::ShortPress), &of_no_room));
    }

    #[test]
    fn only_the_night_is_told_to_the_whole_house() {
        let whole = |verb| takes_a_room(KeyGesture::Button(ButtonEvent::LongPressStart), &KeyRoom { room_id: WHOLE_HOUSE, verb });
        assert_eq!(RoomVerb::ALL.map(whole), RoomVerb::ALL.map(RoomVerb::is_of_the_night));
        assert!(takes_a_room(KeyGesture::Button(ButtonEvent::ShortPress), &room(RoomVerb::GoodNight)));
    }

    #[test]
    fn a_key_hears_its_own_gesture_of_its_own_device() {
        let hears = |at, verb, event| is_pressed_by((&key(at), &room(verb)), DEVICE, 1, event);
        assert!(hears(ButtonEvent::ShortPress, RoomVerb::Toggle, ButtonEvent::ShortPress));
        assert!(!hears(ButtonEvent::ShortPress, RoomVerb::Toggle, ButtonEvent::DoublePress));
        assert!(!hears(ButtonEvent::ShortPress, RoomVerb::Toggle, ButtonEvent::LongPressRepeat));
        assert!(hears(ButtonEvent::LongPressStart, RoomVerb::DimAlternate, ButtonEvent::LongPressStart));
        assert!(hears(ButtonEvent::LongPressStart, RoomVerb::DimAlternate, ButtonEvent::LongPressRepeat));
        assert!(!hears(ButtonEvent::LongPressStart, RoomVerb::On, ButtonEvent::LongPressRepeat));
        assert!(hears(ButtonEvent::LongPressStart, RoomVerb::DimAlternate, ButtonEvent::LongPressStop));
        assert!(!hears(ButtonEvent::LongPressStart, RoomVerb::On, ButtonEvent::LongPressStop));
        assert!(
            hears(ButtonEvent::Press, RoomVerb::Toggle, ButtonEvent::DoublePress),
            "IEC 62386-301 tells the second press as a double one"
        );
        let pressed = (&key(ButtonEvent::ShortPress), &room(RoomVerb::Toggle));
        assert!(!is_pressed_by(pressed, DEVICE, 2, ButtonEvent::ShortPress));
        assert!(!is_pressed_by(pressed, (DEVICE.0, DEVICE.1 + 1), 1, ButtonEvent::ShortPress));
    }
}
