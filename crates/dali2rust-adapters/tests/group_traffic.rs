use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::{build_http_test_stack, BusStackRuntime, DaliRuntimeConfig, HttpTestPorts};
use dali2rust_api::http::router::Router;
use dali2rust_bus::BusConfig;
use dali2rust_gear_model::{ColorMode, Gear, GearSpec};
use dali2rust_test_support::try_wait_until;
use serde_json::{json, Value};

const SEEDS_VARIABLE: &str = "GROUP_SEEDS";
const SEEDS: std::ops::RangeInclusive<u32> = 1..=6;
const BURSTS: u32 = 8;
const LONGEST_BURST: u32 = 6;
const SCAN_PATIENCE: Duration = Duration::from_secs(30);
const SETTLE: Duration = Duration::from_secs(10);
const SCENE: u8 = 3;
const NOT_IN_THE_SCENE: u8 = 0xFF;
const GROUPS: u32 = 5;
const MARKER: u8 = 9;
const LIT_ONCE: u8 = 128;
const DEVICES: &str = "/api/v1/adapters/0/physical-devices";
const OFF: u8 = 0x00;
const GO_TO_SCENE: u8 = 0x10;
const ADD_TO_GROUP: u8 = 0x60;
const REMOVE_FROM_GROUP: u8 = 0x70;
const BROADCAST: u8 = 0xFF;
const GO_TO_LAST_ACTIVE_LEVEL: u8 = 0x0A;
const FOREIGN_DIMMING: [u8; 9] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, GO_TO_LAST_ACTIVE_LEVEL];
const OWN_DIMMING: [&str; 6] = ["up", "down", "step_up", "step_down", "on_and_step_up", "step_down_and_off"];
const MIREK_PER_KELVIN: u64 = 1_000_000;
const TC_RANGE: (u16, u16) = (153, 370);
const OVERLAPPING_GROUPS: [(u8, u8); 6] = [(0, 1), (1, 0), (1, 2), (2, 1), (1, 3), (3, 1)];
const GROUP_ZERO: &str = "/api/v1/adapters/0/groups/0/target-state";
const IN_GROUP_ZERO: [usize; 4] = [0, 1, 2, 6];
const TO_GROUP_ZERO: u8 = 0x81;
const RECALL_MAX_LEVEL: u8 = 0x05;
const RECALL_MIN_LEVEL: u8 = 0x06;
const ON_AND_STEP_UP: u8 = 0x08;
const EIGHT_SECONDS_OF_FADE: u8 = 8;
const AT_A_LEVEL_NOBODY_KNOWS: &str = "is at a level nobody knows";
const ROUNDS_OF_READING: u8 = 4;
const SEND_PATIENCE: Duration = Duration::from_secs(1);
const DALI_WORKER: usize = 0;

struct Lamp {
    groups: u16,
    limits: (u8, u8),
    scene: u8,
    white: bool,
}

const fn lamp(groups: u16, limits: (u8, u8), scene: u8, white: bool) -> Lamp {
    Lamp { groups, limits, scene, white }
}

const LAMPS: [Lamp; 10] = [
    lamp(0b0_0011, (85, 254), 120, false),
    lamp(0b0_0001, (1, 254), 200, false),
    lamp(0b0_0011, (10, 254), 90, true),
    lamp(0b0_0110, (1, 180), NOT_IN_THE_SCENE, true),
    lamp(0b0_0110, (20, 200), 150, false),
    lamp(0b0_0000, (1, 254), 60, false),
    lamp(0b0_1111, (1, 254), 250, false),
    lamp(0b0_1000, (170, 230), 200, true),
    lamp(0b0_1010, (1, 254), NOT_IN_THE_SCENE, false),
    lamp(0b0_0000, (1, 254), NOT_IN_THE_SCENE, false),
];

struct Dice(u32);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % sides
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.roll(of.len() as u32) as usize]
    }

    fn level(&mut self) -> u8 {
        1 + self.roll(254) as u8
    }

    fn command_address(&mut self) -> u8 {
        match self.roll(8) {
            0 => BROADCAST,
            1 | 2 => (self.roll(u32::from(MARKER)) as u8) << 1 | 1,
            _ => 0x81 | (self.roll(GROUPS) as u8) << 1,
        }
    }
}

struct Rig {
    router: Router,
    wire: Arc<Mutex<SimDaliTransport>>,
    absent: Vec<u8>,
    told: Vec<String>,
    marks: u8,
    begun: Instant,
    _runtime: Box<BusStackRuntime>,
}

fn installation() -> SimDaliTransport {
    let specs = LAMPS.iter().zip(0u8..).map(|(lamp, short)| {
        let random = 0x10_0000 + u32::from(short) * 0x111;
        match lamp.white {
            true => GearSpec::dt8(Some(short), random, (true, false, false), TC_RANGE),
            false => GearSpec::dt6(Some(short), random),
        }
    });
    let mut sim = SimDaliTransport::new(specs.collect()).unpaced();
    for (gear, lamp) in sim.fleet_mut().gears_mut().iter_mut().zip(&LAMPS) {
        gear.groups = lamp.groups;
        (gear.min_level, gear.max_level) = lamp.limits;
        gear.scenes[usize::from(SCENE)] = lamp.scene;
    }
    sim
}

impl Rig {
    fn commissioned() -> Self {
        let mut rig = Self::scanned();
        for short in 0..LAMPS.len() {
            rig.read(short as u64, &["common_102", "groups", "scenes", "runtime_status"]);
            let of_this_gear = format!("gear {short} ");
            let taken = || !rig.differences().iter().any(|difference| difference.starts_with(&of_this_gear));
            assert!(try_wait_until(taken, SETTLE), "the first reading: {:#?}", rig.differences());
        }
        rig.on_the_wire(&[[BROADCAST & 0xFE, LIT_ONCE]]);
        rig.settle("the first light");
        rig
    }

    fn scanned() -> Self {
        let begun = Instant::now();
        let wire = Arc::new(Mutex::new(installation()));
        let (router, _hub, runtime) = build_http_test_stack(
            "0.1.0-test",
            Arc::clone(&wire),
            BusConfig::default(),
            DaliRuntimeConfig::default(),
            None,
            &[],
            HttpTestPorts::default(),
        );
        let rig = Self { router, wire, absent: Vec::new(), told: Vec::new(), marks: 0, begun, _runtime: runtime };
        rig.send("POST", "/api/v1/adapters/0/discovery-runs", &json!({ "mode": "scan_known_short_addresses" }));
        assert!(try_wait_until(|| rig.devices().len() == LAMPS.len(), SCAN_PATIENCE), "{:?}", rig.devices());
        for short in 0..LAMPS.len() {
            let binding = format!("/api/v1/adapters/0/virtual-lamps/{short}/binding");
            rig.send("PUT", &binding, &json!({ "physical_short_address": short }));
        }
        rig
    }

    fn send(&self, method: &str, path: &str, body: &Value) {
        let response = self.router.dispatch(method, path, body.to_string().as_bytes());
        let status = response.status;
        let answer = String::from_utf8_lossy(&response.into_body_bytes()).into_owned();
        assert!((200..300).contains(&status), "{method} {path} {body} answered {status}: {answer}; {:?}", self.told);
    }

    fn read(&self, short: u64, groups: &[&str]) {
        let body = json!({ "attribute_groups": groups, "memory_banks": "none" });
        self.send("POST", &format!("{DEVICES}/{short}/attribute-reads"), &body);
    }

    fn read_group_zero(&self) {
        IN_GROUP_ZERO.iter().for_each(|short| self.read(*short as u64, &["runtime_status"]));
    }

    fn gears(&self, change: impl FnMut(&mut Gear)) {
        self.wire.lock().expect("the simulated wire").fleet_mut().gears_mut().iter_mut().for_each(change);
    }

    fn pass(&self, ms: u64) {
        let now = self.begun.elapsed().as_millis() as u64;
        self.wire.lock().expect("the simulated wire").fleet_mut().advance_to_ms(now + ms);
    }

    fn devices(&self) -> Vec<Value> {
        let answer = self.router.dispatch("GET", DEVICES, &[]).into_body_bytes();
        let list: Value = serde_json::from_slice(&answer).unwrap_or(Value::Null);
        list["physical_devices"].as_array().cloned().unwrap_or_default()
    }

    fn levels(&self, shorts: [usize; 4]) -> [Option<u64>; 4] {
        let devices = self.devices();
        let of = |short| devices.iter().find(|device| device["short_address"] == short);
        shorts.map(|short| of(short).and_then(|device| device["state"]["level"].as_u64()))
    }

    fn held(&self, shorts: [usize; 4], of: fn(&Gear) -> u8) -> [Option<u64>; 4] {
        let wire = self.wire.lock().expect("the simulated wire");
        shorts.map(|short| Some(u64::from(of(&wire.fleet().gears()[short]))))
    }

    fn reads_completed(&self) -> u64 {
        diagnostics(&self.router)["poller"]["reads_completed"].as_u64().expect("a counter")
    }

    fn ends_with_what_group_zero_holds(&self, after: &str) {
        let read = || self.levels(IN_GROUP_ZERO) == self.held(IN_GROUP_ZERO, |gear| gear.level);
        assert!(try_wait_until(read, SETTLE), "{after}: {:?}, {:?}", self.levels(IN_GROUP_ZERO), self.held(IN_GROUP_ZERO, |gear| gear.level));
    }

    fn shows_group_zero_lit_at_no_level(&self, after: &str) {
        let members = || self.devices().into_iter().filter(|device| device["short_address"].as_u64().is_some_and(|short| IN_GROUP_ZERO.contains(&(short as usize))));
        let unknown = || members().all(|device| device["state"]["power"] == "on" && device["state"]["level"].is_null());
        assert!(try_wait_until(unknown, SETTLE), "{after}: {:?}", self.levels(IN_GROUP_ZERO));
    }

    fn differences(&self) -> Vec<String> {
        let devices = self.devices();
        let sim = self.wire.lock().expect("the simulated wire");
        let present = sim.fleet().gears().iter().zip(0u8..).filter(|(_, short)| !self.absent.contains(short));
        present.filter_map(|(gear, short)| {
            let seen = devices.iter().find(|device| device["short_address"] == short)?;
            differs(gear, seen).map(|why| format!("gear {short} {why}: {}", seen["state"]))
        }).collect()
    }

    fn settle(&mut self, after: &str) {
        for _ in 0..ROUNDS_OF_READING {
            let honest = || self.differences().iter().all(|difference| difference.contains(AT_A_LEVEL_NOBODY_KNOWS));
            assert!(try_wait_until(honest, SETTLE), "after {after}\n{:#?}\n{:#?}", self.differences(), self.told);
            if self.differences().is_empty() {
                return;
            }
            self.read_the_levels_nobody_knows();
        }
        panic!("after {after} the reads somebody asked for left\n{:#?}\n{:#?}", self.differences(), self.told);
    }

    fn read_the_levels_nobody_knows(&self) {
        let of_a_present_gear = |short: &u64| !self.absent.iter().any(|absent| u64::from(*absent) == *short);
        let unknown = || {
            let devices = self.devices().into_iter().filter(|device| device["state"]["level"].is_null());
            devices.filter_map(|device| device["short_address"].as_u64()).filter(of_a_present_gear).collect::<Vec<_>>()
        };
        unknown().into_iter().for_each(|short| self.read(short, &["runtime_status"]));
        try_wait_until(|| unknown().is_empty(), SETTLE);
    }

    fn own(&mut self, dice: &mut Dice) {
        let group = format!("/api/v1/adapters/0/groups/{}/target-state", dice.roll(GROUPS));
        let (method, path, body) = match dice.roll(14) {
            0..=3 => ("PUT", group, json!({ "power": "on", "level": dice.level() })),
            4 => ("PUT", group, json!({ "power": dice.one_of(&["on", "off"]) })),
            5 => ("PUT", group, json!({ "recall": dice.one_of(&["max_level", "min_level"]) })),
            6..=8 => ("PUT", group, json!({ "dim": dice.one_of(&OWN_DIMMING) })),
            9 => ("PUT", white_group(dice), white(dice)),
            11 => ("PUT", white_group(dice), colour_alone(dice)),
            12 => return self.two_overlapping_groups_while_the_wire_is_busy(dice),
            10 => ("PUT", format!("{DEVICES}/{}/target-state", dice.roll(u32::from(MARKER))), json!({ "power": "on", "level": dice.level() })),
            _ => {
                let recall = json!({ "scope": "group", "group_id": dice.roll(GROUPS) });
                ("POST", format!("/api/v1/adapters/0/scenes/{SCENE}/recall"), recall)
            }
        };
        self.told.push(format!("own {method} {path} {body}"));
        self.send(method, &path, &body);
    }

    fn two_overlapping_groups_while_the_wire_is_busy(&mut self, dice: &mut Dice) {
        let (first, second) = dice.one_of(&OVERLAPPING_GROUPS);
        let of_group = |group: u8| format!("/api/v1/adapters/0/groups/{group}/target-state");
        let (earlier, later) = (dice.level(), dice.level());
        let commands = [
            (format!("{DEVICES}/{MARKER}/target-state"), lit_at(dice.level())),
            (of_group(first), lit_at(earlier)),
            (of_group(second), lit_at(later)),
            (of_group(first), colour_alone(dice)),
        ];
        self.told.extend(commands.iter().map(|(path, body)| format!("while the wire is busy PUT {path} {body}")));
        self.queue_up(&commands);
        self.assert_levels(|groups| match (groups & 1 << second != 0, groups & 1 << first != 0) {
            (true, _) => Some(later),
            (false, true) => Some(earlier),
            _ => None,
        });
    }

    fn queue_up(&self, commands: &[(String, Value)]) {
        let busy = self.wire.lock().expect("the simulated wire");
        std::thread::scope(|senders| {
            for (path, body) in commands {
                let queued = commands_queued_for_the_wire(&self.router);
                let router = &self.router;
                senders.spawn(move || {
                    let status = router.dispatch("PUT", path, body.to_string().as_bytes()).status;
                    assert!((200..300).contains(&status), "PUT {path} {body} answered {status}");
                });
                assert!(try_wait_until(|| commands_queued_for_the_wire(router) > queued, SEND_PATIENCE), "{path} was not queued");
            }
            drop(busy);
        });
    }

    fn assert_levels(&self, asked: impl Fn(u16) -> Option<u8>) {
        let sim = self.wire.lock().expect("the simulated wire");
        for gear in sim.fleet().gears().iter().filter(|gear| gear.enabled) {
            let Some(level) = asked(gear.groups) else {
                continue;
            };
            let held = level.clamp(gear.min_level, gear.max_level);
            assert_eq!(gear.level, held, "a gear in groups {:#07b}\n{:#?}", gear.groups, self.told);
        }
    }

    fn foreign(&mut self, dice: &mut Dice) {
        let address = dice.command_address();
        let group = dice.roll(GROUPS) as u8;
        let frames = match dice.roll(10) {
            0 | 1 => vec![[address & 0xFE, dice.level()]],
            2 => vec![[address, OFF]],
            3..=5 => vec![[address, dice.one_of(&FOREIGN_DIMMING)]],
            6 => vec![[address, GO_TO_SCENE | SCENE]],
            7 => return self.foreign_membership([address, ADD_TO_GROUP | group]),
            8 => return self.foreign_membership([address, REMOVE_FROM_GROUP | group]),
            _ => vec![[address, ADD_TO_GROUP | group], [address, OFF]],
        };
        self.on_the_wire(&frames);
    }

    fn foreign_membership(&mut self, frame: [u8; 2]) {
        self.mark();
        self.settle("the frames before a membership");
        self.on_the_wire(&[frame; 2]);
        self.settle("a membership");
    }

    fn on_the_wire(&mut self, frames: &[[u8; 2]]) {
        let mut sim = self.wire.lock().expect("the simulated wire");
        for frame in frames {
            self.told.push(format!("foreign {:02X}{:02X}", frame[0], frame[1]));
            let frame = u16::from_be_bytes(*frame);
            assert!(sim.inject_foreign_frame(frame), "the sniffer's queue is full");
            sim.fleet_mut().exchange(frame, false);
        }
    }

    fn mark(&mut self) {
        self.marks += 1;
        if self.wire.lock().expect("the simulated wire").fleet().gears()[usize::from(MARKER)].level == self.marks {
            self.marks += 1;
        }
        let level = self.marks;
        self.on_the_wire(&[[MARKER << 1, level]]);
        let heard = || self.devices().iter().any(|device| device["short_address"] == MARKER && device["state"]["level"] == level);
        assert!(try_wait_until(heard, SETTLE), "the marker was not heard: {:#?}", self.told);
    }

    fn unplug(&mut self, short: u8) {
        self.told.push(format!("gear {short} goes"));
        self.wire.lock().expect("the simulated wire").fleet_mut().gears_mut()[usize::from(short)].enabled = false;
        self.absent.push(short);
    }
}

fn white_group(dice: &mut Dice) -> String {
    format!("/api/v1/adapters/0/groups/{}/target-state", dice.roll(4))
}

fn white(dice: &mut Dice) -> Value {
    json!({ "power": "on", "level": dice.level(), "color_mode": "cct", "color_temperature_kelvin": kelvin(dice) })
}

fn colour_alone(dice: &mut Dice) -> Value {
    json!({ "color_mode": "cct", "color_temperature_kelvin": kelvin(dice) })
}

fn kelvin(dice: &mut Dice) -> u32 {
    2_800 + dice.roll(35) * 100
}

fn lit_at(level: u8) -> Value {
    json!({ "power": "on", "level": level })
}

fn commands_queued_for_the_wire(router: &Router) -> u64 {
    let diagnostics = diagnostics(router);
    diagnostics["bus"]["command_subscribers"][DALI_WORKER]["delivered"].as_u64().expect("a counter")
}

fn diagnostics(router: &Router) -> Value {
    let answer = router.dispatch("GET", "/api/v1/diagnostics", &[]).into_body_bytes();
    serde_json::from_slice(&answer).expect("the diagnostics")
}

// IEC 62386-102 §9.4
fn differs(gear: &Gear, seen: &Value) -> Option<String> {
    if seen["groups_membership"] != gear.groups {
        return Some(format!("is in groups {:#07b}, not {}", gear.groups, seen["groups_membership"]));
    }
    if seen["state"]["level"].is_null() {
        return Some(AT_A_LEVEL_NOBODY_KNOWS.to_owned());
    }
    let held = seen["state"]["level"].as_u64().map(|asked| match asked {
        0 => 0,
        asked => asked.clamp(u64::from(gear.min_level), u64::from(gear.max_level)),
    });
    if held != Some(u64::from(gear.level)) {
        return Some(format!("holds level {} within {}..={}", gear.level, gear.min_level, gear.max_level));
    }
    let power = if gear.level > 0 { "on" } else { "off" };
    if seen["state"]["power"] != power {
        return Some(format!("is {power}"));
    }
    let kelvin = seen["state"]["color_temperature_kelvin"].as_u64().filter(|kelvin| *kelvin > 0)?;
    let mirek = u64::from(gear.color_ct);
    let same = gear.color_mode == ColorMode::Cct && (MIREK_PER_KELVIN / kelvin).abs_diff(mirek) <= 1;
    (!same).then(|| format!("holds {mirek} mirek"))
}

fn seeds() -> Vec<u32> {
    let asked = std::env::var(SEEDS_VARIABLE).ok();
    asked.map_or_else(|| SEEDS.collect(), |list| list.split(',').filter_map(|seed| seed.trim().parse().ok()).collect())
}

fn an_evening_of_group_traffic(seed: u32) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut rig = Rig::commissioned();
    let (leaves_at, leaves) = (1 + dice.roll(BURSTS - 1), dice.roll(u32::from(MARKER)) as u8);
    for burst in 0..BURSTS {
        if burst == leaves_at {
            rig.unplug(leaves);
        }
        let foreign = dice.roll(2) == 0;
        for _ in 0..=dice.roll(LONGEST_BURST) {
            match foreign {
                true => rig.foreign(&mut dice),
                false => rig.own(&mut dice),
            }
        }
        rig.mark();
        rig.settle(&format!("burst {burst} of seed {seed}"));
    }
}

#[test]
fn the_registry_ends_every_burst_of_group_traffic_with_what_the_gears_hold() {
    let seeds = seeds();
    assert!(!seeds.is_empty(), "{SEEDS_VARIABLE} names no seed");
    for seed in seeds {
        an_evening_of_group_traffic(seed);
    }
}

#[test]
fn a_gear_of_the_group_with_no_lamp_obeys_and_its_record_waits_for_a_read() {
    const LAMPLESS: u8 = 1;
    const ASKED: u8 = 77;
    let mut rig = Rig::commissioned();
    rig.send("DELETE", &format!("/api/v1/adapters/0/virtual-lamps/{LAMPLESS}/binding"), &json!({}));
    rig.send("PUT", "/api/v1/adapters/0/groups/0/target-state", &lit_at(ASKED));
    rig.mark();

    let level = |rig: &Rig| rig.devices().iter().find(|device| device["short_address"] == LAMPLESS).map(|device| device["state"]["level"].clone());
    let held = rig.wire.lock().expect("the simulated wire").fleet().gears()[usize::from(LAMPLESS)].level;
    assert_eq!((held, level(&rig)), (ASKED, Some(json!(LIT_ONCE))), "the group's lamps are told, and this gear has none");
    rig.read(u64::from(LAMPLESS), &["runtime_status"]);
    assert!(try_wait_until(|| level(&rig) == Some(json!(ASKED)), SETTLE), "{:?}", level(&rig));
}

// IEC 62386-102 §11.3.12
#[test]
fn a_group_switched_on_after_a_dim_nobody_read_lit_shows_no_level_until_someone_reads_it() {
    let rig = Rig::commissioned();
    let before = rig.reads_completed();
    rig.send("PUT", GROUP_ZERO, &json!({ "dim": "up" }));
    rig.send("PUT", GROUP_ZERO, &json!({ "power": "off" }));
    let read_dark = before + IN_GROUP_ZERO.len() as u64;
    assert!(try_wait_until(|| rig.reads_completed() == read_dark, SETTLE), "each member was read dark after our UP");
    rig.send("PUT", GROUP_ZERO, &json!({ "power": "on" }));
    rig.shows_group_zero_lit_at_no_level("on");
    rig.read_group_zero();
    rig.ends_with_what_group_zero_holds("the read somebody asked for");
    assert_eq!(rig.reads_completed(), read_dark, "the poller read nothing after ON");
}

// IEC 62386-102 §9.4
#[test]
fn a_group_read_in_mid_fade_comes_back_to_the_level_it_was_told_and_not_to_the_one_the_read_saw() {
    const AN_HOUR_MS: u64 = 3_600_000;
    let rig = Rig::commissioned();
    rig.gears(|gear| gear.fade_time = EIGHT_SECONDS_OF_FADE);
    rig.send("PUT", GROUP_ZERO, &json!({ "power": "off" }));
    rig.pass(1_000);
    rig.read_group_zero();
    let caught = |level: Option<u64>| level > Some(0) && level < Some(u64::from(LIT_ONCE));
    assert!(try_wait_until(|| rig.levels(IN_GROUP_ZERO).into_iter().all(caught), SETTLE), "{:?}", rig.levels(IN_GROUP_ZERO));
    rig.pass(AN_HOUR_MS);
    rig.read_group_zero();
    assert!(try_wait_until(|| rig.levels(IN_GROUP_ZERO) == [Some(0); 4], SETTLE), "{:?}", rig.levels(IN_GROUP_ZERO));
    rig.send("PUT", GROUP_ZERO, &json!({ "power": "on" }));
    rig.pass(2 * AN_HOUR_MS);
    rig.ends_with_what_group_zero_holds("the light back on");
    assert_eq!(rig.levels(IN_GROUP_ZERO), [Some(u64::from(LIT_ONCE)); 4]);
}

// IEC 62386-102 §9.7.2
#[test]
fn a_recall_between_limits_nobody_read_lights_the_group_at_no_level_until_someone_reads_it() {
    let mut rig = Rig::scanned();
    rig.gears(|gear| gear.set_level(LIT_ONCE));
    IN_GROUP_ZERO.iter().for_each(|short| rig.read(*short as u64, &["groups"]));
    rig.read_group_zero();
    rig.ends_with_what_group_zero_holds("the first reading");
    let before = rig.reads_completed();
    for own in ["max_level", "min_level"] {
        rig.send("PUT", GROUP_ZERO, &json!({ "recall": own }));
        rig.shows_group_zero_lit_at_no_level(own);
        rig.read_group_zero();
        rig.ends_with_what_group_zero_holds(own);
    }
    for foreign in [RECALL_MAX_LEVEL, RECALL_MIN_LEVEL, ON_AND_STEP_UP] {
        rig.on_the_wire(&[[TO_GROUP_ZERO, foreign]]);
        rig.shows_group_zero_lit_at_no_level(&format!("{foreign:02X}"));
        rig.read_group_zero();
        rig.ends_with_what_group_zero_holds(&format!("{foreign:02X}"));
    }
    assert_eq!(rig.reads_completed(), before, "the poller read nothing after any of them");
}

// IEC 62386-102 §9.4, Table 14
#[test]
fn a_group_read_twice_after_a_power_cycle_comes_back_at_its_maximum() {
    const POWER_ON: u8 = 150;
    let rig = Rig::commissioned();
    rig.gears(|gear| gear.power_on.level = POWER_ON);
    rig.wire.lock().expect("the simulated wire").fleet_mut().power_cycle();
    let before = rig.reads_completed();
    for _ in 0..2 {
        rig.read_group_zero();
    }
    rig.ends_with_what_group_zero_holds("the power cycle");
    rig.send("PUT", GROUP_ZERO, &json!({ "power": "off" }));
    rig.send("PUT", GROUP_ZERO, &json!({ "power": "on" }));
    rig.ends_with_what_group_zero_holds("the light back on");
    assert_eq!(rig.levels(IN_GROUP_ZERO), rig.held(IN_GROUP_ZERO, |gear| gear.max_level));
    assert_eq!(rig.reads_completed(), before, "the registry knew the level without asking");
}
