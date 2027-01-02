use std::hash::{Hash, Hasher};

use dali2rust_views::ha::{
    group_discovery_json, input_component, input_instance_discovery_json, input_state_is_retained, key_switch_discovery_json,
    lamp_discovery_json, master_switch_discovery_json, night_switch_discovery_json, scene_select_discovery_json, HaTopics,
    DISCOVERY_RETRACTION, NIGHT_OBJECT_ID, SWITCH,
};
use dali2rust_bus::worker_counters::bump;
use dali2rust_contracts::msg::{ErrorCode, OperationWorkerSignalEvent};
use dali2rust_domain::dali::dev103::event::instance_type::PUSH_BUTTON;
use dali2rust_domain::registry::{
    ClusterIdentity, HaInputInstanceView, HaInputView, HaPlacementView, HaPublishReadPort, HomeAssistantSettingsView,
};
use dali2rust_domain::rooms::masters::{master_id_of, MAX_MASTERS};

use crate::runtime::bus_out::publish_event;
use crate::runtime::ha_out::HaOut;
use crate::runtime::moves::{known_home, placed, queue_move};
use crate::runtime::state::{clear_lamp_retained, clear_state, publish_lamp_availability, republish_state, StateGate};
use crate::runtime::worker::{MqttWorkerPorts, WORKER_STACK};

const DISCOVERY_BATCH: usize = 4;

const LIGHT: &str = "light";

const SELECT: &str = "select";

pub(super) struct DiscoveryJob {
    pending: Vec<(u8, Step)>,
    gate: Gate,
    published: u16,
    failed: u16,
    pub(super) workflow: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Entity {
    Lamp(u8),
    Group(u8),
    Input(u8, u8),
    KeySwitch(u8, u8),
    SceneSelect,
    Night,
    MasterSwitch(u8),
}

pub(super) type EntityKey = (u8, Entity);

const HOUSE: u8 = 0;

pub(super) const NIGHT: EntityKey = (HOUSE, Entity::Night);

pub(super) const fn of_a_master(number: u8) -> EntityKey {
    (HOUSE, Entity::MasterSwitch(number))
}

pub(super) fn entities_of_the_house() -> impl Iterator<Item = EntityKey> {
    std::iter::once(NIGHT).chain((1..=MAX_MASTERS as u8).map(of_a_master))
}

#[derive(Clone, Copy)]
enum Step {
    Announce(Entity),
    State(Entity),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Gate {
    Force,
    IfChanged,
    IfAnnounced,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Announced {
    Skipped,
    Published,
    Refused,
}

impl From<bool> for Announced {
    fn from(delivered: bool) -> Self {
        if delivered {
            Self::Published
        } else {
            Self::Refused
        }
    }
}

#[inline(never)]
pub(super) fn plan_discovery(ports: &MqttWorkerPorts, adapter_count: u8, workflow: Option<u64>) -> DiscoveryJob {
    let gate = if workflow.is_some() { Gate::Force } else { Gate::IfChanged };
    let mut job = plan_announcements(ports, adapter_count, gate, workflow);
    let port = ports.read_port.as_ref();
    let of_the_house = entities_of_the_house().map(|(house, entity)| (house, Step::State(entity)));
    let states: Vec<_> = (0..adapter_count).flat_map(|adapter_id| plan_states(port, adapter_id)).chain(of_the_house).collect();
    job.pending.splice(0..0, states.into_iter().rev());
    job
}

pub(super) fn plan_rescan(ports: &MqttWorkerPorts, adapter_count: u8) -> DiscoveryJob {
    plan_announcements(ports, adapter_count, Gate::IfAnnounced, None)
}

fn plan_announcements(ports: &MqttWorkerPorts, adapter_count: u8, gate: Gate, workflow: Option<u64>) -> DiscoveryJob {
    let mut pending = Vec::new();
    for adapter_id in 0..adapter_count {
        plan_adapter(&mut pending, ports.read_port.as_ref(), adapter_id);
    }
    pending.extend(entities_of_the_house().map(|(house, entity)| (house, Step::Announce(entity))));
    pending.reverse();
    DiscoveryJob { pending, gate, published: 0, failed: 0, workflow }
}

fn plan_states(port: &dyn HaPublishReadPort, adapter_id: u8) -> Vec<(u8, Step)> {
    let lamps = port.ha_lamp_views(adapter_id).into_iter().map(|lamp| Entity::Lamp(lamp.virtual_lamp_id));
    let groups = port.ha_group_views(adapter_id).into_iter().map(|group| Entity::Group(group.group_id));
    let inputs: Vec<Entity> = port.ha_input_views(adapter_id).iter().flat_map(input_entities).collect();
    let entities = lamps.chain(groups).chain(std::iter::once(Entity::SceneSelect)).chain(inputs);
    entities.map(|entity| (adapter_id, Step::State(entity))).collect()
}

fn plan_adapter(pending: &mut Vec<(u8, Step)>, port: &dyn HaPublishReadPort, adapter_id: u8) {
    let mut plan = |entity| pending.push((adapter_id, Step::Announce(entity)));
    port.ha_input_views(adapter_id).iter().flat_map(input_entities).for_each(&mut plan);
    port.ha_lamp_views(adapter_id).iter().for_each(|lamp| plan(Entity::Lamp(lamp.virtual_lamp_id)));
    port.ha_group_views(adapter_id).iter().for_each(|group| plan(Entity::Group(group.group_id)));
    plan(Entity::SceneSelect);
    port.ha_retracted_lamp_ids(adapter_id).into_iter().for_each(|id| plan(Entity::Lamp(id)));
    port.ha_retracted_group_ids(adapter_id).into_iter().for_each(|id| plan(Entity::Group(id)));
    port.ha_retracted_input_views(adapter_id).iter().flat_map(input_entities).for_each(plan);
}

pub(super) fn input_entities(view: &HaInputView) -> impl Iterator<Item = Entity> + '_ {
    view.instances
        .iter()
        .filter(|instance| instance.instance_type.and_then(input_component).is_some())
        .flat_map(|instance| instance_entities(view.short_address, instance))
}

fn instance_entities(short_address: u8, instance: &HaInputInstanceView) -> impl Iterator<Item = Entity> {
    let number = instance.instance_number;
    let key = (instance.instance_type == Some(PUSH_BUTTON)).then_some(Entity::KeySwitch(short_address, number));
    std::iter::once(Entity::Input(short_address, number)).chain(key)
}

pub(super) fn input_view(port: &dyn HaPublishReadPort, adapter_id: u8, short_address: u8) -> Option<HaInputView> {
    port.ha_input_view(adapter_id, short_address).or_else(|| {
        port.ha_retracted_input_views(adapter_id).into_iter().find(|view| view.short_address == short_address)
    })
}

pub(super) fn advance_job(out: &mut HaOut<'_>, job: &mut Option<DiscoveryJob>) {
    let Some(active) = job.as_mut() else {
        return;
    };
    let finished = advance_discovery(out, active);
    WORKER_STACK.note("discovery-advance");
    if finished {
        let done = job.take().expect("job present");
        publish_discovery_outcome(out.ports, &done);
        WORKER_STACK.note("discovery-outcome");
    }
}

#[inline(never)]
fn advance_discovery(out: &mut HaOut<'_>, job: &mut DiscoveryJob) -> bool {
    for _ in 0..DISCOVERY_BATCH {
        let Some((adapter_id, step)) = job.pending.pop() else {
            return true;
        };
        match step {
            Step::Announce(entity) => {
                let announced = announce(out, adapter_id, entity, job.gate);
                if announced == Announced::Refused {
                    out.session.switches.owe((adapter_id, entity));
                }
                tally(out.ports, job, announced);
            }
            Step::State(entity) => republish_state(out, adapter_id, entity, state_gate(job.gate)),
        }
    }
    job.pending.is_empty()
}

fn state_gate(gate: Gate) -> StateGate {
    if gate == Gate::Force { StateGate::Always } else { StateGate::IfMoved }
}

fn tally(ports: &MqttWorkerPorts, job: &mut DiscoveryJob, announced: Announced) {
    match announced {
        Announced::Skipped => {}
        Announced::Published => {
            job.published = job.published.saturating_add(1);
            bump(&ports.counters.discovery_published_total);
        }
        Announced::Refused => {
            job.failed = job.failed.saturating_add(1);
            bump(&ports.counters.discovery_failed_total);
        }
    }
}

#[inline(never)]
fn publish_discovery_outcome(ports: &MqttWorkerPorts, job: &DiscoveryJob) {
    let Some(workflow) = job.workflow else {
        return;
    };
    publish_event(
        ports,
        workflow,
        dali2rust_contracts::msg::HomeAssistantDiscoveryPublishedEvent {
            entities_published: job.published,
            entities_failed: job.failed,
        },
    );
    publish_event(ports, workflow, terminal_signal(job, workflow));
}

fn terminal_signal(
    job: &DiscoveryJob,
    workflow: u64,
) -> dali2rust_contracts::msg::OperationWorkerSignalEvent {
    if job.failed > 0 {
        OperationWorkerSignalEvent::failed(
            workflow,
            ErrorCode::ExecutionFailed,
            "discovery_publish_refused",
        )
    } else {
        OperationWorkerSignalEvent::succeeded(workflow)
    }
}

#[inline(never)]
pub(super) fn announce(out: &mut HaOut<'_>, adapter_id: u8, entity: Entity, gate: Gate) -> Announced {
    let key = (adapter_id, entity);
    let of_the_registry = |placed| out.ports.read_port.ha_placement(adapter_id, placed);
    let placement = placed(entity).map_or_else(|| placement_of_the_house(out.ports), of_the_registry);
    if placement.held {
        return Announced::Skipped;
    }
    let Some(announcement) = build_discovery(out, adapter_id, entity, placement.wanted.as_ref()) else {
        out.session.forget(key);
        return Announced::Skipped;
    };
    if announcement.retracts() {
        return retract(out, key, &announcement, gate);
    }
    let home = placement.wanted_home();
    if known_home(out.session, key, &placement) != Some(home) {
        queue_move(out, adapter_id, entity, home);
        return Announced::Skipped;
    }
    let hash = config_hash(&announcement.payload);
    if gate != Gate::Force && out.session.announced.get(&key) == Some(&hash) {
        return Announced::Skipped;
    }
    let delivered = deliver(out, key, &announcement);
    if delivered {
        out.session.note_announced(key, hash);
        out.session.homes.insert(key, home);
    }
    Announced::from(delivered)
}

fn retract(out: &mut HaOut<'_>, key: EntityKey, retraction: &Announcement, gate: Gate) -> Announced {
    let stood = out.session.forget(key);
    let is_asked_once = gate == Gate::IfChanged || matches!(key.1, Entity::MasterSwitch(_));
    let said = is_asked_once && out.session.retracted.contains(&key);
    if !stood && (gate == Gate::IfAnnounced || said) {
        return Announced::Skipped;
    }
    let retracted = publish_config(out, retraction);
    let cleared = retraction.stateless || clear_paired_topics(out, key);
    if retracted && cleared {
        out.session.retracted.insert(key);
    }
    Announced::from(retracted && cleared)
}

pub(super) fn deliver(out: &mut HaOut<'_>, (adapter_id, entity): EntityKey, announcement: &Announcement) -> bool {
    if !publish_config(out, announcement) {
        return false;
    }
    match entity {
        Entity::Lamp(lamp_id) => {
            publish_lamp_availability(out, adapter_id, lamp_id, announcement.lamp_unreachable)
        }
        _ => true,
    }
}

fn publish_config(out: &mut HaOut<'_>, announcement: &Announcement) -> bool {
    let retain = retain_config(&announcement.payload, out.settings);
    out.publish(&announcement.topic, &announcement.payload, retain)
}

fn clear_paired_topics(out: &mut HaOut<'_>, key: EntityKey) -> bool {
    match key {
        (adapter_id, Entity::Lamp(lamp_id)) => clear_lamp_retained(out, adapter_id, lamp_id),
        _ => clear_state(out, key),
    }
}

pub(super) struct Announcement {
    pub(super) topic: String,
    pub(super) payload: String,
    lamp_unreachable: bool,
    stateless: bool,
}

impl Announcement {
    fn config(topic: String, payload: String) -> Self {
        Self { topic, payload, lamp_unreachable: false, stateless: false }
    }

    fn retraction(topic: String) -> Self {
        Self::config(topic, DISCOVERY_RETRACTION.to_string())
    }

    pub(super) fn retracts(&self) -> bool {
        self.payload == DISCOVERY_RETRACTION
    }
}

pub(super) fn build_discovery(
    out: &HaOut<'_>,
    adapter_id: u8,
    entity: Entity,
    cluster: Option<&ClusterIdentity>,
) -> Option<Announcement> {
    match entity {
        Entity::Lamp(lamp_id) => Some(build_lamp(out, adapter_id, lamp_id, cluster)),
        Entity::Group(group_id) => Some(build_group(out, adapter_id, group_id, cluster)),
        Entity::Input(short_address, instance_number) => {
            build_input(out, adapter_id, (short_address, instance_number), cluster)
        }
        Entity::KeySwitch(short_address, instance_number) => {
            build_key_switch(out, (adapter_id, short_address, instance_number), cluster)
        }
        Entity::SceneSelect => Some(build_scene_select(out, adapter_id, cluster)),
        Entity::Night => Some(build_night(out)),
        Entity::MasterSwitch(number) => Some(build_master_switch(out, number)),
    }
}

fn placement_of_the_house(ports: &MqttWorkerPorts) -> HaPlacementView {
    HaPlacementView { held: ports.has_not_read_the_rooms(), ..HaPlacementView::on_controller() }
}

#[inline(never)]
fn build_night(out: &HaOut<'_>) -> Announcement {
    let topic = out.topics.discovery_topic(SWITCH, NIGHT_OBJECT_ID);
    if !out.ports.has_rooms() {
        return Announcement::retraction(topic);
    }
    Announcement::config(topic, night_switch_discovery_json(out.topics, &out.device(None)))
}

#[inline(never)]
fn build_master_switch(out: &HaOut<'_>, number: u8) -> Announcement {
    let topic = out.topics.discovery_topic(SWITCH, &HaTopics::master_switch_object_id(number));
    let table = out.ports.rooms.rooms_table();
    match master_id_of(number).and_then(|id| table.rooms.master(id)) {
        Some(master) => Announcement::config(topic, master_switch_discovery_json(out.topics, &out.device(None), (number, &master.name))),
        None => Announcement::retraction(topic),
    }
}

fn group_topic(topics: &HaTopics, adapter_id: u8, group_id: u8) -> String {
    topics.discovery_topic(LIGHT, &HaTopics::group_object_id(adapter_id, group_id))
}

fn scene_select_topic(topics: &HaTopics, adapter_id: u8) -> String {
    topics.discovery_topic(SELECT, &HaTopics::scene_select_object_id(adapter_id))
}

#[inline(never)]
fn build_lamp(out: &HaOut<'_>, adapter_id: u8, lamp_id: u8, cluster: Option<&ClusterIdentity>) -> Announcement {
    let topic = out.topics.discovery_topic(LIGHT, &HaTopics::lamp_object_id(adapter_id, lamp_id));
    let Some(lamp) = out.ports.read_port.ha_lamp_view(adapter_id, lamp_id) else {
        return Announcement::retraction(topic);
    };
    Announcement {
        topic,
        payload: lamp_discovery_json(out.topics, &out.device(cluster), adapter_id, &lamp),
        lamp_unreachable: lamp.unreachable,
        stateless: false,
    }
}

#[inline(never)]
fn build_group(out: &HaOut<'_>, adapter_id: u8, group_id: u8, cluster: Option<&ClusterIdentity>) -> Announcement {
    let topic = group_topic(out.topics, adapter_id, group_id);
    match out.ports.read_port.ha_group_view(adapter_id, group_id) {
        Some(group) => {
            Announcement::config(topic, group_discovery_json(out.topics, &out.device(cluster), adapter_id, &group))
        }
        None => Announcement::retraction(topic),
    }
}

#[inline(never)]
fn build_scene_select(out: &HaOut<'_>, adapter_id: u8, cluster: Option<&ClusterIdentity>) -> Announcement {
    let topic = scene_select_topic(out.topics, adapter_id);
    let scenes = out.ports.read_port.ha_scene_views(adapter_id);
    if scenes.is_empty() {
        return Announcement::retraction(topic);
    }
    Announcement::config(topic, scene_select_discovery_json(out.topics, &out.device(cluster), adapter_id, &scenes))
}

#[inline(never)]
fn build_input(
    out: &HaOut<'_>,
    adapter_id: u8,
    (short_address, instance_number): (u8, u8),
    cluster: Option<&ClusterIdentity>,
) -> Option<Announcement> {
    let view = input_view(out.ports.read_port.as_ref(), adapter_id, short_address)?;
    let instance_type = view.instances.iter().find(|i| i.instance_number == instance_number)?.instance_type?;
    let component = input_component(instance_type)?;
    let topic = out.topics.discovery_topic(
        component,
        &HaTopics::input_object_id(adapter_id, short_address, instance_number),
    );
    if !(out.settings.expose_input_devices && view.ha_expose) {
        let stateless = !input_state_is_retained(instance_type);
        return Some(Announcement { stateless, ..Announcement::retraction(topic) });
    }
    let payload = input_instance_discovery_json(
        out.topics,
        &out.device(cluster),
        adapter_id,
        view.name.as_deref(),
        short_address,
        instance_number,
        instance_type,
    )?;
    Some(Announcement::config(topic, payload))
}

pub(super) fn shows_a_switch(settings: &HomeAssistantSettingsView, view: &HaInputView, instance_number: u8) -> Option<bool> {
    let instance = view.instances.iter().find(|instance| instance.instance_number == instance_number)?;
    Some(settings.expose_input_devices && view.ha_expose && instance.own_switch)
}

#[inline(never)]
fn build_key_switch(
    out: &HaOut<'_>,
    key @ (adapter_id, short_address, instance_number): (u8, u8, u8),
    cluster: Option<&ClusterIdentity>,
) -> Option<Announcement> {
    let view = input_view(out.ports.read_port.as_ref(), adapter_id, short_address)?;
    let is_shown = shows_a_switch(out.settings, &view, instance_number)?;
    let object_id = HaTopics::key_switch_object_id(adapter_id, short_address, instance_number);
    let topic = out.topics.discovery_topic(SWITCH, &object_id);
    if !is_shown {
        return Some(Announcement::retraction(topic));
    }
    let payload = key_switch_discovery_json(out.topics, &out.device(cluster), view.name.as_deref(), key);
    Some(Announcement::config(topic, payload))
}

fn retain_config(payload: &str, settings: &HomeAssistantSettingsView) -> bool {
    payload.is_empty() || settings.retain_discovery
}

pub(super) fn config_hash(payload: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    payload.hash(&mut hasher);
    hasher.finish()
}
