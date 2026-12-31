use dali2rust_domain::key_actions::KeyTarget;
use dali2rust_domain::rooms::together::{ComesOnWith, LightSource, Link, LinkState, LinkTime, Links};
use dali2rust_domain::rooms::RoomTarget;
use serde::Serialize;
use serde_json::Value;

use super::json_node::Node;
use super::key_actions::{key_target, KeyTargetDto};

const TIMES: [(&str, LinkTime); 3] = [("always", LinkTime::Always), ("after_sunset", LinkTime::AfterSunset), ("at_night", LinkTime::AtNight)];
const ROOM: &str = "room";
const COMPANY_FIELDS: &[&str] = &["own", "others"];
const LINK_FIELDS: &[&str] = &["source", "when", "trouble"];
const ROOM_FIELDS: &[&str] = &["scope", "id"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ComesOnWithDto {
    pub own: bool,
    pub others: Vec<LinkDto>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LinkDto {
    pub source: LightSourceDto,
    pub when: &'static str,
    pub trouble: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum LightSourceDto {
    Room { scope: &'static str, id: u8 },
    Light(KeyTargetDto),
}

impl From<LightSource> for LightSourceDto {
    fn from(source: LightSource) -> Self {
        match source {
            LightSource::Room(id) => Self::Room { scope: ROOM, id },
            LightSource::Light(target) => Self::Light(KeyTarget::from(target).into()),
        }
    }
}

const fn trouble(state: LinkState) -> Option<&'static str> {
    match state {
        LinkState::Works => None,
        LinkState::Missing => Some("missing"),
        LinkState::CannotLead => Some("cannot_lead"),
    }
}

impl ComesOnWithDto {
    pub(super) fn of(room: u8, with: &ComesOnWith, links: &Links<'_>) -> Self {
        let shown = |link: &Link| LinkDto {
            source: link.source.into(),
            when: TIMES.iter().find(|(_, time)| *time == link.when).map_or("", |(name, _)| name),
            trouble: trouble(links.state(room, link.source)),
        };
        Self { own: with.own, others: with.others.iter().map(shown).collect() }
    }
}

pub(super) fn comes_on_with(node: &Node<'_>) -> Result<ComesOnWith, String> {
    node.only(COMPANY_FIELDS)?;
    Ok(ComesOnWith { own: node.flag("own")?, others: node.each("others", |one| link(&one))? })
}

fn link(node: &Node<'_>) -> Result<Link, String> {
    node.only(LINK_FIELDS)?;
    let time = |told: &Value| TIMES.iter().find(|(name, _)| told.as_str() == Some(*name)).map(|(_, time)| *time);
    Ok(Link { source: source(node)?, when: node.read("when", time)? })
}

fn source(node: &Node<'_>) -> Result<LightSource, String> {
    let told = node.child("source")?;
    if told.read("scope", Value::as_str)? == ROOM {
        told.only(ROOM_FIELDS)?;
        return Ok(LightSource::Room(told.number("id")?));
    }
    RoomTarget::of(key_target(&told)?).map(LightSource::Light).ok_or_else(|| node.at("source"))
}
