use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, PublishResult};
use dali2rust_contracts::msg::{
    DaliTargetScope, DeliveryStatus, ErrorCode, LightSetpoint, PowerState,
};
use dali2rust_dali_runtime::{
    spawn_dali_worker, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock,
    DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::pres::command::DaliCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_contracts::msg::BusEventPayload;
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_test_support::{recv_event_matching, wait_until};

const SHORT: u8 = 5;

fn dapc_frame(level: u8) -> u16 {
    DaliCommand::Standard {
        address: DaliAddress::short(SHORT).expect("short"),
        command: StandardCommand::DirectArcPower { level },
    }
    .to_forward_frame()
    .raw()
}

fn target_state_frame(correlation_id: u64, power: PowerState, level: u8) -> BusFrame {
    let setpoint = LightSetpoint {
        power,
        level: Some(level),
        color: None,
    };
    BusFrame::command(dali2rust_contracts::bus::command_envelope(
        0,
        correlation_id,
        BusId::default().0,
        None,
        dali2rust_contracts::msg::DaliSetTargetStateCommand {
            registry_adapter_id: 0,
            scope: DaliTargetScope::Short,
            short_address: SHORT,
            virtual_lamp_id: 0,
            group_id: 0,
            setpoint,
            hold_hcl: true,
            over_level: None,
        },
    ))
}

#[test]
fn stale_target_state_commands_are_superseded_within_one_drain() {
    for power in [PowerState::On, PowerState::Unknown] {
        only_the_newest_level_reaches_the_wire(power);
    }
}

fn only_the_newest_level_reaches_the_wire(power: PowerState) {
    let (host, publisher, (worker_cmd, event_obs, conf_obs)) =
        BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
                reg.subscribe_events(16, dali2rust_contracts::msg::EVENT_VARIANT_NAMES),
                reg.subscribe_confirmations(16),
            )
        });

    for (corr, level) in [(11u64, 100u8), (12, 150), (13, 220)] {
        assert_eq!(
            publisher.try_publish(BusChannel::Commands, target_state_frame(corr, power, level)),
            PublishResult::Queued
        );
    }
    wait_until(
        || {
            host.counters_snapshot()
                .command_subscribers
                .first()
                .map(|sub| sub.delivered == 3)
                .unwrap_or(false)
        },
        Duration::from_secs(1),
    );

    let transport = Arc::new(std::sync::Mutex::new(MockDaliTransport::new()));
    transport
        .lock()
        .expect("mock lock")
        .expect_forward_frame(dapc_frame(220));
    let controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
    let read_port = Arc::new(RegistryStore::with_adapter_count(1));
    let counters = Arc::new(DaliWorkerCounters::default());
    let _worker = spawn_dali_worker(
        worker_cmd,
        controller,
        DaliRuntimeConfig::default(),
        read_port,
        publisher.clone(),
        BusId::default(),
        Arc::clone(&counters),
        Arc::new(dali2rust_platform::dali::WireActivity::new()),
        Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
    );

    let conf_rx = conf_obs;
    let mut superseded = Vec::new();
    for _ in 0..2 {
        let BusFrame::Confirmation(conf) = conf_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("confirmation")
        else {
            panic!("expected confirmation frame");
        };
        assert_ne!(conf.status, DeliveryStatus::Ok);
        assert_eq!(
            conf.confirmation.error.as_ref().map(|e| e.code),
            Some(ErrorCode::Superseded),
            "displaced commands answer superseded: {conf:?}"
        );
        superseded.push(conf.meta.correlation_id);
    }
    superseded.sort_unstable();
    assert_eq!(superseded, vec![11, 12], "older correlations are displaced");

    let applied_ev = recv_event_matching(&event_obs, Duration::from_secs(1), |payload| {
        matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
    });
    let BusEventPayload::DaliTargetStateAppliedEvent(body) = &applied_ev.payload else {
        unreachable!("predicate selected this variant");
    };
    let applied = (applied_ev.meta.correlation_id, body.clone());
    assert_eq!(applied.0, 13, "newest correlation wins");
    assert_eq!(applied.1.setpoint.level, Some(220));
    assert_eq!(applied.1.short_address, Some(SHORT));

    assert_eq!(
        counters.target_state_superseded.load(Relaxed),
        2,
        "both displaced commands are counted"
    );
    assert_eq!(
        counters.commands_handled.load(Relaxed),
        1,
        "only the surviving command reached the dispatch table"
    );

    let mock = transport.lock().expect("mock lock");
    assert_eq!(
        mock.scripted_exchanges_remaining(),
        0,
        "only the winning setpoint touched the wire: {:?}",
        mock.sent_frames()
    );
    assert_eq!(mock.script_error(), None);
}

fn rules_frame(correlation_id: u64, setpoint: LightSetpoint, hold_hcl: bool) -> BusFrame {
    BusFrame::command(dali2rust_contracts::bus::command_envelope(
        0,
        correlation_id,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Rules),
        dali2rust_contracts::msg::DaliSetTargetStateCommand {
            hold_hcl,
            ..dali2rust_contracts::msg::DaliSetTargetStateCommand::for_short(0, SHORT, &setpoint)
        },
    ))
}

#[test]
fn commands_that_differ_in_hold_hcl_never_fold_into_one() {
    let (host, publisher, (worker_cmd, event_obs, _conf_obs)) =
        BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
                reg.subscribe_events(16, dali2rust_contracts::msg::EVENT_VARIANT_NAMES),
                reg.subscribe_confirmations(16),
            )
        });
    let switched_on = LightSetpoint { power: PowerState::On, level: Some(100), color: None };
    let level_only = LightSetpoint { power: PowerState::Unknown, level: Some(150), color: None };
    for frame in [rules_frame(21, switched_on, true), rules_frame(22, level_only, false)] {
        assert_eq!(publisher.try_publish(BusChannel::Commands, frame), PublishResult::Queued);
    }
    wait_until(
        || {
            host.counters_snapshot()
                .command_subscribers
                .first()
                .is_some_and(|sub| sub.delivered == 2)
        },
        Duration::from_secs(1),
    );
    let transport = Arc::new(std::sync::Mutex::new(MockDaliTransport::new()));
    {
        let mock = transport.lock().expect("mock lock");
        mock.expect_forward_frame(dapc_frame(100));
        mock.expect_forward_frame(dapc_frame(150));
    }
    let _worker = spawn_dali_worker(
        worker_cmd,
        DaliController::new(Arc::clone(&transport), Box::new(StdClock::new())),
        DaliRuntimeConfig::default(),
        Arc::new(RegistryStore::with_adapter_count(1)),
        publisher.clone(),
        BusId::default(),
        Arc::new(DaliWorkerCounters::default()),
        Arc::new(dali2rust_platform::dali::WireActivity::new()),
        Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
    );

    let applied: Vec<(u64, Option<u8>, bool)> = (0..2)
        .map(|_| {
            let ev = recv_event_matching(&event_obs, Duration::from_secs(1), |payload| {
                matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_))
            });
            let BusEventPayload::DaliTargetStateAppliedEvent(body) = &ev.payload else {
                unreachable!("predicate selected this variant");
            };
            (ev.meta.correlation_id, body.setpoint.level, body.hold_hcl)
        })
        .collect();
    assert_eq!(
        applied,
        vec![(21, Some(100), true), (22, Some(150), false)],
        "folding would have committed one claim for both commands"
    );
    let mock = transport.lock().expect("mock lock");
    assert_eq!(mock.scripted_exchanges_remaining(), 0, "{:04X?}", mock.sent_frames());
    assert_eq!(mock.script_error(), None);
}

const CARRIED: u64 = 31;
const CARRIER: u64 = 32;
const CARRIER_LEVEL: u8 = 150;
const ANSWER_DEADLINE: Duration = Duration::from_secs(2);
const NO_FURTHER_ANSWER: Duration = Duration::from_millis(200);

fn short_frame(correlation_id: u64, setpoint: LightSetpoint) -> BusFrame {
    BusFrame::command(dali2rust_contracts::bus::command_envelope(
        0,
        correlation_id,
        BusId::default().0,
        None,
        dali2rust_contracts::msg::DaliSetTargetStateCommand::for_short(0, SHORT, &setpoint),
    ))
}

fn answers_of_a_carried_pair(wire_fails: bool, expected: usize) -> Vec<(u64, DeliveryStatus, Option<ErrorCode>)> {
    let (host, publisher, (worker_cmd, conf_rx)) = BusHost::spawn(BusConfig::default(), |reg| {
        (
            reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS),
            reg.subscribe_confirmations(16),
        )
    });
    let switched_on = LightSetpoint { power: PowerState::On, level: Some(100), color: None };
    let level_only = LightSetpoint { power: PowerState::Unknown, level: Some(CARRIER_LEVEL), color: None };
    for frame in [short_frame(CARRIED, switched_on), short_frame(CARRIER, level_only)] {
        assert_eq!(publisher.try_publish(BusChannel::Commands, frame), PublishResult::Queued);
    }
    wait_until(
        || {
            host.counters_snapshot()
                .command_subscribers
                .first()
                .is_some_and(|sub| sub.delivered == 2)
        },
        Duration::from_secs(1),
    );
    let transport = Arc::new(std::sync::Mutex::new(MockDaliTransport::new()));
    {
        let mock = transport.lock().expect("mock lock");
        if wire_fails {
            mock.expect_forward_frame_send_error(dapc_frame(CARRIER_LEVEL));
        } else {
            mock.expect_forward_frame(dapc_frame(CARRIER_LEVEL));
        }
    }
    let counters = Arc::new(DaliWorkerCounters::default());
    let _worker = spawn_dali_worker(
        worker_cmd,
        DaliController::new(Arc::clone(&transport), Box::new(StdClock::new())),
        DaliRuntimeConfig::default(),
        Arc::new(RegistryStore::with_adapter_count(1)),
        publisher.clone(),
        BusId::default(),
        Arc::clone(&counters),
        Arc::new(dali2rust_platform::dali::WireActivity::new()),
        Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
    );
    let deadline = std::time::Instant::now() + ANSWER_DEADLINE;
    let mut answers = Vec::new();
    while answers.len() < expected {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let Ok(BusFrame::Confirmation(conf)) = conf_rx.recv_timeout(left) else {
            break;
        };
        answers.push((
            conf.meta.correlation_id,
            conf.status,
            conf.confirmation.error.as_ref().map(|e| e.code),
        ));
    }
    assert!(
        conf_rx.recv_timeout(NO_FURTHER_ANSWER).is_err(),
        "a request was answered twice: {answers:?}"
    );
    answers.sort_by_key(|answer| answer.0);
    let mock = transport.lock().expect("mock lock");
    assert_eq!(mock.scripted_exchanges_remaining(), 0, "{:04X?}", mock.sent_frames());
    answers
}

#[test]
fn a_carried_request_answers_with_the_outcome_of_the_frame_that_carries_it() {
    let applied = answers_of_a_carried_pair(false, 1);
    assert_eq!(
        applied,
        vec![(CARRIED, DeliveryStatus::Ok, None)],
        "control: the carrier reached the wire, so the request it carried succeeds; the \
         carrier's own answer is the registry's"
    );
    let failed = answers_of_a_carried_pair(true, 2);
    assert_eq!(failed.len(), 2, "both requests are answered: {failed:?}");
    assert_eq!(
        (failed[0].0, failed[1].0),
        (CARRIED, CARRIER),
        "{failed:?}"
    );
    assert_ne!(failed[1].1, DeliveryStatus::Ok, "the carrier failed on the wire: {failed:?}");
    assert_eq!(
        (failed[0].1, failed[0].2),
        (failed[1].1, failed[1].2),
        "the carried request reported success before its carrier ran, yet the carrier failed"
    );
}
