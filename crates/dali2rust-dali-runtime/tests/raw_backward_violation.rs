mod support;

use support::{spawn_mock_worker, EVENT_BUDGET};

use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId};
use dali2rust_contracts::msg::{DaliCommandPayload, DeliveryStatus, Origin};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_dali_runtime::{DaliWorkerCounters, DALI_WORKER_HANDLED_COMMANDS};
use dali2rust_platform::dali::WireActivity;
use dali2rust_test_support::{publish_queued, recv_confirmation_for};

const CORRELATION: u64 = 4_201;
const WORKER_INBOX: usize = 16;
const ANSWER_INBOX: usize = 64;
const QUERY_WIRE_ADDRESS: u8 = 0x03;
const QUERY_ACTUAL_LEVEL: u8 = 0xA0;
const QUERY_FRAME: u16 = 0x03A0;

#[derive(Clone, Copy)]
enum Window {
    Violated,
    Silent,
}

fn query(raw_mode: bool) -> DaliCommandPayload {
    DaliCommandPayload {
        wire_address: QUERY_WIRE_ADDRESS,
        command: QUERY_ACTUAL_LEVEL,
        repeat_count: 1,
        raw_mode,
        raw_expects_backward: raw_mode,
    }
}

fn confirmed(payload: DaliCommandPayload, window: Window) -> (DeliveryStatus, u8, bool) {
    let (_host, publisher, (worker_commands, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
        (
            reg.subscribe_commands(WORKER_INBOX, DALI_WORKER_HANDLED_COMMANDS),
            reg.subscribe_confirmations(ANSWER_INBOX),
        )
    });
    let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
    if matches!(window, Window::Violated) {
        transport.lock().expect("mock lock").expect_forward_frame_corrupted_in_window(QUERY_FRAME);
    }
    let counters = Arc::new(DaliWorkerCounters::default());
    let _worker = spawn_mock_worker(worker_commands, &transport, &publisher, &counters, Arc::new(WireActivity::new()));
    let command = dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION, BusId::default().0, Some(Origin::Api), payload);
    publish_queued(&publisher, BusChannel::Commands, BusFrame::command(command));
    let answer = recv_confirmation_for(&confirmations, CORRELATION, EVENT_BUDGET);
    assert_eq!(transport.lock().expect("mock lock").sent_frames(), vec![QUERY_FRAME]);
    (answer.status, answer.confirmation.backward_frame, answer.confirmation.backward_violation)
}

// IEC 62386-101 §8.2.5
#[test]
fn a_raw_query_answered_by_a_violating_frame_is_a_failure_that_names_the_violation() {
    let answer = confirmed(query(true), Window::Violated);
    assert_eq!(answer, (DeliveryStatus::ExecutionFailed, 0, true));
}

// IEC 62386-101 §8.2.5
#[test]
fn a_typed_query_answered_by_a_violating_frame_is_a_failure_that_names_the_violation() {
    let answer = confirmed(query(false), Window::Violated);
    assert_eq!(answer, (DeliveryStatus::ExecutionFailed, 0, true));
}

#[test]
fn a_silent_raw_query_is_a_failure_without_a_violation() {
    let answer = confirmed(query(true), Window::Silent);
    assert_eq!(answer, (DeliveryStatus::ExecutionFailed, 0, false));
}

#[test]
fn a_silent_typed_query_is_a_failure_without_a_violation() {
    let answer = confirmed(query(false), Window::Silent);
    assert_eq!(answer, (DeliveryStatus::ExecutionFailed, 0, false));
}
