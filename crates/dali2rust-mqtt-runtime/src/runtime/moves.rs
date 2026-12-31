use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use dali2rust_contracts::msg::{ClusterPlacementEntity as Placed, HaHome, HomeAssistantDeviceMovedCommand};
use dali2rust_domain::registry::HaPlacementView;
use dali2rust_platform::liveness::monotonic_ms;
use dali2rust_platform::mqtt::MqttQos;

use crate::runtime::bus_out::publish_command;
use crate::runtime::discovery::{build_discovery, config_hash, deliver, input_entities, input_view, Entity, EntityKey};
use crate::runtime::face::enqueue_move;
use crate::runtime::ha_out::HaOut;
use crate::runtime::session::Session;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) struct Move {
    adapter_id: u8,
    placed: Placed,
    home: HaHome,
    session: u32,
    members: u64,
    step: u16,
}

const STEPS_PER_MEMBER: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum Progress {
    Spent,
    Done,
    Delivered,
    Waiting,
    Failed,
}

impl Move {
    pub(in crate::runtime) fn names(&self, other: &Self) -> bool {
        (self.adapter_id, self.placed) == (other.adapter_id, other.placed)
    }

    pub(in crate::runtime) fn carries(&self, adapter_id: u8, entity: Entity) -> bool {
        self.adapter_id == adapter_id && placed(entity) == Some(self.placed)
    }

    pub(in crate::runtime) const fn sent_in(&self, session: u32) -> bool {
        self.session == session
    }

    pub(in crate::runtime) const fn again(self) -> Self {
        Self { step: 0, ..self }
    }

    fn member(&self) -> usize {
        usize::from(self.step / STEPS_PER_MEMBER)
    }

    const fn retracts(&self) -> bool {
        self.step % STEPS_PER_MEMBER == 0
    }

    #[cfg(test)]
    pub(in crate::runtime) const fn sent(placed: Placed, session: u32, step: u16) -> Self {
        Self { adapter_id: 0, placed, home: HaHome::Controller, session, members: 0, step }
    }
}

pub(in crate::runtime) const fn placed(entity: Entity) -> Option<Placed> {
    Some(match entity {
        Entity::Lamp(lamp) => Placed::Lamp(lamp),
        Entity::Group(group) => Placed::Group(group),
        Entity::Input(short_address, _) | Entity::KeySwitch(short_address, _) => Placed::InputDevice(short_address),
        Entity::SceneSelect => Placed::SceneSelect,
        Entity::Night | Entity::MasterSwitch(_) => return None,
    })
}

pub(in crate::runtime) fn shown(session: &Session, key: EntityKey) -> bool {
    session.is_announced(key) || session.retiring.as_ref().is_some_and(|retiring| retiring.moving(key))
}

pub(in crate::runtime) fn known_home(session: &Session, key: EntityKey, placement: &HaPlacementView) -> Option<HaHome> {
    session.homes.get(&key).copied().or(placement.delivered)
}

pub(in crate::runtime) fn queue_move(out: &mut HaOut<'_>, adapter_id: u8, entity: Entity, home: HaHome) {
    let Some(placed) = placed(entity) else { return };
    let queued = Move { adapter_id, placed, home, session: out.session.generation, members: 0, step: 0 };
    enqueue_move(&mut out.session.retiring, queued, monotonic_ms());
}

fn members(out: &HaOut<'_>, adapter_id: u8, placed: Placed) -> Vec<Entity> {
    match placed {
        Placed::Lamp(lamp) => vec![Entity::Lamp(lamp)],
        Placed::Group(group) => vec![Entity::Group(group)],
        Placed::SceneSelect => vec![Entity::SceneSelect],
        Placed::InputDevice(short_address) => input_view(out.ports.read_port.as_ref(), adapter_id, short_address)
            .map(|view| input_entities(&view).collect())
            .unwrap_or_default(),
        Placed::NewEntities => Vec::new(),
    }
}

fn fingerprint(members: &[Entity]) -> u64 {
    let mut hasher = DefaultHasher::new();
    members.hash(&mut hasher);
    hasher.finish()
}

fn settled(out: &HaOut<'_>, adapter_id: u8, members: &[Entity], placement: &HaPlacementView) -> bool {
    let home = Some(placement.wanted_home());
    members.iter().all(|entity| known_home(out.session, (adapter_id, *entity), placement) == home)
}

#[inline(never)]
pub(in crate::runtime) fn advance_move(out: &mut HaOut<'_>, queued: &mut Move) -> Progress {
    let placement = out.ports.read_port.ha_placement(queued.adapter_id, queued.placed);
    if placement.held {
        return Progress::Waiting;
    }
    let members = members(out, queued.adapter_id, queued.placed);
    let (session, held) = (out.session.generation, fingerprint(&members));
    if placement.wanted_home() != queued.home || !queued.sent_in(session) || queued.members != held {
        *queued = Move { home: placement.wanted_home(), session, members: held, step: 0, ..*queued };
    }
    if queued.step == 0 && settled(out, queued.adapter_id, &members, &placement) {
        return if placement.moves() { Progress::Delivered } else { Progress::Done };
    }
    if placement.delivered.is_some() {
        record(out, queued, None);
        return Progress::Waiting;
    }
    loop {
        let Some(&entity) = members.get(queued.member()) else {
            return Progress::Delivered;
        };
        match take_step(out, queued, entity, &placement) {
            Some(progress) => return progress,
            None => queued.step = queued.step.saturating_add(1),
        }
    }
}

fn take_step(out: &mut HaOut<'_>, queued: &mut Move, entity: Entity, placement: &HaPlacementView) -> Option<Progress> {
    let key = (queued.adapter_id, entity);
    let announcement = build_discovery(out, queued.adapter_id, entity, placement.wanted.as_ref())?;
    let retracting = queued.retracts();
    if !retracting && announcement.retracts() {
        out.session.forget(key);
        return None;
    }
    let sent = if retracting {
        out.send(&announcement.topic, "", MqttQos::AtLeastOnce, true)
    } else {
        deliver(out, key, &announcement)
    };
    if !sent {
        return Some(Progress::Failed);
    }
    if retracting {
        out.session.forget(key);
        out.session.homes.remove(&key);
    } else {
        out.session.note_announced(key, config_hash(&announcement.payload));
        out.session.homes.insert(key, queued.home);
    }
    queued.step = queued.step.saturating_add(1);
    Some(Progress::Spent)
}

pub(in crate::runtime) fn acknowledge(out: &HaOut<'_>, queued: &Move) {
    record(out, queued, Some(queued.home));
}

fn record(out: &HaOut<'_>, queued: &Move, home: Option<HaHome>) {
    let identity = out.settings.delivery_identity();
    publish_command(out.ports, HomeAssistantDeviceMovedCommand { adapter_id: queued.adapter_id, entity: queued.placed, home, identity });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_instance_of_an_input_device_is_one_move() {
        assert_eq!(placed(Entity::Input(5, 0)), placed(Entity::Input(5, 3)));
        assert_ne!(placed(Entity::Input(5, 0)), placed(Entity::Input(6, 0)));
        let queued = |placed| Move { adapter_id: 0, placed, home: HaHome::Controller, session: 1, members: 0, step: 0 };
        let moved = Move { step: 3, home: HaHome::Cluster { tag: 1 }, ..queued(Placed::Lamp(2)) };
        assert!(queued(Placed::Lamp(2)).names(&moved), "one move per entity, whatever its progress");
        assert!(!queued(Placed::Lamp(2)).names(&queued(Placed::Group(2))));
    }
}
