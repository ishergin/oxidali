use std::sync::{Arc, Mutex};
use std::time::Duration;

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
const LIT_AT_A_LEVEL_NOBODY_KNOWS: &str = "is lit at a level nobody knows";
const FOREIGN_DIMMING: [u8; 9] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, GO_TO_LAST_ACTIVE_LEVEL];
const OWN_DIMMING: [&str; 6] = ["up", "down", "step_up", "step_down", "on_and_step_up", "step_down_and_off"];
const MIREK_PER_KELVIN: u64 = 1_000_000;
const TC_RANGE: (u16, u16) = (153, 370);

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
    recalled_a_last_level: bool,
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
        let mut rig = Self { router, wire, absent: Vec::new(), told: Vec::new(), marks: 0, recalled_a_last_level: false, _runtime: runtime };
        rig.send("POST", "/api/v1/adapters/0/discovery-runs", &json!({ "mode": "scan_known_short_addresses" }));
        assert!(try_wait_until(|| rig.devices().len() == LAMPS.len(), SCAN_PATIENCE), "{:?}", rig.devices());
        for short in 0..LAMPS.len() {
            let binding = format!("/api/v1/adapters/0/virtual-lamps/{short}/binding");
            rig.send("PUT", &binding, &json!({ "physical_short_address": short }));
            rig.read(short as u64, &["common_102", "groups", "scenes", "runtime_status"]);
        }
        rig.settle("the first reading");
        rig.on_the_wire(&[[BROADCAST & 0xFE, LIT_ONCE]]);
        rig.settle("the first light");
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

    fn devices(&self) -> Vec<Value> {
        let answer = self.router.dispatch("GET", DEVICES, &[]).into_body_bytes();
        let list: Value = serde_json::from_slice(&answer).unwrap_or(Value::Null);
        list["physical_devices"].as_array().cloned().unwrap_or_default()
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

    // IEC 62386-102 §11.3.12
    fn read_the_last_levels_nobody_knew(&mut self) {
        if !std::mem::take(&mut self.recalled_a_last_level) {
            return;
        }
        let honest = || self.differences().iter().all(|difference| difference.contains(LIT_AT_A_LEVEL_NOBODY_KNOWS));
        assert!(try_wait_until(honest, SETTLE), "{:#?}\n{:#?}", self.differences(), self.told);
        for device in self.devices().iter().filter(|device| device["state"]["level"].is_null()) {
            self.read(device["short_address"].as_u64().expect("an address"), &["runtime_status"]);
        }
    }

    fn settle(&mut self, after: &str) {
        self.read_the_last_levels_nobody_knew();
        let settled = try_wait_until(|| self.differences().is_empty(), SETTLE);
        assert!(settled, "after {after}\n{:#?}\n{:#?}", self.differences(), self.told);
    }

    fn own(&mut self, dice: &mut Dice) {
        let group = format!("/api/v1/adapters/0/groups/{}/target-state", dice.roll(GROUPS));
        let (method, path, body) = match dice.roll(12) {
            0..=3 => ("PUT", group, json!({ "power": "on", "level": dice.level() })),
            4 => ("PUT", group, json!({ "power": dice.one_of(&["on", "off"]) })),
            5 => ("PUT", group, json!({ "recall": dice.one_of(&["max_level", "min_level"]) })),
            6..=8 => ("PUT", group, json!({ "dim": dice.one_of(&OWN_DIMMING) })),
            9 => ("PUT", white_group(dice), white(dice)),
            10 => ("PUT", format!("{DEVICES}/{}/target-state", dice.roll(u32::from(MARKER))), json!({ "power": "on", "level": dice.level() })),
            _ => {
                let recall = json!({ "scope": "group", "group_id": dice.roll(GROUPS) });
                ("POST", format!("/api/v1/adapters/0/scenes/{SCENE}/recall"), recall)
            }
        };
        self.recalled_a_last_level |= body == json!({ "power": "on" });
        self.told.push(format!("own {method} {path} {body}"));
        self.send(method, &path, &body);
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
            self.recalled_a_last_level |= frame[0] & 1 == 1 && frame[1] == GO_TO_LAST_ACTIVE_LEVEL;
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
    let kelvin = 2_800 + dice.roll(35) * 100;
    json!({ "power": "on", "level": dice.level(), "color_mode": "cct", "color_temperature_kelvin": kelvin })
}

// IEC 62386-102 §9.4
fn differs(gear: &Gear, seen: &Value) -> Option<String> {
    if seen["groups_membership"] != gear.groups {
        return Some(format!("is in groups {:#07b}, not {}", gear.groups, seen["groups_membership"]));
    }
    if seen["state"]["level"].is_null() && seen["state"]["power"] == "on" && gear.level > 0 {
        return Some(LIT_AT_A_LEVEL_NOBODY_KNOWS.to_owned());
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
