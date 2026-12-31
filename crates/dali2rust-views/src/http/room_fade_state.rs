use dali2rust_contracts::msg::FadeWrite;
use dali2rust_domain::rooms::{LampFade, RoomFade};
use serde::Serialize;
use serde_json::{Map, Value};

use super::json_node::Node;

pub const FADE_FIELDS: &[&str] = &["fade_time_ms", "extended_fade_time_ms", "fade_rate"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomFadeDto {
    pub lamps: Vec<LampFadeDto>,
    pub channels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LampFadeDto {
    pub adapter_id: u8,
    pub id: u8,
    pub short_address: Option<u8>,
    pub fade_time_ms: Option<u32>,
    pub extended_fade_time_ms: Option<u32>,
    pub has_extended_fade_time: Option<bool>,
    pub fade_rate: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrongFade {
    Nothing,
    Beyond { field: &'static str, least: u32, most: u32 },
}

impl From<RoomFade> for RoomFadeDto {
    fn from(room: RoomFade) -> Self {
        Self { lamps: room.lamps.iter().map(LampFadeDto::from).collect(), channels: room.channels }
    }
}

impl From<&LampFade> for LampFadeDto {
    fn from(lamp: &LampFade) -> Self {
        Self {
            adapter_id: lamp.lamp.adapter_id,
            id: lamp.lamp.id,
            short_address: lamp.short_address,
            fade_time_ms: lamp.fade_time_ms,
            extended_fade_time_ms: lamp.extended_fade_time_ms,
            has_extended_fade_time: lamp.has_extended_fade_time(),
            fade_rate: lamp.fade_rate,
        }
    }
}

pub fn parse_fade(body: &Map<String, Value>) -> Result<FadeWrite, WrongFade> {
    let node = Node::body(body);
    let within = |field: &'static str, (least, most): (u32, u32)| {
        let beyond = WrongFade::Beyond { field, least, most };
        let told: Option<u32> = node.number_or_null(field).map_err(|_| beyond)?;
        if told.is_some_and(|value| !(least..=most).contains(&value)) { Err(beyond) } else { Ok(told) }
    };
    let rates = (u32::from(*FadeWrite::RATES.start()), u32::from(*FadeWrite::RATES.end()));
    let fade = FadeWrite {
        fade_time_ms: within("fade_time_ms", (0, FadeWrite::LONGEST_MS))?,
        extended_fade_time_ms: within("extended_fade_time_ms", (0, FadeWrite::LONGEST_EXTENDED_MS))?,
        fade_rate: within("fade_rate", rates)?.and_then(|rate| u8::try_from(rate).ok()),
    };
    if fade.is_empty() { Err(WrongFade::Nothing) } else { Ok(fade) }
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::rooms::RoomLamp;
    use serde_json::json;

    use super::*;

    fn read(body: Value) -> Result<FadeWrite, WrongFade> {
        parse_fade(body.as_object().expect("an object"))
    }

    fn beyond(field: &'static str, least: u32, most: u32) -> Result<FadeWrite, WrongFade> {
        Err(WrongFade::Beyond { field, least, most })
    }

    #[test]
    fn a_value_left_out_or_null_stays_as_it_is() {
        let rate = FadeWrite { fade_rate: Some(7), ..FadeWrite::default() };
        assert_eq!(read(json!({ "fade_rate": 7 })), Ok(rate));
        assert_eq!(read(json!({ "fade_time_ms": null, "extended_fade_time_ms": null, "fade_rate": 7 })), Ok(rate));
        assert_eq!(read(json!({})), Err(WrongFade::Nothing));
        assert_eq!(read(json!({ "fade_time_ms": null, "extended_fade_time_ms": null, "fade_rate": null })), Err(WrongFade::Nothing));
    }

    #[test]
    fn every_value_is_held_to_the_bounds_of_the_standard() {
        let whole = FadeWrite { fade_time_ms: Some(90_500), extended_fade_time_ms: Some(960_000), fade_rate: Some(15) };
        assert_eq!(read(json!({ "fade_time_ms": 90_500, "extended_fade_time_ms": 960_000, "fade_rate": 15 })), Ok(whole));
        let least = FadeWrite { fade_time_ms: Some(0), extended_fade_time_ms: Some(0), fade_rate: Some(1) };
        assert_eq!(read(json!({ "fade_time_ms": 0, "extended_fade_time_ms": 0, "fade_rate": 1 })), Ok(least));
        assert_eq!(read(json!({ "fade_time_ms": 90_501 })), beyond("fade_time_ms", 0, 90_500));
        assert_eq!(read(json!({ "extended_fade_time_ms": 960_001 })), beyond("extended_fade_time_ms", 0, 960_000));
        assert_eq!(read(json!({ "fade_rate": 0 })), beyond("fade_rate", 1, 15));
        assert_eq!(read(json!({ "fade_rate": 16 })), beyond("fade_rate", 1, 15));
        assert_eq!(read(json!({ "fade_rate": "7" })), beyond("fade_rate", 1, 15));
    }

    #[test]
    fn a_lamp_is_shown_with_what_it_holds_and_whether_it_has_the_extended_time() {
        let lamp = RoomLamp { adapter_id: 1, id: 4 };
        let old = LampFade { lamp, short_address: Some(9), fade_time_ms: Some(700), extended_fade_time_ms: None, version: Some(1), fade_rate: None };
        let new = LampFade { version: Some(8), ..old };
        let unread = LampFade { version: None, short_address: None, fade_time_ms: None, ..old };
        let read_back = LampFade { extended_fade_time_ms: Some(0), ..old };
        let room = RoomFade { lamps: vec![old, new, unread, read_back], channels: vec![5] };
        let told = serde_json::to_value(RoomFadeDto::from(room)).expect("json");
        assert_eq!(told["channels"], json!([5]));
        let first = json!({
            "adapter_id": 1, "id": 4, "short_address": 9, "fade_time_ms": 700, "extended_fade_time_ms": null,
            "has_extended_fade_time": false, "fade_rate": null,
        });
        assert_eq!(told["lamps"][0], first);
        let has = |at: usize| told["lamps"][at]["has_extended_fade_time"].clone();
        assert_eq!((has(1), has(2), has(3)), (json!(true), json!(null), json!(true)));
    }
}
