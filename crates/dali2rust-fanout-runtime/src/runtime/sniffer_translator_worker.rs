use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use dali2rust_bsp::{esp_thread, std_thread_stack};
use dali2rust_bus::{
    publish_required, BusChannel, BusFrame, BusId, BusPublisher, PublishResult,
    REQUIRED_PUBLISH_BACKOFF_MS, REQUIRED_PUBLISH_UNCAPPED,
};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusUnitIdentificationObservedEvent, BusUnitNvmObservedEvent, BusUnitNvmRow,
    BusUnitQuiescenceObservedEvent, ColorFamily, ColorMode,
    Dali103PowerNotificationCommand, Dali103TestFrameCommand, ColorValue, DaliInputDeviceLifecycleEvent, DaliInputEventObservedEvent,
    DaliInputManualConfigEvent,
    DaliObservedFrameEvent, DaliSceneRecalledEvent, DaliTargetScope, DecodeStatus,
    InputDeviceLifecycleKind,
    LevelTransition,
    InputEventKind, LightSetpoint, ManualConfigSource, ObservedFrameWidth, ObservedKind, Origin,
    PowerState, RuntimeSource,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::{
    decode_event, type_event, EventSource, ForwardFrame24, InputEvent, TypedInputEvent,
};
use dali2rust_domain::registry::InputInstanceTypeReadPort;
use dali2rust_domain::dali::devices::dt8_color::{
    dim_level_to_srgb_channel, Dt8Command, COLOUR_VALUE_LEVEL_MASK, COLOUR_VALUE_MASK,
};
use dali2rust_domain::dali::devices::DeviceType;
use dali2rust_domain::dali::net::address::{decode_wire_address, DaliAddress};
use dali2rust_domain::dali::frame::{send_twice_span_ms, ForwardFrame};
use dali2rust_domain::dali::pres::codec::dali_command_from_wire;
use dali2rust_domain::dali::pres::special::SpecialCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::pres::DaliCommand;
use dali2rust_domain::registry::mirek_to_kelvin;
use dali2rust_platform::bus_unit::{
    BusUnitEvidence, BusUnitIdentification, BusUnitNvm, BusUnitQuiescence, PowerNotice,
};
use dali2rust_platform::dali::{
    FrameDirection, ObservedBytes, ObservedItem, ObservedRawFrame, ObservedRawFrameKind, SnifferRecord,
    SnifferTap,
};

const DT8_SET_TEMPORARY_X_COORDINATE_OPCODE: u8 = Dt8Command::SetTemporaryXCoordinate.opcode();
const DT8_SET_TEMPORARY_Y_COORDINATE_OPCODE: u8 = Dt8Command::SetTemporaryYCoordinate.opcode();
const DT8_ACTIVATE_OPCODE: u8 = Dt8Command::Activate.opcode();
const DT8_SET_TEMPERATURE_TC_OPCODE: u8 = Dt8Command::SetTemporaryColourTemperature.opcode();
const DT8_SET_TEMPORARY_RGB_DIMLEVEL_OPCODE: u8 = Dt8Command::SetTemporaryRgbDimLevel.opcode();
const DT8_SET_TEMPORARY_WAF_DIMLEVEL_OPCODE: u8 = Dt8Command::SetTemporaryWafDimLevel.opcode();
const DT8_SET_TEMPORARY_RGBWAF_CONTROL_OPCODE: u8 = Dt8Command::SetTemporaryRgbwafControl.opcode();
const DT8_DEVICE_TYPE: u8 = DeviceType::Color.code();
const DT8_QUERY_COLOUR_VALUE_OPCODE: u8 = Dt8Command::QueryColourValue.opcode();
const DT8_CONTROL_OPCODES: core::ops::RangeInclusive<u8> =
    DT8_SET_TEMPORARY_X_COORDINATE_OPCODE..=Dt8Command::CopyReportToTemporary.opcode();
const DEVICE_TYPE_IGNORED_FIRST: u8 = 0xFE;
const READ_MEMORY_LOCATION_OPCODE: u8 = 0xC5;
const DAPC_MASK_LEVEL: u8 = 255;
const TC_IGNORED_MIREK: u16 = 0;

pub const SNIFFER_TRANSLATOR_REQUIRED_EVENTS: &[&str] = &[
    "DaliInputEventObservedEvent",
    "DaliInputDeviceLifecycleEvent",
    "DaliInputManualConfigEvent",
    "DaliSceneRecalledEvent",
    "BusUnitNvmObservedEvent",
    "BusUnitQuiescenceObservedEvent",
    "BusUnitIdentificationObservedEvent",
    "DaliObservedFrameEvent",
];

#[derive(Debug, Default)]
pub struct SnifferTranslatorCounters {
    pub observed_published: AtomicU32,
    pub unknown_seen: AtomicU32,
    pub dimming_unprojectable: AtomicU32,
    pub special_tracked: AtomicU32,
    pub dt8_staged: AtomicU32,
    pub backward_ignored: AtomicU32,
    pub publish_failed: AtomicU32,
    pub input_events_typed: AtomicU32,
    pub input_events_generic: AtomicU32,
    pub input_events_typed_from_registry: AtomicU32,
    pub input_events_ambiguous_scheme: AtomicU32,
    pub input_lifecycle: AtomicU32,
    pub fact_publish_retried: AtomicU32,
    pub bus_unit_reports: AtomicU32,
    pub scene_writes_observed: AtomicU32,
    pub unaddressed_ignored: AtomicU32,
}

struct ColourStage {
    wire_address: u8,
    x: Option<u16>,
    y: Option<u16>,
    rgb: Option<[u8; 3]>,
    waf: Option<[u8; 3]>,
    blind: [bool; STAGED_COMPONENTS],
}

const STAGED_COMPONENTS: usize = 4;
const BLIND_X: usize = 0;
const BLIND_Y: usize = 1;
const BLIND_RGB: usize = 2;
const BLIND_WAF: usize = 3;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Armed {
    #[default]
    None,
    Every(u8),
    Part(Option<u8>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dt8Arm {
    No,
    Every,
    Part,
}

impl Armed {
    // IEC 62386-102 §11.7.14
    const fn after_addressed(self, address: DaliAddress) -> Self {
        match (self, address) {
            (_, DaliAddress::Broadcast) => Self::None,
            (Self::Every(device_type), _) => Self::Part(Some(device_type)),
            (armed, _) => armed,
        }
    }

    const fn dt8(self) -> Dt8Arm {
        match self {
            Self::Every(DT8_DEVICE_TYPE) => Dt8Arm::Every,
            Self::Part(Some(DT8_DEVICE_TYPE) | None) => Dt8Arm::Part,
            Self::None | Self::Every(_) | Self::Part(Some(_)) => Dt8Arm::No,
        }
    }
}

#[derive(Default)]
struct DecoderState {
    dtr0: Option<u8>,
    dtr1: Option<u8>,
    dtr2: Option<u8>,
    armed: Armed,
    colour_stage: Option<ColourStage>,
    pending_config_write: Option<(ObservedBytes, u32)>,
}

impl DecoderState {
    fn dtr_pair(&self) -> Option<u16> {
        Some(u16::from(self.dtr1?) << 8 | u16::from(self.dtr0?))
    }

    fn dtr_triple(&self) -> Option<[u8; 3]> {
        Some([self.dtr0?, self.dtr1?, self.dtr2?])
    }

    fn forget(&mut self, effect: DtrEffect) {
        match effect {
            DtrEffect::Keep => {}
            DtrEffect::ForgetDtr0 => self.dtr0 = None,
            DtrEffect::ForgetDtr0Dtr1 => (self.dtr0, self.dtr1) = (None, None),
            DtrEffect::ForgetAll => (self.dtr0, self.dtr1, self.dtr2) = (None, None, None),
        }
    }

    fn after_frame(&mut self, wire_address: u8) {
        if let Ok(address) = decode_wire_address(wire_address) {
            self.armed = self.armed.after_addressed(address);
        }
    }

    fn blind_staged_colour(&mut self) {
        if let Some(stage) = self.colour_stage.as_mut() {
            let staged = [stage.x.is_some(), stage.y.is_some(), stage.rgb.is_some(), stage.waf.is_some()];
            for (blind, staged) in stage.blind.iter_mut().zip(staged) {
                *blind |= staged;
            }
        }
    }

    fn lose_sight(&mut self) {
        self.forget(DtrEffect::ForgetAll);
        self.armed = Armed::Part(None);
        self.pending_config_write = None;
        self.blind_staged_colour();
    }

    fn colour_stage_for(&mut self, wire_address: u8) -> &mut ColourStage {
        let stale = self
            .colour_stage
            .as_ref()
            .is_none_or(|stage| stage.wire_address != wire_address);
        if stale {
            self.colour_stage = Some(ColourStage {
                wire_address,
                x: None,
                y: None,
                rgb: None,
                waf: None,
                blind: [false; STAGED_COMPONENTS],
            });
        }
        self.colour_stage.as_mut().expect("stage just ensured")
    }
}

pub fn spawn_sniffer_translator_worker(
    raw_rx: Receiver<ObservedItem>,
    publisher: BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: Arc<SnifferTranslatorCounters>,
    sniffer_tap: Option<Arc<SnifferTap>>,
    instance_types: Arc<dyn InputInstanceTypeReadPort>,
) -> std::thread::JoinHandle<()> {
    let mut translator = Translator {
        publisher,
        bus_id,
        registry_adapter_id,
        counters,
        sniffer_tap,
        instance_types,
        state: DecoderState::default(),
    };
    esp_thread::spawn_named_stack_in(
        c"sniffer_translator_worker",
        std_thread_stack::EVENT_WORKER_STACK,
        esp_thread::StackHome::ExternalOnXip,
        move || {
            while let Ok(item) = raw_rx.recv() {
                translator.handle(item);
                while let Ok(item) = raw_rx.try_recv() {
                    translator.handle(item);
                }
            }
        },
    )
}

struct Translator {
    publisher: BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: Arc<SnifferTranslatorCounters>,
    sniffer_tap: Option<Arc<SnifferTap>>,
    instance_types: Arc<dyn InputInstanceTypeReadPort>,
    state: DecoderState,
}

impl Translator {
    fn handle(&mut self, item: ObservedItem) {
        match item {
            ObservedItem::Frame(raw) => {
                mirror_to_sniffer_window(self.sniffer_tap.as_deref(), self.registry_adapter_id, &raw);
                translate_raw_frame(
                    &self.publisher,
                    self.bus_id,
                    self.registry_adapter_id,
                    &self.counters,
                    &mut self.state,
                    &raw,
                    self.instance_types.as_ref(),
                );
            }
            ObservedItem::BusUnit(evidence) => self.report_bus_unit(evidence),
            ObservedItem::BusUnitQuiescence(quiescence) => self.report_quiescence(quiescence),
            ObservedItem::BusUnitIdentification(identification) => self.report_identification(identification),
            ObservedItem::BusUnitTestFrame { data, dtr } => self.send_test_frame(data, dtr),
            ObservedItem::BusUnitPowerNotification(notice) => self.send_power_notification(notice),
            ObservedItem::OwnForward16(bytes) => track_own_forward16(&mut self.state, bytes),
            ObservedItem::OwnForward24 | ObservedItem::OwnForward32 => self.state.pending_config_write = None,
            ObservedItem::FrameUnseen => self.state.lose_sight(),
        }
    }

    // IEC 62386-103 §11.10.21
    fn send_test_frame(&self, data: u8, dtr: [u8; 3]) {
        let registry_adapter_id = self.registry_adapter_id;
        self.send_bus_unit_frame(Dali103TestFrameCommand { registry_adapter_id, data, dtr });
    }

    // IEC 62386-103 §9.12.2
    fn send_power_notification(&self, notice: PowerNotice) {
        self.send_bus_unit_frame(Dali103PowerNotificationCommand {
            registry_adapter_id: self.registry_adapter_id,
            short_address: notice.short_address,
            device_groups: notice.device_groups,
        });
    }

    fn send_bus_unit_frame(&self, command: impl Into<BusCommandPayload>) {
        let ce = command_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, self.bus_id.0, Some(Origin::Sniffer), command);
        if self.publisher.try_publish(BusChannel::Commands, BusFrame::command(ce)) != PublishResult::Queued {
            self.counters.publish_failed.fetch_add(1, Ordering::Relaxed);
        }
    }

    // IEC 62386-103 §9.9.3
    fn report_quiescence(&self, quiescence: BusUnitQuiescence) {
        self.counters.bus_unit_reports.fetch_add(1, Ordering::Relaxed);
        publish_required_fact(&self.publisher, self.bus_id, &self.counters, BusUnitQuiescenceObservedEvent {
            sequence: quiescence.sequence,
            remaining_ms: quiescence.remaining_ms,
        });
    }

    // IEC 62386-103 §9.14.3
    fn report_identification(&self, identification: BusUnitIdentification) {
        self.counters.bus_unit_reports.fetch_add(1, Ordering::Relaxed);
        publish_required_fact(&self.publisher, self.bus_id, &self.counters, BusUnitIdentificationObservedEvent {
            sequence: identification.sequence,
            remaining_ms: identification.remaining_ms,
        });
    }

    // IEC 62386-103 §9.2.3
    fn report_bus_unit(&self, evidence: BusUnitEvidence) {
        self.counters.bus_unit_reports.fetch_add(1, Ordering::Relaxed);
        publish_required_fact(&self.publisher, self.bus_id, &self.counters, BusUnitNvmObservedEvent {
            adopted: nvm_row(evidence.adopted),
            adopted_revision: evidence.adopted_revision,
            observed: nvm_row(evidence.observed),
            wire_sequence: evidence.wire_sequence,
        });
    }
}

const fn nvm_row(nvm: BusUnitNvm) -> BusUnitNvmRow {
    BusUnitNvmRow {
        short_address: nvm.short_address,
        random_address: nvm.random_address,
        device_groups: nvm.device_groups,
        operating_mode: nvm.operating_mode,
        power_cycle_notification: nvm.power_cycle_notification,
        application_active: nvm.application_active,
    }
}

fn mirror_to_sniffer_window(
    tap: Option<&SnifferTap>,
    registry_adapter_id: u8,
    raw: &ObservedRawFrame,
) {
    let Some(tap) = tap else {
        return;
    };
    let direction = match raw.kind {
        ObservedRawFrameKind::Backward8 => FrameDirection::Reply,
        _ => FrameDirection::ForeignRx,
    };
    tap.record(SnifferRecord {
        at_ms: raw.observed_at_ms,
        direction,
        kind: raw.kind,
        bytes: raw.bytes,
        adapter_id: registry_adapter_id,
        attempt: 0,
    });
}

fn translate_raw_frame(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    state: &mut DecoderState,
    raw: &ObservedRawFrame,
    instance_types: &dyn InputInstanceTypeReadPort,
) {
    if raw.kind != ObservedRawFrameKind::Forward16 {
        state.pending_config_write = None;
    }
    match raw.kind {
        ObservedRawFrameKind::Backward8 => {
            counters.backward_ignored.fetch_add(1, Ordering::Relaxed);
        }
        ObservedRawFrameKind::Forward32 => count_unknown(counters),
        ObservedRawFrameKind::Forward24 => {
            translate_forward24(
                publisher,
                bus_id,
                registry_adapter_id,
                counters,
                raw,
                instance_types,
            );
        }
        ObservedRawFrameKind::Forward16 => {
            translate_forward16(publisher, bus_id, registry_adapter_id, counters, state, raw);
        }
    }
}

fn translate_forward16(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    state: &mut DecoderState,
    raw: &ObservedRawFrame,
) {
    let effect = dtr_effect(state.armed, raw.bytes[0], raw.bytes[1]);
    translate_command16(publisher, bus_id, registry_adapter_id, counters, state, raw);
    state.forget(effect);
    state.after_frame(raw.bytes[0]);
}

fn track_own_forward16(state: &mut DecoderState, [wire_address, command]: [u8; 2]) {
    let effect = dtr_effect(state.armed, wire_address, command);
    state.pending_config_write = None;
    match dali_command_from_wire(wire_address, command, 0) {
        Ok(DaliCommand::Special(special)) => apply_special(state, special),
        Ok(DaliCommand::Extended { .. })
            if state.armed.dt8() != Dt8Arm::No && DT8_CONTROL_OPCODES.contains(&command) =>
        {
            state.blind_staged_colour();
        }
        _ => {}
    }
    state.forget(effect);
    state.after_frame(wire_address);
}

#[derive(Clone, Copy)]
enum DtrEffect {
    Keep,
    ForgetDtr0,
    ForgetDtr0Dtr1,
    ForgetAll,
}

fn dtr_effect(armed: Armed, wire_address: u8, command: u8) -> DtrEffect {
    match dali_command_from_wire(wire_address, command, 0) {
        Ok(DaliCommand::Special(special)) => special_dtr_effect(special),
        Ok(DaliCommand::Standard { command, .. }) => standard_dtr_effect(command),
        Ok(DaliCommand::Extended { .. }) => extended_dtr_effect(armed, command),
        Err(_) if command == READ_MEMORY_LOCATION_OPCODE && reads_memory(wire_address) => DtrEffect::ForgetDtr0,
        Ok(_) | Err(_) => DtrEffect::ForgetAll,
    }
}

// IEC 62386-102 §9.10.4
fn reads_memory(wire_address: u8) -> bool {
    wire_address & 0x01 == 1 && decode_wire_address(wire_address).is_ok()
}

// IEC 62386-102 §11.4.3, §11.5.19
const fn standard_dtr_effect(command: StandardCommand) -> DtrEffect {
    match command {
        StandardCommand::StoreActualLevelInDtr0 => DtrEffect::ForgetDtr0,
        StandardCommand::QueryLightSourceType => DtrEffect::ForgetAll,
        _ => DtrEffect::Keep,
    }
}

// IEC 62386-102 §9.10.5
const fn special_dtr_effect(special: SpecialCommand) -> DtrEffect {
    match special {
        SpecialCommand::WriteMemoryLocation(_) | SpecialCommand::WriteMemoryLocationNoReply(_) => DtrEffect::ForgetDtr0,
        _ => DtrEffect::Keep,
    }
}

// IEC 62386-209 §11.3.4.3
const fn extended_dtr_effect(armed: Armed, opcode: u8) -> DtrEffect {
    match armed {
        Armed::None => DtrEffect::Keep,
        Armed::Every(DT8_DEVICE_TYPE) | Armed::Part(Some(DT8_DEVICE_TYPE)) if opcode == DT8_QUERY_COLOUR_VALUE_OPCODE => {
            DtrEffect::ForgetDtr0Dtr1
        }
        Armed::Every(DT8_DEVICE_TYPE) | Armed::Part(Some(DT8_DEVICE_TYPE)) => DtrEffect::Keep,
        Armed::Every(_) | Armed::Part(_) => DtrEffect::ForgetAll,
    }
}

#[inline(never)]
fn translate_command16(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    state: &mut DecoderState,
    raw: &ObservedRawFrame,
) {
    let (wire_address, command) = (raw.bytes[0], raw.bytes[1]);
    let held_config_write = state.pending_config_write.take();
    let dt8 = decode_dt8(state, state.armed.dt8(), wire_address, command);
    if handle_dt8_outcome(publisher, bus_id, registry_adapter_id, counters, raw, dt8) {
        return;
    }
    match dali_command_from_wire(wire_address, command, 0) {
        Ok(DaliCommand::Special(special)) => {
            track_special(state, counters, special);
        }
        Ok(DaliCommand::Standard { address, command }) => match config_write_of(command) {
            Some(write) => {
                let publish = Publish { publisher, bus_id, registry_adapter_id, counters };
                track_config_write(&publish, state, raw, held_config_write, address, write);
            }
            None => publish_standard(
                publisher,
                bus_id,
                registry_adapter_id,
                counters,
                raw,
                address,
                command,
            ),
        },
        Ok(_) | Err(_) => count_unknown(counters),
    }
}

struct Publish<'a> {
    publisher: &'a BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &'a Arc<SnifferTranslatorCounters>,
}

#[derive(Clone, Copy)]
enum ConfigWrite {
    Scene { kind: ObservedKind, scene: u8 },
    Membership { kind: ObservedKind, group: u8 },
}

fn config_write_of(command: StandardCommand) -> Option<ConfigWrite> {
    Some(match command {
        StandardCommand::SetScene { scene } => ConfigWrite::Scene { kind: ObservedKind::SceneWriteObserved, scene },
        StandardCommand::RemoveScene { scene } => ConfigWrite::Scene { kind: ObservedKind::SceneRemovalObserved, scene },
        StandardCommand::AddToGroup { group } => ConfigWrite::Membership { kind: ObservedKind::GroupAddObserved, group },
        StandardCommand::RemoveFromGroup { group } => {
            ConfigWrite::Membership { kind: ObservedKind::GroupRemovalObserved, group }
        }
        _ => return None,
    })
}

// IEC 62386-101 §9.3
fn track_config_write(
    publish: &Publish<'_>,
    state: &mut DecoderState,
    raw: &ObservedRawFrame,
    held: Option<(ObservedBytes, u32)>,
    address: DaliAddress,
    write: ConfigWrite,
) {
    let paired = held.is_some_and(|(first, at)| {
        first == raw.bytes && raw.observed_at_mono_ms.wrapping_sub(at) < CONFIG_PAIR_SPAN_MS
    });
    if !paired {
        state.pending_config_write = Some((raw.bytes, raw.observed_at_mono_ms));
        return;
    }
    let Some(target) = scope_of(address) else {
        count_unaddressed(publish.counters);
        return;
    };
    if matches!(write, ConfigWrite::Scene { .. }) {
        publish.counters.scene_writes_observed.fetch_add(1, Ordering::Relaxed);
    }
    publish_observed(
        publish.publisher,
        publish.bus_id,
        publish.registry_adapter_id,
        publish.counters,
        raw,
        config_write_fact(target, write),
    );
}

fn config_write_fact(target: Target, write: ConfigWrite) -> ObservedFact {
    match write {
        ConfigWrite::Scene { kind, scene } => {
            ObservedFact { scene_id: Some(scene), ..ObservedFact::bare(kind, target) }
        }
        ConfigWrite::Membership { kind, group } => {
            ObservedFact { written_group: Some(group), ..ObservedFact::bare(kind, target) }
        }
    }
}

fn publish_standard(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    raw: &ObservedRawFrame,
    address: DaliAddress,
    command: StandardCommand,
) {
    let Some(target) = scope_of(address) else {
        count_unaddressed(counters);
        return;
    };
    if let Some(recall) = foreign_recall(registry_adapter_id, raw, target, command) {
        publish_required_fact(publisher, bus_id, counters, recall);
        return;
    }
    match classify_standard(target, command) {
        Some(observed) => {
            publish_observed(publisher, bus_id, registry_adapter_id, counters, raw, observed);
        }
        None => match unprojectable_dimming(target, command) {
            Some(observed) => {
                counters.dimming_unprojectable.fetch_add(1, Ordering::Relaxed);
                publish_observed(publisher, bus_id, registry_adapter_id, counters, raw, observed);
            }
            None => count_unknown(counters),
        },
    }
}

fn track_special(
    state: &mut DecoderState,
    counters: &Arc<SnifferTranslatorCounters>,
    special: SpecialCommand,
) {
    apply_special(state, special);
    counters.special_tracked.fetch_add(1, Ordering::Relaxed);
}

fn apply_special(state: &mut DecoderState, special: SpecialCommand) {
    match special {
        SpecialCommand::Dtr0(v) => state.dtr0 = Some(v),
        SpecialCommand::Dtr1(v) => state.dtr1 = Some(v),
        SpecialCommand::Dtr2(v) => state.dtr2 = Some(v),
        SpecialCommand::EnableDeviceType(device_type) if device_type < DEVICE_TYPE_IGNORED_FIRST => {
            state.armed = Armed::Every(device_type);
        }
        _ => {}
    }
}

struct ObservedFact {
    kind: ObservedKind,
    scope: DaliTargetScope,
    short_address: Option<u8>,
    group_id: Option<u8>,
    scene_id: Option<u8>,
    setpoint: Option<LightSetpoint>,
    dapc_observed: bool,
    level_transition: Option<LevelTransition>,
    unknown_color_family: ColorFamily,
    written_group: Option<u8>,
}

impl ObservedFact {
    const fn bare(kind: ObservedKind, (scope, short_address, group_id): Target) -> Self {
        Self {
            kind,
            scope,
            short_address,
            group_id,
            scene_id: None,
            setpoint: None,
            dapc_observed: false,
            level_transition: None,
            unknown_color_family: ColorFamily::None,
            written_group: None,
        }
    }
}

type Target = (DaliTargetScope, Option<u8>, Option<u8>);

fn scope_of(address: DaliAddress) -> Option<Target> {
    match address {
        DaliAddress::Short(a) => Some((DaliTargetScope::Short, Some(a), None)),
        DaliAddress::Group(g) => Some((DaliTargetScope::Group, None, Some(g))),
        DaliAddress::Broadcast => Some((DaliTargetScope::Broadcast, None, None)),
        DaliAddress::BroadcastUnaddressed => None,
    }
}

fn classify_standard(target: Target, command: StandardCommand) -> Option<ObservedFact> {
    let target_state = |(setpoint, dapc_observed)| ObservedFact {
        setpoint: Some(setpoint),
        dapc_observed,
        ..ObservedFact::bare(ObservedKind::TargetStateObserved, target)
    };
    classify_product_shape(command)
        .map(target_state)
        .or_else(|| level_transition_of(command).map(|verb| ObservedFact {
            level_transition: Some(verb),
            ..ObservedFact::bare(ObservedKind::LevelTransitionObserved, target)
        }))
}

fn classify_product_shape(command: StandardCommand) -> Option<(LightSetpoint, bool)> {
    match command {
        StandardCommand::DirectArcPower { level } if level == DAPC_MASK_LEVEL => None,
        StandardCommand::DirectArcPower { level } => Some((level_setpoint(level), true)),
        StandardCommand::Off => Some((
            LightSetpoint {
                power: PowerState::Off,
                level: Some(0),
                color: None,
            },
            false,
        )),
        _ => None,
    }
}

fn foreign_recall(
    registry_adapter_id: u8,
    raw: &ObservedRawFrame,
    (scope, short_address, group_id): Target,
    command: StandardCommand,
) -> Option<DaliSceneRecalledEvent> {
    let StandardCommand::GoToScene { scene } = command else {
        return None;
    };
    Some(DaliSceneRecalledEvent {
        registry_adapter_id,
        scope,
        short_address: short_address.unwrap_or(0),
        group_id: group_id.unwrap_or(0),
        scene_id: scene,
        error: None,
        recalled_at_mono_ms: raw.observed_at_mono_ms,
        source: RuntimeSource::Sniffer,
        hold_hcl: true,
        virtual_lamp_id: None,
    })
}

fn level_transition_of(command: StandardCommand) -> Option<LevelTransition> {
    Some(match command {
        StandardCommand::RecallMaxLevel => LevelTransition::RecallMaxLevel,
        StandardCommand::RecallMinLevel => LevelTransition::RecallMinLevel,
        StandardCommand::StepUp => LevelTransition::StepUp,
        StandardCommand::StepDown => LevelTransition::StepDown,
        StandardCommand::StepDownAndOff => LevelTransition::StepDownAndOff,
        StandardCommand::OnAndStepUp => LevelTransition::OnAndStepUp,
        StandardCommand::GoToLastActiveLevel => LevelTransition::GoToLastActiveLevel,
        _ => return None,
    })
}

// IEC 62386-102 §9.5.6, §9.7.3
fn unprojectable_dimming(target: Target, command: StandardCommand) -> Option<ObservedFact> {
    let (kind, level_transition) = match command {
        StandardCommand::Up => (ObservedKind::DimmingObserved, Some(LevelTransition::Up)),
        StandardCommand::Down => (ObservedKind::DimmingObserved, Some(LevelTransition::Down)),
        StandardCommand::DirectArcPower { level } if level == DAPC_MASK_LEVEL => {
            (ObservedKind::FadeStopObserved, None)
        }
        _ => return None,
    };
    Some(ObservedFact { level_transition, ..ObservedFact::bare(kind, target) })
}

fn level_setpoint(level: u8) -> LightSetpoint {
    LightSetpoint::from_level(level, None)
}

fn handle_dt8_outcome(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    raw: &ObservedRawFrame,
    outcome: Dt8Outcome,
) -> bool {
    match outcome {
        Dt8Outcome::NotDt8 => false,
        Dt8Outcome::Staged => {
            counters.dt8_staged.fetch_add(1, Ordering::Relaxed);
            true
        }
        Dt8Outcome::Consumed => true,
        Dt8Outcome::Observed(observed) => {
            publish_observed(publisher, bus_id, registry_adapter_id, counters, raw, observed);
            true
        }
        Dt8Outcome::Ambiguous => {
            count_unknown(counters);
            true
        }
        Dt8Outcome::Unaddressed => {
            count_unaddressed(counters);
            true
        }
    }
}

enum Dt8Outcome {
    NotDt8,
    Staged,
    Observed(ObservedFact),
    Ambiguous,
    Consumed,
    Unaddressed,
}

fn decode_dt8(state: &mut DecoderState, arm: Dt8Arm, wire_address: u8, command: u8) -> Dt8Outcome {
    if arm == Dt8Arm::No || wire_address & 0x01 != 1 {
        return Dt8Outcome::NotDt8;
    }
    let Ok(address) = decode_wire_address(wire_address) else {
        return Dt8Outcome::NotDt8;
    };
    if arm == Dt8Arm::Part {
        return decode_dt8_in_some_gear(state, wire_address, address, command);
    }
    decode_dt8_command(state, wire_address, address, command)
}

fn decode_dt8_in_some_gear(state: &mut DecoderState, wire_address: u8, address: DaliAddress, command: u8) -> Dt8Outcome {
    state.blind_staged_colour();
    let held = (state.dtr0.take(), state.dtr1.take(), state.dtr2.take());
    let outcome = decode_dt8_command(state, wire_address, address, command);
    (state.dtr0, state.dtr1, state.dtr2) = held;
    outcome
}

fn decode_dt8_command(state: &mut DecoderState, wire_address: u8, address: DaliAddress, command: u8) -> Dt8Outcome {
    match command {
        DT8_SET_TEMPORARY_X_COORDINATE_OPCODE => stage_xy_half(state, wire_address, true),
        DT8_SET_TEMPORARY_Y_COORDINATE_OPCODE => stage_xy_half(state, wire_address, false),
        DT8_ACTIVATE_OPCODE => activate_color(state, wire_address, address),
        DT8_SET_TEMPERATURE_TC_OPCODE => decode_cct(state, address),
        DT8_SET_TEMPORARY_RGB_DIMLEVEL_OPCODE => stage_channels(state, wire_address, true),
        DT8_SET_TEMPORARY_WAF_DIMLEVEL_OPCODE => stage_channels(state, wire_address, false),
        DT8_SET_TEMPORARY_RGBWAF_CONTROL_OPCODE => Dt8Outcome::Consumed,
        _ => Dt8Outcome::NotDt8,
    }
}

fn stage_xy_half(state: &mut DecoderState, wire_address: u8, is_x: bool) -> Dt8Outcome {
    let pair = state.dtr_pair();
    let stage = state.colour_stage_for(wire_address);
    let (value, blind) = if is_x {
        (&mut stage.x, &mut stage.blind[BLIND_X])
    } else {
        (&mut stage.y, &mut stage.blind[BLIND_Y])
    };
    *value = pair;
    *blind = pair.is_none();
    staging_outcome(pair.is_some())
}

fn stage_channels(state: &mut DecoderState, wire_address: u8, is_rgb: bool) -> Dt8Outcome {
    let levels = state.dtr_triple();
    let stage = state.colour_stage_for(wire_address);
    let (value, blind) = if is_rgb {
        (&mut stage.rgb, &mut stage.blind[BLIND_RGB])
    } else {
        (&mut stage.waf, &mut stage.blind[BLIND_WAF])
    };
    *value = levels;
    *blind = levels.is_none();
    staging_outcome(levels.is_some())
}

fn staging_outcome(read: bool) -> Dt8Outcome {
    if read {
        Dt8Outcome::Staged
    } else {
        Dt8Outcome::Ambiguous
    }
}

fn activate_color(state: &mut DecoderState, wire_address: u8, address: DaliAddress) -> Dt8Outcome {
    let Some(stage) = state.colour_stage.take() else {
        return Dt8Outcome::Consumed;
    };
    if stage.wire_address != wire_address {
        return Dt8Outcome::Ambiguous;
    }
    let stage = moving_components(&stage);
    match staged_colour(&stage) {
        Some(color) => color_fact(address, color, ColorFamily::None),
        None if stages_nothing(&stage) => Dt8Outcome::Consumed,
        None => color_fact(address, sniffer_color(ColorMode::Unknown), moved_family(&stage)),
    }
}

fn moving_components(stage: &ColourStage) -> ColourStage {
    let pair = |value: Option<u16>| value.filter(|v| *v != COLOUR_VALUE_MASK);
    let levels = |value: Option<[u8; 3]>| value.filter(|l| *l != [COLOUR_VALUE_LEVEL_MASK; 3]);
    ColourStage {
        wire_address: stage.wire_address,
        x: pair(stage.x),
        y: pair(stage.y),
        rgb: levels(stage.rgb),
        waf: levels(stage.waf),
        blind: stage.blind,
    }
}

fn staged_colour(stage: &ColourStage) -> Option<ColorValue> {
    let partly_masked = |levels: Option<[u8; 3]>| levels.is_some_and(|l| l.contains(&COLOUR_VALUE_LEVEL_MASK));
    if stage.blind.contains(&true) || partly_masked(stage.rgb) || partly_masked(stage.waf) {
        return None;
    }
    match (stage.x, stage.y, stage.rgb, stage.waf) {
        (Some(x), Some(y), None, None) => Some(ColorValue {
            x,
            y,
            ..sniffer_color(ColorMode::Xy)
        }),
        (None, None, Some(rgb), None) => Some(channel_colour(ColorMode::Rgb, rgb, [0; 3])),
        (None, None, Some(rgb), Some(waf)) => Some(channel_colour(ColorMode::Rgbwaf, rgb, waf)),
        _ => None,
    }
}

fn stages_nothing(stage: &ColourStage) -> bool {
    moved_family(stage) == ColorFamily::None
}

fn moved_family(stage: &ColourStage) -> ColorFamily {
    let xy = stage.x.is_some() || stage.y.is_some() || stage.blind[BLIND_X] || stage.blind[BLIND_Y];
    let channels =
        stage.rgb.is_some() || stage.waf.is_some() || stage.blind[BLIND_RGB] || stage.blind[BLIND_WAF];
    match (xy, channels) {
        (false, false) => ColorFamily::None,
        (true, false) => ColorFamily::Xy,
        (false, true) => ColorFamily::Channels,
        (true, true) => ColorFamily::XyAndChannels,
    }
}

// IEC 62386-209 §11.3.4.1
fn decode_cct(state: &DecoderState, address: DaliAddress) -> Dt8Outcome {
    let tc = state.dtr_pair();
    if tc.is_some_and(|mirek| mirek == COLOUR_VALUE_MASK || mirek == TC_IGNORED_MIREK) {
        return Dt8Outcome::Consumed;
    }
    let Some(kelvin) = tc.and_then(mirek_to_kelvin) else {
        return color_fact(address, sniffer_color(ColorMode::Unknown), ColorFamily::Tc);
    };
    let mut color = sniffer_color(ColorMode::Cct);
    color.color_temperature_kelvin = kelvin;
    color_fact(address, color, ColorFamily::None)
}

fn channel_colour(mode: ColorMode, rgb: [u8; 3], waf: [u8; 3]) -> ColorValue {
    let [r, g, b] = rgb.map(dim_level_to_srgb_channel);
    let [w, a, f] = waf.map(dim_level_to_srgb_channel);
    ColorValue {
        r,
        g,
        b,
        w,
        a,
        f,
        ..sniffer_color(mode)
    }
}

fn sniffer_color(mode: ColorMode) -> ColorValue {
    ColorValue {
        mode,
        ..ColorValue::default()
    }
}

fn color_fact(address: DaliAddress, color: ColorValue, unknown_color_family: ColorFamily) -> Dt8Outcome {
    let Some(target) = scope_of(address) else {
        return Dt8Outcome::Unaddressed;
    };
    Dt8Outcome::Observed(ObservedFact {
        setpoint: Some(LightSetpoint {
            power: PowerState::Unknown,
            level: None,
            color: Some(color),
        }),
        unknown_color_family,
        ..ObservedFact::bare(ObservedKind::TargetStateObserved, target)
    })
}

const CONFIG_PAIR_SPAN_MS: u32 = send_twice_span_ms(ForwardFrame::DATA_BITS);

#[inline(never)]
fn translate_forward24(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    raw: &ObservedRawFrame,
    instance_types: &dyn InputInstanceTypeReadPort,
) {
    let [address, instance, info, _] = raw.bytes;
    let Some(decoded) = decode_event(ForwardFrame24::from_bytes([address, instance, info])) else {
        count_unknown(counters);
        return;
    };

    match decoded {
        InputEvent::PowerCycle {
            short_address,
            device_group,
        } => {
            counters.input_lifecycle.fetch_add(1, Ordering::Relaxed);
            publish_required_fact(
                publisher,
                bus_id,
                counters,
                DaliInputDeviceLifecycleEvent {
                    registry_adapter_id,
                    kind: InputDeviceLifecycleKind::PowerCycle,
                    short_address,
                    device_group,
                    observed_at_ms: raw.observed_at_ms,
                    observed_at_mono_ms: raw.observed_at_mono_ms,
                },
            );
        }
        InputEvent::ManualConfig { short_address, source } => publish_manual_config(
            publisher, bus_id, counters, raw, registry_adapter_id, short_address, source,
        ),
        InputEvent::Instance { source, info } => publish_instance_event(
            publisher,
            bus_id,
            registry_adapter_id,
            counters,
            raw,
            instance_types,
            &source,
            info,
        ),
    }
}

#[inline(never)]
fn publish_manual_config(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<SnifferTranslatorCounters>,
    raw: &ObservedRawFrame,
    registry_adapter_id: u8,
    short_address: Option<u8>,
    source: ManualConfigSource,
) {
    let body = DaliInputManualConfigEvent {
        registry_adapter_id,
        short_address,
        source,
        observed_at_ms: raw.observed_at_ms,
        observed_at_mono_ms: raw.observed_at_mono_ms,
    };
    publish_required_fact(publisher, bus_id, counters, body);
}

#[allow(clippy::too_many_arguments, reason = "threaded, not rebuilt per call")]
#[inline(never)]
fn publish_instance_event(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    raw: &ObservedRawFrame,
    instance_types: &dyn InputInstanceTypeReadPort,
    source: &EventSource,
    info: u16,
) {
    count_typed(counters, source, type_event(source.instance_type, info));
    let resolved = resolve_instance_type(registry_adapter_id, source, counters, instance_types);
    publish_required_fact(
        publisher,
        bus_id,
        counters,
        input_event_payload(
            registry_adapter_id,
            source,
            info,
            type_event(resolved, info),
            resolved,
            raw,
        ),
    );
}

fn resolve_instance_type(
    registry_adapter_id: u8,
    source: &EventSource,
    counters: &Arc<SnifferTranslatorCounters>,
    instance_types: &dyn InputInstanceTypeReadPort,
) -> Option<u8> {
    if source.instance_type.is_some() {
        return source.instance_type;
    }
    let (Some(short_address), Some(instance_number)) =
        (source.short_address, source.instance_number)
    else {
        return None;
    };
    let resolved =
        instance_types.input_instance_type(registry_adapter_id, short_address, instance_number);
    if resolved.is_some() {
        counters
            .input_events_typed_from_registry
            .fetch_add(1, Ordering::Relaxed);
    }
    resolved
}

fn input_event_payload(
    registry_adapter_id: u8,
    source: &EventSource,
    info: u16,
    typed: TypedInputEvent,
    instance_type: Option<u8>,
    raw: &ObservedRawFrame,
) -> DaliInputEventObservedEvent {
    let (kind, value) = match typed {
        TypedInputEvent::Button(b) => (InputEventKind::Button, b.code()),
        TypedInputEvent::Occupancy(o) => (InputEventKind::Occupancy, o.to_info()),
        TypedInputEvent::Position(m) => (InputEventKind::Position, m.raw),
        TypedInputEvent::Illuminance(m) => (InputEventKind::Illuminance, m.raw),
        TypedInputEvent::Generic { .. } => (InputEventKind::Generic, 0),
    };
    DaliInputEventObservedEvent {
        registry_adapter_id,
        scheme: source.scheme.code(),
        short_address: source.short_address,
        device_group: source.device_group,
        instance_group: source.instance_group,
        instance_number: source.instance_number,
        instance_type,
        event_info: info,
        typed: kind,
        typed_value: value,
        observed_at_ms: raw.observed_at_ms,
        observed_at_mono_ms: raw.observed_at_mono_ms,
        heard_passive: raw.heard_passive,
    }
}

fn count_typed(
    counters: &Arc<SnifferTranslatorCounters>,
    source: &EventSource,
    typed: TypedInputEvent,
) {
    if matches!(typed, TypedInputEvent::Generic { .. }) {
        counters.input_events_generic.fetch_add(1, Ordering::Relaxed);
    } else {
        counters.input_events_typed.fetch_add(1, Ordering::Relaxed);
    }
    if !source.scheme.identifies_device() {
        counters
            .input_events_ambiguous_scheme
            .fetch_add(1, Ordering::Relaxed);
    }
}

fn publish_required_fact<P>(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<SnifferTranslatorCounters>,
    payload: P,
) where
    dali2rust_contracts::msg::BusEventPayload: From<P>,
{
    let env = event_envelope(
        SOURCE_ID_UNSPECIFIED,
        CORRELATION_NONE,
        bus_id.0,
        Some(Origin::Sniffer),
        payload,
    );
    let outcome = publish_required(
        publisher,
        BusChannel::Events,
        BusFrame::event(env),
        &REQUIRED_PUBLISH_BACKOFF_MS,
        REQUIRED_PUBLISH_UNCAPPED,
        "sniffer-translator-fact",
    );
    if outcome.queued {
        counters.observed_published.fetch_add(1, Ordering::Relaxed);
    } else {
        counters.publish_failed.fetch_add(1, Ordering::Relaxed);
    }
    if outcome.retries > 0 {
        counters
            .fact_publish_retried
            .fetch_add(outcome.retries, Ordering::Relaxed);
    }
}

fn publish_observed(
    publisher: &BusPublisher,
    bus_id: BusId,
    registry_adapter_id: u8,
    counters: &Arc<SnifferTranslatorCounters>,
    raw: &ObservedRawFrame,
    fact: ObservedFact,
) {
    let [first, second, third, _] = raw.bytes;
    publish_required_fact(publisher, bus_id, counters, DaliObservedFrameEvent {
        registry_adapter_id,
        observed_kind: fact.kind,
        scope: fact.scope,
        short_address: fact.short_address,
        group_id: fact.group_id,
        scene_id: fact.scene_id,
        setpoint: fact.setpoint,
        dapc_observed: fact.dapc_observed,
        level_transition: fact.level_transition,
        raw_frame: [first, second, third],
        raw_width: ObservedFrameWidth::Forward16,
        decode_status: DecodeStatus::Decoded,
        observed_at_ms: raw.observed_at_ms,
        observed_at_mono_ms: raw.observed_at_mono_ms,
        unknown_color_family: fact.unknown_color_family,
        written_group: fact.written_group,
    });
}

fn count_unknown(counters: &Arc<SnifferTranslatorCounters>) {
    counters.unknown_seen.fetch_add(1, Ordering::Relaxed);
}

fn count_unaddressed(counters: &Arc<SnifferTranslatorCounters>) {
    counters.unaddressed_ignored.fetch_add(1, Ordering::Relaxed);
}
