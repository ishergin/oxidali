use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::{build_http_test_stack, BusStackRuntime, DaliRuntimeConfig, HttpTestPorts};
use dali2rust_api::http::router::Router;
use dali2rust_bus::BusConfig;
use dali2rust_button_record::{PortMode, Settings};
use dali2rust_contracts::msg::{ButtonIdentity, OperationStatus};
use dali2rust_domain::dali::db4b::identity_bytes;
use dali2rust_domain::key_actions::{KeyAction, KeyGesture};
use dali2rust_gear_model::device_memory::ButtonSpec;
use dali2rust_gear_model::input_device::{instances_of, DeviceFleet, InputDeviceSpec};
use dali2rust_gear_model::{ColorMode, Gear, GearSpec};
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_test_support::try_wait_until;
use dali2rust_views::http::key_actions::KeyActionDto;
use serde_json::{json, Value};

use crate::button::Told;

pub const LAMPS: usize = 6;
pub const FIRST_SHORT: u8 = 10;
const MARKER_LAMP: usize = LAMPS;
const TC_RANGE: (u16, u16) = (153, 370);
const PATIENCE: Duration = Duration::from_secs(20);
const MIREK_PER_KELVIN: u64 = 1_000_000;
const KNOBS: u8 = 1;
const GROUP_3: u16 = 1 << 3;
const GROUP_4: u16 = 1 << 4;
const LIMITS: [(u8, u8); LAMPS] = [(1, 254), (85, 254), (1, 254), (1, 220), (10, 254), (1, 254)];
const GROUPS: [u16; LAMPS] = [GROUP_3, GROUP_3, GROUP_3 | GROUP_4, GROUP_4, 0, 0];
const SCENES: [(usize, [u8; LAMPS]); 2] = [(2, [120, 0, 90, 200, 0xFF, 60]), (5, [30, 100, 0, 0xFF, 250, 0])];
const UNDER_WAY: [&str; 2] = [OperationStatus::Accepted.rest_name(), OperationStatus::Running.rest_name()];
const API: &str = "/api/v1/adapters/0";

pub struct Controller {
    router: Router,
    wire: Arc<Mutex<SimDaliTransport>>,
    marks: u8,
    _runtime: Box<BusStackRuntime>,
}

fn lamp_specs() -> Vec<GearSpec> {
    let dt8 = |index: u8, features| GearSpec::dt8(Some(FIRST_SHORT + index), 0x10_0000 + u32::from(index) * 0x111, features, TC_RANGE);
    let dt6 = |index: u8| GearSpec::dt6(Some(FIRST_SHORT + index), 0x10_0000 + u32::from(index) * 0x111);
    vec![dt6(0), dt6(1), dt8(2, (true, false, false)), dt8(3, (true, true, true)), dt6(4), dt8(5, (true, false, false)), dt6(6)]
}

fn button(short_address: u8, port_mode: PortMode) -> InputDeviceSpec {
    let serial = [0xDB, 0x4B, 0, 0, 0, 0, 0, short_address + 1];
    let identity = ButtonIdentity { gtin: Some([4, 0x65, 0x2A, 0x10, 0x20, 0x30]), firmware: Some([1, 0]), serial, hardware: Some([4, 1]) };
    InputDeviceSpec {
        short_address: Some(short_address),
        random_address: 0x0DB4B0 + u32::from(short_address),
        application_controller: true,
        manual_config: None,
        button: Some(ButtonSpec { identity: identity_bytes(&identity), port_mode, generation: 1 }),
        instances: instances_of(port_mode),
    }
}

fn installation() -> SimDaliTransport {
    let mut sim = SimDaliTransport::new(lamp_specs()).unpaced();
    let lamps = sim.fleet_mut().gears_mut();
    for (index, lamp) in lamps.iter_mut().take(LAMPS).enumerate() {
        lamp.groups = GROUPS[index];
        (lamp.min_level, lamp.max_level) = LIMITS[index];
        for (scene, levels) in SCENES {
            lamp.scenes[scene] = levels[index];
        }
    }
    *sim.input_fleet_mut() = DeviceFleet::new(vec![button(0, PortMode::FourKeys), button(KNOBS, PortMode::EncoderAndTwoKeys)]);
    sim
}

impl Controller {
    pub fn commissioned() -> Self {
        let wire = Arc::new(Mutex::new(installation()));
        let (router, _hub, runtime) = build_http_test_stack(
            "0.1.0-test", Arc::clone(&wire), BusConfig::default(), DaliRuntimeConfig::default(), None, &[], HttpTestPorts::default(),
        );
        let controller = Self { router, wire, marks: 0, _runtime: runtime };
        controller.run("POST", "/discovery-runs", &json!({ "mode": "scan_known_short_addresses" }));
        for lamp in 0..=LAMPS {
            let short = usize::from(FIRST_SHORT) + lamp;
            controller.run("PUT", &format!("/virtual-lamps/{lamp}/binding"), &json!({ "physical_short_address": short }));
            let groups = json!({ "attribute_groups": ["common_102", "groups", "scenes", "runtime_status"], "memory_banks": "none" });
            controller.run("POST", &format!("/physical-devices/{short}/attribute-reads"), &groups);
        }
        controller.run("POST", "/input-devices/scan", &json!({}));
        for button in 0..=KNOBS {
            let group = |controller: &Self| controller.get(&format!("/input-devices/{button}/button"))["presence"]["controllers_group"].is_u64();
            assert!(try_wait_until(|| group(&controller), PATIENCE), "button {button} asks nobody");
            controller.run("POST", &format!("/input-devices/{button}/button/settings/refresh"), &json!({}));
        }
        controller
    }

    fn line(&self) -> MutexGuard<'_, SimDaliTransport> {
        self.wire.lock().expect("the simulated wire")
    }

    fn get(&self, path: &str) -> Value {
        let path = if path.starts_with('/') { format!("{API}{path}") } else { format!("/{path}") };
        serde_json::from_slice(&self.router.dispatch("GET", &path, &[]).into_body_bytes()).unwrap_or(Value::Null)
    }

    fn run(&self, method: &str, path: &str, body: &Value) {
        let response = self.router.dispatch(method, &format!("{API}{path}"), body.to_string().as_bytes());
        let status = response.status;
        let answer: Value = serde_json::from_slice(&response.into_body_bytes()).unwrap_or(Value::Null);
        assert!((200..300).contains(&status), "{method} {path} {body} answered {status}: {answer}");
        let Some(operation) = answer["operation_id"].as_str() else { return };
        let state = || self.get(&format!("api/v1/operations/{operation}"))["status"].as_str().map(String::from);
        let ended = || state().is_some_and(|state| !UNDER_WAY.contains(&state.as_str()));
        assert!(try_wait_until(ended, PATIENCE), "{path}: {:?}", state());
        assert_eq!(state().as_deref(), Some("succeeded"), "{method} {path} {body}: {}", self.get(&format!("api/v1/operations/{operation}")));
    }

    pub fn save(&self, (instance, gesture): (u8, KeyGesture), action: &KeyAction) -> (Settings, Value) {
        let key = format!("/input-devices/{}/keys/{instance}/{}", device_of(gesture), gesture.name());
        let action = serde_json::to_value(KeyActionDto::from(action)).expect("an action");
        self.run("PUT", &key, &json!({ "action": action, "without_controller": { "same": true } }));
        let held = self.line().input_fleet_mut().button_settings(usize::from(device_of(gesture))).cloned();
        (held.expect("a button"), self.get(&key))
    }

    pub fn forget(&self, (instance, gesture): (u8, KeyGesture)) {
        self.run("DELETE", &format!("/input-devices/{}/keys/{instance}/{}", device_of(gesture), gesture.name()), &json!({}));
    }

    pub fn light(&mut self, levels: &[u8; LAMPS], before: &[u8; LAMPS]) {
        for (lamp, (&level, &before)) in levels.iter().zip(before).enumerate() {
            let target = format!("/virtual-lamps/{lamp}/target-state");
            let white = json!({ "color_mode": "cct", "color_temperature_kelvin": 4000 });
            let mut on = json!({ "power": "on", "level": if level == 0 { before } else { level } });
            if self.line().fleet().gears()[lamp].spec.tc_capable {
                on.as_object_mut().expect("a body").extend(white.as_object().expect("a body").clone());
            }
            self.run("PUT", &target, &on);
            if level == 0 {
                self.run("PUT", &target, &json!({ "power": "off" }));
            }
        }
        self.mark();
        assert!(try_wait_until(|| self.unlike().is_empty(), PATIENCE), "{:#?}", self.unlike());
    }

    fn unlike(&self) -> Vec<String> {
        let seen: Vec<Value> = (0..LAMPS).map(|lamp| self.get(&format!("/virtual-lamps/{lamp}"))["state"].clone()).collect();
        let line = self.line();
        let lamps = line.fleet().gears().iter().zip(seen).enumerate();
        lamps.filter_map(|(lamp, (gear, seen))| differs(gear, &seen).then(|| format!("lamp {lamp} holds {}: {seen}", gear.level))).collect()
    }

    pub fn lamps(&self) -> Vec<Gear> {
        self.line().fleet().gears().to_vec()
    }

    pub fn told(&mut self, device: u8, told: &Told, acts: bool, is_the_last: bool) {
        let started = self.rules("activations_total");
        let frame = [device << 1, told.instance_byte, told.info];
        assert!(self.line().inject_observed_frame(frame, ObservedRawFrameKind::Forward24), "nobody listens to the line");
        if acts {
            let done = || self.rules("activations_total") > started && (!is_the_last || self.rules("continuations_pending") == 0);
            assert!(try_wait_until(done, PATIENCE), "{told:?} started nothing or did not end");
        }
        self.mark();
    }

    fn rules(&self, counter: &str) -> u64 {
        self.get("api/v1/stats")["rules"][counter].as_u64().expect("a counter")
    }

    pub fn mark(&mut self) {
        self.marks = if self.line().fleet().gears()[MARKER_LAMP].level == self.marks % 100 + 1 { self.marks + 2 } else { self.marks + 1 } % 100;
        let level = self.marks % 100 + 1;
        self.run("PUT", &format!("/virtual-lamps/{MARKER_LAMP}/target-state"), &json!({ "power": "on", "level": level }));
        let reached = || self.line().fleet().gears()[MARKER_LAMP].level == level;
        assert!(try_wait_until(reached, PATIENCE), "the marker stays at {}", self.line().fleet().gears()[MARKER_LAMP].level);
    }

    pub fn sent(&self) -> Vec<String> {
        self.line().sent_frames().iter().map(|frame| format!("{frame:04X}")).collect()
    }
}

pub fn device_of(gesture: KeyGesture) -> u8 {
    if gesture.is_a_turn() { KNOBS } else { 0 }
}

fn differs(gear: &Gear, seen: &Value) -> bool {
    let level = u64::from(gear.level);
    let warm = seen["color_temperature_kelvin"].as_u64().filter(|kelvin| *kelvin > 0 && gear.color_mode == ColorMode::Cct);
    let mirek = warm.map(|kelvin| MIREK_PER_KELVIN / kelvin);
    seen["power"] != if level > 0 { "on" } else { "off" }
        || seen["level"].as_u64().map(|asked| if asked == 0 { 0 } else { asked.clamp(gear.min_level.into(), gear.max_level.into()) }) != Some(level)
        || mirek.is_some_and(|mirek| mirek.abs_diff(u64::from(gear.color_ct)) > 1)
}
