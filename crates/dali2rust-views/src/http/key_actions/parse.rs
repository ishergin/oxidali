use dali2rust_contracts::msg::{KeyRoom, RoomVerb};
use dali2rust_domain::key_actions::room::{names_a_place, takes_a_room};
use dali2rust_domain::key_actions::standin::Standin;
use dali2rust_domain::key_actions::{
    KeyAction, KeyCommands, KeyEffect, KeyGesture, KeyStep, KeyTarget, KeyVerb, MINUTES_PER_DAY,
};
use dali2rust_domain::rooms::masters::master_id_of;
use dali2rust_domain::rooms::{is_a_room_id, WHOLE_HOUSE};
use serde_json::{Map, Value};

use super::super::button_settings::parse_standin;
use super::super::json_node::{channels, Node};
use super::{MINUTES_PER_HOUR, PLAIN_VERBS, ROOM_VERBS};

const ACTION: &str = "action";
const ROOM: &str = "room";
const MASTER: &str = "master";
const REPLACE: &str = "replace";
const NODE: &str = "node";
const WITHOUT_CONTROLLER: &str = "without_controller";
const CLOCK_DIGITS: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySave {
    pub action: Option<KeyAction>,
    pub room: Option<KeyRoom>,
    pub replace: bool,
    pub node: Option<u8>,
    pub without_controller: WithoutController,
}

impl KeySave {
    pub const NOTHING: Self =
        Self { action: None, room: None, replace: true, node: None, without_controller: WithoutController::Same };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WithoutController {
    AsItWas,
    Same,
    Own(Option<Standin>),
}

pub fn parse_key_save(body: &Map<String, Value>, gesture: KeyGesture) -> Result<KeySave, String> {
    let room = who_leads(body, gesture)?;
    let action = match body.get(ACTION) {
        None if room.is_none() => return Err(ACTION.to_owned()),
        None | Some(Value::Null) => None,
        Some(value) => Some(action(&Node::of(ACTION.to_owned(), value)?, gesture)?),
    };
    let without_controller = match body.get(WITHOUT_CONTROLLER) {
        None | Some(Value::Null) => WithoutController::AsItWas,
        Some(value) => without_controller(&Node::of(WITHOUT_CONTROLLER.to_owned(), value)?, gesture)?,
    };
    let whole = Node::body(body);
    let replace = body.contains_key(REPLACE) && whole.flag(REPLACE)?;
    let node = if body.contains_key(NODE) { whole.number_or_null(NODE)? } else { None };
    Ok(KeySave { action, room, replace, node, without_controller })
}

fn who_leads(body: &Map<String, Value>, gesture: KeyGesture) -> Result<Option<KeyRoom>, String> {
    let whole = Node::body(body);
    let room = whole.child_or_null(ROOM)?.map(|node| room(&node, gesture)).transpose()?;
    let master = whole.child_or_null(MASTER)?.map(|node| master(&node, gesture)).transpose()?;
    if room.is_some() && master.is_some() { Err(MASTER.to_owned()) } else { Ok(room.or(master)) }
}

fn room(node: &Node<'_>, gesture: KeyGesture) -> Result<KeyRoom, String> {
    node.only(&["room_id", "verb"])?;
    let room = KeyRoom { room_id: place(node)?, verb: node.read("verb", room_verb)? };
    let field = if names_a_place(&room) { "verb" } else { "room_id" };
    if takes_a_room(gesture, &room) { Ok(room) } else { Err(node.at(field)) }
}

fn place(node: &Node<'_>) -> Result<u8, String> {
    match node.number_or_told_null("room_id")? {
        Some(id) if !is_a_room_id(id) => Err(node.at("room_id")),
        told => Ok(told.unwrap_or(WHOLE_HOUSE)),
    }
}

fn master(node: &Node<'_>, gesture: KeyGesture) -> Result<KeyRoom, String> {
    node.only(&["master_id", "verb"])?;
    let room_id = node.read("master_id", |value| master_id_of(u8::try_from(value.as_u64()?).ok()?))?;
    let led = KeyRoom { room_id, verb: node.read("verb", room_verb)? };
    if takes_a_room(gesture, &led) { Ok(led) } else { Err(node.at("verb")) }
}

pub(in crate::http) fn room_verb(value: &Value) -> Option<RoomVerb> {
    let given = value.as_str()?;
    ROOM_VERBS.iter().find(|(name, _)| *name == given).map(|(_, verb)| *verb)
}

fn without_controller(node: &Node<'_>, gesture: KeyGesture) -> Result<WithoutController, String> {
    node.only(&["same", "simpler", "outdated", "unknown_lamp", "action"])?;
    if node.flag("same")? {
        return Ok(WithoutController::Same);
    }
    let standin = node.child_or_null("action")?;
    Ok(WithoutController::Own(standin.map(|node| parse_standin(&node, gesture.is_a_turn())).transpose()?))
}

fn action(node: &Node<'_>, gesture: KeyGesture) -> Result<KeyAction, String> {
    let kind = node.read("kind", Value::as_str)?;
    node.only(fields_of(kind))?;
    let targeted = fields_of(kind).contains(&"targets");
    let targets = if targeted { node.each("targets", |target| self::target(&target))? } else { Vec::new() };
    let action = KeyAction { targets, effect: effect(kind, node)? };
    action.check(gesture).map_err(|field| node.at(&field))?;
    Ok(action)
}

fn fields_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "toggle" | "on" => &["kind", "targets", "level"],
        "scene" => &["kind", "targets", "scene"],
        "temperature" => &["kind", "targets", "kelvin", "level"],
        "colour" => &["kind", "targets", "rgb", "level"],
        "commands" => &["kind", "depends_on", "lit", "dark", "repeats"],
        "on_then_off" => &["kind", "targets", "level", "seconds"],
        "night" => &["kind", "targets", "level", "night_level", "from", "to"],
        "next_scene" => &["kind", "targets", "scenes"],
        "all_off" => &["kind"],
        "turn_temperature" => &["kind", "targets", "from_kelvin", "to_kelvin"],
        _ => &["kind", "targets"],
    }
}

fn effect(kind: &str, node: &Node<'_>) -> Result<KeyEffect, String> {
    Ok(match kind {
        "off" => KeyEffect::Off,
        "all_off" => KeyEffect::AllOff,
        "dim" => KeyEffect::Dim,
        "on" => KeyEffect::On { level: node.number("level")? },
        "scene" => KeyEffect::Scene { scene: node.number("scene")? },
        "next_scene" => KeyEffect::NextScene { scenes: node.read("scenes", scenes)? },
        "commands" => KeyEffect::Commands(commands(node)?),
        "turn_brightness" | "turn_temperature" | "turn_colour" => effect_of_a_turn(kind, node)?,
        _ => effect_at_a_level(kind, node)?,
    })
}

fn effect_of_a_turn(kind: &str, node: &Node<'_>) -> Result<KeyEffect, String> {
    Ok(match kind {
        "turn_brightness" => KeyEffect::TurnBrightness,
        "turn_colour" => KeyEffect::TurnColour,
        _ => KeyEffect::TurnTemperature { from_kelvin: node.number("from_kelvin")?, to_kelvin: node.number("to_kelvin")? },
    })
}

fn effect_at_a_level(kind: &str, node: &Node<'_>) -> Result<KeyEffect, String> {
    let level = node.number_or_null("level");
    Ok(match kind {
        "toggle" => KeyEffect::Toggle { level: level? },
        "temperature" => KeyEffect::Temperature { kelvin: node.number("kelvin")?, level: level? },
        "colour" => KeyEffect::Colour { rgb: node.read("rgb", channels)?, level: level? },
        "on_then_off" => KeyEffect::OnThenOff { level: level?, seconds: node.number("seconds")? },
        "night" => KeyEffect::Night {
            level: level?,
            night_level: node.number("night_level")?,
            from_min: node.read("from", minute)?,
            to_min: node.read("to", minute)?,
        },
        _ => return Err(node.at("kind")),
    })
}

fn commands(node: &Node<'_>) -> Result<KeyCommands, String> {
    Ok(KeyCommands {
        depends_on: node.child_or_null("depends_on")?.map(|asked| target(&asked)).transpose()?,
        lit: node.each("lit", step)?,
        dark: node.each("dark", step)?,
        repeats: node.flag("repeats")?,
    })
}

pub(in crate::http) fn target(node: &Node<'_>) -> Result<KeyTarget, String> {
    let scope = node.read("scope", Value::as_str)?;
    let target = match scope {
        "virtual_lamp" => KeyTarget::Lamp { adapter_id: node.number("adapter_id")?, id: node.number("id")? },
        "group" => KeyTarget::Group { adapter_id: node.number("adapter_id")?, id: node.number("id")? },
        "broadcast" => KeyTarget::All { adapter_id: node.number("adapter_id")? },
        "cluster_channel" => KeyTarget::Channel(node.number("id")?),
        _ => return Err(node.at("scope")),
    };
    node.only(match scope {
        "broadcast" => &["scope", "adapter_id"],
        "cluster_channel" => &["scope", "id"],
        _ => &["scope", "adapter_id", "id"],
    })?;
    Ok(target)
}

fn step(node: Node<'_>) -> Result<KeyStep, String> {
    let command = node.read("command", Value::as_str)?;
    if command == "pause" {
        node.only(&["command", "pause_ms"])?;
        return Ok(KeyStep::Wait(node.number("pause_ms")?));
    }
    let (operand, verb) = verb(command, &node)?;
    node.only(&["command", "target", operand])?;
    Ok(KeyStep::Light { target: target(&node.child("target")?)?, verb })
}

fn verb(command: &str, node: &Node<'_>) -> Result<(&'static str, KeyVerb), String> {
    if let Some((_, verb)) = PLAIN_VERBS.iter().find(|(name, _)| *name == command) {
        return Ok(("command", *verb));
    }
    Ok(match command {
        "level" => ("level", KeyVerb::Level(node.number("level")?)),
        "scene" => ("scene", KeyVerb::Scene(node.number("scene")?)),
        "temperature" => ("kelvin", KeyVerb::Temperature(node.number("kelvin")?)),
        "colour" => ("rgb", KeyVerb::Colour(node.read("rgb", channels)?)),
        _ => return Err(node.at("command")),
    })
}

fn scenes(value: &Value) -> Option<Vec<u8>> {
    value.as_array()?.iter().map(|scene| u8::try_from(scene.as_u64()?).ok()).collect()
}

pub(in crate::http) fn minute(value: &Value) -> Option<u16> {
    let (hour, minute) = value.as_str()?.split_once(':')?;
    let digits = |part: &str| part.len() == CLOCK_DIGITS && part.bytes().all(|digit| digit.is_ascii_digit());
    let number = |part: &str| part.parse::<u16>().ok().filter(|_| digits(part));
    let (hour, minute) = (number(hour)?, number(minute).filter(|minute| *minute < MINUTES_PER_HOUR)?);
    Some(hour * MINUTES_PER_HOUR + minute).filter(|minute| *minute < MINUTES_PER_DAY)
}
