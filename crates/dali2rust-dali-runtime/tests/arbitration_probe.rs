mod support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CommandArrivalObserver,
};
use dali2rust_contracts::msg::{
    BusEventPayload, Dali103ArbitrationProbeCommand, Dali103ArbitrationProbedEvent, Dali103ControllersGroupAnsweredEvent,
    Origin, ProbeAudience, EVENT_VARIANT_NAMES,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_dali_runtime::{DaliWorkerCounters, WireArrivalObserver, DALI_WORKER_HANDLED_COMMANDS};
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command};
use dali2rust_platform::dali::{TransferOutcome, WireActivity};
use dali2rust_test_support::{publish_queued, wait_until};
use support::{dapc_frame, interactive_target_state_frame, spawn_mock_worker};

const ADAPTER: u8 = 0;
const GROUP: u8 = 31;
const YES: u8 = 0xFF;
const DEADLINE: Duration = Duration::from_secs(5);
const UNPROVED: ProbeAudience = ProbeAudience::GroupThenSegment(GROUP);
const PROVED: ProbeAudience = ProbeAudience::Group(GROUP);

struct Rig {
    publisher: BusPublisher,
    events: BusSubscriberRx,
    transport: Arc<Mutex<MockDaliTransport>>,
    counters: Arc<DaliWorkerCounters>,
    _worker: std::thread::JoinHandle<()>,
    _host: BusHost,
}

fn rig(script: impl FnOnce(&MockDaliTransport)) -> Rig {
    let activity = Arc::new(WireActivity::new());
    let arrivals: Arc<dyn CommandArrivalObserver> =
        Arc::new(WireArrivalObserver::new(Arc::clone(&activity), BusId::default()));
    let (host, publisher, (commands, events)) =
        BusHost::spawn_with_command_observer(BusConfig::default(), Some(arrivals), |reg| {
            (reg.subscribe_commands(16, DALI_WORKER_HANDLED_COMMANDS), reg.subscribe_events(64, EVENT_VARIANT_NAMES))
        });
    let mock = MockDaliTransport::new();
    script(&mock);
    let transport = Arc::new(Mutex::new(mock));
    let counters = Arc::new(DaliWorkerCounters::default());
    let worker = spawn_mock_worker(commands, &transport, &publisher, &counters, activity);
    Rig { publisher, events, transport, counters, _worker: worker, _host: host }
}

impl Rig {
    fn probe(&self, audience: ProbeAudience) {
        let envelope = dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            1,
            BusId::default().0,
            Some(Origin::Poller),
            Dali103ArbitrationProbeCommand { registry_adapter_id: ADAPTER, audience },
        );
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    fn events_through_the_verdict(&self) -> Vec<BusEventPayload> {
        let mut heard = Vec::new();
        while !matches!(heard.last(), Some(BusEventPayload::Dali103ArbitrationProbedEvent(_))) {
            match self.events.recv_timeout(DEADLINE).expect("a verdict") {
                BusFrame::Event(event) => heard.push(event.payload.clone()),
                other => panic!("not an event: {other:?}"),
            }
        }
        heard
    }

    fn wait_for_a_started_command(&self) {
        wait_until(|| self.counters.commands_handled.load(Ordering::Relaxed) >= 1, DEADLINE);
    }

    fn failed_probes(&self) -> u32 {
        self.counters.arbitration_probe_failed.load(Ordering::Relaxed)
    }
}

fn question(address: Device103Address) -> [u8; 3] {
    Device103Command::QueryApplicationControlEnabled.frame(address).as_bytes()
}

fn verdict(owned: bool) -> BusEventPayload {
    Dali103ArbitrationProbedEvent { registry_adapter_id: ADAPTER, owned, outside_the_group: false }.into()
}

fn group_answers(mock: &MockDaliTransport) {
    mock.script_frame24_answer(question(Device103Address::Group(GROUP)), YES);
}

#[test]
fn the_first_yes_of_the_group_is_told_before_the_verdict() {
    let rig = rig(group_answers);
    rig.probe(UNPROVED);
    let answered = Dali103ControllersGroupAnsweredEvent { registry_adapter_id: ADAPTER, group: GROUP };
    assert_eq!(rig.events_through_the_verdict(), [answered.into(), verdict(true)]);
}

#[test]
fn a_proved_group_is_not_told_again_at_every_probe() {
    let rig = rig(group_answers);
    rig.probe(PROVED);
    assert_eq!(rig.events_through_the_verdict(), [verdict(true)]);
}

#[test]
fn the_segment_s_answer_tells_of_no_group_and_that_it_came_from_outside() {
    let rig = rig(|mock| mock.script_frame24_answer(question(Device103Address::Broadcast), YES));
    let outside = Dali103ArbitrationProbedEvent { registry_adapter_id: ADAPTER, owned: true, outside_the_group: true };
    rig.probe(UNPROVED);
    assert_eq!(rig.events_through_the_verdict(), [outside.into()]);
    rig.probe(ProbeAudience::Segment);
    assert_eq!(rig.events_through_the_verdict(), [verdict(true)], "without a group nobody is outside it");
}

#[test]
fn a_probe_without_a_window_gives_no_verdict_and_counts_as_failed() {
    let rig = rig(|mock| mock.script_frame24_outcome(TransferOutcome::Collision));
    rig.probe(UNPROVED);
    rig.wait_for_a_started_command();
    rig.probe(PROVED);
    assert_eq!(rig.events_through_the_verdict(), [verdict(false)], "only the second probe had a verdict");
    assert_eq!(rig.failed_probes(), 1);
}

#[test]
fn an_operator_does_not_wait_for_the_second_question() {
    let mut unblock = Arc::new(AtomicBool::new(false));
    let rig = rig(|mock| {
        unblock = mock.get_unblock_flag();
        mock.block_next_send();
    });
    rig.probe(UNPROVED);
    rig.wait_for_a_started_command();
    publish_queued(&rig.publisher, BusChannel::Commands, interactive_target_state_frame(2));
    unblock.store(false, Ordering::Release);
    wait_until(|| rig.transport.lock().expect("mock lock").sent_frames().contains(&dapc_frame()), DEADLINE);
    let sent = rig.transport.lock().expect("mock lock").sent_frames24();
    assert_eq!(sent, [question(Device103Address::Group(GROUP))], "the segment was not asked");
    assert_eq!(rig.failed_probes(), 0, "a yield is not a failed probe");
}
