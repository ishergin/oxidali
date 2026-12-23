use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_contracts::msg::ProbeAudience;
use dali2rust_dali_runtime::runtime::controller::DaliController;
use dali2rust_dali_runtime::runtime::executor::arbitration::probe_application_controller;
use dali2rust_dali_runtime::runtime::executor::dev103::{
    commission_control_devices, identify_device, require_application_controller,
    scan_control_devices, set_application_controller_verified, set_event_filter_verified,
    set_event_scheme_verified, Scan103Summary, ScannedDevice,
};
use dali2rust_dali_runtime::runtime::executor::dev103_manual::ManualConfigBytes;
use dali2rust_dali_runtime::runtime::executor::helpers::{
    VERIFY_CONTENDED_MESSAGE, VERIFY_FAILED_MESSAGE, VERIFY_UNANSWERED_MESSAGE,
};
use dali2rust_domain::dali::dev103::{
    instance_type, Device103Address, Device103Command, EventScheme, Instance103Command,
    InstanceAddress, Manual333Command, Special103Command,
};
use dali2rust_domain::dali::ses::RetryPolicy;
use dali2rust_platform::dali::{DaliWireCounters, TransferOutcome};
use dali2rust_test_support::StoppedClock;

fn controller() -> (DaliController<MockDaliTransport>, Arc<Mutex<MockDaliTransport>>) {
    let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
    let controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    (controller, transport)
}

fn frames24(transport: &Arc<Mutex<MockDaliTransport>>) -> Vec<[u8; 3]> {
    transport.lock().expect("mock lock").sent_frames24()
}

const FRAMES_TO_THE_FIRST_COMPARE: usize = 10;
const SEARCH_ADDRESS_FRAMES: usize = 3;

// IEC 62386-101 §9.1.4
// IEC 62386-103 §11.10.6
#[test]
fn a_collided_compare_goes_again_with_its_search_address() {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        for _ in 0..FRAMES_TO_THE_FIRST_COMPARE {
            guard.script_frame24_outcome(TransferOutcome::NoAnswer);
        }
        guard.script_frame24_outcome(TransferOutcome::Collision);
    }

    commission_control_devices(&mut controller, false, 0, &mut |_, _| {}).expect("no device answers");

    let frames = frames24(&transport);
    let probe = &frames[FRAMES_TO_THE_FIRST_COMPARE - SEARCH_ADDRESS_FRAMES..=FRAMES_TO_THE_FIRST_COMPARE];
    let again = &frames[FRAMES_TO_THE_FIRST_COMPARE + 1..=FRAMES_TO_THE_FIRST_COMPARE + probe.len()];
    assert_eq!(again, probe, "the search address goes again before the COMPARE it stages");
}

#[test]
fn a_scan_probes_every_address_and_never_opens_a_session() {
    let (mut controller, transport) = controller();
    let mut seen: Vec<ScannedDevice> = Vec::new();
    let summary = scan_control_devices(&mut controller, &mut |d| seen.push(d.clone()))
        .expect("scan runs on a mock");

    assert_eq!(summary.devices_found, 0);
    assert!(seen.is_empty());

    let frames = frames24(&transport);
    assert_eq!(frames.len(), 64, "one presence probe per short address");
    for (short_address, frame) in frames.iter().enumerate() {
        let expected = Device103Command::QueryNumberOfInstances
            .frame(Device103Address::Short(
                u8::try_from(short_address).expect("0..64"),
            ))
            .as_bytes();
        assert_eq!(*frame, expected, "probe {short_address}");
    }
    assert!(
        !frames
            .iter()
            .any(|f| *f == Special103Command::Initialise.frame(0xFF).as_bytes()),
        "a scan must be safe on a live bus: it opens no INITIALISE session"
    );
}

#[test]
fn a_scan_enumerates_the_instances_a_device_declares() {
    let (mut controller, transport) = controller();
    transport
        .lock()
        .expect("mock lock")
        .set_persistent_response(2);

    let mut seen: Vec<ScannedDevice> = Vec::new();
    scan_control_devices(&mut controller, &mut |d| seen.push(d.clone())).expect("scan");

    assert_eq!(seen.len(), 64, "every address answered, so every one is a device");
    let first = &seen[0];
    assert_eq!(first.short_address, 0);
    assert_eq!(first.instance_count, 2);
    assert_eq!(first.instances, vec![(0, 2), (1, 2)]);
    assert!(
        seen.iter().all(|d| !d.presence_unproven),
        "a readable answer proves presence; flagging one of these would cost \
         a real panel its Home Assistant entity"
    );

    let frames = frames24(&transport);
    assert_eq!(
        frames[0],
        Device103Command::QueryNumberOfInstances
            .frame(Device103Address::Short(0))
            .as_bytes()
    );
    for instance in 0u8..2 {
        assert_eq!(
            frames[1 + usize::from(instance)],
            Instance103Command::QueryInstanceType
                .frame(
                    Device103Address::Short(0),
                    InstanceAddress::Number(instance)
                )
                .as_bytes(),
            "instance {instance} type query"
        );
    }
}

#[test]
fn setting_an_event_scheme_arms_the_dtr_sends_twice_and_reads_back() {
    let (mut controller, transport) = controller();
    transport
        .lock()
        .expect("mock lock")
        .set_persistent_response(EventScheme::DeviceInstance.code());

    set_event_scheme_verified(&mut controller, 3, 0, EventScheme::DeviceInstance)
        .expect("the device confirmed the scheme");

    let frames = frames24(&transport);
    let address = Device103Address::Short(3);
    let instance = InstanceAddress::Number(0);
    let expected = [
        Special103Command::Dtr0.frame(2).as_bytes(),
        Device103Command::QueryContentDtr0.frame(address).as_bytes(),
        Instance103Command::SetEventScheme
            .frame(address, instance)
            .as_bytes(),
        Instance103Command::SetEventScheme
            .frame(address, instance)
            .as_bytes(),
        Instance103Command::QueryEventScheme
            .frame(address, instance)
            .as_bytes(),
    ];
    assert_eq!(frames, expected);
}

#[test]
fn a_scheme_the_device_did_not_take_is_a_failure_not_a_success() {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        guard.enqueue_response(2);
        guard.enqueue_response(0);
    }

    let outcome = set_event_scheme_verified(&mut controller, 3, 0, EventScheme::DeviceInstance);
    assert!(
        outcome.is_err(),
        "a scheme that reverted must not report success: every rule keyed on \
         that panel would stop matching, silently"
    );
}

#[test]
fn identify_sends_the_pair_and_nothing_else() {
    let (mut controller, transport) = controller();
    identify_device(&mut controller, 7).expect("identify");

    let expected = Device103Command::IdentifyDevice
        .frame(Device103Address::Short(7))
        .as_bytes();
    assert_eq!(
        frames24(&transport),
        vec![expected, expected],
        "IDENTIFY DEVICE is send-twice, and the 10 s window belongs to the \
         device — there is nothing to send after it"
    );
}

#[test]
fn a_collided_24_bit_frame_is_sent_again_and_the_sequence_completes() {
    for contended in [TransferOutcome::Collision, TransferOutcome::BusBusy] {
        let (mut controller, transport) = controller();
        let counters = Arc::new(DaliWireCounters::default());
        controller.set_wire_counters(Arc::clone(&counters));
        {
            let guard = transport.lock().expect("mock lock");
            guard.script_frame24_outcome(contended);
            guard.set_persistent_response(EventScheme::DeviceInstance.code());
        }

        set_event_scheme_verified(&mut controller, 3, 0, EventScheme::DeviceInstance)
            .unwrap_or_else(|e| panic!("{contended:?}: the retransmission carries the sequence, got {e:?}"));

        let frames = frames24(&transport);
        assert_eq!(
            frames[0], frames[1],
            "{contended:?}: the frame the wire refused goes out again before anything else"
        );
        assert_eq!(
            frames.len(),
            6,
            "{contended:?}: one retransmission, then the five-frame sequence as written"
        );
        assert_eq!(
            counters.exchange_retries.load(Relaxed),
            1,
            "{contended:?}: the retry is counted, so a retrying bus does not look like a clear one"
        );
    }
}

#[test]
fn a_collided_24_bit_write_is_rearmed_and_reproved_before_it_goes_again() {
    let (mut controller, transport) = controller();
    let scheme = EventScheme::DeviceInstance.code();
    {
        let guard = transport.lock().expect("mock lock");
        guard.script_frame24_outcome(TransferOutcome::NoAnswer);
        guard.script_frame24_outcome(TransferOutcome::Answer(scheme));
        guard.script_frame24_outcome(TransferOutcome::Collision);
        guard.set_persistent_response(scheme);
    }

    set_event_scheme_verified(&mut controller, 3, 0, EventScheme::DeviceInstance)
        .expect("the restarted unit lands the scheme");

    let address = Device103Address::Short(3);
    let instance = InstanceAddress::Number(0);
    let arm = Special103Command::Dtr0.frame(scheme).as_bytes();
    let proof = Device103Command::QueryContentDtr0.frame(address).as_bytes();
    let set = Instance103Command::SetEventScheme.frame(address, instance).as_bytes();
    let query = Instance103Command::QueryEventScheme.frame(address, instance).as_bytes();
    assert_eq!(
        frames24(&transport),
        vec![arm, proof, set, arm, proof, set, set, query],
        "the pair goes again only behind a DTR0 that was armed and proved again"
    );
}

const FILTER: [u8; 3] = [0x0F, 0x80, 0x01];

const GENERIC: u8 = instance_type::GENERIC;

fn filter_queries() -> [Instance103Command; 3] {
    [
        Instance103Command::QueryEventFilter0To7,
        Instance103Command::QueryEventFilter8To15,
        Instance103Command::QueryEventFilter16To23,
    ]
}

fn instance_frame(command: Instance103Command) -> [u8; 3] {
    command
        .frame(Device103Address::Short(3), InstanceAddress::Number(0))
        .as_bytes()
}

fn answer_filter_write(
    transport: &Arc<Mutex<MockDaliTransport>>,
    kind: Option<u8>,
    read_back: [Option<u8>; 3],
) {
    let guard = transport.lock().expect("mock lock");
    guard.script_frame24_answer(
        Device103Command::QueryContentDtr0.frame(Device103Address::Short(3)).as_bytes(),
        FILTER[0],
    );
    if let Some(kind) = kind {
        guard.script_frame24_answer(instance_frame(Instance103Command::QueryInstanceType), kind);
    }
    for (query, answer) in filter_queries().into_iter().zip(read_back) {
        if let Some(answer) = answer {
            guard.script_frame24_answer(instance_frame(query), answer);
        }
    }
}

fn filter_write_frames(read_back: usize) -> Vec<[u8; 3]> {
    let set = instance_frame(Instance103Command::SetEventFilter);
    let mut expected = vec![
        Special103Command::Dtr2.frame(FILTER[2]).as_bytes(),
        Special103Command::Dtr1.frame(FILTER[1]).as_bytes(),
        Special103Command::Dtr0.frame(FILTER[0]).as_bytes(),
        Device103Command::QueryContentDtr0.frame(Device103Address::Short(3)).as_bytes(),
        set,
        set,
        instance_frame(Instance103Command::QueryInstanceType),
    ];
    expected.extend(filter_queries().into_iter().take(read_back).map(instance_frame));
    expected
}

#[test]
fn an_event_filter_reads_back_every_byte_it_set() {
    let (mut controller, transport) = controller();
    answer_filter_write(&transport, Some(GENERIC), FILTER.map(Some));

    let held = set_event_filter_verified(&mut controller, 3, 0, FILTER).expect("every byte read back");

    assert_eq!(held, FILTER);
    assert_eq!(
        frames24(&transport),
        filter_write_frames(3),
        "SET EVENT FILTER takes bits 8-23 from DTR1 and DTR2, so bits 8-23 are read back too"
    );
}

#[test]
fn an_upper_filter_byte_that_did_not_land_refuses_the_write() {
    for corrupted in [1usize, 2] {
        let (mut controller, transport) = controller();
        let mut read_back = FILTER.map(Some);
        read_back[corrupted] = Some(FILTER[corrupted] ^ 0xFF);
        answer_filter_write(&transport, Some(GENERIC), read_back);

        let outcome = set_event_filter_verified(&mut controller, 3, 0, FILTER);

        assert_eq!(
            outcome.err().map(|error| error.message()),
            Some(VERIFY_FAILED_MESSAGE),
            "byte {corrupted} came from another master's DTR: the filter gained or lost events"
        );
    }
}

#[test]
fn a_full_width_filter_byte_that_goes_unanswered_proves_nothing() {
    for silent in [1usize, 2] {
        let (mut controller, transport) = controller();
        let mut read_back = FILTER.map(Some);
        read_back[silent] = None;
        answer_filter_write(&transport, Some(GENERIC), read_back);

        let outcome = set_event_filter_verified(&mut controller, 3, 0, FILTER);

        assert_eq!(
            outcome.err().map(|error| error.message()),
            Some(VERIFY_UNANSWERED_MESSAGE),
            "a generic instance holds all 24 bits, so silence on byte {silent} is no answer"
        );
    }
}

#[test]
fn an_instance_whose_type_goes_unanswered_proves_nothing() {
    let (mut controller, transport) = controller();
    answer_filter_write(&transport, None, FILTER.map(Some));

    let outcome = set_event_filter_verified(&mut controller, 3, 0, FILTER);

    assert_eq!(
        outcome.err().map(|error| error.message()),
        Some(VERIFY_UNANSWERED_MESSAGE),
        "without the type the filter width is unknown"
    );
}

#[test]
fn a_violation_on_an_upper_filter_byte_is_contended() {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        let staged = [
            TransferOutcome::NoAnswer,
            TransferOutcome::NoAnswer,
            TransferOutcome::NoAnswer,
            TransferOutcome::Answer(FILTER[0]),
            TransferOutcome::NoAnswer,
            TransferOutcome::NoAnswer,
            TransferOutcome::Answer(GENERIC),
            TransferOutcome::Answer(FILTER[0]),
            TransferOutcome::CorruptedInWindow,
        ];
        for outcome in staged {
            guard.script_frame24_outcome(outcome);
        }
    }

    let outcome = set_event_filter_verified(&mut controller, 3, 0, FILTER);

    assert_eq!(
        outcome.err().map(|error| error.message()),
        Some(VERIFY_CONTENDED_MESSAGE)
    );
    assert_eq!(frames24(&transport), filter_write_frames(2));
}

// IEC 62386-103 §9.6.4
#[test]
fn a_narrowed_filter_reads_back_only_the_bytes_it_has() {
    let narrowed = [
        (instance_type::PUSH_BUTTON, 1),
        (instance_type::ABSOLUTE_INPUT, 1),
        (instance_type::OCCUPANCY, 1),
        (instance_type::LIGHT_SENSOR, 1),
        (instance_type::COLOUR_SENSOR, 1),
        (instance_type::GENERAL_PURPOSE_SENSOR, 2),
    ];
    for (kind, width) in narrowed {
        let (mut controller, transport) = controller();
        let mut read_back = [None; 3];
        read_back[..width].copy_from_slice(&FILTER.map(Some)[..width]);
        answer_filter_write(&transport, Some(kind), read_back);

        let held = set_event_filter_verified(&mut controller, 3, 0, FILTER)
            .expect("a narrowed filter ignores the registers past its width");

        let mut expected = [0; 3];
        expected[..width].copy_from_slice(&FILTER[..width]);
        assert_eq!(
            held, expected,
            "type {kind}: the bytes the instance does not have are not reported as written"
        );
        assert_eq!(frames24(&transport), filter_write_frames(width));
    }
}

#[test]
fn a_foreign_frame_in_a_24_bit_window_is_terminal_and_not_resent() {
    let (mut controller, transport) = controller();
    transport
        .lock()
        .expect("mock lock")
        .script_frame24_outcome(TransferOutcome::ForeignInWindow);

    let outcome = set_event_scheme_verified(&mut controller, 3, 0, EventScheme::DeviceInstance);

    assert_eq!(
        outcome.err().map(|error| error.message()),
        Some("frame24_foreign_in_window"),
        "a frame the device may have executed is not a no-answer — the half of \
         the 103 frames that discard their response would read it as success"
    );
    assert_eq!(
        frames24(&transport).len(),
        1,
        "and it is not sent again: the device may have executed the copy it heard"
    );
}

#[test]
fn a_24_bit_frame_destroyed_on_every_attempt_names_the_collision() {
    let (mut controller, transport) = controller();
    let attempts = usize::from(RetryPolicy::default().effective_max_attempts());
    {
        let guard = transport.lock().expect("mock lock");
        for _ in 0..attempts {
            guard.script_frame24_outcome(TransferOutcome::Collision);
        }
    }

    let outcome = set_event_scheme_verified(&mut controller, 3, 0, EventScheme::DeviceInstance);

    assert_eq!(
        outcome.err().map(|error| error.message()),
        Some("frame24_collision")
    );
    assert_eq!(
        frames24(&transport).len(),
        attempts,
        "every attempt went out, and not one more"
    );
}

#[test]
fn a_contended_read_costs_the_field_and_the_device_is_still_published() {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        guard.script_frame24_outcome(TransferOutcome::Answer(0));
        guard.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
    }

    let mut seen: Vec<ScannedDevice> = Vec::new();
    let summary = scan_control_devices(&mut controller, &mut |d| seen.push(d.clone()))
        .expect("a contended read must not fail the scan");

    assert_eq!(
        summary.devices_found, 1,
        "the device answered its presence probe and is published: dropping it \
         reads on every surface as a panel taken off the wall"
    );
    assert_eq!(
        summary.addresses_contended, 1,
        "and the contention is counted, so a scan that reported success is not \
         the only record of a walk that came back with holes in it"
    );
    let device = seen.first().expect("the device is published");
    assert_eq!(
        device.declarations.capabilities, None,
        "no byte is invented from a window nobody can be attributed in — the \
         field is simply unset, and the registry's merge is sticky on `None`"
    );
    let frames = frames24(&transport);
    assert!(
        frames.len() >= 64,
        "the walk must still visit every remaining address, not stop at the \
         contended one (saw {} frames)",
        frames.len()
    );
}

fn manual_config_frame(command: Manual333Command, instance_number: u8) -> [u8; 3] {
    command
        .frame(Device103Address::Short(0), InstanceAddress::FeatureNumber(instance_number))
        .as_bytes()
}

type ScriptedAnswers<'a> = &'a [([u8; 3], u8)];

fn scan_push_buttons(
    instances: u8,
    answers: ScriptedAnswers<'_>,
    outcomes: &[TransferOutcome],
) -> (ScannedDevice, Scan103Summary, Vec<[u8; 3]>) {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        let presence = Device103Command::QueryNumberOfInstances.frame(Device103Address::Short(0));
        guard.script_frame24_answer(presence.as_bytes(), instances);
        for number in 0..instances {
            let ty = Instance103Command::QueryInstanceType
                .frame(Device103Address::Short(0), InstanceAddress::Number(number));
            guard.script_frame24_answer(ty.as_bytes(), instance_type::PUSH_BUTTON);
        }
        for (frame, answer) in answers {
            guard.script_frame24_answer(*frame, *answer);
        }
        for outcome in outcomes {
            guard.script_frame24_outcome(*outcome);
        }
    }
    let mut seen: Vec<ScannedDevice> = Vec::new();
    let summary = scan_control_devices(&mut controller, &mut |d| seen.push(d.clone()))
        .expect("scan");
    let device = seen.into_iter().next().expect("device 0 is published");
    (device, summary, frames24(&transport))
}

const fn manual_bytes(part_103: Option<u8>, part_3xx: Option<u8>, feature: Option<u8>) -> ManualConfigBytes {
    ManualConfigBytes { part_103, part_3xx, feature }
}

// IEC 62386-333 §11.12.4, §11.12.5, §11.12.6, Table 6
#[test]
fn the_scan_reads_each_part_an_instance_holds_once_its_103_part_answered() {
    let part_103 = manual_config_frame(Manual333Command::QueryManualConfig103, 0);
    let part_3xx = manual_config_frame(Manual333Command::QueryManualConfig3xx, 0);
    let feature = manual_config_frame(Manual333Command::QueryManualConfigFeature3xx, 0);
    let scan = |answers: ScriptedAnswers<'_>| {
        let (device, _, frames) = scan_push_buttons(1, answers, &[]);
        let asked = frames.contains(&part_3xx) && frames.contains(&feature);
        (device.instance_facts[0].manual_config, asked)
    };
    let cases: &[(ScriptedAnswers<'_>, ManualConfigBytes, bool, &str)] = &[
        (&[(part_103, 0x08)], manual_bytes(Some(8), None, None), true, "the other parts are asked and silent"),
        (&[(part_103, 0x7F)], manual_bytes(Some(0x7F), None, None), true, "the top of Table 6's range"),
        (&[(part_103, 0x00), (part_3xx, 0x04)], manual_bytes(Some(0), Some(4), None), true, "a 3xx variable"),
        (&[(part_103, 0x00), (feature, 0x02)], manual_bytes(Some(0), None, Some(2)), true, "a feature variable"),
        (&[(part_103, 0x80)], manual_bytes(None, None, None), false, "bit 7 of manualConfigInstance103 is reserved"),
        (&[(part_103, 0x00), (part_3xx, 0x80)], manual_bytes(Some(0), Some(0x80), None), true, "a 3xx part owns all 8 bits"),
        (&[(part_103, 0xFF)], manual_bytes(None, None, None), false, "MASK is never a value"),
        (&[(part_103, 0x00), (part_3xx, 0xFF), (feature, 0xFF)], manual_bytes(Some(0), None, None), true, "MASK is never a value"),
    ];
    for (answers, bytes, asked, why) in cases {
        assert_eq!(scan(answers), (*bytes, *asked), "{why}");
    }
}

// IEC 62386-333 §11.12.4, §11.12.6, Table 5
#[test]
fn the_device_level_bytes_are_read_with_device_feature_addressing() {
    let device_frame = |command: Manual333Command| {
        command.frame(Device103Address::Short(0), InstanceAddress::FeatureDevice).as_bytes()
    };
    let part_103 = device_frame(Manual333Command::QueryManualConfig103);
    let part_3xx = device_frame(Manual333Command::QueryManualConfig3xx);
    let feature = device_frame(Manual333Command::QueryManualConfigFeature3xx);
    let scan = |answers: ScriptedAnswers<'_>| {
        let (device, _, frames) = scan_push_buttons(1, answers, &[]);
        assert!(!frames.contains(&part_3xx), "a device holds no 3xx part");
        (device.declarations.manual_config, frames.contains(&feature))
    };
    assert_eq!(scan(&[(part_103, 0x1F), (feature, 0x01)]), (manual_bytes(Some(0x1F), None, Some(1)), true));
    assert_eq!(scan(&[(part_103, 0x20)]), (manual_bytes(None, None, None), false), "five bits are defined");
    assert_eq!(scan(&[]), (manual_bytes(None, None, None), false), "a silent device is not asked further");
}

#[test]
fn each_instance_is_asked_about_its_own_variables() {
    let frame = manual_config_frame;
    let answers = [
        (frame(Manual333Command::QueryManualConfig103, 0), 0x08),
        (frame(Manual333Command::QueryManualConfig103, 1), 0x00),
        (frame(Manual333Command::QueryManualConfig3xx, 1), 0x00),
    ];
    let (device, _, _) = scan_push_buttons(2, &answers, &[]);
    let states: Vec<ManualConfigBytes> =
        device.instance_facts.iter().map(|facts| facts.manual_config).collect();
    assert_eq!(
        states,
        [manual_bytes(Some(8), None, None), manual_bytes(Some(0), Some(0), None)],
        "instance feature addressing names the instance the answer belongs to"
    );
}

#[test]
fn a_device_silent_to_part_333_is_unknown_and_never_asked_about_3xx() {
    let (device, summary, frames) = scan_push_buttons(1, &[], &[]);
    assert_eq!(device.instance_facts[0].manual_config, manual_bytes(None, None, None));
    assert!(frames.contains(&manual_config_frame(Manual333Command::QueryManualConfig103, 0)));
    assert!(
        !frames.contains(&manual_config_frame(Manual333Command::QueryManualConfig3xx, 0)),
        "3xx is asked only of an instance that answered 103 with 0"
    );
    assert_eq!(summary.addresses_contended, 0);
}

#[test]
fn a_contended_103_answer_leaves_the_state_unknown_and_is_counted() {
    let outcomes = [
        TransferOutcome::Answer(1),
        TransferOutcome::Answer(instance_type::PUSH_BUTTON),
        TransferOutcome::NoAnswer,
        TransferOutcome::CorruptedInWindow,
    ];
    let (device, summary, frames) = scan_push_buttons(1, &[], &outcomes);
    assert_eq!(
        frames[3],
        manual_config_frame(Manual333Command::QueryManualConfig103, 0),
        "the fourth frame is the 103 query the violation lands on"
    );
    assert_eq!(device.instance_facts[0].manual_config, manual_bytes(None, None, None));
    assert!(
        !frames.contains(&manual_config_frame(Manual333Command::QueryManualConfig3xx, 0)),
        "a window nobody can be attributed in is not an answer of 0"
    );
    assert_eq!(summary.addresses_contended, 1);
}

#[test]
fn a_contended_3xx_answer_leaves_the_state_unknown_and_is_counted() {
    let outcomes = [
        TransferOutcome::Answer(1),
        TransferOutcome::Answer(instance_type::PUSH_BUTTON),
        TransferOutcome::NoAnswer,
        TransferOutcome::Answer(0),
        TransferOutcome::CorruptedInWindow,
    ];
    let (device, summary, frames) = scan_push_buttons(1, &[], &outcomes);
    assert_eq!(
        frames[4],
        manual_config_frame(Manual333Command::QueryManualConfig3xx, 0),
        "the fifth frame is the 3xx query the violation lands on"
    );
    assert_eq!(
        device.instance_facts[0].manual_config, manual_bytes(Some(0), None, None),
        "a 103 answer of 0 says nothing about a 3xx variable nobody could read"
    );
    assert_eq!(summary.addresses_contended, 1);
}

#[test]
fn a_collided_arbitration_probe_is_not_sent_again() {
    let (mut controller, transport) = controller();
    transport
        .lock()
        .expect("mock lock")
        .script_frame24_outcome(TransferOutcome::Collision);

    let outcome = probe_application_controller(&mut controller, ProbeAudience::Segment);

    assert_eq!(
        outcome.err().map(|error| error.message()),
        Some("frame24_collision"),
        "a destroyed probe is reported, so the worker records no verdict"
    );
    assert_eq!(
        frames24(&transport).len(),
        1,
        "and the next probe is one interval away, not one break away"
    );
}

use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::ses::{DaliPriority, TransactionPriority};

fn priorities24(transport: &Arc<Mutex<MockDaliTransport>>) -> Vec<DaliPriority> {
    let lead = 3 * 104;
    transport
        .lock()
        .expect("mock lock")
        .sent_frame24_settle_us()
        .iter()
        .map(|requested| requested + lead)
        .map(|us| {
            [
                DaliPriority::Transaction,
                DaliPriority::UserAction,
                DaliPriority::Configuration,
                DaliPriority::Automatic,
                DaliPriority::PeriodicQuery,
            ]
            .into_iter()
            .find(|p| p.contains_settle_us(us))
            .unwrap_or_else(|| panic!("{us} µs on the wire falls in no Table 22 band"))
        })
        .collect()
}

#[test]
fn the_arbitration_probe_leaves_at_priority_five() {
    let (mut controller, transport) = controller();

    controller
        .with_wire_class(Some(TransactionPriority::PeriodicQuery), |c| {
            probe_application_controller(c, ProbeAudience::GroupThenSegment(31))
        })
        .expect("a silent mock is an unowned bus, not a fault");

    assert_eq!(priorities24(&transport), vec![DaliPriority::PeriodicQuery; 2], "each question is its own");
}

#[test]
fn a_dtr_armed_103_write_continues_at_priority_one_after_its_proof() {
    let (mut controller, transport) = controller();
    transport
        .lock()
        .expect("mock lock")
        .set_persistent_response(EventScheme::DeviceInstance.code());

    controller
        .with_wire_class(Some(TransactionPriority::Configuration), |c| {
            set_event_scheme_verified(c, 3, 0, EventScheme::DeviceInstance)
        })
        .expect("the device confirmed the scheme");

    assert_eq!(
        priorities24(&transport),
        vec![
            DaliPriority::Configuration,
            DaliPriority::Transaction,
            DaliPriority::Transaction,
            DaliPriority::Transaction,
            DaliPriority::Configuration,
        ],
        "DTR0 at the class, proof + pair at priority 1, read-back a first frame"
    );
}

#[test]
fn a_broadcast_read_back_is_contended_the_moment_a_second_panel_answers() {
    let mut sim = SimDaliTransport::demo_bus();
    let fleet = sim.input_fleet_mut();
    let staged = 0x5A;
    fleet.exchange24(Special103Command::Dtr0.frame(staged).as_bytes(), false);

    let broadcast = fleet.exchange24(
        Device103Command::QueryContentDtr0
            .frame(Device103Address::Broadcast)
            .as_bytes(),
        true,
    );
    assert_eq!(
        broadcast,
        TransferOutcome::CorruptedInWindow,
        "two devices answering one backward window is a violating frame \
         (§8.2.5) — an answer with no readable content, and it stays one when \
         both of them hold the same byte"
    );

    for short in [0u8, 1] {
        let addressed = fleet.exchange24(
            Device103Command::QueryContentDtr0
                .frame(Device103Address::Short(short))
                .as_bytes(),
            true,
        );
        assert_eq!(
            addressed,
            TransferOutcome::Answer(staged),
            "one answerer, one readable byte — panel {short}"
        );
    }
}

#[test]
fn an_instance_write_lands_on_a_segment_with_two_panels() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));

    for short in [0u8, 1] {
        set_event_scheme_verified(&mut controller, short, 0, EventScheme::Device).unwrap_or_else(
            |e| {
                panic!(
                    "panel {short}: the instance write did not complete on a two-panel \
                     segment ({e:?}) — `stage_dtr0`'s proof must be ADDRESSED"
                )
            },
        );
    }
}

#[test]
fn a_transient_violation_is_asked_again_and_does_not_manufacture_a_device() {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        guard.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
        guard.script_frame24_outcome(TransferOutcome::NoAnswer);
    }

    let mut seen: Vec<ScannedDevice> = Vec::new();
    let summary = scan_control_devices(&mut controller, &mut |d| seen.push(d.clone()))
        .expect("scan");

    assert_eq!(
        summary.devices_found, 0,
        "a transient violation must not publish a device: it did, and the \
         phantoms reached the registry with `ha_expose: true`"
    );
    assert!(seen.is_empty(), "nothing may be published for an empty address");
    assert_eq!(
        summary.addresses_reprobed, 1,
        "and the re-probe must be COUNTED — a run that leaves this at zero has \
         not exercised the mechanism, whatever else it proves"
    );
}

#[test]
fn a_violation_that_repeats_is_still_a_device() {
    let (mut controller, transport) = controller();
    {
        let guard = transport.lock().expect("mock lock");
        guard.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
        guard.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
    }

    let mut seen: Vec<ScannedDevice> = Vec::new();
    let summary = scan_control_devices(&mut controller, &mut |d| seen.push(d.clone()))
        .expect("scan");

    assert_eq!(
        summary.devices_found, 1,
        "a violation that repeats is something that is really there, and \
         dropping it would declare a duplicated address empty"
    );
    assert_eq!(summary.addresses_reprobed, 1, "asked twice, once");
    let device = seen.first().expect("published");
    assert_eq!(
        device.instance_count, 0,
        "the count it could not state stays unstated rather than invented"
    );
    assert!(
        device.presence_unproven,
        "nothing readable ever came back, and the registry needs that fact to \
         withhold the Home Assistant entity — publishing the address while \
         silently calling its presence proven announces a phantom device"
    );
}

const DEMO_SWITCH_SHORT: u8 = 1;
const STATUS_APPLICATION_ACTIVE: u8 = 1 << 3;

#[test]
fn the_application_controller_switch_is_proved_by_the_unit_that_holds_it() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));

    require_application_controller(&mut controller, DEMO_SWITCH_SHORT).expect("declared");
    for enabled in [true, false, true] {
        let proof = set_application_controller_verified(&mut controller, DEMO_SWITCH_SHORT, enabled);
        assert_eq!(proof.outcome, Ok(()), "enabled = {enabled}");
        let status = proof.seen.expect("a proved write carries the status it read");
        assert_eq!(status & STATUS_APPLICATION_ACTIVE != 0, enabled);
    }
}

#[test]
fn a_unit_without_a_controller_is_refused_and_one_that_ignores_the_pair_fails_the_proof() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));

    let refused = require_application_controller(&mut controller, 0).expect_err("no controller");
    assert_eq!(refused.message(), "no_application_controller");
    let proof = set_application_controller_verified(&mut controller, 0, true);
    assert_eq!(proof.outcome.expect_err("ignored").message(), VERIFY_FAILED_MESSAGE);
    assert_eq!(proof.seen, Some(0), "the status the unit answered is still reported");
}

fn switch_frame(command: Device103Command) -> [u8; 3] {
    command.frame(Device103Address::Short(DEMO_SWITCH_SHORT)).as_bytes()
}

#[test]
fn an_answer_outside_the_declared_bits_proves_nothing() {
    for reserved in [0xFF_u8, 0x04, 0x07] {
        let (mut controller, transport) = controller();
        let capabilities = switch_frame(Device103Command::QueryDeviceCapabilities);
        transport.lock().unwrap().script_frame24_answer(capabilities, reserved);
        let garbled = require_application_controller(&mut controller, DEMO_SWITCH_SHORT)
            .expect_err("a reserved capability bit");
        assert_eq!(garbled.message(), VERIFY_FAILED_MESSAGE, "capabilities {reserved:#04X}");
    }
    for reserved in [0xFF_u8, 0x80, 0x88] {
        let (mut controller, transport) = controller();
        let status = switch_frame(Device103Command::QueryDeviceStatus);
        transport.lock().unwrap().script_frame24_answer(status, reserved);
        let proof = set_application_controller_verified(&mut controller, DEMO_SWITCH_SHORT, true);
        assert_eq!(proof.outcome.expect_err("a reserved status bit").message(), VERIFY_FAILED_MESSAGE);
        assert_eq!(proof.seen, None, "status {reserved:#04X} is not a status");
    }
}

#[test]
fn every_defined_status_bit_beside_the_proved_one_is_accepted() {
    let (mut controller, transport) = controller();
    let status = switch_frame(Device103Command::QueryDeviceStatus);
    transport.lock().unwrap().script_frame24_answer(status, 0x7F);
    let proof = set_application_controller_verified(&mut controller, DEMO_SWITCH_SHORT, true);
    assert_eq!(proof.outcome, Ok(()));
    assert_eq!(proof.seen, Some(0x7F));
}

#[test]
fn silence_before_the_pair_and_after_it_are_different_failures() {
    let (mut controller, transport) = controller();
    let silent = require_application_controller(&mut controller, DEMO_SWITCH_SHORT).expect_err("silent");
    assert_eq!(silent.message(), "capabilities_unanswered");
    assert_eq!(frames24(&transport).len(), 1, "nothing follows an unanswered declaration");

    let proof = set_application_controller_verified(&mut controller, DEMO_SWITCH_SHORT, false);
    assert_eq!(proof.outcome.expect_err("silent").message(), VERIFY_UNANSWERED_MESSAGE);
    assert!(proof.pair_left && proof.seen.is_none());
}
