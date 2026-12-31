use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ColorMode, ColorValue, DaliRecallLastActiveLevelCommand,
    DaliRecallLevelPresetCommand, DaliRecallSceneCommand, DaliSetTargetStateCommand, DaliStepCommand, DaliTargetScope,
    DeliveryStatus, ErrorCode, EventEnvelope, HclTargetScope, LevelPreset, LevelSource, LightSetpoint, Origin, PowerState,
    RuntimeSource, StepKind,
};
use dali2rust_contracts::{rules_chain_correlation, rules_echo_correlation, CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_dali_runtime::{
    spawn_dali_worker_with_sources, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock, WorkerSources,
    DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::dev105::NoFirmwareBlocks;
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::rooms::{OwnLight, ReachedGear, SwitchOn, TableLight, TableLightReadPort, ToldAs, ToldLight};
use dali2rust_platform::clock::Clock;
use dali2rust_platform::dali::WireActivity;
use dali2rust_test_support::{publish_queued, recv_confirmation_for, recv_event_matching};
use support::{HeldAfter, ReadPortDouble, SentFrames};

mod support;
mod switched_on_by_the_table {
    mod of_a_schedule;
}

const DEADLINE: Duration = Duration::from_secs(5);
const REGISTRY_CATCHES_UP: Duration = Duration::from_millis(500);
const PROMPT_ATTEMPTS: usize = 10;
const QUIET: Duration = Duration::from_millis(200);
const INBOX: usize = 64;
const FACTS: &[&str] = &["DaliTargetStateAppliedEvent", "DaliTargetStateFailedEvent"];
const GROUP: u8 = 3;
const HALL: DaliAddress = DaliAddress::Group(GROUP);
const TOLD: u64 = 40;
const TOLD_NEXT: u64 = 41;
const DEPTH: u8 = 2;
const MORE_THAN_ANY_RETRY: usize = 32;
const KELVIN: u16 = 4_000;
const ON: LightSetpoint = LightSetpoint { power: PowerState::On, level: None, color: None };
const OFF: LightSetpoint = LightSetpoint { power: PowerState::Off, level: None, color: None };

const GO_TO_LAST_ACTIVE_LEVEL: u16 = 0x0A;
const ENABLE_DT8: u16 = 0xC108;
const ACTIVATE: u16 = 0xE2;
const STORE_GEAR_FEATURES: u16 = 0xF3;
const QUERY_CONTENT_DTR0: u16 = 0x98;
const A_FRAME_MS: u64 = 100;
const AUTOMATIC_ACTIVATION: u8 = 1;
const DTR0_AUTOMATIC_ACTIVATION: u16 = 0xA301;
const SET_TEMPORARY_COLOUR_TEMPERATURE: u16 = 0xE7;
const STAGED: usize = 4;

struct Table {
    light: TableLight,
    outside: Mutex<Option<Vec<ReachedGear>>>,
    stands_at: AtomicU8,
    asked: Mutex<Vec<(SwitchOn, Vec<ToldLight>)>>,
}

impl TableLightReadPort for Table {
    fn light_of(&self, switch_on: SwitchOn, just_told: &[ToldLight]) -> TableLight {
        self.asked.lock().expect("asked lock").push((switch_on, just_told.to_vec()));
        self.light.clone()
    }

    fn outside_the_rooms(&self, _adapter_id: u8, _address: DaliAddress) -> Option<Vec<ReachedGear>> {
        self.outside.lock().expect("outside lock").clone()
    }

    fn is_left_at(&self, level: u8, _gear: (u8, DaliAddress), just_told: &[ToldLight]) -> bool {
        self.stands_at.load(Ordering::Relaxed) == level && just_told.is_empty()
    }
}

struct Bench {
    _host: BusHost,
    publisher: BusPublisher,
    events: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    wire: Wire,
    table: Arc<Table>,
}

type Wire = Arc<Mutex<MockDaliTransport>>;

struct SlowFrames(Wire);

impl Clock for SlowFrames {
    fn monotonic_ms(&self) -> u64 {
        self.0.lock().expect("mock lock").sent_frames().len() as u64 * A_FRAME_MS
    }

    fn sleep(&self, _step: Duration) {}
}

const fn lamp(id: u8, short_address: u8, level: Option<u8>) -> OwnLight {
    OwnLight { short_address, virtual_lamp: Some(id), level }
}

fn two_levels_a_lit_lamp_and_gear_that_is_no_lamp() -> TableLight {
    let nobody = OwnLight { short_address: 13, virtual_lamp: None, level: None };
    TableLight::Each(vec![lamp(1, 10, Some(100)), lamp(2, 11, Some(80)), lamp(3, 12, None), nobody])
}

fn to(scope: DaliTargetScope, setpoint: LightSetpoint) -> DaliSetTargetStateCommand {
    DaliSetTargetStateCommand {
        registry_adapter_id: 0,
        scope,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id: GROUP,
        setpoint,
        hold_hcl: true,
        over_level: None,
    }
}

fn to_the_group(setpoint: LightSetpoint) -> DaliSetTargetStateCommand {
    to(DaliTargetScope::Group, setpoint)
}

const fn standard(short_address: u16, opcode: u16) -> u16 {
    (short_address << 1 | 1) << 8 | opcode
}

const fn arc(short_address: u16, level: u16) -> u16 {
    short_address << 9 | level
}

const fn step(step: StepKind) -> DaliStepCommand {
    DaliStepCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Group,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id: GROUP,
        step,
        hold_hcl: false,
    }
}

impl Bench {
    fn with(light: TableLight) -> Self {
        Self::over(|_| ReadPortDouble::default(), light)
    }

    fn over(registry: impl FnOnce(&Wire) -> ReadPortDouble, light: TableLight) -> Self {
        Self::timed(registry, light, |_| Box::new(StdClock::new()))
    }

    fn timed(registry: impl FnOnce(&Wire) -> ReadPortDouble, light: TableLight, clock: impl FnOnce(&Wire) -> Box<dyn Clock>) -> Self {
        let (host, publisher, (rx, events, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
            let worker = reg.subscribe_commands(INBOX, DALI_WORKER_HANDLED_COMMANDS);
            (worker, reg.subscribe_events(INBOX, FACTS), reg.subscribe_confirmations(INBOX))
        });
        let wire = Arc::new(Mutex::new(MockDaliTransport::new()));
        let table = Arc::new(Table { light, outside: Mutex::default(), stands_at: AtomicU8::default(), asked: Mutex::default() });
        let registry = ReadPortDouble { bound: vec![(1, 10), (2, 11), (3, 12)], ..registry(&wire) };
        let _worker = spawn_dali_worker_with_sources(
            rx,
            DaliController::new(Arc::clone(&wire), clock(&wire)),
            DaliRuntimeConfig::default(),
            Arc::new(registry),
            publisher.clone(),
            BusId::default(),
            Arc::new(DaliWorkerCounters::default()),
            Arc::new(WireActivity::new()),
            Arc::new(CorrelationIdAllocator::new()),
            WorkerSources { firmware: Arc::new(NoFirmwareBlocks), table: Arc::clone(&table) as _ },
        );
        Self { _host: host, publisher, events, confirmations, wire, table }
    }

    fn asked(&self) -> Vec<(SwitchOn, Vec<ToldLight>)> {
        std::mem::take(&mut self.table.asked.lock().expect("asked lock"))
    }

    fn lit_by(&self, command: impl Into<BusCommandPayload>) -> Vec<(DaliAddress, ToldAs)> {
        self.publish(TOLD, Origin::Mqtt, command);
        self.publish(TOLD_NEXT, Origin::Mqtt, to_the_group(ON));
        for correlation in [TOLD, TOLD_NEXT] {
            assert_eq!(recv_confirmation_for(&self.confirmations, correlation, DEADLINE).status, DeliveryStatus::Ok);
        }
        let (_, just_told) = self.asked().pop().expect("the table is asked");
        just_told.iter().map(|told| (told.address, told.told)).collect()
    }

    fn publish(&self, correlation: u64, origin: Origin, command: impl Into<BusCommandPayload>) {
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation, BusId::default().0, Some(origin), command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    fn answered(&self, command: impl Into<BusCommandPayload>) -> DeliveryStatus {
        self.publish(TOLD, Origin::Mqtt, command);
        recv_confirmation_for(&self.confirmations, TOLD, DEADLINE).status
    }

    fn told(&self, command: impl Into<BusCommandPayload>) {
        assert_eq!(self.answered(command), DeliveryStatus::Ok);
    }

    fn sent(&self) -> Vec<u16> {
        self.wire.lock().expect("mock lock").sent_frames()
    }

    fn failed(&self) -> (DaliTargetScope, Option<u8>) {
        match self.event().payload {
            BusEventPayload::DaliTargetStateFailedEvent(failed) => (failed.scope, failed.group_id),
            other => panic!("{other:?}"),
        }
    }

    fn event(&self) -> EventEnvelope {
        (*recv_event_matching(&self.events, DEADLINE, |_| true)).clone()
    }

    fn applied(&self) -> (DaliTargetScope, Option<u8>, Option<u8>, LightSetpoint, LevelSource) {
        match self.event().payload {
            BusEventPayload::DaliTargetStateAppliedEvent(applied) => {
                assert_eq!((applied.source, applied.hold_hcl), (RuntimeSource::Mqtt, true));
                let named = applied.virtual_lamp_id.or(applied.group_id);
                (applied.scope, named, applied.short_address, applied.setpoint, applied.level_source)
            }
            other => panic!("{other:?}"),
        }
    }
}

const fn at(level: u8) -> LightSetpoint {
    LightSetpoint { level: Some(level), ..ON }
}

fn warm() -> Option<ColorValue> {
    Some(ColorValue { mode: ColorMode::Cct, color_temperature_kelvin: KELVIN, ..ColorValue::default() })
}

#[test]
fn a_group_of_one_brightness_is_told_it_in_the_same_command() {
    let bench = Bench::with(TableLight::Whole(100));
    bench.told(to_the_group(ON));
    assert_eq!(bench.sent(), [0x8664]);
    assert_eq!(bench.applied(), (DaliTargetScope::Group, Some(GROUP), None, at(100), LevelSource::Table));
}

#[test]
fn a_group_of_several_is_lit_lamp_by_lamp_and_never_as_a_group() {
    let bench = Bench::with(two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    bench.told(to_the_group(ON));
    let last = |short| standard(short, GO_TO_LAST_ACTIVE_LEVEL);
    assert_eq!(bench.sent(), [arc(10, 100), arc(11, 80), last(12), last(13)]);
    let lamp = DaliTargetScope::VirtualLamp;
    let own = LevelSource::EachLampItsOwn;
    assert_eq!(bench.applied(), (lamp, Some(1), Some(10), at(100), own));
    assert_eq!(bench.applied(), (lamp, Some(2), Some(11), at(80), own));
    assert_eq!(bench.applied(), (lamp, Some(3), Some(12), ON, own));
    assert_eq!(bench.applied(), (DaliTargetScope::Short, None, Some(13), ON, own));
    assert_eq!(bench.applied(), (DaliTargetScope::Group, Some(GROUP), None, ON, LevelSource::EachLampItsOwn));
    let later = std::iter::from_fn(|| bench.confirmations.recv_timeout(QUIET).ok());
    let answers = later.filter(|frame| matches!(frame, BusFrame::Confirmation(one) if one.meta.correlation_id == TOLD));
    assert_eq!(answers.count(), 0, "one command has one answer");
}

#[test]
fn a_colour_is_staged_once_for_everybody_and_no_lamp_s_fade_is_stopped_after_it() {
    let bench = Bench::with(two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    let everyone = LightSetpoint { color: warm(), ..ON };
    bench.told(to(DaliTargetScope::Broadcast, everyone.clone()));
    let sent = bench.sent();
    let staged = sent.iter().position(|frame| *frame == 0xFF00 | SET_TEMPORARY_COLOUR_TEMPERATURE).expect("a staged colour");
    let each = |short| [ENABLE_DT8, standard(short, ACTIVATE), standard(short, GO_TO_LAST_ACTIVE_LEVEL)];
    let expected: Vec<u16> = [arc(10, 100), arc(11, 80)].into_iter().chain(each(12)).chain(each(13)).collect();
    assert_eq!(sent[staged + 1..], expected);
    assert_eq!(bench.applied().3, LightSetpoint { color: warm(), ..at(100) }, "whoever keeps the light decides which lamp has a colour");
    let last = std::iter::from_fn(|| Some(bench.applied())).find(|applied| applied.0 == DaliTargetScope::Broadcast);
    assert_eq!(last.map(|applied| (applied.3, applied.4)), Some((everyone, LevelSource::EachLampItsOwn)));
}

#[test]
fn a_lamp_told_a_level_gets_back_the_bit_that_lets_the_level_bring_its_colour() {
    let registry = |_: &Wire| ReadPortDouble { colour_by_activate_only: vec![10, 12], ..ReadPortDouble::default() };
    let bench = Bench::over(registry, two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    bench.wire.lock().expect("mock lock").set_persistent_response(AUTOMATIC_ACTIVATION);
    bench.told(to_the_group(LightSetpoint { color: warm(), ..ON }));
    let sent = bench.sent();
    let at = |frame| sent.iter().position(|sent| *sent == frame);
    let staged = at(0x8700 | SET_TEMPORARY_COLOUR_TEMPERATURE);
    assert!(at(standard(10, STORE_GEAR_FEATURES)).is_some_and(|stored| Some(stored) < staged), "{sent:04X?}");
    assert_eq!(at(standard(11, STORE_GEAR_FEATURES)), None, "its bit is set");
    assert_eq!(at(standard(12, STORE_GEAR_FEATURES)), None, "ACTIVATE asks for no bit");
    let bench = Bench::over(registry, two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    bench.told(to_the_group(ON));
    assert!(!bench.sent().contains(&standard(10, STORE_GEAR_FEATURES)), "no colour is stated");
}

#[test]
fn a_lamp_that_does_not_answer_for_its_bit_keeps_nobody_dark() {
    let registry = |_: &Wire| ReadPortDouble { colour_by_activate_only: vec![10, 12], ..ReadPortDouble::default() };
    let bench = Bench::over(registry, two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    bench.told(to_the_group(LightSetpoint { color: warm(), ..ON }));
    let sent = bench.sent();
    assert!(sent.contains(&standard(10, QUERY_CONTENT_DTR0)) && !sent.contains(&standard(10, STORE_GEAR_FEATURES)), "{sent:04X?}");
    assert!(sent.contains(&arc(10, 100)) && sent.contains(&arc(11, 80)), "{sent:04X?}");
}

#[test]
fn a_line_that_stays_taken_while_a_lamp_is_made_ready_ends_the_command() {
    let registry = |_: &Wire| ReadPortDouble { colour_by_activate_only: vec![10, 11], ..ReadPortDouble::default() };
    let bench = Bench::over(registry, two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    {
        let wire = bench.wire.lock().expect("mock lock");
        for frame in [DTR0_AUTOMATIC_ACTIVATION, standard(11, QUERY_CONTENT_DTR0)] {
            wire.answer_frame(frame, None);
        }
        for _ in 0..MORE_THAN_ANY_RETRY {
            wire.expect_forward_frame_collision(standard(10, QUERY_CONTENT_DTR0));
        }
    }
    assert_eq!(bench.answered(to_the_group(LightSetpoint { color: warm(), ..ON })), DeliveryStatus::ExecutionFailed);
    assert!(!bench.sent().contains(&standard(11, QUERY_CONTENT_DTR0)), "the next lamp does not wait for the same line");
}

#[test]
fn every_lamp_of_a_long_command_of_an_operator_may_be_told_again_after_a_collision() {
    const LAMPS: u8 = 16;
    const LAST: u16 = LAMPS as u16 - 1;
    let once_more = [standard(LAST, QUERY_CONTENT_DTR0), 0x8700 | SET_TEMPORARY_COLOUR_TEMPERATURE, arc(LAST, u16::from(LAMPS))];
    let registry = |_: &Wire| ReadPortDouble { colour_by_activate_only: (0..LAMPS).collect(), ..ReadPortDouble::default() };
    let lamps = (0..LAMPS).map(|short| lamp(short, short, Some(short + 1))).collect();
    let bench = Bench::timed(registry, TableLight::Each(lamps), |wire| Box::new(SlowFrames(Arc::clone(wire))));
    {
        let wire = bench.wire.lock().expect("mock lock");
        for frame in (0..=u16::MAX).filter(|frame| !once_more.contains(frame)) {
            wire.answer_frame(frame, Some(AUTOMATIC_ACTIVATION));
        }
        for frame in once_more {
            wire.expect_forward_frame_collision(frame);
            wire.expect_forward_frame_with_backward(frame, Some(AUTOMATIC_ACTIVATION));
        }
    }
    bench.publish(TOLD, Origin::Api, to_the_group(LightSetpoint { color: warm(), ..ON }));
    assert_eq!(recv_confirmation_for(&bench.confirmations, TOLD, DEADLINE).status, DeliveryStatus::Ok);
    let sent = bench.sent();
    assert_eq!(once_more.map(|frame| sent.iter().filter(|sent| **sent == frame).count()), [2; 3], "{sent:04X?}");
}

#[test]
fn a_command_that_names_its_level_or_switches_off_never_asks_the_table() {
    let bench = Bench::with(TableLight::Whole(100));
    bench.told(to_the_group(at(30)));
    bench.told(to_the_group(OFF));
    bench.told(to_the_group(LightSetpoint { power: PowerState::Unknown, level: Some(31), ..ON }));
    bench.told(to_the_group(at(0)));
    assert_eq!(bench.sent(), [0x861E, 0x8600, 0x861F, 0x8664], "an ON of level 0 names none");
    assert_eq!(bench.asked().len(), 1);
}

#[test]
fn a_light_the_table_says_nothing_of_goes_to_its_last_level() {
    let bench = Bench::with(TableLight::AsTold);
    bench.told(to_the_group(ON));
    assert_eq!(bench.sent(), [0x870A]);
    assert_eq!(bench.applied(), (DaliTargetScope::Group, Some(GROUP), None, ON, LevelSource::Told));
}

fn asked_within_the_window(told: &[LightSetpoint]) -> Option<(SwitchOn, Vec<ToldLight>)> {
    let bench = Bench::with(TableLight::AsTold);
    let started = Instant::now();
    told.iter().for_each(|setpoint| bench.told(to_the_group(setpoint.clone())));
    let was_prompt = started.elapsed() < REGISTRY_CATCHES_UP;
    let asked = bench.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    asked.into_iter().next().filter(|_| was_prompt)
}

#[test]
fn the_table_hears_what_the_wire_was_just_told_and_the_registry_may_not_know_yet() {
    let only_a_colour = LightSetpoint { power: PowerState::Unknown, level: None, color: warm() };
    let prompt = (0..PROMPT_ATTEMPTS).find_map(|_| asked_within_the_window(&[OFF, only_a_colour.clone(), ON]));
    let (switch_on, just_told) = prompt.expect("three commands within the time the registry is given to catch up");
    assert_eq!(switch_on, SwitchOn { adapter_id: 0, address: HALL, states_color: false });
    assert_eq!(just_told.iter().map(|told| (told.address, told.told)).collect::<Vec<_>>(), [(HALL, ToldAs::Dark)]);
    let bench = Bench::with(TableLight::AsTold);
    bench.told(to_the_group(LightSetpoint { color: warm(), ..ON }));
    assert!(bench.asked()[0].0.states_color);
}

#[test]
fn every_command_that_lights_whatever_was_is_told_to_the_table() {
    let bench = || Bench::with(TableLight::AsTold);
    let preset = |preset| DaliRecallLevelPresetCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Group,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id: GROUP,
        preset,
        hold_hcl: false,
    };
    let hall_lit = [(HALL, ToldAs::Lit)];
    assert_eq!(bench().lit_by(preset(LevelPreset::MaxLevel)), hall_lit);
    assert_eq!(bench().lit_by(preset(LevelPreset::MinLevel)), hall_lit);
    assert_eq!(bench().lit_by(step(StepKind::OnAndUp)), hall_lit);
    assert_eq!(bench().lit_by(step(StepKind::Up)), [(HALL, ToldAs::Moved)], "a dark lamp stays dark");
    assert_eq!(bench().lit_by(step(StepKind::DownAndOff)), [(HALL, ToldAs::Moved)]);
    let scene = DaliRecallSceneCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Group,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id: GROUP,
        scene_id: 1,
        hold_hcl: false,
    };
    assert_eq!(bench().lit_by(scene), [(HALL, ToldAs::Scene(1))]);
    let last = DaliRecallLastActiveLevelCommand { registry_adapter_id: 0, scope: HclTargetScope::Broadcast, group_id: None };
    assert_eq!(bench().lit_by(last), [(DaliAddress::Broadcast, ToldAs::Lit)]);
}

#[test]
fn an_off_the_wire_lost_is_not_told_to_the_table() {
    let bench = Bench::with(TableLight::AsTold);
    for _ in 0..MORE_THAN_ANY_RETRY {
        bench.wire.lock().expect("mock lock").expect_forward_frame_collision(0x8600);
    }
    assert_eq!(bench.answered(to_the_group(OFF)), DeliveryStatus::ExecutionFailed);
    bench.wire.lock().expect("mock lock").clear();
    bench.told(to_the_group(ON));
    assert_eq!(bench.asked()[0].1, []);
}

#[test]
fn a_lamp_the_wire_never_told_ends_the_command_and_the_group_is_not_called_lit() {
    let bench = Bench::with(two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
    bench.wire.lock().expect("mock lock").expect_forward_frame(arc(10, 100));
    for _ in 0..MORE_THAN_ANY_RETRY {
        bench.wire.lock().expect("mock lock").expect_forward_frame_collision(arc(11, 80));
    }
    assert_eq!(bench.answered(to_the_group(ON)), DeliveryStatus::ExecutionFailed);
    assert_eq!(bench.applied(), (DaliTargetScope::VirtualLamp, Some(1), Some(10), at(100), LevelSource::EachLampItsOwn));
    assert_eq!(bench.failed(), (DaliTargetScope::Group, Some(GROUP)));
    assert!(bench.sent().iter().skip(1).all(|frame| *frame == arc(11, 80)), "{:04X?}", bench.sent());
}

#[test]
fn a_wire_taken_away_refuses_a_command_not_begun_and_fails_one_that_lit_a_lamp() {
    let taken_after = |frames| {
        move |wire: &Wire| {
            let (transport, sent, queries) = (Arc::clone(wire), SentFrames::Of16(frames), AtomicUsize::new(0));
            let held_after = HeldAfter { transport, sent, passive: true, queries };
            ReadPortDouble { held_after: Some(held_after), ..ReadPortDouble::default() }
        }
    };
    let answered = |frames, setpoint| {
        let bench = Bench::over(taken_after(frames), two_levels_a_lit_lamp_and_gear_that_is_no_lamp());
        bench.publish(TOLD, Origin::Mqtt, to_the_group(setpoint));
        let error = recv_confirmation_for(&bench.confirmations, TOLD, DEADLINE).confirmation.error.clone();
        (error.map(|error| error.code), bench.sent().len())
    };
    assert_eq!(answered(0, ON), (Some(ErrorCode::Conflict), 0));
    assert_eq!(answered(1, ON), (Some(ErrorCode::OperationFailed), 1));
    let in_warm = LightSetpoint { color: warm(), ..ON };
    assert_eq!(answered(STAGED, in_warm), (Some(ErrorCode::Conflict), STAGED), "a colour only staged has lit nobody");
}

#[test]
fn a_lamp_s_own_fact_keeps_the_depth_of_the_rule_and_the_id_of_nobody_else() {
    let bench = Bench::with(TableLight::Each(vec![lamp(1, 10, Some(100)), lamp(2, 11, None)]));
    let of_a_rule = rules_chain_correlation(DEPTH, 7);
    bench.publish(of_a_rule, Origin::Rules, to_the_group(ON));
    let heard: Vec<u64> = (0..3).map(|_| bench.event().meta.correlation_id).collect();
    assert_eq!(heard, [rules_echo_correlation(DEPTH), rules_echo_correlation(DEPTH), of_a_rule]);
    bench.publish(TOLD, Origin::Mqtt, to_the_group(ON));
    let heard: Vec<u64> = (0..3).map(|_| bench.event().meta.correlation_id).collect();
    assert_eq!(heard, [CORRELATION_NONE, CORRELATION_NONE, TOLD]);
}
