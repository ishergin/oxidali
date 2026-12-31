use std::collections::HashMap;

use dali2rust_contracts::msg::{
    BusEventPayload, DaliInputEventObservedEvent, DaliInputManualConfigEvent, DaliLampPowerReadEvent, DaliTargetScope,
    InputEventKind as WireKind, PowerState, RuntimeStateChangedEvent,
};
use dali2rust_contracts::is_cluster_repeat;
use dali2rust_rules_model::{GroupRef, LampRef, LightTarget};

use crate::runtime::engine::{ChangeOrigin, Commander, EngineInput, GroupState, InputEventKind};
use crate::runtime::world_port::RulesWorldPort;

mod cluster;
mod night;
pub(crate) use cluster::unheard;

pub(crate) use cluster::ClusterWatch;

pub(crate) fn button_kind(code: u16) -> Option<InputEventKind> {
    Some(match code {
        0x000 => InputEventKind::Release,
        0x001 => InputEventKind::Press,
        0x002 => InputEventKind::ShortPress,
        0x005 => InputEventKind::DoublePress,
        0x009 => InputEventKind::LongPressStart,
        0x00B => InputEventKind::LongPressRepeat,
        0x00C => InputEventKind::LongPressStop,
        0x00E => InputEventKind::ButtonFree,
        0x00F => InputEventKind::ButtonStuck,
        _ => return None,
    })
}

fn manual_config_inputs(ev: &DaliInputManualConfigEvent) -> Vec<EngineInput<'static>> {
    ev.named_short_addresses()
        .into_iter()
        .flatten()
        .map(|short_address| EngineInput::ManualConfigChanged {
            adapter_id: ev.registry_adapter_id,
            short_address,
        })
        .collect()
}

pub(crate) fn news_for_a_question(payload: &BusEventPayload) -> Vec<EngineInput<'static>> {
    match payload {
        BusEventPayload::DaliLampPowerReadEvent(read) => {
            target_read(read).map(|target| EngineInput::LitAnswered { target, lit: read.lit }).into_iter().collect()
        }
        BusEventPayload::RuntimeStateChangedEvent(ev) if ev.commit_dimensions.level => {
            let says_on_or_off = ev.state_setpoint.commanded_power().is_some();
            let Some(by) = Commander::of(ev.commit_source).filter(|_| says_on_or_off) else {
                return Vec::new();
            };
            ev.virtual_lamps.iter().map(|lamp_id| EngineInput::LampCommanded { adapter_id: ev.adapter_id, lamp_id, by }).collect()
        }
        _ => Vec::new(),
    }
}

fn target_read(read: &DaliLampPowerReadEvent) -> Option<LightTarget> {
    let adapter_id = read.registry_adapter_id;
    Some(match read.scope {
        DaliTargetScope::VirtualLamp => LightTarget::Lamp(LampRef { adapter_id, id: u16::from(read.virtual_lamp_id) }),
        DaliTargetScope::Group => LightTarget::Group(GroupRef { adapter_id, id: u16::from(read.group_id) }),
        DaliTargetScope::Broadcast => LightTarget::Broadcast { adapter_id },
        DaliTargetScope::Short | DaliTargetScope::AddressRange => return None,
    })
}

const OCCUPANCY_OCCUPIED_BIT: u16 = 1 << 1;
const OCCUPANCY_MOVEMENT_BIT: u16 = 1 << 0;
const OCCUPANCY_STILL_BIT: u16 = 1 << 2;

pub(crate) fn event_kinds<K: Eq + std::hash::Hash>(
    typed: WireKind,
    typed_value: u16,
    event_info: u16,
    occupied: &mut HashMap<K, bool>,
    key: Option<K>,
) -> Vec<(InputEventKind, u16)> {
    let mut kinds = Vec::new();
    match typed {
        WireKind::Button => {
            if let Some(kind) = button_kind(typed_value) {
                kinds.push((kind, typed_value));
            }
        }
        WireKind::Occupancy => occupancy_kinds(typed_value, occupied, key, &mut kinds),
        WireKind::Illuminance => kinds.push((InputEventKind::LightCrossedAbove, typed_value)),
        WireKind::Position => kinds.push((InputEventKind::PositionChanged, typed_value)),
        WireKind::Generic => kinds.push((InputEventKind::Generic, event_info)),
    }
    kinds
}

fn occupancy_kinds<K: Eq + std::hash::Hash>(
    typed_value: u16,
    occupied: &mut HashMap<K, bool>,
    key: Option<K>,
    kinds: &mut Vec<(InputEventKind, u16)>,
) {
    let still = typed_value & OCCUPANCY_STILL_BIT != 0;
    kinds.push((occupancy_report_kind(typed_value, still), typed_value));
    let Some(key) = key else {
        return;
    };
    let now_occupied = typed_value & OCCUPANCY_OCCUPIED_BIT != 0;
    let previous = occupied.insert(key, now_occupied);
    if occupancy_edge(previous, now_occupied, still) {
        let edge = if now_occupied { InputEventKind::BecameOccupied } else { InputEventKind::BecameVacant };
        kinds.push((edge, typed_value));
    }
}

fn occupancy_report_kind(typed_value: u16, still: bool) -> InputEventKind {
    if still {
        InputEventKind::OccupancyRepeat
    } else if typed_value & OCCUPANCY_MOVEMENT_BIT != 0 {
        InputEventKind::Movement
    } else {
        InputEventKind::NoMovement
    }
}

fn occupancy_edge(previous: Option<bool>, now_occupied: bool, still: bool) -> bool {
    match previous {
        Some(was) => was != now_occupied,
        None => !still,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Mover {
    adapter_id: u8,
    lamp_id: u16,
    lit: bool,
    origin: ChangeOrigin,
}

impl Mover {
    fn of(input: &EngineInput<'_>) -> Option<Self> {
        match *input {
            EngineInput::LampChanged { adapter_id, lamp_id, is_on, was_on, origin, .. } if is_on != was_on => {
                Some(Self { adapter_id, lamp_id, lit: is_on, origin })
            }
            _ => None,
        }
    }

    fn flipped(&self, group: &GroupState) -> bool {
        let member = 1u64.checked_shl(u32::from(self.lamp_id)).is_some_and(|bit| group.members & bit != 0);
        member && group.adapter_id == self.adapter_id && group.any_on == self.lit
    }
}

fn origin_of_flip(group: &GroupState, movers: &[Mover]) -> Option<ChangeOrigin> {
    if movers.is_empty() {
        return Some(ChangeOrigin::Unproven);
    }
    movers.iter().find(|mover| mover.flipped(group)).map(|mover| mover.origin)
}

#[derive(Default)]
pub(crate) struct FunnelState {
    occupied: HashMap<(u8, u8, u8), bool>,
    lamps: HashMap<(u8, u16), (bool, Option<u8>)>,
    groups: HashMap<(u8, u16), bool>,
    devices: HashMap<(u8, u8), bool>,
    active: Option<bool>,
    hcl: HashMap<dali2rust_rules_model::LightTarget, bool>,
    watch_groups: bool,
    cluster: cluster::ClusterFunnel,
    pub(crate) night: night::NightEdges,
}

impl FunnelState {
    pub(crate) fn map<'a>(
        &mut self,
        payload: &'a BusEventPayload,
        correlation_id: u64,
        world: &dyn RulesWorldPort,
    ) -> Vec<EngineInput<'a>> {
        match payload {
            BusEventPayload::DaliInputEventObservedEvent(ev) => self.input_event(ev, world),
            BusEventPayload::RuntimeStateChangedEvent(ev) => {
                let mut inputs = self.lamp_events(ev, ChangeOrigin::of(ev.commit_source, correlation_id));
                let movers: Vec<Mover> = inputs.iter().filter_map(Mover::of).collect();
                inputs.extend(self.group_edges(world, &movers));
                inputs
            }
            BusEventPayload::DaliSceneRecalledEvent(ev) if ev.error.is_none() && !is_cluster_repeat(correlation_id) => {
                vec![EngineInput::SceneRecalled {
                    adapter_id: ev.registry_adapter_id,
                    scene_id: ev.scene_id,
                    origin: ChangeOrigin::of(ev.source, correlation_id),
                }]
            }
            BusEventPayload::DaliInputManualConfigEvent(ev) => manual_config_inputs(ev),
            BusEventPayload::DaliInputDeviceLifecycleEvent(ev) => {
                vec![EngineInput::PowerCycled {
                    adapter_id: ev.registry_adapter_id,
                    short_address: ev.short_address,
                }]
            }
            BusEventPayload::Dali103ButtonSettingsReadEvent(ev) if ev.chunk_count > 0 => {
                vec![EngineInput::ButtonSettingsChanged {
                    adapter_id: ev.registry_adapter_id,
                    short_address: ev.short_address,
                }]
            }
            BusEventPayload::DaliSettingsChangedEvent(_) => self.controller_edge(world),
            BusEventPayload::RedundancyTransitionEvent(ev) => {
                self.controller_edge_from(ev.now_active)
            }
            BusEventPayload::MqttRuleMessageEvent(ev) => vec![EngineInput::MqttMessage {
                topic: ev.topic.as_str(),
                payload: ev.payload.as_slice(),
                truncated: ev.truncated,
            }],
            other => self.cluster.map(other),
        }
    }

    fn input_event<'a>(
        &mut self,
        ev: &'a DaliInputEventObservedEvent,
        world: &dyn RulesWorldPort,
    ) -> Vec<EngineInput<'a>> {
        let groups = match (ev.short_address, ev.instance_number) {
            (Some(short), Some(instance)) => {
                world.input_instance_groups(ev.registry_adapter_id, short, instance)
            }
            _ => [ev.instance_group, None, None],
        };
        let key = ev.short_address.zip(ev.instance_number).map(|(short, instance)| (ev.registry_adapter_id, short, instance));
        let kinds = event_kinds(ev.typed, ev.typed_value, ev.event_info, &mut self.occupied, key);
        kinds
            .into_iter()
            .map(|(kind, value)| EngineInput::InputEvent {
                adapter_id: ev.registry_adapter_id,
                short_address: ev.short_address,
                instance_number: ev.instance_number,
                instance_type: ev.instance_type,
                instance_groups: groups,
                kind,
                value,
            })
            .collect()
    }

    fn lamp_events<'a>(&mut self, ev: &RuntimeStateChangedEvent, origin: ChangeOrigin) -> Vec<EngineInput<'a>> {
        ev.virtual_lamps.iter().map(|lamp_id| self.lamp_event(ev, lamp_id, origin)).collect()
    }

    fn lamp_event<'a>(&mut self, ev: &RuntimeStateChangedEvent, lamp_id: u8, origin: ChangeOrigin) -> EngineInput<'a> {
        let key = (ev.adapter_id, u16::from(lamp_id));
        let held = self.lamps.get(&key).copied();
        let is_on = match ev.state_setpoint.power {
            PowerState::On => true,
            PowerState::Unknown => held.is_some_and(|(was_on, _)| was_on),
            _ => false,
        };
        let level = ev.state_setpoint.level;
        let (was_on, previous_level) = held.unwrap_or((is_on, level));
        self.lamps.insert(key, (is_on, level));
        EngineInput::LampChanged {
            adapter_id: ev.adapter_id,
            lamp_id: u16::from(lamp_id),
            is_on,
            level,
            was_on,
            previous_level,
            origin,
        }
    }

    fn controller_edge<'a>(&mut self, world: &dyn RulesWorldPort) -> Vec<EngineInput<'a>> {
        let active = world.controller_active();
        self.controller_edge_from(active)
    }

    fn controller_edge_from<'a>(&mut self, active: bool) -> Vec<EngineInput<'a>> {
        if self.active.replace(active) == Some(active) {
            return Vec::new();
        }
        let mut inputs = Vec::new();
        if active {
            inputs.push(EngineInput::ControllerStarts);
        }
        inputs.push(EngineInput::ControllerActive { active });
        inputs
    }

    pub(crate) fn seed_active(&mut self, active: bool) {
        self.active = Some(active);
    }

    pub(crate) fn set_cluster_watch(&mut self, watch: ClusterWatch) {
        self.cluster.set_watch(watch);
    }

    pub(crate) fn cluster_edges<'a>(&mut self, port: Option<&dyn crate::runtime::cluster_port::RulesClusterPort>) -> Vec<EngineInput<'a>> {
        port.map_or_else(Vec::new, |port| self.cluster.edges(port))
    }

    pub(crate) fn set_watch_groups(&mut self, on: bool) {
        if !on {
            self.groups.clear();
        }
        self.watch_groups = on;
    }

    pub(crate) fn group_edges<'a>(&mut self, world: &dyn RulesWorldPort, movers: &[Mover]) -> Vec<EngineInput<'a>> {
        if !self.watch_groups {
            return Vec::new();
        }
        let mut inputs = Vec::new();
        for group in world.groups() {
            let was_any_on = *self.groups.entry((group.adapter_id, group.id)).or_insert(group.any_on);
            if was_any_on == group.any_on {
                continue;
            }
            let Some(origin) = origin_of_flip(&group, movers) else {
                continue;
            };
            self.groups.insert((group.adapter_id, group.id), group.any_on);
            let (adapter_id, group_id, any_on) = (group.adapter_id, group.id, group.any_on);
            inputs.push(EngineInput::GroupChanged { adapter_id, group_id, any_on, was_any_on, origin });
        }
        inputs
    }

    pub(crate) fn hcl_edges<'a>(&mut self, world: &dyn RulesWorldPort) -> Vec<EngineInput<'a>> {
        let mut inputs = Vec::new();
        for state in crate::runtime::engine::hcl_per_target(world.hcl()) {
            let previous = self.hcl.insert(state.target, state.overridden);
            if previous.is_some() && previous != Some(state.overridden) {
                inputs.push(EngineInput::HclOverride {
                    started: state.overridden,
                    target: state.target,
                });
            }
        }
        inputs
    }

    pub(crate) fn tick_edges<'a>(
        &mut self,
        world: &dyn RulesWorldPort,
    ) -> Vec<EngineInput<'a>> {
        let mut inputs = self.group_edges(world, &[]);
        inputs.extend(self.hcl_edges(world));
        for device in world.devices() {
            let key = (device.adapter_id, device.short_address);
            let previous = self.devices.insert(key, device.online);
            if previous.is_some() && previous != Some(device.online) {
                inputs.push(EngineInput::DevicePresence {
                    adapter_id: device.adapter_id,
                    short_address: device.short_address,
                    online: device.online,
                });
            }
        }
        inputs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::{IdSet, LightSetpoint, RuntimeObservation, RuntimeSource};

    #[test]
    fn the_answer_and_a_command_that_says_on_or_off_are_news_for_a_question() {
        let read = |scope| DaliLampPowerReadEvent { registry_adapter_id: 1, scope, virtual_lamp_id: 6, group_id: 2, lit: Some(true) };
        for (scope, target) in [
            (DaliTargetScope::VirtualLamp, Some(LightTarget::Lamp(LampRef { adapter_id: 1, id: 6 }))),
            (DaliTargetScope::Group, Some(LightTarget::Group(GroupRef { adapter_id: 1, id: 2 }))),
            (DaliTargetScope::Broadcast, Some(LightTarget::Broadcast { adapter_id: 1 })),
            (DaliTargetScope::Short, None),
        ] {
            let news: Vec<_> = target.map(|target| EngineInput::LitAnswered { target, lit: Some(true) }).into_iter().collect();
            assert_eq!(news_for_a_question(&read(scope).into()), news, "{scope:?}");
        }
        let commit = |commit_source, level| {
            let state_setpoint = LightSetpoint { power: PowerState::Unknown, level, color: None };
            RuntimeStateChangedEvent {
                adapter_id: 1,
                virtual_lamps: [6, 9].into_iter().collect(),
                short_addresses: [6, 9].into_iter().collect(),
                commit_dimensions: state_setpoint.dimensions(),
                state_setpoint,
                state_observation: RuntimeObservation::default(),
                commit_source,
                commit_holds_hcl: true,
            }
        };
        let news = |source, level| news_for_a_question(&commit(source, level).into());
        let commanded = |by| vec![EngineInput::LampCommanded { adapter_id: 1, lamp_id: 6, by }, EngineInput::LampCommanded { adapter_id: 1, lamp_id: 9, by }];
        for source in [RuntimeSource::Sniffer, RuntimeSource::Api, RuntimeSource::Mqtt] {
            assert_eq!(news(source, Some(0)), commanded(Commander::SomebodyElse), "{source:?}");
            assert_eq!(news(source, None), [], "a colour alone turns nothing on or off");
        }
        for source in [RuntimeSource::Rules, RuntimeSource::Cluster, RuntimeSource::Rooms] {
            assert_eq!(news(source, Some(200)), commanded(Commander::PerhapsThisRule), "{source:?}");
        }
        for source in [RuntimeSource::Hcl, RuntimeSource::ClusterHcl, RuntimeSource::Readback, RuntimeSource::Poller] {
            assert_eq!(news(source, Some(200)), [], "{source:?} is nobody's press");
        }
        let mut dimmed = commit(RuntimeSource::Sniffer, None);
        dimmed.commit_dimensions.level = true;
        assert_eq!(news_for_a_question(&dimmed.into()), [], "a dim step of a lamp nobody read says neither on nor off");
    }

    fn lamp_said(funnel: &mut FunnelState, power: PowerState, level: Option<u8>) -> (bool, bool) {
        let state_setpoint = LightSetpoint { power, level, color: None };
        let event = RuntimeStateChangedEvent {
            adapter_id: 0,
            virtual_lamps: IdSet::one(1),
            short_addresses: IdSet::one(1),
            commit_dimensions: state_setpoint.dimensions(),
            state_setpoint,
            state_observation: RuntimeObservation::default(),
            commit_source: RuntimeSource::Api,
            commit_holds_hcl: true,
        };
        match funnel.lamp_events(&event, ChangeOrigin::Unproven).as_slice() {
            [EngineInput::LampChanged { was_on, is_on, .. }] => (*was_on, *is_on),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_event_that_states_no_power_is_no_edge_of_it() {
        let mut funnel = FunnelState::default();
        assert_eq!(lamp_said(&mut funnel, PowerState::On, Some(200)), (true, true), "the first word is a baseline");
        assert_eq!(lamp_said(&mut funnel, PowerState::Unknown, None), (true, true), "nobody said the lamp went dark");
        assert_eq!(lamp_said(&mut funnel, PowerState::Off, Some(0)), (true, false));
        assert_eq!(lamp_said(&mut funnel, PowerState::Unknown, None), (false, false));
        assert_eq!(lamp_said(&mut funnel, PowerState::On, Some(9)), (false, true));
        assert_eq!(lamp_said(&mut FunnelState::default(), PowerState::Unknown, None), (false, false));
    }

    fn lamp_said_by(lamp_id: u16, was_on: bool, is_on: bool) -> EngineInput<'static> {
        let (level, previous_level, origin) = (None, None, ChangeOrigin::Outside);
        EngineInput::LampChanged { adapter_id: 0, lamp_id, is_on, level, was_on, previous_level, origin }
    }

    #[test]
    fn a_lamp_flips_the_groups_it_is_in_and_only_the_way_it_went_itself() {
        let group = |adapter_id, members, any_on| GroupState { adapter_id, id: 2, any_on, all_off: !any_on, members, power_known: true };
        let lit = Mover::of(&lamp_said_by(1, false, true)).expect("it moved");
        assert!(lit.flipped(&group(0, 0b10, true)));
        assert!(!lit.flipped(&group(0, 0b01, true)), "another lamp's group");
        assert!(!lit.flipped(&group(1, 0b10, true)), "another adapter's group");
        assert!(!lit.flipped(&group(0, 0b10, false)), "a lamp that was lit darkened nothing");
        let far = Mover::of(&lamp_said_by(64, false, true)).expect("it moved");
        assert!(!far.flipped(&group(0, u64::MAX, true)));
        assert!(Mover::of(&lamp_said_by(1, true, true)).is_none(), "it stood still");
    }

    #[test]
    fn a_flip_seen_with_another_lamp_waits_for_the_lamp_that_made_it() {
        let group = GroupState { adapter_id: 0, id: 2, any_on: false, all_off: true, members: 0b10, power_known: true };
        let member = Mover::of(&lamp_said_by(1, true, false)).expect("it moved");
        let stranger = Mover::of(&lamp_said_by(5, true, false)).expect("it moved");
        assert_eq!(origin_of_flip(&group, &[stranger]), None, "its own lamp's event is still to come");
        assert_eq!(origin_of_flip(&group, &[stranger, member]), Some(ChangeOrigin::Outside));
        assert_eq!(origin_of_flip(&group, &[]), Some(ChangeOrigin::Unproven), "nobody moved and nothing is worth waiting for");
    }

    const SENSOR: Option<u8> = Some(1);
    const OCCUPIED_MOVING: u16 = 0b011;
    const OCCUPIED_MOVING_STILL: u16 = 0b111;
    const OCCUPIED_STILL: u16 = 0b110;
    const VACANT: u16 = 0b000;

    fn kinds(occupied: &mut HashMap<u8, bool>, key: Option<u8>, typed_value: u16) -> Vec<InputEventKind> {
        event_kinds(WireKind::Occupancy, typed_value, typed_value, occupied, key)
            .into_iter()
            .map(|(kind, _)| kind)
            .collect()
    }

    // IEC 62386-303 Table 2
    #[test]
    fn the_first_report_after_start_that_is_not_a_repeat_is_an_edge() {
        let mut occupied = HashMap::new();
        assert_eq!(kinds(&mut occupied, SENSOR, OCCUPIED_MOVING), [InputEventKind::Movement, InputEventKind::BecameOccupied]);
    }

    #[test]
    fn a_first_vacant_report_after_start_is_a_vacant_edge() {
        let mut occupied = HashMap::new();
        assert_eq!(kinds(&mut occupied, SENSOR, VACANT), [InputEventKind::NoMovement, InputEventKind::BecameVacant]);
    }

    // IEC 62386-303 Table 2
    #[test]
    fn still_repeats_of_the_remembered_state_wake_only_a_repeat() {
        let mut occupied = HashMap::new();
        kinds(&mut occupied, SENSOR, OCCUPIED_MOVING);
        assert_eq!(kinds(&mut occupied, SENSOR, OCCUPIED_MOVING_STILL), [InputEventKind::OccupancyRepeat]);
        assert_eq!(kinds(&mut occupied, SENSOR, OCCUPIED_STILL), [InputEventKind::OccupancyRepeat]);
    }

    #[test]
    fn a_first_still_report_after_start_only_seeds_the_state() {
        let mut occupied = HashMap::new();
        assert_eq!(kinds(&mut occupied, SENSOR, OCCUPIED_STILL), [InputEventKind::OccupancyRepeat]);
        assert_eq!(kinds(&mut occupied, SENSOR, VACANT), [InputEventKind::NoMovement, InputEventKind::BecameVacant]);
    }

    #[test]
    fn a_still_repeat_that_differs_from_the_remembered_state_is_an_edge() {
        let mut occupied = HashMap::new();
        kinds(&mut occupied, SENSOR, VACANT);
        assert_eq!(kinds(&mut occupied, SENSOR, OCCUPIED_STILL), [InputEventKind::OccupancyRepeat, InputEventKind::BecameOccupied]);
    }

    #[test]
    fn a_report_of_the_remembered_state_is_not_an_edge() {
        let mut occupied = HashMap::new();
        kinds(&mut occupied, SENSOR, OCCUPIED_MOVING);
        assert_eq!(kinds(&mut occupied, SENSOR, OCCUPIED_MOVING), [InputEventKind::Movement]);
    }

    #[test]
    fn a_report_without_an_instance_has_no_edge() {
        let mut occupied = HashMap::new();
        assert_eq!(kinds(&mut occupied, None, OCCUPIED_MOVING), [InputEventKind::Movement]);
        assert_eq!(kinds(&mut occupied, None, OCCUPIED_MOVING_STILL), [InputEventKind::OccupancyRepeat]);
    }
}
