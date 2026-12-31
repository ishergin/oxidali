use dali2rust_contracts::msg::{KeyAddress, KeyRoom, NightAdoptCommand, NightMarks, NightScope, NightSettingsSetCommand};
use dali2rust_domain::key_actions::{KeyGesture, MINUTES_PER_DAY};
use dali2rust_domain::rooms::night::{NightBegins, NightCause, NightClock, NightReadPort, NightReport, NightSettings, OwnNight, RoomSet, ScopeView, Turned};
use dali2rust_domain::rooms::{is_a_room_id, Rooms, WHOLE_HOUSE};
use dali2rust_platform::wall_clock::local_minute;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::json_node::Node;
use super::key_actions::{clock, minute};
use super::rooms_state::{RoomKeyDto, RoomsHttpState};

const WITH_THE_HOUSE: &str = "with_the_house";
const BY_ITSELF: &str = "by_itself";
const HOURS_FIELDS: &[&str] = &["not_before", "at_latest", "until_weekday", "until_weekend"];
const OWN_FIELDS: &[&str] = &["begins", "key", "hours", "dark_minutes", "takes_along"];
const KEY_FIELDS: &[&str] = &["adapter_id", "short_address", "instance", "gesture", "missing"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NightDto {
    pub clock_is_set: bool,
    pub everywhere: bool,
    pub everybody_left: bool,
    pub rooms: Vec<u8>,
    pub settings: NightSettingsDto,
    pub house: NightScopeDto,
    pub house_ended: Option<NightTurnedDto>,
    pub by_room: Vec<RoomNightDto>,
    pub keys: Vec<RoomKeyDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NightSettingsDto {
    pub revision: u32,
    #[serde(flatten)]
    pub hours: NightHoursDto,
    pub dark_minutes: u8,
    pub quiet_minutes: u8,
    pub asks_lamps: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NightHoursDto {
    pub not_before: String,
    pub at_latest: String,
    pub until_weekday: String,
    pub until_weekend: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NightScopeDto {
    pub begun: Option<NightTurnedDto>,
    pub until: Option<String>,
    pub dark_since: Option<String>,
    pub comes_at: Option<String>,
    pub latest_at: Option<String>,
    pub usual_until_evening: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomNightDto {
    pub room_id: u8,
    #[serde(flatten)]
    pub night: NightScopeDto,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NightTurnedDto {
    pub at: Option<String>,
    pub by: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyPlaceDto>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct KeyPlaceDto {
    pub adapter_id: u8,
    pub short_address: u8,
    pub instance: u8,
    pub gesture: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct NightKeyDto {
    #[serde(flatten)]
    pub place: KeyPlaceDto,
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "begins", rename_all = "snake_case")]
pub enum NightBeginsDto {
    WithTheHouse,
    ByItself { key: Option<NightKeyDto>, hours: Option<NightHoursDto>, dark_minutes: Option<u8>, takes_along: Vec<u8> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NightToldDto {
    pub night: Option<NightMarksDto>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NightMarksDto {
    pub begun: ScopesDto,
    pub usual_until_evening: Vec<u8>,
    pub waits_for_dark: ScopesDto,
    pub is_over: ScopesDto,
    #[serde(default)]
    pub everybody_left: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopesDto {
    pub house: bool,
    pub rooms: Vec<u8>,
}

impl RoomsHttpState {
    #[must_use]
    pub fn night(&self) -> NightDto {
        let report = self.night.night();
        let NightReport { rooms, view, .. } = &*report;
        let by_room = view.rooms.iter().map(|(room_id, scope)| RoomNightDto { room_id: *room_id, night: scope.into() });
        NightDto {
            clock_is_set: local_minute(self.wall.as_ref()).is_some(),
            everywhere: view.is_everywhere,
            everybody_left: report.told.is_left,
            rooms: rooms.iter().collect(),
            settings: self.table().rooms.night().into(),
            house: (&view.house).into(),
            house_ended: view.house_ended.as_ref().map(Into::into),
            by_room: by_room.collect(),
            keys: self.keys_of(WHOLE_HOUSE),
        }
    }

    #[must_use]
    pub fn night_for_the_peer(&self) -> NightToldDto {
        night_told(self.night.as_ref())
    }
}

#[must_use]
pub fn night_told(night: &dyn NightReadPort) -> NightToldDto {
    let report = night.night();
    NightToldDto { night: (report.is_known && !night.waits_for_the_peer()).then(|| (&report.told).into()) }
}

impl From<&NightClock> for NightHoursDto {
    fn from(hours: &NightClock) -> Self {
        Self {
            not_before: clock(hours.not_before),
            at_latest: clock(hours.at_latest),
            until_weekday: clock(hours.until_weekday),
            until_weekend: clock(hours.until_weekend),
        }
    }
}

impl From<&NightSettings> for NightSettingsDto {
    fn from(settings: &NightSettings) -> Self {
        let NightSettings { clock, dark_minutes, quiet_minutes, asks_lamps } = settings;
        Self {
            revision: settings.revision(),
            hours: clock.into(),
            dark_minutes: *dark_minutes,
            quiet_minutes: *quiet_minutes,
            asks_lamps: *asks_lamps,
        }
    }
}

impl From<&ScopeView> for NightScopeDto {
    fn from(scope: &ScopeView) -> Self {
        Self {
            begun: scope.begun.as_ref().map(Into::into),
            until: scope.until.map(time_of_day),
            dark_since: scope.dark_since.map(time_of_day),
            comes_at: scope.comes_at.map(time_of_day),
            latest_at: scope.latest_at.map(time_of_day),
            usual_until_evening: scope.is_over,
        }
    }
}

impl From<&Turned> for NightTurnedDto {
    fn from(turned: &Turned) -> Self {
        let key = if let NightCause::Key(key) = &turned.by { Some(key.into()) } else { None };
        Self { at: turned.at.map(time_of_day), by: cause_name(turned.by), key }
    }
}

impl From<&KeyAddress> for KeyPlaceDto {
    fn from(key: &KeyAddress) -> Self {
        Self {
            adapter_id: key.registry_adapter_id,
            short_address: key.short_address,
            instance: key.instance_number,
            gesture: KeyGesture::from_code(key.gesture).map_or("", KeyGesture::name),
        }
    }
}

impl NightBeginsDto {
    pub(super) fn of(room: u8, night: &NightBegins, keys: &[(KeyAddress, KeyRoom)]) -> Self {
        let Some(own) = night.own() else { return Self::WithTheHouse };
        let missing = own.key_in_force(room, keys).is_none();
        Self::ByItself {
            key: own.key.as_ref().map(|key| NightKeyDto { place: key.into(), missing }),
            hours: own.clock.as_ref().map(Into::into),
            dark_minutes: own.dark_minutes,
            takes_along: own.takes_along.iter().collect(),
        }
    }
}

const fn cause_name(cause: NightCause) -> &'static str {
    match cause {
        NightCause::Dark => "dark",
        NightCause::Late => "late",
        NightCause::Restart => "restart",
        NightCause::OtherController => "other_controller",
        NightCause::Key(_) => "key",
        NightCause::HomeAssistant => "home_assistant",
        NightCause::Rule => "rule",
        NightCause::Screen => "screen",
    }
}

fn time_of_day(local_minute: u32) -> String {
    clock((local_minute % u32::from(MINUTES_PER_DAY)) as u16)
}

pub fn parse_night_settings(body: &Map<String, Value>) -> Result<NightSettingsSetCommand, String> {
    let node = Node::body(body);
    let hours = hours(&node)?;
    let (dark_minutes, quiet_minutes, asks_lamps) = (node.number("dark_minutes")?, node.number("quiet_minutes")?, node.flag("asks_lamps")?);
    let settings = NightSettings { clock: hours, dark_minutes, quiet_minutes, asks_lamps };
    settings.check().map_err(str::to_owned)?;
    let NightClock { not_before, at_latest, until_weekday, until_weekend } = hours;
    let seen_revision = node.number("revision")?;
    Ok(NightSettingsSetCommand { not_before, at_latest, until_weekday, until_weekend, dark_minutes, quiet_minutes, asks_lamps, seen_revision })
}

fn hours(node: &Node<'_>) -> Result<NightClock, String> {
    let at = |name| node.read(name, minute);
    Ok(NightClock {
        not_before: at("not_before")?,
        at_latest: at("at_latest")?,
        until_weekday: at("until_weekday")?,
        until_weekend: at("until_weekend")?,
    })
}

pub fn parse_night_scope(body: &Map<String, Value>, rooms: &Rooms) -> Result<NightScope, String> {
    let node = Node::body(body);
    let is_there = |room: &u8| rooms.room(*room).is_some();
    match node.read("scope", Value::as_str)? {
        "house" => node.only(&["scope"]).map(|()| NightScope::House),
        "room" => {
            node.only(&["scope", "room_id"])?;
            let room = node.number("room_id")?;
            if is_there(&room) { Ok(NightScope::RoomAndItsOwn(room)) } else { Err(node.at("room_id")) }
        }
        "rooms" => {
            node.only(&["scope", "room_ids"])?;
            let told = node.read("room_ids", numbers)?;
            let is_known = !told.is_empty() && told.iter().all(is_there);
            if is_known { Ok(NightScope::Rooms(told.into_iter().collect::<RoomSet>().mask())) } else { Err(node.at("room_ids")) }
        }
        _ => Err(node.at("scope")),
    }
}

pub(super) fn night_begins(node: &Node<'_>) -> Result<NightBegins, String> {
    match node.read("begins", Value::as_str)? {
        WITH_THE_HOUSE => node.only(&["begins"]).map(|()| NightBegins::WithTheHouse),
        BY_ITSELF => own_night(node).map(NightBegins::ByItself),
        _ => Err(node.at("begins")),
    }
}

fn own_night(node: &Node<'_>) -> Result<OwnNight, String> {
    node.only(OWN_FIELDS)?;
    let own_hours = |told: Node<'_>| told.only(HOURS_FIELDS).and_then(|()| hours(&told));
    Ok(OwnNight {
        key: node.child_or_told_null("key")?.map(|key| key_place(&key)).transpose()?,
        clock: node.child_or_told_null("hours")?.map(own_hours).transpose()?,
        dark_minutes: node.number_or_told_null("dark_minutes")?,
        takes_along: node.read("takes_along", room_numbers)?.into_iter().collect(),
    })
}

fn key_place(node: &Node<'_>) -> Result<KeyAddress, String> {
    node.only(KEY_FIELDS)?;
    let gesture = node.read("gesture", |name| KeyGesture::from_name(name.as_str()?))?;
    Ok(KeyAddress {
        registry_adapter_id: node.number("adapter_id")?,
        short_address: node.number("short_address")?,
        instance_number: node.number("instance")?,
        gesture: gesture.code(),
    })
}

fn room_numbers(value: &Value) -> Option<Vec<u8>> {
    numbers(value).filter(|rooms| rooms.iter().all(|room| is_a_room_id(*room)))
}

fn numbers(value: &Value) -> Option<Vec<u8>> {
    value.as_array()?.iter().map(|one| u8::try_from(one.as_u64()?).ok()).collect()
}

impl From<&NightAdoptCommand> for NightMarksDto {
    fn from(told: &NightAdoptCommand) -> Self {
        Self {
            begun: told.begun.into(),
            usual_until_evening: RoomSet::from_mask(told.usual_till_evening).iter().collect(),
            waits_for_dark: told.waits_for_dark.into(),
            is_over: told.is_over.into(),
            everybody_left: told.is_left,
        }
    }
}

impl From<NightMarks> for ScopesDto {
    fn from(marks: NightMarks) -> Self {
        Self { house: marks.house, rooms: RoomSet::from_mask(marks.rooms).iter().collect() }
    }
}

impl From<ScopesDto> for NightMarks {
    fn from(told: ScopesDto) -> Self {
        Self { house: told.house, rooms: told.rooms.into_iter().collect::<RoomSet>().mask() }
    }
}

#[must_use]
pub fn parse_night_of_the_peer(body: &[u8]) -> Option<Option<NightAdoptCommand>> {
    let NightToldDto { night } = serde_json::from_slice(body).ok()?;
    let told = |NightMarksDto { begun, usual_until_evening, waits_for_dark, is_over, everybody_left }| NightAdoptCommand {
        begun: begun.into(),
        usual_till_evening: usual_until_evening.into_iter().collect::<RoomSet>().mask(),
        waits_for_dark: waits_for_dark.into(),
        is_over: is_over.into(),
        is_left: everybody_left,
    };
    Some(night.map(told))
}
