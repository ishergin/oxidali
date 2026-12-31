use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, PublishResult};
use dali2rust_contracts::bus::{build_confirmation_envelope, command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, CommandEnvelope, DeliveryStatus, InputEventKind, KeyAddress, OperationRegistryResetCommand, Origin,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::key_actions::{KeyAction, KeyEffect, KeyGesture, KeyTarget};
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_runtime::{spawn_rules_worker, RulesStore, RulesWorkerCounters, RulesWorkerSeams};
use dali2rust_test_support::{hold_the_router, try_recv_command_matching, wait_until};

use crate::{bound_lamp, empty_world, input_observed, EmptyWorld, EFFECT_LAMP, EXECUTOR_OUTPUT, KNOB};

const CENTRE: u16 = 512;
const LEVELS_PER_DETENT: u8 = 8;
const FULL: u8 = 254;
const WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(2);
const LONGER_THAN_AN_ANSWER_TAKES_MS: u32 = 10_001;
const FEW_COMMANDS: usize = 4;
const REFUSALS: u32 = 3;
const INBOX: usize = 32;

struct Rig {
    hears: BusPublisher,
    speaks: BusPublisher,
    commands: BusSubscriberRx,
    counters: Arc<RulesWorkerCounters>,
    skipped_ms: Arc<AtomicU32>,
    _hosts: [BusHost; 2],
    _worker: std::thread::JoinHandle<()>,
}

fn rig() -> Rig {
    let (heard, hears, (worker, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
        let commands = dali2rust_rules_runtime::RULES_WORKER_HANDLED_COMMANDS;
        let events = dali2rust_rules_runtime::RULES_WORKER_HANDLED_EVENTS;
        (reg.subscribe_commands_and_events(INBOX, commands, events), reg.subscribe_confirmations(INBOX))
    });
    let narrow = BusConfig { commands_ingress: FEW_COMMANDS, ..BusConfig::default() };
    let (spoken, speaks, commands) = BusHost::spawn(narrow, |reg| reg.subscribe_commands(INBOX, EXECUTOR_OUTPUT));
    let world = EmptyWorld { lamps: vec![bound_lamp(EFFECT_LAMP)], ..empty_world() };
    world.keys.hold(vec![dims_the_lamp()]);
    let (counters, skipped_ms) = (Arc::new(RulesWorkerCounters::default()), Arc::clone(&world.skipped_ms));
    let seams = RulesWorkerSeams {
        store: Arc::new(RulesStore::new()),
        compiler: Arc::new(dali2rust_rules_lang::RulesLangV1),
        resolver: Arc::new(StubResolver::permissive()),
        slices: None,
        keys: world.keys.clone(),
        rooms: world.keys.clone(),
        night: Arc::clone(&world.keys.night) as _,
        cluster: None,
        world: Arc::new(world),
        confirmations: Some(confirmations),
        correlation: Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
    };
    let beat = Arc::new(dali2rust_platform::liveness::LivenessBeat::new("test", 60_000));
    let worker = spawn_rules_worker(worker, speaks.clone(), BusId::default(), seams, Arc::clone(&counters), Arc::default(), beat);
    Rig { hears, speaks, commands, counters, skipped_ms, _hosts: [heard, spoken], _worker: worker }
}

fn dims_the_lamp() -> (KeyAddress, KeyAction) {
    let (short_address, instance_number) = KNOB;
    let key = KeyAddress { registry_adapter_id: 0, short_address, instance_number, gesture: KeyGesture::Turn.code() };
    let lamp = KeyTarget::Lamp { adapter_id: 0, id: u8::try_from(EFFECT_LAMP).expect("a lamp") };
    (key, KeyAction { targets: vec![lamp], effect: KeyEffect::TurnBrightness })
}

impl Rig {
    fn turn_to(&self, position: u16) {
        let event = input_observed(KNOB, InputEventKind::Position, instance_type::ABSOLUTE_INPUT, position);
        let frame = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, BusId::default().0, Some(Origin::Internal), event);
        assert_eq!(self.hears.try_publish(BusChannel::Events, BusFrame::event(frame)), PublishResult::Queued);
    }

    fn next_command(&self, within: Duration) -> Option<CommandEnvelope> {
        try_recv_command_matching(&self.commands, within, |_| true)
    }

    fn next_level(&self, within: Duration) -> Option<u8> {
        match self.next_command(within)?.payload {
            BusCommandPayload::DaliSetTargetStateCommand(state) => state.setpoint.level,
            other => panic!("{other:?}"),
        }
    }

    fn next_recentre(&self, within: Duration) -> Option<u64> {
        let command = self.next_command(within)?;
        assert!(matches!(command.payload, BusCommandPayload::Dali103KnobRecentreCommand(_)), "{command:?}");
        Some(command.meta.correlation_id)
    }

    fn answer(&self, correlation_id: u64, status: DeliveryStatus) {
        let answer = build_confirmation_envelope(correlation_id, status, 0, SOURCE_ID_UNSPECIFIED);
        assert_eq!(self.hears.try_publish(BusChannel::Confirmations, BusFrame::confirmation(answer)), PublishResult::Queued);
    }

    fn fill_the_ingress(&self) {
        let filler = || command_envelope(SOURCE_ID_UNSPECIFIED, 1, BusId::default().0, Some(Origin::Internal), OperationRegistryResetCommand {});
        for _ in 0..FEW_COMMANDS {
            assert_eq!(self.speaks.try_publish(BusChannel::Commands, BusFrame::command(filler())), PublishResult::Queued);
        }
    }
}

#[test]
fn the_last_value_of_a_turn_a_full_ingress_refused_is_sent_once_there_is_room() {
    let rig = rig();
    let parked = hold_the_router(&rig.speaks);
    rig.fill_the_ingress();
    rig.turn_to(CENTRE + 2);
    wait_until(|| rig.counters.effects_ingress_rejected.load(Ordering::Relaxed) >= REFUSALS, WAIT);
    parked.release();
    assert_eq!(rig.next_level(WAIT), Some(2 * LEVELS_PER_DETENT));
    assert_eq!(rig.next_level(QUIET), None, "accepted once, sent once");
}

#[test]
fn a_recentre_the_button_did_not_take_is_asked_again_and_one_it_took_is_not() {
    let rig = rig();
    rig.turn_to(CENTRE + 400);
    let first = rig.next_recentre(WAIT).expect("the knob is far from its centre");
    rig.answer(first, DeliveryStatus::ExecutionFailed);
    let second = rig.next_recentre(WAIT).expect("the button did not take the first one");
    assert_ne!(first, second);
    rig.answer(second, DeliveryStatus::Ok);
    assert_eq!(rig.next_recentre(2 * QUIET), None);
}

#[test]
fn a_recentre_nobody_answers_is_asked_again() {
    let rig = rig();
    rig.turn_to(CENTRE + 400);
    let first = rig.next_recentre(WAIT).expect("the knob is far from its centre");
    assert_eq!(rig.next_recentre(QUIET), None, "the answer may still come");
    rig.skipped_ms.store(LONGER_THAN_AN_ANSWER_TAKES_MS, Ordering::Relaxed);
    let second = rig.next_recentre(WAIT).expect("nobody answered");
    assert_ne!(first, second);
}

#[test]
fn a_recentre_the_button_took_leaves_one_reading_of_the_positions_after_it() {
    let rig = rig();
    rig.turn_to(CENTRE - 256);
    let asked = rig.next_recentre(WAIT).expect("the knob is far from its centre");
    for back in [200, 150, 100, 40] {
        rig.turn_to(CENTRE - back);
    }
    while rig.next_level(WAIT) != Some(FULL) {}
    rig.answer(asked, DeliveryStatus::Ok);
    rig.turn_to(CENTRE - 1);
    rig.turn_to(CENTRE - 2);
    assert_eq!(rig.next_level(WAIT), Some(FULL - LEVELS_PER_DETENT));
    rig.turn_to(CENTRE - 1);
    assert_eq!(rig.next_level(WAIT), Some(FULL));
}
