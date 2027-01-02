use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use dali2rust_views::coalesce::BurstCoalescer;
use dali2rust_bus::worker_counters::{bump, bump_by, mirror, raise};
use dali2rust_bus::{BusFrame, BusSubscriberRx};
use dali2rust_contracts::msg::{BusEventPayload, ClusterSubject, CommandEnvelope};

use crate::runtime::bus_out::refuse_command;
use crate::runtime::discovery::{announce, plan_discovery, plan_rescan, DiscoveryJob, Entity, Gate};
use crate::runtime::face::{wake_face, wake_face_records, wake_face_restate};
use crate::runtime::ha_out::HaOut;
use crate::runtime::rule_traffic::{drain_rule_publishes, RulePublishBudget};
use crate::runtime::state::{
    follow_the_house, follow_the_keys, follow_the_masters, publish_adapter_tiles, publish_input_event, publish_key_switch, publish_lamp_states,
    republish_scene_select, tell_the_keys_owed,
};
use crate::runtime::worker::{MqttWorkerPorts, WORKER_STACK};

pub const BRIDGE_COALESCE_FROM: usize = 16;

const GROUP_ID_COUNT: u8 = 16;

const LAMPS_BETWEEN_EVENTS: usize = 8;

const LIGHTS_SETTLE: Duration = Duration::from_millis(500);

dali2rust_contracts::dispatch_bus_commands! {
    pub const MQTT_WORKER_HANDLED_COMMANDS;
    fn dispatch_mqtt_command(
        payload: &dali2rust_contracts::msg::BusCommandPayload,
        job: &mut Option<DiscoveryJob>,
        rule_publishes: &mut Vec<dali2rust_contracts::msg::MqttPublishCommand>,
        adapter_count: u8,
        ports: &MqttWorkerPorts,
        workflow: u64,
    );
    payload = payload;
    ignored = {};
    HomeAssistantDiscoveryPublishCommand(_body) => {
        *job = Some(plan_discovery(ports, adapter_count, Some(workflow)));
    },
    MqttPublishCommand(body) => {
        rule_publishes.push(body.clone());
    },
}

dali2rust_contracts::dispatch_bus_events! {
    pub const MQTT_WORKER_HANDLED_EVENTS;
    fn consume_event(payload: &BusEventPayload, out: &mut HaOut<'_>);
    payload = payload;
    ignored = {};
    RuntimeStateChangedEvent(body) => {
        let merged = out.session.owed.note(body.adapter_id, body.short_addresses, Instant::now());
        bump_by(&out.ports.counters.bus_coalesced_total, merged);
    },
    DaliInputEventObservedEvent(body) => {
        publish_input_event(out, body);
    },
    InputDeviceChangedEvent(body) => {
        out.session.heard.forget_device(body.adapter_id, body.short_address);
        follow_the_keys(out, body.adapter_id, body.short_address);
    },
    PhysicalDeviceChangedEvent(body) => {
        wake_face(out);
        lights_of_masters_may_differ(out);
        for lamp_id in out.ports.read_port.ha_lamp_ids_for_short(body.adapter_id, body.short_address) {
            announce(out, body.adapter_id, Entity::Lamp(lamp_id), Gate::IfChanged);
        }
        out.session.groups_dirty.insert(body.adapter_id);
    },
    VirtualLampChangedEvent(body) => {
        wake_face(out);
        lights_of_masters_may_differ(out);
        announce(out, body.adapter_id, Entity::Lamp(body.virtual_lamp_id), Gate::IfChanged);
        out.session.groups_dirty.insert(body.adapter_id);
    },
    GroupChangedEvent(body) => {
        announce(out, body.adapter_id, Entity::Group(body.group_id), Gate::IfChanged);
    },
    GroupMatrixChangedEvent(body) => {
        lights_of_masters_may_differ(out);
        for group_id in 0..GROUP_ID_COUNT {
            announce(out, body.adapter_id, Entity::Group(group_id), Gate::IfAnnounced);
        }
    },
    SceneChangedEvent(body) => {
        republish_scene_select(out, body.adapter_id);
    },
    KeyActionsChangedEvent(body) => {
        follow_the_keys(out, body.registry_adapter_id, body.short_address);
    },
    KeyIndicatorChangedEvent(body) => {
        publish_key_switch(out, body);
    },
    ClusterStateChangedEvent(body) => {
        channels_may_differ(out, body.subject);
        if body.subject == ClusterSubject::Info { wake_face_records(out) } else { wake_face(out) }
    },
    ClusterSettingsChangedEvent(_body) => {
        out.session.replan = true;
    },
    AdapterSettingsChangedEvent(body) => {
        announce(out, body.adapter_id, Entity::SceneSelect, Gate::IfAnnounced);
    },
    NightChangedEvent(_body) => {
        out.session.switches.house.entities.within(Duration::ZERO);
    },
}

fn lights_of_masters_may_differ(out: &mut HaOut<'_>) {
    if !out.ports.rooms.rooms_table().rooms.masters().is_empty() {
        out.session.switches.house.lights.within(LIGHTS_SETTLE);
    }
}

fn channels_may_differ(out: &mut HaOut<'_>, subject: ClusterSubject) {
    if subject != ClusterSubject::Inputs && out.ports.rooms.rooms_table().rooms.has_a_channel() {
        lights_of_masters_may_differ(out);
    }
}

fn frame_tag(frame: &BusFrame) -> &'static str {
    match frame {
        BusFrame::Command(ce) => ce.payload.variant_name(),
        BusFrame::Event(ee) => ee.payload.variant_name(),
        BusFrame::Confirmation(_) => "confirmation",
    }
}

fn bus_frames(ev_rx: &BusSubscriberRx, mut take: impl FnMut(BusFrame)) -> bool {
    loop {
        match ev_rx.try_recv() {
            Ok(frame) => take(frame),
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => return false,
        }
    }
}

fn intake(ev_rx: &BusSubscriberRx, burst: &mut BurstCoalescer<BusFrame>, out: &mut HaOut<'_>) -> bool {
    let running = bus_frames(ev_rx, |frame| {
        if let Some(state) = runtime_state(&frame) {
            return consume_event(state, out);
        }
        let key = if burst.len() >= BRIDGE_COALESCE_FROM {
            match &frame {
                BusFrame::Event(event) => dali2rust_views::ws::coalesce_key(event),
                _ => None,
            }
        } else {
            None
        };
        burst.push(key, frame);
    });
    let backlog = u32::try_from(burst.len()).unwrap_or(u32::MAX);
    raise(&out.ports.counters.bus_backlog_peak, backlog);
    let superseded = burst.take_superseded();
    if superseded > 0 {
        bump_by(&out.ports.counters.bus_coalesced_total, superseded);
    }
    running
}

fn runtime_state(frame: &BusFrame) -> Option<&BusEventPayload> {
    match frame {
        BusFrame::Event(event) if matches!(event.payload, BusEventPayload::RuntimeStateChangedEvent(_)) => Some(&event.payload),
        _ => None,
    }
}

#[inline(never)]
pub(super) fn drain_bus(
    ev_rx: &BusSubscriberRx,
    burst: &mut BurstCoalescer<BusFrame>,
    out: &mut HaOut<'_>,
    job: &mut Option<DiscoveryJob>,
    rule_budget: &mut RulePublishBudget,
) -> bool {
    let mut running = true;
    follow_retain(out);
    loop {
        running &= intake(ev_rx, burst, out);
        if out.session.owed.is_late(Instant::now()) {
            send_states(out);
        }
        let Some(frame) = burst.pop_front() else {
            break;
        };
        match &frame {
            BusFrame::Command(command) => take_command(command, out, job, rule_budget),
            BusFrame::Event(event) => consume_event(&event.payload, out),
            BusFrame::Confirmation(_) => continue,
        }
        WORKER_STACK.note(frame_tag(&frame));
    }
    if out.session.owed.is_due(Instant::now()) {
        send_states(out);
    }
    tell_the_house_owed(out);
    tell_the_keys_owed(out);
    replan_if_asked(out, job);
    running
}

fn tell_the_house_owed(out: &mut HaOut<'_>) {
    out.session.switches.house.follow(out.ports.rooms.rooms_table());
    if out.session.switches.house.entities.is_due() && !follow_the_house(out) {
        out.session.switches.house.later();
    }
    if out.session.switches.house.lights.is_due() {
        follow_the_masters(out);
        WORKER_STACK.note("master-switches");
    }
}

fn replan_if_asked(out: &mut HaOut<'_>, job: &mut Option<DiscoveryJob>) {
    if job.is_some() {
        return;
    }
    if core::mem::take(&mut out.session.replan) {
        *job = Some(plan_rescan(out.ports, out.ports.adapter_count));
    } else if core::mem::take(&mut out.session.restate) {
        *job = Some(plan_discovery(out.ports, out.ports.adapter_count, None));
    }
}

fn follow_retain(out: &mut HaOut<'_>) {
    let retain = out.settings.retain_state;
    if out.session.said_retain.replace(retain).is_some_and(|said| said != retain) {
        out.session.restate = true;
        wake_face_restate(out);
    }
}

fn take_command(
    command: &CommandEnvelope,
    out: &mut HaOut<'_>,
    job: &mut Option<DiscoveryJob>,
    rule_budget: &mut RulePublishBudget,
) {
    let mut rule_publishes = Vec::new();
    dispatch_mqtt_command(
        &command.payload,
        job,
        &mut rule_publishes,
        out.ports.adapter_count,
        out.ports,
        command.meta.correlation_id,
    );
    drain_rule_publishes(out, rule_budget, rule_publishes);
}

#[inline(never)]
fn send_states(out: &mut HaOut<'_>) {
    let started = Instant::now();
    raise(&out.ports.counters.state_oldest_peak_ms, millis(out.session.owed.age(started)));
    let Some(portion) = out.session.owed.next(LAMPS_BETWEEN_EVENTS) else {
        return;
    };
    let refused = publish_lamp_states(out, portion.adapter_id, portion.short_addresses);
    WORKER_STACK.note("lamp-states");
    let are_tiles_told = !portion.is_last_of_adapter || publish_adapter_tiles(out, portion.adapter_id);
    WORKER_STACK.note("group-fanout");
    if portion.is_last_of_adapter {
        lights_of_masters_may_differ(out);
    }
    let owed = &mut out.session.owed;
    if !refused.is_empty() || !are_tiles_told {
        owed.refused(portion, refused);
    }
    if let Some(pause) = owed.sent(started.elapsed(), Instant::now()) {
        mirror(&out.ports.counters.state_pause_ms, millis(pause));
    }
}

fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

#[inline(never)]
pub(super) fn discard_bus(ev_rx: &BusSubscriberRx, ports: &MqttWorkerPorts) -> bool {
    bus_frames(ev_rx, |frame| {
        bump(&ports.counters.bus_discarded_total);
        if let BusFrame::Command(command) = &frame {
            refuse_command(ports, command.meta.correlation_id);
        }
    })
}
