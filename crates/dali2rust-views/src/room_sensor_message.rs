use std::borrow::Cow;

use dali2rust_contracts::msg::SensorHeard;
use dali2rust_domain::rooms::sensors::MqttSensor;
use serde_json::Value;

use crate::json_depth::json_too_deep;

#[must_use]
pub fn heard_by(sensor: &MqttSensor, (payload, is_cut): (&[u8], bool)) -> (SensorHeard, String) {
    let itself = || String::from_utf8_lossy(payload).trim().to_owned();
    if is_cut {
        return (SensorHeard::TooLong, itself());
    }
    let Some(word) = word_in(payload, sensor.key.as_deref()) else {
        return (if sensor.key.is_some() { SensorHeard::NoSuchKey } else { SensorHeard::NeitherWord }, itself());
    };
    let heard = if word == sensor.somebody.as_str() {
        SensorHeard::Somebody
    } else if sensor.nobody.as_deref() == Some(&*word) {
        SensorHeard::Nobody
    } else {
        SensorHeard::NeitherWord
    };
    (heard, word.into_owned())
}

fn word_in<'a>(payload: &'a [u8], key: Option<&str>) -> Option<Cow<'a, str>> {
    let Some(key) = key else {
        return std::str::from_utf8(payload).ok().map(|text| text.trim().into());
    };
    if json_too_deep(payload) {
        return None;
    }
    let message: Value = serde_json::from_slice(payload).ok()?;
    match message.get(key)? {
        Value::String(word) => Some(word.trim().to_owned().into()),
        value @ (Value::Bool(_) | Value::Number(_)) => Some(value.to_string().into()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_depth::MAX_JSON_DEPTH;

    fn heard(key: Option<&str>, (somebody, nobody): (&str, Option<&str>), payload: &str) -> (SensorHeard, String) {
        let sensor = MqttSensor {
            topic: "hall/motion".to_owned(),
            key: key.map(str::to_owned),
            somebody: somebody.to_owned(),
            nobody: nobody.map(str::to_owned),
        };
        heard_by(&sensor, (payload.as_bytes(), false))
    }

    fn said(heard: SensorHeard, word: &str) -> (SensorHeard, String) {
        (heard, word.to_owned())
    }

    #[test]
    fn a_whole_message_is_compared_as_a_word_without_the_spaces_around_it() {
        let words = ("ON", Some("OFF"));
        assert_eq!(heard(None, words, "ON"), said(SensorHeard::Somebody, "ON"));
        assert_eq!(heard(None, words, " OFF\n"), said(SensorHeard::Nobody, "OFF"));
        assert_eq!(heard(None, words, "on"), said(SensorHeard::NeitherWord, "on"));
        assert_eq!(heard(None, words, ""), said(SensorHeard::NeitherWord, ""));
        assert_eq!(heard(None, ("ON", None), "OFF"), said(SensorHeard::NeitherWord, "OFF"));
    }

    #[test]
    fn a_key_of_a_json_message_gives_a_text_a_yes_or_no_or_a_number() {
        let motion = |payload| heard(Some("occupancy"), ("true", Some("false")), payload);
        assert_eq!(motion(r#"{"battery":97,"occupancy":true}"#), said(SensorHeard::Somebody, "true"));
        assert_eq!(motion(r#"{"occupancy":false}"#), said(SensorHeard::Nobody, "false"));
        assert_eq!(motion(r#"{"occupancy":"true"}"#), said(SensorHeard::Somebody, "true"));
        assert_eq!(motion(r#"{"occupancy":2}"#), said(SensorHeard::NeitherWord, "2"));
        assert_eq!(heard(Some("people"), ("1", Some("0")), r#"{"people":1}"#), said(SensorHeard::Somebody, "1"));
        assert_eq!(heard(Some("people"), ("1", Some("0")), r#"{"people":0}"#), said(SensorHeard::Nobody, "0"));
    }

    #[test]
    fn a_message_without_the_key_or_that_is_no_json_shows_itself() {
        let motion = |payload| heard(Some("occupancy"), ("true", Some("false")), payload);
        for payload in [r#"{"battery":97}"#, r#"{"occupancy":null}"#, r#"{"occupancy":[true]}"#, "{\"occupancy\":tr", "true", "[]"] {
            assert_eq!(motion(payload), said(SensorHeard::NoSuchKey, payload));
        }
        let deep = format!("{}{}", "[".repeat(MAX_JSON_DEPTH + 1), "]".repeat(MAX_JSON_DEPTH + 1));
        assert_eq!(motion(&deep), said(SensorHeard::NoSuchKey, &deep));
    }

    #[test]
    fn a_message_that_is_no_text_is_neither_word() {
        let sensor = MqttSensor { topic: "t".to_owned(), key: None, somebody: "ON".to_owned(), nobody: None };
        assert_eq!(heard_by(&sensor, (&[0xFF, b'O'], false)), (SensorHeard::NeitherWord, "\u{FFFD}O".to_owned()));
    }

    #[test]
    fn a_message_of_which_only_the_beginning_came_is_not_read() {
        let hall = MqttSensor { topic: "t".to_owned(), key: None, somebody: "ON".to_owned(), nobody: None };
        let by_key = MqttSensor { key: Some("occupancy".to_owned()), ..hall.clone() };
        assert_eq!(heard_by(&hall, (b"ON", true)), said(SensorHeard::TooLong, "ON"));
        assert_eq!(heard_by(&by_key, (br#"{"occupancy":"ON"}"#, true)), said(SensorHeard::TooLong, r#"{"occupancy":"ON"}"#));
    }
}
