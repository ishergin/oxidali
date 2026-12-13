use std::borrow::Cow;
use std::fmt;
use std::marker::PhantomData;
use std::ops::RangeInclusive;

use serde::de::{Deserialize, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};

use super::protocol::Channel;

const HEX_DIGITS: usize = 4;
const ESCAPE_MARK_BYTES: usize = 2;
const SIMPLE_ESCAPE_BYTES: usize = 2;
const ESCAPE_BYTES: usize = ESCAPE_MARK_BYTES + HEX_DIGITS;
const SURROGATE_PAIR_BYTES: usize = 2 * ESCAPE_BYTES;
const HEX_RADIX: u32 = 16;
const HIGH_SURROGATES: RangeInclusive<u16> = 0xD800..=0xDBFF;
const LOW_SURROGATES: RangeInclusive<u16> = 0xDC00..=0xDFFF;

pub(super) fn request_fields(text: &str) -> Option<RequestFields<'_>> {
    let fields = serde_json::from_str::<Shaped<RequestFields<'_>>>(text).ok()?;
    every_value_fits_a_json_value(text).then_some(fields.0)
}

#[inline(never)]
fn every_value_fits_a_json_value(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let next = match byte {
            b'"' => string_end(bytes, at + 1),
            b'-' | b'0'..=b'9' => number_end(text, at),
            _ => Some(at + 1),
        };
        let Some(next) = next else {
            return false;
        };
        at = next;
    }
    true
}

fn string_end(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        at = match *bytes.get(at)? {
            b'"' => return Some(at + 1),
            b'\\' if bytes.get(at + 1) == Some(&b'u') => unicode_escape_end(bytes, at)?,
            b'\\' => at + SIMPLE_ESCAPE_BYTES,
            _ => at + 1,
        };
    }
}

fn unicode_escape_end(bytes: &[u8], at: usize) -> Option<usize> {
    let unit = escaped_unit(bytes, at)?;
    if LOW_SURROGATES.contains(&unit) {
        return None;
    }
    if !HIGH_SURROGATES.contains(&unit) {
        return Some(at + ESCAPE_BYTES);
    }
    let low = escaped_unit(bytes, at + ESCAPE_BYTES)?;
    LOW_SURROGATES.contains(&low).then_some(at + SURROGATE_PAIR_BYTES)
}

fn escaped_unit(bytes: &[u8], at: usize) -> Option<u16> {
    let escape = bytes.get(at..at + ESCAPE_BYTES)?;
    let digits = escape.strip_prefix(b"\\u")?;
    u16::from_str_radix(core::str::from_utf8(digits).ok()?, HEX_RADIX).ok()
}

fn number_end(text: &str, at: usize) -> Option<usize> {
    let token = text.get(at..)?;
    let length = token
        .bytes()
        .position(|byte| !matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
        .unwrap_or(token.len());
    let number = token.get(..length)?;
    serde_json::from_str::<f64>(number).ok().map(|_| at + length)
}

#[derive(Default)]
pub(super) struct RequestFields<'de> {
    pub(super) op: Text<'de>,
    pub(super) channels: Channels<'de>,
    pub(super) logs: Logs<'de>,
}

#[derive(Default)]
pub(super) struct Text<'de>(Option<Cow<'de, str>>);

impl Text<'_> {
    pub(super) fn name(&self) -> &str {
        self.0.as_deref().unwrap_or_default()
    }
}

#[derive(Default)]
pub(super) enum Channels<'de> {
    #[default]
    NotAList,
    Listed(Vec<Channel>),
    Unknown(Text<'de>),
}

#[derive(Default)]
pub(super) struct Logs<'de> {
    pub(super) min_level: Option<Text<'de>>,
}

trait Shape<'de>: Default {
    fn from_text(_text: Cow<'de, str>) -> Self {
        Self::default()
    }

    fn from_seq<A: SeqAccess<'de>>(mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Self::default())
    }

    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Self::default())
    }
}

impl<'de> Shape<'de> for Text<'de> {
    fn from_text(text: Cow<'de, str>) -> Self {
        Self(Some(text))
    }
}

impl<'de> Shape<'de> for Channels<'de> {
    fn from_seq<A: SeqAccess<'de>>(mut seq: A) -> Result<Self, A::Error> {
        let (mut listed, mut unknown) = (Vec::new(), None);
        while let Some(Shaped(entry)) = seq.next_element::<Shaped<Text<'de>>>()? {
            match Channel::parse(entry.name()) {
                Some(channel) if unknown.is_none() => listed.push(channel),
                None if unknown.is_none() => unknown = Some(entry),
                _ => {}
            }
        }
        Ok(unknown.map_or(Self::Listed(listed), Self::Unknown))
    }
}

impl<'de> Shape<'de> for Logs<'de> {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut logs = Self::default();
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::MinLevel => logs.min_level = Some(next_shaped(&mut map)?),
                _ => skip_value(&mut map)?,
            }
        }
        Ok(logs)
    }
}

impl<'de> Shape<'de> for RequestFields<'de> {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut fields = Self::default();
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::Op => fields.op = next_shaped(&mut map)?,
                Key::Channels => fields.channels = next_shaped(&mut map)?,
                Key::Logs => fields.logs = next_shaped(&mut map)?,
                Key::MinLevel | Key::Other => skip_value(&mut map)?,
            }
        }
        Ok(fields)
    }
}

fn skip_value<'de, A: MapAccess<'de>>(map: &mut A) -> Result<(), A::Error> {
    map.next_value::<IgnoredAny>().map(|_| ())
}

fn next_shaped<'de, T: Shape<'de>, A: MapAccess<'de>>(map: &mut A) -> Result<T, A::Error> {
    map.next_value::<Shaped<T>>().map(|shaped| shaped.0)
}

struct Shaped<T>(T);

impl<'de, T: Shape<'de>> Deserialize<'de> for Shaped<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ShapeVisitor(PhantomData)).map(Shaped)
    }
}

struct ShapeVisitor<T>(PhantomData<T>);

impl<'de, T: Shape<'de>> Visitor<'de> for ShapeVisitor<T> {
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<T, E> {
        Ok(T::default())
    }

    fn visit_i64<E: Error>(self, _: i64) -> Result<T, E> {
        Ok(T::default())
    }

    fn visit_u64<E: Error>(self, _: u64) -> Result<T, E> {
        Ok(T::default())
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<T, E> {
        Ok(T::default())
    }

    fn visit_unit<E: Error>(self) -> Result<T, E> {
        Ok(T::default())
    }

    fn visit_borrowed_str<E: Error>(self, text: &'de str) -> Result<T, E> {
        Ok(T::from_text(Cow::Borrowed(text)))
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<T, E> {
        Ok(T::from_text(Cow::Owned(text.to_owned())))
    }

    fn visit_string<E: Error>(self, text: String) -> Result<T, E> {
        Ok(T::from_text(Cow::Owned(text)))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<T, A::Error> {
        T::from_seq(seq)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::from_map(map)
    }
}

enum Key {
    Op,
    Channels,
    Logs,
    MinLevel,
    Other,
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_identifier(KeyVisitor)
    }
}

struct KeyVisitor;

impl Visitor<'_> for KeyVisitor {
    type Value = Key;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object key")
    }

    fn visit_str<E: Error>(self, key: &str) -> Result<Key, E> {
        Ok(match key {
            "op" => Key::Op,
            "channels" => Key::Channels,
            "logs" => Key::Logs,
            "min_level" => Key::MinLevel,
            _ => Key::Other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::request_fields;

    const HOLES: &[&str] = &[
        r#"{"op":"subscribe","channels":["groups"],"x":HOLE}"#,
        r#"{"op":HOLE,"channels":[]}"#,
        r#"{"op":"subscribe","channels":["groups",HOLE]}"#,
        r#"{"op":"subscribe","channels":[],"logs":{"min_level":HOLE}}"#,
        r#"{"op":"subscribe","channels":[],"logs":HOLE}"#,
        r#"{"HOLE":1}"#,
        r#"{"k":[{"a":HOLE}],"op":"unsubscribe"}"#,
        "HOLE",
        "[HOLE]",
    ];

    const PIECES: &[&str] = &[
        "1e400", "-1e400", "1e-400", "0e99999", "1E+308", "1.7976931348623157e309", "01", "1.", "1e", "-", "-0",
        "18446744073709551616", "1.5", r#""a""#, r#""\ud800""#, r#""\udc00""#, r#""𐀀""#,
        r#""\ud800A""#, r#""\ud800x""#, r#""\\ud800""#, r#""\"\ud800""#, r#""\q""#, r#""\u12""#,
        r#""é""#, "true", "nul", "null", "[]", "[1,]", "{}", r#"{"a":1e400}"#, r#"["\udfff"]"#, "\"\\ud800",
    ];

    #[test]
    fn a_frame_parses_exactly_when_a_json_value_would_hold_it() {
        for hole in HOLES {
            for piece in PIECES {
                let text = hole.replace("HOLE", piece);
                let tree = serde_json::from_str::<serde_json::Value>(&text).is_ok();
                assert_eq!(request_fields(&text).is_some(), tree, "{text}");
            }
        }
    }
}
