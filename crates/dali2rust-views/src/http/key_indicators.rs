use dali2rust_contracts::msg::KeyIndicatorShows;
use dali2rust_domain::key_actions::indicator::{KeyIndicator, INDICATOR_GESTURES};
use dali2rust_domain::key_actions::KeyGesture;
use serde::Serialize;
use serde_json::{Map, Value};

const MODE: &str = "mode";
const GESTURE: &str = "gesture";
const CHANNEL: &str = "channel";

pub const KEY_INDICATOR_WRITABLE: [&str; 3] = [MODE, GESTURE, CHANNEL];
pub const KEY_INDICATOR_READ_ONLY: [&str; 2] = ["instance", "lit"];

const NONE: &str = "none";
const LIGHT: &str = "light";
const OWN: &str = "own";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct KeyIndicatorDto {
    pub instance: u8,
    pub mode: &'static str,
    pub gesture: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    pub lit: Option<bool>,
}

impl KeyIndicatorDto {
    #[must_use]
    pub const fn new(instance: u8, indicator: &KeyIndicator, lit: Option<bool>) -> Self {
        let mode = match indicator.shows {
            KeyIndicatorShows::Light => LIGHT,
            KeyIndicatorShows::Own { .. } => OWN,
        };
        Self { instance, mode, gesture: indicator.gesture.name(), channel: indicator.channel(), lit }
    }

    #[must_use]
    pub const fn off(instance: u8) -> Self {
        let [default, ..] = INDICATOR_GESTURES;
        Self { instance, mode: NONE, gesture: default.name(), channel: None, lit: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyIndicatorSave {
    pub gesture: KeyGesture,
    pub shows: Option<KeyIndicatorShows>,
}

pub fn parse_key_indicator(body: &Map<String, Value>) -> Result<KeyIndicatorSave, &'static str> {
    let mode = body.get(MODE).and_then(Value::as_str).ok_or(MODE)?;
    let gesture = match body.get(GESTURE) {
        None => INDICATOR_GESTURES[0],
        Some(name) => name.as_str().and_then(KeyGesture::from_name).ok_or(GESTURE)?,
    };
    let channel = match body.get(CHANNEL) {
        None | Some(Value::Null) => None,
        Some(number) => Some(number.as_u64().and_then(|number| u8::try_from(number).ok()).ok_or(CHANNEL)?),
    };
    let shows = match mode {
        NONE => None,
        LIGHT => Some(KeyIndicatorShows::Light),
        OWN => Some(KeyIndicatorShows::Own { channel }),
        _ => return Err(MODE),
    };
    if mode != OWN && channel.is_some() {
        return Err(CHANNEL);
    }
    if !INDICATOR_GESTURES.contains(&gesture) {
        return Err(GESTURE);
    }
    if shows.is_some_and(|shows| KeyIndicator::of(gesture, shows).is_none()) {
        return Err(CHANNEL);
    }
    Ok(KeyIndicatorSave { gesture, shows })
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::dali::dev103::ButtonEvent;
    use serde_json::json;

    use super::*;

    const PRESS: KeyGesture = KeyGesture::Button(ButtonEvent::ShortPress);
    const HOLD: KeyGesture = KeyGesture::Button(ButtonEvent::LongPressStart);

    fn parsed(body: Value) -> Result<KeyIndicatorSave, &'static str> {
        parse_key_indicator(body.as_object().expect("an object"))
    }

    #[test]
    fn a_row_says_the_channel_only_when_the_state_is_shared() {
        let row = |shows| {
            let indicator = KeyIndicator::of(HOLD, shows).expect("an indicator");
            serde_json::to_value(KeyIndicatorDto::new(2, &indicator, Some(true))).expect("json")
        };
        let light = json!({ "instance": 2, "mode": "light", "gesture": "long_press_start", "lit": true });
        assert_eq!(row(KeyIndicatorShows::Light), light);
        let own = json!({ "instance": 2, "mode": "own", "gesture": "long_press_start", "lit": true });
        assert_eq!(row(KeyIndicatorShows::Own { channel: None }), own);
        let shared = json!({ "instance": 2, "mode": "own", "gesture": "long_press_start", "channel": 4, "lit": true });
        assert_eq!(row(KeyIndicatorShows::Own { channel: Some(4) }), shared);
        let off = json!({ "instance": 0, "mode": "none", "gesture": "short_press", "lit": null });
        assert_eq!(serde_json::to_value(KeyIndicatorDto::off(0)).expect("json"), off);
    }

    #[test]
    fn a_body_goes_by_a_press_unless_it_names_another_gesture() {
        let save = |gesture, shows| Ok(KeyIndicatorSave { gesture, shows });
        assert_eq!(parsed(json!({ "mode": "light" })), save(PRESS, Some(KeyIndicatorShows::Light)));
        assert_eq!(parsed(json!({ "mode": "none" })), save(PRESS, None));
        let own = |channel| Some(KeyIndicatorShows::Own { channel });
        assert_eq!(parsed(json!({ "mode": "own", "gesture": "long_press_start" })), save(HOLD, own(None)));
        assert_eq!(parsed(json!({ "mode": "own", "gesture": "short_press", "channel": 4 })), save(PRESS, own(Some(4))));
    }

    #[test]
    fn a_body_that_makes_no_indicator_is_refused_by_the_name_of_its_field() {
        for (body, field) in [
            (json!({}), "mode"),
            (json!({ "mode": "blink" }), "mode"),
            (json!({ "mode": "light", "gesture": "press" }), "gesture"),
            (json!({ "mode": "light", "gesture": 1 }), "gesture"),
            (json!({ "mode": "light", "channel": 4 }), "channel"),
            (json!({ "mode": "own", "channel": 255 }), "channel"),
            (json!({ "mode": "own", "channel": "4" }), "channel"),
        ] {
            assert_eq!(parsed(body.clone()), Err(field), "{body}");
        }
    }
}
