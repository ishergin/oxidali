use dali2rust_contracts::msg::ButtonPortMode;
use dali2rust_domain::dali::db4b::port_mode_code;
use dali2rust_domain::dali::db4b::record::{
    Condition, NewAction, PortMode, RecordError, Settings, SettingsWriter, Source, Step, Target,
};
use serde_json::{Map, Value};

use super::super::input_device_state::port_mode_name;
use super::SOURCES;

const RECORD: &str = "settings";
const RECORD_FIELDS: &[&str] = &[
    "port_mode", "indicators_fitted", "controllers_group", "encoder_reversed", "transitions_per_detent", "actions",
];
const ACTION_FIELDS: &[&str] = &["instance", "gesture", "repeats", "condition", "lit", "dark"];
const PORT_MODES: [ButtonPortMode; 3] =
    [ButtonPortMode::FourKeys, ButtonPortMode::EncoderAndTwoKeys, ButtonPortMode::EncoderWithPushAndKey];

type MakeStep = fn(Target) -> Step;

const PLAIN_STEPS: [(&str, MakeStep); 16] = [
    ("off", Step::Off),
    ("max", Step::Max),
    ("min", Step::Min),
    ("last_active", Step::LastActive),
    ("up", Step::Up),
    ("down", Step::Down),
    ("dim_alternate", Step::DimAlternate),
    ("step_up", Step::StepUp),
    ("step_down", Step::StepDown),
    ("on_and_step_up", Step::OnAndStepUp),
    ("step_down_and_off", Step::StepDownAndOff),
    ("stop_fading", Step::StopFading),
    ("warmer", Step::Warmer),
    ("cooler", Step::Cooler),
    ("hue_forward", Step::HueForward),
    ("hue_back", Step::HueBack),
];

struct Node<'a> {
    path: String,
    object: &'a Map<String, Value>,
}

impl<'a> Node<'a> {
    fn of(path: String, value: &'a Value) -> Result<Self, String> {
        match value.as_object() {
            Some(object) => Ok(Self { path, object }),
            None => Err(path),
        }
    }

    fn only(&self, fields: &[&str]) -> Result<(), String> {
        match self.object.keys().find(|key| !fields.contains(&key.as_str())) {
            Some(key) => Err(self.at(key)),
            None => Ok(()),
        }
    }

    fn at(&self, name: &str) -> String {
        format!("{}.{name}", self.path)
    }

    fn read<T>(&self, name: &str, read: impl FnOnce(&'a Value) -> Option<T>) -> Result<T, String> {
        self.object.get(name).and_then(read).ok_or_else(|| self.at(name))
    }

    fn number<T: TryFrom<u64>>(&self, name: &str) -> Result<T, String> {
        self.read(name, |value| T::try_from(value.as_u64()?).ok())
    }

    fn flag(&self, name: &str) -> Result<bool, String> {
        self.read(name, Value::as_bool)
    }

    fn child(&self, name: &str) -> Result<Node<'a>, String> {
        Self::of(self.at(name), self.read(name, Some)?)
    }

    fn each<T>(&self, name: &str, read: impl Fn(Node<'a>) -> Result<T, String>) -> Result<Vec<T>, String> {
        let items = self.read(name, Value::as_array)?;
        let child = |(index, item)| read(Self::of(format!("{}[{index}]", self.at(name)), item)?);
        items.iter().enumerate().map(child).collect()
    }
}

struct OwnedAction {
    instance: u8,
    source: Source,
    repeats: bool,
    condition: Condition,
    lit: Vec<Step>,
    dark: Vec<Step>,
}

pub fn parse_button_record(value: &Value, controllers_group: Option<u8>) -> Result<Settings, String> {
    let record = Node::of(RECORD.to_owned(), value)?;
    record.only(RECORD_FIELDS)?;
    let mode = port_mode(&record)?;
    let mut writer = SettingsWriter::new(mode)
        .indicators(record.flag("indicators_fitted")?)
        .controllers_group(controllers_group)
        .encoder(record.flag("encoder_reversed")?, record.number("transitions_per_detent")?);
    for (index, action) in record.each("actions", action)?.iter().enumerate() {
        let OwnedAction { instance, source, repeats, condition, ref lit, ref dark } = *action;
        if matches!(source, Source::Knob(_)) != mode.is_encoder(instance) {
            return Err(format!("{}.gesture", action_path(index)));
        }
        let action = NewAction { instance, source, repeats, condition, lit, dark };
        writer.action(&action).map_err(|_| action_path(index))?;
    }
    writer.finish().map_err(field_of)
}

fn action_path(index: impl std::fmt::Display) -> String {
    format!("{RECORD}.actions[{index}]")
}

fn field_of(error: RecordError) -> String {
    let field = match error {
        RecordError::PortMode => "port_mode",
        RecordError::Flags => "indicators_fitted",
        RecordError::ControllersGroup => "controllers_group",
        RecordError::EncoderFlags => "encoder_reversed",
        RecordError::TransitionsPerDetent => "transitions_per_detent",
        RecordError::Reserved | RecordError::Full => "actions",
        RecordError::Action { index } | RecordError::ActionTwice { index } => return action_path(index),
    };
    format!("{RECORD}.{field}")
}

fn port_mode(record: &Node<'_>) -> Result<PortMode, String> {
    record.read("port_mode", |value| {
        let mode = PORT_MODES.into_iter().find(|mode| value.as_str() == Some(port_mode_name(*mode)))?;
        PortMode::from_byte(port_mode_code(mode))
    })
}

fn action(node: Node<'_>) -> Result<OwnedAction, String> {
    node.only(ACTION_FIELDS)?;
    let named = |value: &Value| SOURCES.iter().find(|(_, name)| value.as_str() == Some(name)).map(|(source, _)| *source);
    Ok(OwnedAction {
        instance: node.number("instance")?,
        source: node.read("gesture", named)?,
        repeats: node.flag("repeats")?,
        condition: condition(&node.child("condition")?)?,
        lit: node.each("lit", step)?,
        dark: node.each("dark", step)?,
    })
}

fn condition(node: &Node<'_>) -> Result<Condition, String> {
    let kind = node.read("kind", Value::as_str)?;
    let condition = match kind {
        "always" => Condition::Always,
        "remembered" => Condition::Remembered,
        "lamp" => Condition::Lamp(target(node)?),
        _ => return Err(node.at("kind")),
    };
    node.only(if kind == "lamp" { &["kind", "target"] } else { &["kind"] })?;
    Ok(condition)
}

fn target(parent: &Node<'_>) -> Result<Target, String> {
    let node = parent.child("target")?;
    let scope = node.read("scope", Value::as_str)?;
    let target = match scope {
        "short" => Target::Short(node.number("address")?),
        "group" => Target::Group(node.number("address")?),
        "broadcast" => Target::Broadcast,
        _ => return Err(node.at("scope")),
    };
    node.only(if scope == "broadcast" { &["scope"] } else { &["scope", "address"] })?;
    Target::from_byte(target.to_byte()).filter(|known| *known == target).ok_or_else(|| node.at("address"))
}

fn step(node: Node<'_>) -> Result<Step, String> {
    let command = node.read("command", Value::as_str)?;
    let plain = PLAIN_STEPS.iter().find(|(name, _)| *name == command);
    let step = match plain {
        Some((_, make)) => make(target(&node)?),
        None => step_with_operand(command, &node)?,
    };
    node.only(operands(command))?;
    if step.is_valid() { Ok(step) } else { Err(node.path) }
}

fn step_with_operand(command: &str, node: &Node<'_>) -> Result<Step, String> {
    Ok(match command {
        "level" => Step::Level(target(node)?, node.number("level")?),
        "scene" => Step::Scene(target(node)?, node.number("scene")?),
        "temperature" => Step::Temperature(target(node)?, node.number("mirek")?),
        "colour" => Step::Colour(target(node)?, node.read("rgb", channels)?),
        "pause" => Step::Pause(node.number("pause_ms")?),
        "raw16" => {
            let [address, opcode] = node.read("frame", frame)?;
            Step::Raw16 { frame: u16::from_be_bytes([address, opcode]), twice: node.flag("twice")? }
        }
        "raw24" => Step::Raw24 { frame: node.read("frame", frame)?, twice: node.flag("twice")? },
        _ => return Err(node.at("command")),
    })
}

fn operands(command: &str) -> &'static [&'static str] {
    match command {
        "level" => &["command", "target", "level"],
        "scene" => &["command", "target", "scene"],
        "temperature" => &["command", "target", "mirek"],
        "colour" => &["command", "target", "rgb"],
        "pause" => &["command", "pause_ms"],
        "raw16" | "raw24" => &["command", "frame", "twice"],
        _ => &["command", "target"],
    }
}

fn channels(value: &Value) -> Option<[u8; 3]> {
    let channels: Option<Vec<u8>> = value.as_array()?.iter().map(|one| u8::try_from(one.as_u64()?).ok()).collect();
    channels?.try_into().ok()
}

const HEX_DIGITS_PER_BYTE: usize = 2;
const HEX: u32 = 16;

fn frame<const N: usize>(value: &Value) -> Option<[u8; N]> {
    let text = value.as_str().filter(|text| text.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
    let bytes = text.as_bytes().chunks(HEX_DIGITS_PER_BYTE).map(std::str::from_utf8);
    let bytes: Option<Vec<u8>> = bytes.map(|pair| u8::from_str_radix(pair.ok()?, HEX).ok()).collect();
    (text.len() == N * HEX_DIGITS_PER_BYTE).then_some(bytes?)?.try_into().ok()
}

#[cfg(test)]
mod tests;
