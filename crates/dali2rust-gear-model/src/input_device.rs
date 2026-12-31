use dali2rust_button_record::{PortMode, Settings};
use dali2rust_domain::dali::db4b::{instance_type_of, port_mode_from};
use dali2rust_domain::dali::dev103::{
    feedback_capability, feedback_colour_capability, instance_type, ButtonEvent, Device103Address,
    ForwardFrame24, InstanceAddress, MAX_SHORT_ADDRESS, SHORT_ADDRESS_MASK,
};
use dali2rust_platform::dali::TransferOutcome;

use crate::device_memory::{BankAnswer, ButtonSpec, DeviceMemory};
use crate::firmware_receiver::FirmwareReceiver;
use crate::manual_config::{ManualConfigSpec, ManualConfigState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackDialect {
    DiiaCorrected,
    Ed1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackSpec {
    pub dialect: FeedbackDialect,
    pub capability: u8,
    pub colour_capability: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct InstanceSpec {
    pub instance_type: u8,
    pub feedback: Option<FeedbackSpec>,
}

#[derive(Debug, Clone)]
pub struct InputDeviceSpec {
    pub short_address: Option<u8>,
    pub random_address: u32,
    pub application_controller: bool,
    pub manual_config: Option<ManualConfigSpec>,
    pub button: Option<ButtonSpec>,
    pub instances: Vec<InstanceSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FeedbackState {
    spec: FeedbackSpec,
    active: bool,
    timing: u8,
    active_brightness: u8,
    active_colour: u8,
    inactive_brightness: u8,
    inactive_colour: u8,
}

impl FeedbackState {
    fn new(spec: FeedbackSpec) -> Self {
        Self {
            spec,
            active: false,
            timing: 255,
            active_brightness: 255,
            active_colour: 63,
            inactive_brightness: 0,
            inactive_colour: 63,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InstanceState {
    instance_type: u8,
    enabled: bool,
    scheme: u8,
    filter: [u8; 3],
    priority: u8,
    groups: [Option<u8>; 3],
    timers: [u8; 4],
    feedback: Option<FeedbackState>,
    occupancy: u8,
    manual: Option<ManualConfigState>,
}

pub const T_SHORT_MIN_UNITS: u8 = 5;
pub const T_DOUBLE_MIN_UNITS: u8 = 5;

impl InstanceState {
    fn new(spec: &InstanceSpec, manual: Option<ManualConfigSpec>) -> Self {
        Self {
            manual: manual.map(ManualConfigState::of_instance),
            instance_type: spec.instance_type,
            enabled: true,
            scheme: 0,
            filter: [0xF4, 0, 0],
            priority: 3,
            groups: [None; 3],
            timers: [25, 0, 8, 20],
            feedback: spec.feedback.map(FeedbackState::new),
            occupancy: 0x00,
        }
    }

    // IEC 62386-103 §9.11.1
    fn after_reset(&self) -> Self {
        let spec = InstanceSpec { instance_type: self.instance_type, feedback: self.feedback.map(|feedback| feedback.spec) };
        Self { enabled: self.enabled, occupancy: self.occupancy, manual: self.manual, ..Self::new(&spec, None) }
    }
}

#[derive(Debug)]
struct DeviceState {
    on_the_line: bool,
    short_address: Option<u8>,
    random_address: u32,
    initialise: bool,
    withdrawn: bool,
    device_groups: u32,
    application_controller: bool,
    application_active: bool,
    manual: Option<ManualConfigState>,
    memory: DeviceMemory,
    firmware: Option<FirmwareReceiver>,
    write_enabled: bool,
    instances: Vec<InstanceState>,
}

#[derive(Debug)]
pub struct DeviceFleet {
    devices: Vec<DeviceState>,
    dtr: [u8; 3],
    search: [u8; 3],
    quiescent: bool,
    pending_twice: Option<[u8; 3]>,
}

impl DeviceFleet {
    #[must_use]
    pub fn new(specs: Vec<InputDeviceSpec>) -> Self {
        let devices = specs
            .into_iter()
            .map(|spec| DeviceState {
                on_the_line: true,
                short_address: spec.short_address,
                random_address: spec.random_address & 0x00FF_FFFF,
                initialise: false,
                withdrawn: false,
                device_groups: 0,
                application_controller: spec.application_controller,
                application_active: spec.application_controller,
                manual: spec.manual_config.map(ManualConfigState::of_device),
                memory: spec.button.as_ref().map_or_else(DeviceMemory::of_panel, DeviceMemory::of_button),
                firmware: spec.button.as_ref().map(|button| FirmwareReceiver::new(&button.identity)),
                write_enabled: false,
                instances: spec
                    .instances
                    .iter()
                    .map(|instance| InstanceState::new(instance, spec.manual_config))
                    .collect(),
            })
            .collect();
        Self {
            devices,
            dtr: [0; 3],
            search: [0xFF; 3],
            quiescent: false,
            pending_twice: None,
        }
    }

    // IEC 62386-101 §9.3
    pub fn hear_another_length(&mut self) {
        self.devices.iter_mut().filter_map(|device| device.firmware.as_mut()).for_each(FirmwareReceiver::interrupt);
    }

    pub fn exchange32(&mut self, bytes: [u8; 4]) -> TransferOutcome {
        self.pending_twice = None;
        let mut answers = Vec::new();
        for device in self.devices.iter_mut().filter(|device| device.on_the_line) {
            let Some(receiver) = device.firmware.as_mut() else { continue };
            answers.extend(receiver.receive(bytes, device.short_address));
            device.memory.hold_firmware_version(receiver.firmware());
        }
        heard(&answers, 0)
    }

    pub fn exchange24(&mut self, bytes: [u8; 3], _expects_backward: bool) -> TransferOutcome {
        self.hear_another_length();
        let frame = ForwardFrame24::from_bytes(bytes);
        if !frame.is_command() {
            return TransferOutcome::NoAnswer;
        }
        let twice_armed = self.pending_twice == Some(bytes);
        let outcome = if let Some(Device103Address::Special(_)) = frame.address() {
            self.on_special(bytes[1], bytes[2], twice_armed)
        } else {
            self.on_addressed(frame, bytes, twice_armed)
        };
        self.pending_twice = if twice_armed { None } else { Some(bytes) };
        outcome
    }

    fn on_addressed(
        &mut self,
        frame: ForwardFrame24,
        bytes: [u8; 3],
        twice_armed: bool,
    ) -> TransferOutcome {
        let (Some(address), Some(instance)) = (frame.address(), frame.instance()) else {
            return TransferOutcome::NoAnswer;
        };
        let opcode = frame.opcode();
        if instance == InstanceAddress::Device && opcode == READ_MEMORY_LOCATION {
            return self.read_memory(address);
        }
        let dtr = self.dtr;
        let mut answers: Vec<u8> = Vec::new();
        let mut yes_without_value = 0u32;
        for device in self.devices.iter_mut().filter(|d| addressed(d, address)) {
            device.write_enabled &= instance == InstanceAddress::Device && READS_A_REGISTER.contains(&opcode);
            match device_or_instance(device, instance, opcode, dtr, twice_armed) {
                Reply::Value(v) => answers.push(v),
                Reply::Yes => yes_without_value += 1,
                Reply::Silent => {}
            }
        }
        let _ = bytes;
        heard(&answers, yes_without_value)
    }

    fn read_memory(&mut self, address: Device103Address) -> TransferOutcome {
        let [location, bank, _] = self.dtr;
        let holders = self.devices.iter_mut().filter(|device| addressed(device, address));
        let reads: Vec<BankAnswer> = holders
            .filter_map(|device| {
                device.write_enabled = false;
                device.memory.read(bank, location)
            })
            .collect();
        self.answer_from_the_bank(&reads)
    }

    // IEC 62386-103 §9.10.5
    fn write_memory(&mut self, value: u8) -> TransferOutcome {
        let [location, bank, _] = self.dtr;
        let writable = self.devices.iter_mut().filter(|device| device.on_the_line && device.write_enabled);
        let written: Vec<BankAnswer> = writable.filter_map(|device| device.write(bank, location, value)).collect();
        self.answer_from_the_bank(&written)
    }

    fn answer_from_the_bank(&mut self, touched: &[BankAnswer]) -> TransferOutcome {
        if let Some(first) = touched.first() {
            self.dtr[0] = first.next_location;
        }
        let answers: Vec<u8> = touched.iter().filter_map(|answer| answer.value).collect();
        heard(&answers, 0)
    }

    fn on_special(&mut self, selector: u8, data: u8, twice_armed: bool) -> TransferOutcome {
        if !KEEPS_WRITE_ENABLE.contains(&selector) {
            self.devices.iter_mut().for_each(|device| device.write_enabled = false);
        }
        match selector {
            0x20 => return self.write_memory(data),
            0x30 => self.dtr[0] = data,
            0x31 => self.dtr[1] = data,
            0x32 => self.dtr[2] = data,
            0x05 => self.search[0] = data,
            0x06 => self.search[1] = data,
            0x07 => self.search[2] = data,
            0x00 => self.terminate(),
            // IEC 62386-103 Table 23
            0x01 if twice_armed => self.initialise(data),
            0x02 if twice_armed => {}
            0x03 => return self.compare(),
            0x04 => self.withdraw(),
            0x08 => self.program_short_address(data),
            0x09 => return self.verify_short_address(data),
            0x0A => return self.query_short_address(),
            _ => {}
        }
        TransferOutcome::NoAnswer
    }

    fn terminate(&mut self) {
        for device in &mut self.devices {
            device.initialise = false;
            device.withdrawn = false;
        }
    }

    fn initialise(&mut self, scope: u8) {
        for device in self.devices.iter_mut().filter(|device| device.on_the_line) {
            device.initialise = match scope {
                0x7F => device.short_address.is_none(),
                0xFF => true,
                raw => device.short_address == Some(raw & 0x3F),
            };
            device.withdrawn = false;
        }
    }

    fn compare(&mut self) -> TransferOutcome {
        let search = u32::from(self.search[0]) << 16
            | u32::from(self.search[1]) << 8
            | u32::from(self.search[2]);
        let yes = self
            .devices
            .iter()
            .filter(|d| d.initialise && !d.withdrawn && d.random_address <= search)
            .count();
        match yes {
            0 => TransferOutcome::NoAnswer,
            1 => TransferOutcome::Answer(0xFF),
            _ => TransferOutcome::CorruptedInWindow,
        }
    }

    fn withdraw(&mut self) {
        let search = u32::from(self.search[0]) << 16
            | u32::from(self.search[1]) << 8
            | u32::from(self.search[2]);
        for device in &mut self.devices {
            if device.initialise && device.random_address == search {
                device.withdrawn = true;
            }
        }
    }

    // IEC 62386-103 §11.10.10
    fn program_short_address(&mut self, raw: u8) {
        let search = u32::from(self.search[0]) << 16
            | u32::from(self.search[1]) << 8
            | u32::from(self.search[2]);
        for device in &mut self.devices {
            if device.initialise && !device.withdrawn && device.random_address == search {
                device.short_address = (raw <= 0x3F).then_some(raw & 0x3F);
                if raw > 0x3F {
                    device.short_address = None;
                }
                revert_schemes_needing_address(device);
            }
        }
    }

    fn verify_short_address(&mut self, raw: u8) -> TransferOutcome {
        let yes = self
            .devices
            .iter()
            .filter(|d| d.initialise && d.short_address == Some(raw & 0x3F))
            .count();
        match yes {
            0 => TransferOutcome::NoAnswer,
            1 => TransferOutcome::Answer(0xFF),
            _ => TransferOutcome::CorruptedInWindow,
        }
    }

    fn query_short_address(&mut self) -> TransferOutcome {
        let mut answers = self
            .devices
            .iter()
            .filter(|d| d.initialise && !d.withdrawn)
            .filter_map(|d| d.short_address);
        match (answers.next(), answers.next()) {
            (None, _) => TransferOutcome::NoAnswer,
            (Some(a), None) => TransferOutcome::Answer(a),
            _ => TransferOutcome::CorruptedInWindow,
        }
    }

    pub fn set_on_the_line(&mut self, device: usize, on_the_line: bool) -> bool {
        let Some(device) = self.devices.get_mut(device) else {
            return false;
        };
        device.on_the_line = on_the_line;
        device.initialise &= on_the_line;
        if let Some(receiver) = device.firmware.as_mut().filter(|_| !on_the_line) {
            receiver.lose_power();
        }
        true
    }

    #[must_use]
    pub fn button_settings(&self, device: usize) -> Option<&Settings> {
        self.devices.get(device)?.memory.settings()
    }

    pub fn set_application_active(&mut self, device: usize, active: bool) {
        if let Some(device) = self.devices.get_mut(device) {
            device.application_active = active && device.application_controller;
        }
    }

    pub fn commission_instance(
        &mut self,
        device: usize,
        instance: usize,
        scheme: u8,
        event_filter: u8,
    ) -> bool {
        let Some(dev) = self.devices.get_mut(device) else {
            return false;
        };
        let Some(inst) = dev.instances.get_mut(instance) else {
            return false;
        };
        inst.scheme = scheme;
        inst.filter[0] = event_filter;
        true
    }

    pub fn set_quiescent(&mut self, on: bool) {
        self.quiescent = on;
    }

    pub fn button_edge(&mut self, device: usize, instance: usize, pressed: bool) -> Vec<[u8; 3]> {
        self.button_event(device, instance, if pressed { ButtonEvent::Press } else { ButtonEvent::Release })
    }

    pub fn button_event(&mut self, device: usize, instance: usize, event: ButtonEvent) -> Vec<[u8; 3]> {
        let quiescent = self.quiescent;
        let Some(dev) = self.devices.get_mut(device).filter(|dev| dev.on_the_line) else { return Vec::new() };
        let short = dev.short_address;
        let Some(inst) = dev.instances.get_mut(instance) else { return Vec::new() };
        if quiescent || !inst.enabled || inst.instance_type != 1 {
            return Vec::new();
        }
        if inst.filter[0] & event.filter_bit() == 0 {
            return Vec::new();
        }
        encode_event(inst, short, instance as u8, event.code())
            .map(|f| vec![f])
            .unwrap_or_default()
    }

    pub fn occupancy_transition(
        &mut self,
        device: usize,
        instance: usize,
        input_value: u8,
        event_info: u16,
    ) -> Vec<[u8; 3]> {
        let quiescent = self.quiescent;
        let Some(dev) = self.devices.get_mut(device).filter(|dev| dev.on_the_line) else { return Vec::new() };
        let short = dev.short_address;
        let Some(inst) = dev.instances.get_mut(instance) else { return Vec::new() };
        if inst.instance_type != 3 {
            return Vec::new();
        }
        inst.occupancy = input_value;
        if quiescent || !inst.enabled {
            return Vec::new();
        }
        encode_event(inst, short, instance as u8, event_info)
            .map(|f| vec![f])
            .unwrap_or_default()
    }
}

// IEC 62386-103 §11.6.15
const READ_MEMORY_LOCATION: u8 = 0x3C;
// IEC 62386-103 §9.10.5
const READS_A_REGISTER: [u8; 3] = [0x36, 0x37, 0x38];
const KEEPS_WRITE_ENABLE: [u8; 5] = [0x20, 0x21, 0x30, 0x31, 0x32];

const KEY_INDICATOR: FeedbackSpec = FeedbackSpec {
    dialect: FeedbackDialect::DiiaCorrected,
    capability: feedback_capability::VISIBLE | feedback_capability::BRIGHTNESS,
    colour_capability: 0,
};

impl DeviceState {
    fn write(&mut self, bank: u8, location: u8, value: u8) -> Option<BankAnswer> {
        let shape = |settings: &Settings| (settings.port_mode(), settings.indicators_fitted());
        let before = self.memory.settings().map(shape);
        let written = self.memory.write(bank, location, value);
        let after = self.memory.settings().map(shape);
        if let Some((mode, fitted)) = after.filter(|_| after != before) {
            if before.is_none_or(|(was, _)| was != mode) {
                self.instances = instances_of(mode).iter().map(|spec| InstanceState::new(spec, None)).collect();
            }
            self.fit_indicators(fitted);
        }
        written
    }

    fn fit_indicators(&mut self, fitted: bool) {
        for key in self.instances.iter_mut().filter(|key| key.instance_type == instance_type::PUSH_BUTTON) {
            key.feedback = fitted.then(|| FeedbackState::new(KEY_INDICATOR));
        }
    }
}

#[must_use]
pub fn instances_of(mode: PortMode) -> Vec<InstanceSpec> {
    let types = port_mode_from(mode as u8).into_iter().flat_map(|mode| (0..).map_while(move |n| instance_type_of(mode, n)));
    types.map(|instance_type| InstanceSpec { instance_type, feedback: None }).collect()
}

// IEC 62386-101 §8.2.5
fn heard(answers: &[u8], yes_without_value: u32) -> TransferOutcome {
    match (answers, yes_without_value) {
        ([], 0) => TransferOutcome::NoAnswer,
        ([only], 0) => TransferOutcome::Answer(*only),
        _ => TransferOutcome::CorruptedInWindow,
    }
}

fn addressed(device: &DeviceState, address: Device103Address) -> bool {
    device.on_the_line && answers_to(device, address)
}

fn answers_to(device: &DeviceState, address: Device103Address) -> bool {
    match address {
        Device103Address::Short(short) => device.short_address == Some(short),
        Device103Address::Group(group) => group < 32 && device.device_groups & (1 << group) != 0,
        Device103Address::Broadcast => true,
        Device103Address::BroadcastUnaddressed => device.short_address.is_none(),
        Device103Address::Special(_) => false,
    }
}

enum Reply {
    Value(u8),
    Yes,
    Silent,
}

fn device_or_instance(
    device: &mut DeviceState,
    instance: InstanceAddress,
    opcode: u8,
    dtr: [u8; 3],
    twice_armed: bool,
) -> Reply {
    match instance {
        InstanceAddress::FeatureDevice => manual_device_command(device, opcode, dtr[0], twice_armed),
        InstanceAddress::Device => on_device_command(device, opcode, dtr, twice_armed),
        InstanceAddress::Number(n) => {
            with_instances(device, |i| i.0 == usize::from(n), opcode, dtr, twice_armed, false)
        }
        InstanceAddress::Group(g) => with_instances(
            device,
            |i| i.1.groups.iter().flatten().any(|x| *x == g),
            opcode,
            dtr,
            twice_armed,
            false,
        ),
        InstanceAddress::Type(t) => {
            with_instances(device, |i| i.1.instance_type == t, opcode, dtr, twice_armed, false)
        }
        InstanceAddress::Broadcast => with_instances(device, |_| true, opcode, dtr, twice_armed, false),
        InstanceAddress::FeatureNumber(n) => {
            with_instances(device, |i| i.0 == usize::from(n), opcode, dtr, twice_armed, true)
        }
        InstanceAddress::FeatureGroup(g) => with_instances(
            device,
            |i| i.1.groups[0] == Some(g) || i.1.groups[1] == Some(g) || i.1.groups[2] == Some(g),
            opcode,
            dtr,
            twice_armed,
            true,
        ),
        InstanceAddress::FeatureType(t) => {
            with_instances(device, |i| i.1.instance_type == t, opcode, dtr, twice_armed, true)
        }
        InstanceAddress::FeatureBroadcast => {
            with_instances(device, |_| true, opcode, dtr, twice_armed, true)
        }
    }
}

// IEC 62386-333 Table 9
const MANUAL_CONFIG_LAST_OPCODE: u8 = 0x0F;
const MANUAL_SHORT_ADDRESS: u8 = 1 << 0;

fn manual_reply(
    manual: Option<&mut ManualConfigState>,
    opcode: u8,
    dtr0: u8,
    twice_armed: bool,
) -> Reply {
    manual
        .and_then(|state| state.command(opcode, dtr0, twice_armed))
        .map_or(Reply::Silent, Reply::Value)
}

// IEC 62386-333 §9.4.5.2
fn manual_device_command(device: &mut DeviceState, opcode: u8, dtr0: u8, twice_armed: bool) -> Reply {
    let held = |device: &DeviceState| device.manual.is_some_and(|m| m.part_103() & MANUAL_SHORT_ADDRESS != 0);
    let before = held(device);
    let reply = manual_reply(device.manual.as_mut(), opcode, dtr0, twice_armed);
    if before && !held(device) {
        device.short_address = None;
    }
    reply
}

const STATUS_SHORT_ADDRESS_MASK: u8 = 1 << 2;
const STATUS_APPLICATION_ACTIVE: u8 = 1 << 3;

// IEC 62386-103 Table 15
fn device_status(device: &DeviceState) -> u8 {
    let unaddressed = if device.short_address.is_none() { STATUS_SHORT_ADDRESS_MASK } else { 0 };
    let active = if device.application_active { STATUS_APPLICATION_ACTIVE } else { 0 };
    unaddressed | active
}

// IEC 62386-103 §11.5.6, §11.5.7
fn set_application_active(device: &mut DeviceState, active: bool, twice_armed: bool) -> Reply {
    if twice_armed && device.application_controller {
        device.application_active = active;
    }
    Reply::Silent
}

// IEC 62386-103 §11.5.4
fn set_short_address(device: &mut DeviceState, raw: u8) -> Reply {
    if raw <= MAX_SHORT_ADDRESS || raw == SHORT_ADDRESS_MASK {
        device.short_address = Some(raw).filter(|raw| *raw <= MAX_SHORT_ADDRESS);
        revert_schemes_needing_address(device);
    }
    Reply::Silent
}

fn on_device_command(device: &mut DeviceState, opcode: u8, dtr: [u8; 3], twice_armed: bool) -> Reply {
    match opcode {
        0x15 if twice_armed => {
            device.write_enabled = true;
            Reply::Silent
        }
        0x10 if twice_armed => {
            device.device_groups = 0;
            device.instances = device.instances.iter().map(InstanceState::after_reset).collect();
            Reply::Silent
        }
        0x14 if twice_armed => set_short_address(device, dtr[0]),
        0x48 if device.instances.iter().all(|held| *held == held.after_reset()) => Reply::Value(0xFF),
        0x16 => set_application_active(device, true, twice_armed),
        0x17 => set_application_active(device, false, twice_armed),
        0x3D if device.application_active => Reply::Value(0xFF),
        0x30 => Reply::Value(device_status(device)),
        0x33 if device.short_address.is_none() => Reply::Value(0xFF),
        0x34 => Reply::Value(2 << 2),
        0x35 => Reply::Value(u8::try_from(device.instances.len()).unwrap_or(u8::MAX)),
        0x36 => Reply::Value(dtr[0]),
        0x37 => Reply::Value(dtr[1]),
        0x38 => Reply::Value(dtr[2]),
        0x46 => Reply::Value(
            u8::from(!device.instances.is_empty()) << 1 | u8::from(device.application_controller),
        ),
        _ => Reply::Silent,
    }
}

fn with_instances(
    device: &mut DeviceState,
    select: impl Fn((usize, &InstanceState)) -> bool,
    opcode: u8,
    dtr: [u8; 3],
    twice_armed: bool,
    feature: bool,
) -> Reply {
    let selected: Vec<usize> = device
        .instances
        .iter()
        .enumerate()
        .filter(|(n, i)| select((*n, i)))
        .map(|(n, _)| n)
        .collect();
    let mut answers: Vec<u8> = Vec::new();
    for n in selected {
        let reply = if feature && opcode <= MANUAL_CONFIG_LAST_OPCODE {
            manual_reply(device.instances[n].manual.as_mut(), opcode, dtr[0], twice_armed)
        } else if feature {
            feedback_command(&mut device.instances, n, opcode, dtr[0], twice_armed)
        } else {
            bus_instance_command(device, n, opcode, dtr[0], twice_armed)
        };
        match reply {
            Reply::Value(v) => answers.push(v),
            Reply::Yes => answers.push(0xFF),
            Reply::Silent => {}
        }
    }
    match answers.as_slice() {
        [] => Reply::Silent,
        [only] => Reply::Value(*only),
        _ => Reply::Yes,
    }
}

// IEC 62386-333 §9.4.5.1, Table 6
fn write_is_under_local_control(inst: &InstanceState, opcode: u8) -> bool {
    let variable_bit = match opcode {
        0x64 => 0,
        0x65 => 1,
        0x66 => 2,
        0x62 | 0x63 => 3,
        0x61 => 4,
        0x68 => 5,
        0x67 => 6,
        _ => return false,
    };
    inst.manual.is_some_and(|manual| manual.part_103() & (1 << variable_bit) != 0)
}

fn bus_instance_command(
    device: &mut DeviceState,
    n: usize,
    opcode: u8,
    dtr0: u8,
    twice_armed: bool,
) -> Reply {
    if twice_armed && write_is_under_local_control(&device.instances[n], opcode) {
        return Reply::Silent;
    }
    instance_command(device, n, opcode, dtr0, twice_armed)
}

fn instance_command(
    device: &mut DeviceState,
    n: usize,
    opcode: u8,
    dtr0: u8,
    twice_armed: bool,
) -> Reply {
    let short = device.short_address;
    let inst = &mut device.instances[n];
    match opcode {
        0x61 if twice_armed && (2..=5).contains(&dtr0) => set(&mut inst.priority, dtr0),
        0x62 if twice_armed => set(&mut inst.enabled, true),
        0x63 if twice_armed => set(&mut inst.enabled, false),
        0x64 if twice_armed => set_group(&mut inst.groups[0], dtr0),
        0x65 if twice_armed => set_group(&mut inst.groups[1], dtr0),
        0x66 if twice_armed => set_group(&mut inst.groups[2], dtr0),
        0x67 if twice_armed && dtr0 <= 4 => {
            inst.scheme = dtr0;
            revert_scheme_if_unsupported(inst, short);
            Reply::Silent
        }
        0x68 if twice_armed => set(&mut inst.filter[0], dtr0),
        0x00 if twice_armed => set_timer(&mut inst.timers[0], dtr0, T_SHORT_MIN_UNITS, 255, false),
        0x01 if twice_armed => set_timer(&mut inst.timers[1], dtr0, T_DOUBLE_MIN_UNITS, 100, true),
        0x02 if twice_armed => set_timer(&mut inst.timers[2], dtr0, 5, 100, false),
        0x03 if twice_armed => set_timer(&mut inst.timers[3], dtr0, 5, 255, false),
        0x80 => Reply::Value(inst.instance_type),
        0x81 if matches!(inst.instance_type, 2 | 4) => Reply::Value(8),
        0x83 => Reply::Value(if inst.enabled { 0x02 } else { 0x00 }),
        0x84 => Reply::Value(inst.priority),
        0x86 => yes_no(inst.enabled),
        0x88 => group_answer(inst.groups[0]),
        0x89 => group_answer(inst.groups[1]),
        0x8A => group_answer(inst.groups[2]),
        0x8B => Reply::Value(inst.scheme),
        0x8C => Reply::Value(inst.occupancy),
        0x90 => Reply::Value(inst.filter[0]),
        0x91 | 0x92 => Reply::Silent,
        0x0A => Reply::Value(inst.timers[0]),
        0x0B => Reply::Value(T_SHORT_MIN_UNITS),
        0x0C => Reply::Value(inst.timers[1]),
        0x0D => Reply::Value(T_DOUBLE_MIN_UNITS),
        0x0E => Reply::Value(inst.timers[2]),
        0x0F => Reply::Value(inst.timers[3]),
        0x24 if inst.instance_type == 3 => set(&mut inst.occupancy, 0x00),
        _ => Reply::Silent,
    }
}

fn set<T>(slot: &mut T, value: T) -> Reply {
    *slot = value;
    Reply::Silent
}

fn set_group(slot: &mut Option<u8>, dtr0: u8) -> Reply {
    *slot = (dtr0 <= 31).then_some(dtr0);
    if dtr0 == 0xFF {
        *slot = None;
    }
    Reply::Silent
}

fn set_timer(slot: &mut u8, dtr0: u8, min: u8, max: u8, zero_ok: bool) -> Reply {
    if (dtr0 == 0 && zero_ok) || (min..=max).contains(&dtr0) {
        *slot = dtr0;
    }
    Reply::Silent
}

fn yes_no(yes: bool) -> Reply {
    if yes {
        Reply::Value(0xFF)
    } else {
        Reply::Silent
    }
}

fn group_answer(group: Option<u8>) -> Reply {
    Reply::Value(group.unwrap_or(0xFF))
}

fn revert_scheme_if_unsupported(inst: &mut InstanceState, short: Option<u8>) {
    let supported = match inst.scheme {
        1 | 2 => short.is_some(),
        4 => inst.groups[0].is_some(),
        _ => true,
    };
    if !supported {
        inst.scheme = 0;
    }
}

// IEC 62386-103 §9.6.3
fn revert_schemes_needing_address(device: &mut DeviceState) {
    let short = device.short_address;
    for inst in &mut device.instances {
        revert_scheme_if_unsupported(inst, short);
    }
}

fn feedback_command(
    instances: &mut [InstanceState],
    n: usize,
    opcode: u8,
    dtr0: u8,
    twice_armed: bool,
) -> Reply {
    let Some(fb) = instances[n].feedback else {
        return Reply::Silent;
    };
    match opcode {
        0x10 => return set_feedback_active(instances, n, true),
        0x11 => return set_feedback_active(instances, n, false),
        0x20..=0x3F
            if fb.spec.dialect == FeedbackDialect::DiiaCorrected
                || !(0x27..=0x2F).contains(&opcode) =>
        {
            let selected = opcode - 0x20;
            let matches = instances[n].groups[0] == Some(selected);
            return set_feedback_active(instances, n, matches);
        }
        _ => {}
    }
    if (0x12..=0x18).contains(&opcode) {
        if twice_armed {
            feedback_set(instances, n, opcode, dtr0);
        }
        return Reply::Silent;
    }
    feedback_query(&instances[n], opcode)
}

fn set_feedback_active(instances: &mut [InstanceState], n: usize, active: bool) -> Reply {
    if let Some(fb) = instances[n].feedback.as_mut() {
        fb.active = active;
    }
    Reply::Silent
}

fn feedback_set(instances: &mut [InstanceState], n: usize, opcode: u8, dtr0: u8) {
    let Some(fb) = instances[n].feedback else { return };
    let cap = fb.spec.capability;
    let colour_ok = cap & feedback_capability::COLOUR != 0 && (1..=63).contains(&dtr0);
    let visible = cap & feedback_capability::VISIBLE != 0;
    let common_brightness = cap & feedback_capability::COMMON_BRIGHTNESS != 0;
    let common_colour = fb.spec.colour_capability & feedback_colour_capability::COMMON_COLOUR != 0;
    let targets: Vec<usize> = match opcode {
        0x13 | 0x15 if common_brightness => all_with_capability(instances, feedback_capability::COMMON_BRIGHTNESS),
        0x14 | 0x16 if common_colour => (0..instances.len()).collect(),
        _ => vec![n],
    };
    for t in targets {
        let Some(fb) = instances[t].feedback.as_mut() else { continue };
        match opcode {
            0x12 => fb.timing = dtr0,
            0x13 if visible => fb.active_brightness = dtr0,
            0x14 if colour_ok => fb.active_colour = dtr0,
            0x15 if visible => fb.inactive_brightness = dtr0,
            0x16 if colour_ok => fb.inactive_colour = dtr0,
            _ => {}
        }
    }
}

fn all_with_capability(instances: &[InstanceState], bit: u8) -> Vec<usize> {
    instances
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            i.feedback
                .as_ref()
                .is_some_and(|fb| fb.spec.capability & bit != 0)
        })
        .map(|(n, _)| n)
        .collect()
}

fn feedback_query(inst: &InstanceState, opcode: u8) -> Reply {
    let Some(fb) = inst.feedback else { return Reply::Silent };
    let base = match fb.spec.dialect {
        FeedbackDialect::DiiaCorrected => 0x40,
        FeedbackDialect::Ed1 => 0x20,
    };
    if fb.spec.dialect == FeedbackDialect::DiiaCorrected && opcode == 0x46 {
        return Reply::Value(fb.spec.colour_capability);
    }
    let visible = fb.spec.capability & feedback_capability::VISIBLE != 0;
    let colour = fb.spec.capability & feedback_capability::COLOUR != 0;
    match opcode.checked_sub(base) {
        Some(0x0F) => Reply::Value(fb.spec.capability),
        Some(0x0E) => yes_no(fb.active),
        Some(0x0D) => Reply::Value(fb.timing),
        Some(0x0C) if visible => Reply::Value(fb.active_brightness),
        Some(0x0B) if colour => Reply::Value(fb.active_colour),
        Some(0x0A) if visible => Reply::Value(fb.inactive_brightness),
        Some(0x09) if colour => Reply::Value(fb.inactive_colour),
        _ => Reply::Silent,
    }
}

fn encode_event(
    inst: &InstanceState,
    short: Option<u8>,
    instance_number: u8,
    info: u16,
) -> Option<[u8; 3]> {
    let info_hi = u8::try_from((info >> 8) & 0x03).unwrap_or(0);
    let info_lo = u8::try_from(info & 0xFF).unwrap_or(0);
    let (b0, b1_top) = match inst.scheme {
        0 => (0x80 | ((inst.instance_type & 0x1F) << 1), 0x80 | ((instance_number & 0x1F) << 2)),
        1 => ((short? & 0x3F) << 1, (inst.instance_type & 0x1F) << 2),
        2 => ((short? & 0x3F) << 1, 0x80 | ((instance_number & 0x1F) << 2)),
        3 => (
            0x80 | ((inst.groups[0].unwrap_or(0) & 0x1F) << 1),
            (inst.instance_type & 0x1F) << 2,
        ),
        4 => (
            0xC0 | ((inst.groups[0]? & 0x1F) << 1),
            (inst.instance_type & 0x1F) << 2,
        ),
        _ => return None,
    };
    Some([b0, b1_top | info_hi, info_lo])
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_button_record::SettingsWriter;
    use dali2rust_button_record::bank::{COMMIT, COMMIT_AT, GENERATION_AT, LOCK_AT, SETTINGS_AT, UNLOCKED};
    use dali2rust_domain::dali::dev103::{
        decode_event, Device103Command, EventScheme, Feedback332Command, FeedbackOpcodeMap, Instance103Command,
        Special103Command,
    };
    use dali2rust_domain::dali::db4b::{
        crc16, BankSpan, SettingsHeader, HEADER, HEADER_LEN, IDENTITY, IDENTITY_LEN, LAST_BANK, RECORD, SETTINGS_BANK,
    };

    fn panel(dialect: FeedbackDialect) -> DeviceFleet {
        DeviceFleet::new(vec![InputDeviceSpec {
            short_address: Some(0),
            random_address: 0x123456,
            application_controller: false,
            manual_config: None,
            button: None,
            instances: vec![
                InstanceSpec {
                    instance_type: 1,
                    feedback: Some(FeedbackSpec {
                        dialect,
                        capability: 0x07,
                        colour_capability: 0x1F,
                    }),
                },
                InstanceSpec {
                    instance_type: 1,
                    feedback: Some(FeedbackSpec {
                        dialect,
                        capability: 0x07,
                        colour_capability: 0x1F,
                    }),
                },
            ],
        }])
    }

    fn frame(cmd: Feedback332Command, feature: InstanceAddress, map: FeedbackOpcodeMap) -> [u8; 3] {
        cmd.frame(Device103Address::Short(0), feature, map).as_bytes()
    }

    #[test]
    fn every_scheme_round_trips_through_the_product_decoder() {
        let mut fleet = DeviceFleet::new(vec![InputDeviceSpec {
            short_address: Some(5),
            random_address: 1,
            application_controller: false,
            manual_config: None,
            button: None,
            instances: vec![InstanceSpec { instance_type: 1, feedback: None }],
        }]);
        fleet.devices[0].instances[0].filter[0] = 0x03;
        for (scheme, expect) in [
            (0u8, EventScheme::Instance),
            (1, EventScheme::Device),
            (2, EventScheme::DeviceInstance),
            (3, EventScheme::DeviceGroup),
            (4, EventScheme::InstanceGroup),
        ] {
            fleet.devices[0].instances[0].scheme = scheme;
            fleet.devices[0].instances[0].groups[0] = Some(9);
            let frames = fleet.button_edge(0, 0, true);
            assert_eq!(frames.len(), 1, "scheme {scheme}");
            let decoded = decode_event(ForwardFrame24::from_bytes(frames[0]))
                .unwrap_or_else(|| panic!("scheme {scheme} must decode"));
            let source = match decoded {
                dali2rust_domain::dali::dev103::InputEvent::Instance { source, info } => {
                    assert_eq!(info, 0x001, "press code");
                    source
                }
                other => panic!("unexpected decode: {other:?}"),
            };
            assert_eq!(source.scheme, expect, "scheme {scheme}");
            if matches!(expect, EventScheme::Device | EventScheme::DeviceInstance) {
                assert_eq!(source.short_address, Some(5));
            }
        }
    }

    #[test]
    fn select_feedback_is_the_radio_button_primitive() {
        let mut fleet = panel(FeedbackDialect::DiiaCorrected);
        fleet.devices[0].instances[0].groups[0] = Some(4);
        fleet.devices[0].instances[0].groups[1] = Some(7);
        fleet.devices[0].instances[1].groups[0] = Some(5);
        fleet.devices[0].instances[1].groups[1] = Some(7);
        fleet.devices[0].instances[0].feedback.as_mut().unwrap().active = true;
        let select = frame(
            Feedback332Command::Select(5),
            InstanceAddress::FeatureGroup(7),
            FeedbackOpcodeMap::DiiaCorrected,
        );
        fleet.exchange24(select, false);
        assert!(!fleet.devices[0].instances[0].feedback.unwrap().active, "option 4 goes dark");
        assert!(fleet.devices[0].instances[1].feedback.unwrap().active, "option 5 lights");
    }

    #[test]
    fn a_dialect_answers_only_its_own_query_map() {
        for (dialect, own, foreign) in [
            (FeedbackDialect::DiiaCorrected, FeedbackOpcodeMap::DiiaCorrected, FeedbackOpcodeMap::Ed1),
            (FeedbackDialect::Ed1, FeedbackOpcodeMap::Ed1, FeedbackOpcodeMap::DiiaCorrected),
        ] {
            let mut fleet = panel(dialect);
            let ask = |fleet: &mut DeviceFleet, map| {
                fleet.exchange24(
                    frame(Feedback332Command::QueryCapability, InstanceAddress::FeatureNumber(0), map),
                    true,
                )
            };
            assert_eq!(ask(&mut fleet, own), TransferOutcome::Answer(0x07));
            assert_eq!(ask(&mut fleet, foreign), TransferOutcome::NoAnswer);
        }
    }

    #[test]
    fn a_device_taken_off_the_line_hears_and_says_nothing_until_it_returns() {
        const QUERY_DEVICE_STATUS: [u8; 3] = [0x01, 0xFE, 0x30];
        const INITIALISE_ALL: [u8; 3] = [0xC1, 0x01, 0xFF];
        const COMPARE: [u8; 3] = [0xC1, 0x03, 0x00];
        let mut fleet = panel(FeedbackDialect::DiiaCorrected);
        fleet.devices[0].instances[0].filter[0] = 0x03;
        for on_the_line in [false, true] {
            assert!(fleet.set_on_the_line(0, on_the_line));
            let answers = fleet.exchange24(QUERY_DEVICE_STATUS, true) != TransferOutcome::NoAnswer;
            fleet.exchange24(INITIALISE_ALL, false);
            fleet.exchange24(INITIALISE_ALL, false);
            let compared = fleet.exchange24(COMPARE, true) != TransferOutcome::NoAnswer;
            let presses = fleet.button_edge(0, 0, true).len();
            assert_eq!((answers, compared, presses), (on_the_line, on_the_line, usize::from(on_the_line)));
        }
        assert!(!fleet.set_on_the_line(1, false), "no such device");
    }

    #[test]
    fn an_out_of_range_colour_write_is_discarded_without_a_word() {
        let mut fleet = panel(FeedbackDialect::DiiaCorrected);
        let map = FeedbackOpcodeMap::DiiaCorrected;
        for bad in [0u8, 64, 255] {
            fleet.exchange24(ForwardFrame24::special(0x30, bad).as_bytes(), false);
            let set = frame(Feedback332Command::SetActiveColour, InstanceAddress::FeatureNumber(0), map);
            fleet.exchange24(set, false);
            fleet.exchange24(set, false);
        }
        let seen = fleet.exchange24(
            frame(Feedback332Command::QueryActiveColour, InstanceAddress::FeatureNumber(0), map),
            true,
        );
        assert_eq!(seen, TransferOutcome::Answer(63), "the Table 4 default survived three bad writes");
    }

    // IEC 62386-103 §11.6.6
    #[test]
    fn only_a_device_without_an_address_says_it_misses_one() {
        let mut fleet = panel(FeedbackDialect::DiiaCorrected);
        let missing = Device103Command::QueryMissingShortAddress.frame(Device103Address::Broadcast).as_bytes();
        assert_eq!(fleet.exchange24(missing, true), TransferOutcome::NoAnswer);
        fleet.devices[0].short_address = None;
        assert_eq!(fleet.exchange24(missing, true), TransferOutcome::Answer(0xFF));
    }

    #[test]
    fn losing_the_short_address_reverts_the_scheme_silently() {
        let mut fleet = panel(FeedbackDialect::DiiaCorrected);
        fleet.devices[0].instances[0].scheme = 2;
        let init = ForwardFrame24::special(0x01, 0xFF).as_bytes();
        fleet.exchange24(init, false);
        fleet.exchange24(init, false);
        fleet.exchange24(ForwardFrame24::special(0x05, 0x12).as_bytes(), false);
        fleet.exchange24(ForwardFrame24::special(0x06, 0x34).as_bytes(), false);
        fleet.exchange24(ForwardFrame24::special(0x07, 0x56).as_bytes(), false);
        fleet.exchange24(ForwardFrame24::special(0x08, 0xFF).as_bytes(), false);
        assert_eq!(fleet.devices[0].short_address, None);
        assert_eq!(fleet.devices[0].instances[0].scheme, 0, "scheme 2 cannot outlive its precondition");
    }

    #[test]
    fn a_common_brightness_write_spills_onto_the_siblings() {
        let mut fleet = DeviceFleet::new(vec![InputDeviceSpec {
            short_address: Some(0),
            random_address: 1,
            application_controller: false,
            manual_config: None,
            button: None,
            instances: (0..2)
                .map(|_| InstanceSpec {
                    instance_type: 1,
                    feedback: Some(FeedbackSpec {
                        dialect: FeedbackDialect::DiiaCorrected,
                        capability: 0x47,
                        colour_capability: 0x1F,
                    }),
                })
                .collect(),
        }]);
        let map = FeedbackOpcodeMap::DiiaCorrected;
        fleet.exchange24(ForwardFrame24::special(0x30, 200).as_bytes(), false);
        let set = frame(Feedback332Command::SetActiveBrightness, InstanceAddress::FeatureNumber(0), map);
        fleet.exchange24(set, false);
        fleet.exchange24(set, false);
        assert_eq!(fleet.devices[0].instances[1].feedback.unwrap().active_brightness, 200);
    }

    fn wall_switch(application_controller: bool) -> DeviceFleet {
        DeviceFleet::new(vec![InputDeviceSpec {
            short_address: Some(0),
            random_address: 1,
            application_controller,
            manual_config: None,
            button: None,
            instances: vec![InstanceSpec { instance_type: 1, feedback: None }],
        }])
    }

    fn device_frame(command: Device103Command) -> [u8; 3] {
        command.frame(Device103Address::Short(0)).as_bytes()
    }

    #[test]
    fn a_built_in_application_controller_is_switched_by_a_pair_and_shows_in_status() {
        let mut fleet = wall_switch(true);
        let status = device_frame(Device103Command::QueryDeviceStatus);
        let enabled = device_frame(Device103Command::QueryApplicationControlEnabled);
        let disable = device_frame(Device103Command::DisableApplicationController);
        assert_eq!(fleet.exchange24(device_frame(Device103Command::QueryDeviceCapabilities), true), TransferOutcome::Answer(0x03));
        assert_eq!(fleet.exchange24(status, true), TransferOutcome::Answer(0x08));
        fleet.exchange24(disable, false);
        assert_eq!(fleet.exchange24(status, true), TransferOutcome::Answer(0x08), "one frame of the pair changes nothing");
        fleet.exchange24(disable, false);
        fleet.exchange24(disable, false);
        assert_eq!(fleet.exchange24(status, true), TransferOutcome::Answer(0x00));
        assert_eq!(fleet.exchange24(enabled, true), TransferOutcome::NoAnswer);
        let enable = device_frame(Device103Command::EnableApplicationController);
        fleet.exchange24(enable, false);
        fleet.exchange24(enable, false);
        assert_eq!(fleet.exchange24(status, true), TransferOutcome::Answer(0x08));
        assert!(matches!(fleet.exchange24(enabled, true), TransferOutcome::Answer(_)));
    }

    #[test]
    fn a_reset_and_a_new_address_need_the_pair_and_the_reset_keeps_the_address() {
        let mut fleet = wall_switch(true);
        fleet.commission_instance(0, 0, 2, 0x0E);
        let is_reset = device_frame(Device103Command::QueryResetState);
        assert_eq!(fleet.exchange24(is_reset, true), TransferOutcome::NoAnswer);
        let reset = device_frame(Device103Command::Reset);
        fleet.exchange24(reset, false);
        assert_eq!(fleet.exchange24(is_reset, true), TransferOutcome::NoAnswer, "one frame of the pair changes nothing");
        fleet.exchange24(reset, false);
        fleet.exchange24(reset, false);
        assert_eq!(fleet.exchange24(is_reset, true), TransferOutcome::Answer(0xFF));
        let moved = device_frame(Device103Command::SetShortAddress);
        fleet.exchange24(Special103Command::Dtr0.frame(9).as_bytes(), false);
        fleet.exchange24(moved, false);
        fleet.exchange24(moved, false);
        assert_eq!(fleet.exchange24(is_reset, true), TransferOutcome::NoAnswer, "the old address is free");
        let there = Device103Command::QueryResetState.frame(Device103Address::Short(9)).as_bytes();
        assert_eq!(fleet.exchange24(there, true), TransferOutcome::Answer(0xFF));
    }

    #[test]
    fn a_unit_without_an_application_controller_ignores_the_pair() {
        let mut fleet = wall_switch(false);
        let enable = device_frame(Device103Command::EnableApplicationController);
        fleet.exchange24(enable, false);
        fleet.exchange24(enable, false);
        assert_eq!(fleet.exchange24(device_frame(Device103Command::QueryDeviceCapabilities), true), TransferOutcome::Answer(0x02));
        assert_eq!(fleet.exchange24(device_frame(Device103Command::QueryDeviceStatus), true), TransferOutcome::Answer(0x00));
    }

    // IEC 62386-333 §9.4.5.1
    #[test]
    fn a_write_to_a_variable_under_local_control_is_discarded_until_it_is_handed_back() {
        let spec = ManualConfigSpec { device: 0, instance_103: 0x10, instance_3xx: 0, feature: 0 };
        let mut fleet = DeviceFleet::new(vec![InputDeviceSpec {
            short_address: Some(0),
            random_address: 1,
            application_controller: false,
            manual_config: Some(spec),
            button: None,
            instances: vec![InstanceSpec { instance_type: 1, feedback: None }],
        }]);
        let twice = |fleet: &mut DeviceFleet, bytes: [u8; 3]| {
            fleet.exchange24(bytes, false);
            fleet.exchange24(bytes, false);
        };
        let priority = |fleet: &mut DeviceFleet| fleet.exchange24([0x01, 0x00, 0x84], true);

        fleet.exchange24([0xC1, 0x30, 0x04], false);
        twice(&mut fleet, [0x01, 0x00, 0x61]);
        assert_eq!(priority(&mut fleet), TransferOutcome::Answer(3), "held locally, the write is dropped");

        fleet.exchange24([0xC1, 0x30, 0x00], false);
        twice(&mut fleet, [0x01, 0x20, 0x00]);
        fleet.exchange24([0xC1, 0x30, 0x04], false);
        twice(&mut fleet, [0x01, 0x00, 0x61]);
        assert_eq!(priority(&mut fleet), TransferOutcome::Answer(4));
    }

    #[test]
    fn a_button_reads_out_its_banks_and_a_plain_panel_has_only_bank_0() {
        const BUTTON: Device103Address = Device103Address::Short(5);
        const PANEL: Device103Address = Device103Address::Short(0);
        let spec = ButtonSpec { identity: [0x11; IDENTITY_LEN], port_mode: PortMode::EncoderAndTwoKeys, generation: 0x0203 };
        let device = |short_address, button| InputDeviceSpec {
            short_address: Some(short_address),
            random_address: u32::from(short_address),
            application_controller: false,
            manual_config: None,
            button,
            instances: vec![InstanceSpec { instance_type: 1, feedback: None }],
        };
        let mut fleet = DeviceFleet::new(vec![device(0, None), device(5, Some(spec))]);
        let read = Device103Command::ReadMemoryLocation;
        let mut span = |address, span: BankSpan| -> Vec<Option<u8>> {
            fleet.exchange24(Special103Command::Dtr1.frame(span.bank).as_bytes(), false);
            fleet.exchange24(Special103Command::Dtr0.frame(span.start as u8).as_bytes(), false);
            (0..span.length)
                .map(|_| match fleet.exchange24(read.frame(address).as_bytes(), true) {
                    TransferOutcome::Answer(value) => Some(value),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(span(BUTTON, LAST_BANK), [Some(SETTINGS_BANK)]);
        assert_eq!(span(BUTTON, IDENTITY), [Some(0x11); IDENTITY_LEN]);
        let whole = |bytes: Vec<Option<u8>>| bytes.into_iter().collect::<Option<Vec<u8>>>().expect("every byte");
        let header = SettingsHeader::parse(&whole(span(BUTTON, HEADER))).expect("a header of format 1");
        let record = whole(span(BUTTON, RECORD));
        assert_eq!((header.generation, record[0]), (0x0203, 1));
        assert_eq!(header.checksum, crc16(&record));
        assert_eq!(span(PANEL, LAST_BANK), [Some(LAST_BANK.bank)]);
        assert_eq!(span(PANEL, HEADER), [None; HEADER_LEN]);
    }

    fn a_button_alone() -> DeviceFleet {
        let port_mode = PortMode::FourKeys;
        DeviceFleet::new(vec![InputDeviceSpec {
            short_address: Some(5),
            random_address: 5,
            application_controller: true,
            manual_config: None,
            button: Some(ButtonSpec { identity: [0x11; IDENTITY_LEN], port_mode, generation: 7 }),
            instances: instances_of(port_mode),
        }])
    }

    struct Tool<'a>(&'a mut DeviceFleet);

    impl Tool<'_> {
        const BUTTON: Device103Address = Device103Address::Short(5);

        fn ask(&mut self, command: Device103Command) -> TransferOutcome {
            self.0.exchange24(command.frame(Self::BUTTON).as_bytes(), true)
        }

        fn point_at(&mut self, location: u8) {
            self.0.exchange24(Special103Command::Dtr1.frame(SETTINGS_BANK).as_bytes(), false);
            self.0.exchange24(Special103Command::Dtr0.frame(location).as_bytes(), false);
        }

        fn enable(&mut self) {
            self.ask(Device103Command::EnableWriteMemory);
            self.ask(Device103Command::EnableWriteMemory);
        }

        fn write(&mut self, value: u8) -> TransferOutcome {
            self.0.exchange24(Special103Command::WriteMemoryLocation.frame(value).as_bytes(), true)
        }

        fn put(&mut self, location: u8, value: u8) -> TransferOutcome {
            self.point_at(location);
            self.enable();
            self.write(value)
        }

        fn at(&mut self, location: u8) -> TransferOutcome {
            self.point_at(location);
            self.ask(Device103Command::ReadMemoryLocation)
        }
    }

    // IEC 62386-103 §9.10.5
    #[test]
    fn a_settings_write_needs_the_enable_and_the_open_lock_and_any_other_command_ends_it() {
        let mut fleet = a_button_alone();
        let mut tool = Tool(&mut fleet);
        tool.point_at(LOCK_AT);
        assert_eq!(tool.write(UNLOCKED), TransferOutcome::NoAnswer, "nobody enabled the write");
        assert_eq!(tool.put(SETTINGS_AT, 1), TransferOutcome::NoAnswer, "the bank is locked");
        assert_eq!(tool.put(LOCK_AT, UNLOCKED), TransferOutcome::Answer(UNLOCKED));
        assert_eq!(tool.put(SETTINGS_AT, 1), TransferOutcome::Answer(1));
        tool.point_at(SETTINGS_AT);
        tool.enable();
        tool.ask(Device103Command::QueryContentDtr0);
        assert_eq!(tool.write(1), TransferOutcome::Answer(1), "a register query keeps the enable");
        tool.point_at(SETTINGS_AT);
        tool.enable();
        tool.ask(Device103Command::QueryDeviceStatus);
        assert_eq!(tool.write(0), TransferOutcome::NoAnswer, "another command ended it");
        assert_eq!(tool.at(SETTINGS_AT), TransferOutcome::Answer(1));
    }

    #[test]
    fn a_committed_port_mode_raises_the_generation_and_lists_the_instances_anew() {
        let mut fleet = a_button_alone();
        fleet.commission_instance(0, 1, 2, 0xFF);
        let mut tool = Tool(&mut fleet);
        tool.put(LOCK_AT, UNLOCKED);
        tool.put(SETTINGS_AT, PortMode::EncoderAndTwoKeys as u8);
        assert_eq!(tool.ask(Device103Command::QueryNumberOfInstances), TransferOutcome::Answer(4), "only staged");
        assert_eq!(tool.put(COMMIT_AT, COMMIT), TransferOutcome::Answer(COMMIT));
        assert_eq!(tool.at(GENERATION_AT + 1), TransferOutcome::Answer(8));
        assert_eq!(tool.ask(Device103Command::QueryNumberOfInstances), TransferOutcome::Answer(3));
        let ask = |fleet: &mut DeviceFleet, command: Instance103Command, instance| {
            fleet.exchange24(command.frame(Tool::BUTTON, InstanceAddress::Number(instance)).as_bytes(), true)
        };
        assert_eq!(ask(&mut fleet, Instance103Command::QueryInstanceType, 0), TransferOutcome::Answer(instance_type::ABSOLUTE_INPUT));
        assert_eq!(ask(&mut fleet, Instance103Command::QueryInstanceType, 1), TransferOutcome::Answer(instance_type::PUSH_BUTTON));
        assert_eq!(ask(&mut fleet, Instance103Command::QueryEventScheme, 1), TransferOutcome::Answer(0));
    }

    #[test]
    fn the_keys_have_indicators_once_the_settings_say_so_and_until_they_say_otherwise() {
        let mut fleet = a_button_alone();
        let capability = |fleet: &mut DeviceFleet, key| {
            let query = Feedback332Command::QueryCapability;
            let frame = query.frame(Tool::BUTTON, InstanceAddress::FeatureNumber(key), FeedbackOpcodeMap::DiiaCorrected);
            fleet.exchange24(frame.as_bytes(), true)
        };
        assert_eq!(capability(&mut fleet, 0), TransferOutcome::NoAnswer);
        for (fitted, answer) in [(true, TransferOutcome::Answer(3)), (false, TransferOutcome::NoAnswer)] {
            let wanted = SettingsWriter::new(PortMode::FourKeys).indicators(fitted).finish().expect("a record");
            let mut tool = Tool(&mut fleet);
            tool.put(LOCK_AT, UNLOCKED);
            for (location, byte) in (SETTINGS_AT..).zip(wanted.bytes()) {
                tool.put(location, *byte);
            }
            tool.put(COMMIT_AT, COMMIT);
            assert_eq!([0, 3].map(|key| capability(&mut fleet, key)), [answer; 2]);
        }
    }
}
