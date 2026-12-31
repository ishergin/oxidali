use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterHintTarget, ClusterSourceClass};
use dali2rust_domain::rooms::night::RoomSet;
use dali2rust_domain::rooms::{Room, RoomLamps, Rooms, RoomsTable, FIRST_ROOM_ID};
use dali2rust_rules_model::{GroupRef, LampRef, LightTarget, ReadScope};
use dali2rust_rules_runtime::runtime::engine::{NightHere, NightSeen};
use dali2rust_rules_runtime::{
    DeviceState, EngineInput, HclTargetState, InputEventKind, InputState, SunTimes, WallTime, WorldSnapshot,
};

use super::{event_at, group, lamp, world};

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    pub fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }

    pub fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

const TRIGGERS: &[&str] = &[
    "input(dev=3, inst=0) is press",
    "input(dev=3, inst=0) is any_event",
    "input(dev=3, inst=1) becomes occupied",
    "input(dev=3, inst=2).light crosses above 300",
    "lamp(0) turns on",
    "lamp(0) turns off",
    "lamp(1) turns on",
    "lamp(1) turns off",
    "lamp(1).level crosses above 100",
    "group(0) becomes any_on",
    "group(0) becomes all_off",
    "scene(1) recalled",
    "device(3) goes offline",
    "hcl override starts for lamp(0)",
    "controller becomes active",
    "timer(\"t\") fires",
    "timer(\"u\") fires",
    "every 2s",
    "every 7s",
    "at 12:01",
    "at sunset+1m",
    "rule(\"r0\") fails",
    "mqtt \"t\"",
    "http trigger",
    "cluster.lamp(2, 6) turns on",
    "cluster.channel(3) becomes any_on",
    "cluster.scene(1) recalled",
    "night starts",
    "night ends in room(1)",
];

const CONDITIONS: &[&str] = &[
    "lamp(0) is on",
    "lamp(1).level > 90",
    "group(0) any_on",
    "time in 12:00 .. 12:05",
    "timer(\"t\") is running",
    "var(\"v\") >= 3",
    "rule(\"r1\") is enabled",
    "last_fired(\"r0\") older than 3s",
    "controller is active",
    "night is on",
    "night is off in room(1)",
];

const LIGHTS: &[&str] = &[
    "lamp(0).on()",
    "lamp(0).off()",
    "lamp(1).level(120)",
    "lamp(1).toggle()",
    "group(0).off()",
    "group(0).dim_alternate()",
    "broadcast.toggle()",
    "scene(1).recall()",
    "scene.cycle(1, 2)",
    "scene(1).apply()",
    "cluster.lamp(2, 6).toggle()",
    "cluster.channel(3).toggle()",
    "cluster.scene(1).recall()",
];

const STATE: &[&str] = &[
    "hcl.hold(lamp(0))",
    "timer(\"t\").start(1s)",
    "timer(\"u\").restart(3s)",
    "timer(\"t\").cancel()",
    "var(\"v\").add(1)",
    "var(\"v\").set(0)",
    "rule(\"r1\").disable()",
    "rule(\"r1\").enable()",
    "rule(\"r2\").disable()",
    "rule(\"r2\").enable()",
    "mqtt.publish(\"t\", \"1\")",
    "stat(\"n\").count()",
    "log(\"x\")",
    "wait 1s",
    "night.start()",
    "night.end(room(1))",
    "lamp(1).level(var(\"none\"))",
];

pub const RULES: usize = 4;

fn act(rng: &mut Rng, lights: &mut usize) -> String {
    if *lights > 0 && rng.chance(2) {
        *lights -= 1;
        return (*rng.pick(LIGHTS)).to_owned();
    }
    (*rng.pick(STATE)).to_owned()
}

fn block(rng: &mut Rng, lights: &mut usize) -> String {
    let inner = act(rng, lights);
    match rng.below(6) {
        0 => format!("after 2s do {{ {inner} }}"),
        1 => format!("if {} {{ {inner} }} else {{ {} }}", rng.pick(CONDITIONS), rng.pick(STATE)),
        _ => inner,
    }
}

pub fn document(rng: &mut Rng) -> String {
    (0..RULES)
        .map(|n| {
            let mut lights = 2;
            let triggers: Vec<String> = (0..1 + rng.below(3)).map(|_| format!("when {}", rng.pick(TRIGGERS))).collect();
            let gate = if rng.chance(3) { format!("if {}", rng.pick(CONDITIONS)) } else { String::new() };
            let acts: Vec<String> = (0..1 + rng.below(4)).map(|_| block(rng, &mut lights)).collect();
            let cooldown = rng.pick(&["cooldown 0ms", "", "cooldown 1s"]);
            let enabled = if rng.chance(5) { "enabled false" } else { "" };
            format!("rule \"r{n}\" {enabled} {cooldown} {{ {} {gate} do {} }}\n", triggers.join(" "), acts.join(" "))
        })
        .collect()
}

pub fn input(rng: &mut Rng) -> EngineInput<'static> {
    let on = rng.chance(2);
    let id = rng.below(3) as u16;
    match rng.below(15) {
        0 => event_at((3, 0), *rng.pick(&[InputEventKind::Press, InputEventKind::Release, InputEventKind::LongPressStart]), 9),
        1 => event_at((3, 1), *rng.pick(&[InputEventKind::BecameOccupied, InputEventKind::Movement]), 3),
        2 => event_at((3, 2), InputEventKind::LightCrossedAbove, *rng.pick(&[100, 300, 301, 0x3FF, 500])),
        3 | 4 => super::lamp_turned(id, on),
        5 => super::group_turned(id % 2, on),
        6 => super::scene_recalled(1 + id as u8),
        7 => EngineInput::DevicePresence { adapter_id: 0, short_address: 3, online: on },
        8 => EngineInput::HclOverride { started: on, target: LightTarget::Lamp(LampRef { adapter_id: 0, id }) },
        9 => EngineInput::ControllerActive { active: on },
        10 => EngineInput::MqttMessage { topic: "t", payload: b"4", truncated: on },
        13 => super::night_turned(on),
        11 => EngineInput::RunRule { name: ["r0", "r1", "r2", "r3"][rng.below(RULES)], dry: false },
        12 => EngineInput::ClusterCommandSeen {
            node: 2,
            outgoing: on,
            source: ClusterSourceClass::Rules,
            depth: id as u8,
            target: ClusterHintTarget::Scene { scene: 1, channel: None },
        },
        _ => EngineInput::ClusterChannelChanged { channel: 3, reads: ReadScope::Cluster, any_on: on, was_any_on: !on },
    }
}

fn the_hall() -> NightHere {
    let rooms = Rooms::default().with(FIRST_ROOM_ID, Room::named("Hall"), &RoomLamps::default()).expect("a room");
    NightHere { table: Arc::new(RoomsTable { rooms, trouble: None }), seen: None }
}

const MINUTE_MS: u64 = 60_000;
const NOON: u64 = 720;

pub fn seen(rng: &mut Rng, now_ms: u64, since_ms: u64) -> WorldSnapshot {
    let level = *rng.pick(&[None, Some(0), Some(95), Some(200)]);
    let lit = |level: Option<u8>| level.is_some_and(|level| level > 0);
    let other = Some(*rng.pick(&[0, 120]));
    let hcl = HclTargetState {
        target: LightTarget::Group(GroupRef { adapter_id: 0, id: 0 }),
        enabled: rng.chance(2),
        overridden: rng.chance(2),
    };
    let input = InputState {
        adapter_id: 0,
        short_address: 3,
        instance_number: 1,
        instance_type: None,
        occupied: Some(rng.chance(2)),
        light: None,
        position: None,
        last_event_age_ms: None,
        counts_detents: false,
        has_push: false,
        is_absent: false,
        acts_itself: false,
    };
    let device = DeviceState { adapter_id: 0, short_address: 3, online: rng.chance(2) };
    let minutes_of_day = (NOON + since_ms / MINUTE_MS) as u16;
    let hall = NightSeen { rooms: RoomSet::one(FIRST_ROOM_ID), is_everywhere: true };
    let night = NightHere { seen: *rng.pick(&[None, Some(NightSeen::default()), Some(hall)]), ..the_hall() };
    let at = WorldSnapshot {
        night,
        controller_active: !rng.chance(4),
        wall: (!rng.chance(8)).then_some(WallTime { minutes_of_day, weekday: 0 }),
        sun: Some(SunTimes { sunrise_min: 300, sunset_min: NOON as u16 + 1 }),
        ..world(now_ms)
    };
    at.with_view(|view| {
        view.lamps = vec![lamp(0, lit(level), level), lamp(1, lit(other), other), lamp(2, false, None)];
        view.groups = vec![group(0, lit(level) || lit(other), 0b011), group(1, false, 0b100)];
        view.inputs = vec![input];
        view.devices = vec![device];
        view.hcl = vec![hcl];
    })
}
