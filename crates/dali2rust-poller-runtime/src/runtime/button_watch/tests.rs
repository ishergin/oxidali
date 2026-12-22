use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use dali2rust_bus::{BusConfig, BusHost, BusId, BusSubscriberRx, CorrelationIdAllocator};
use dali2rust_contracts::msg::{BusCommandPayload, BusEventPayload, ButtonIdentity, ButtonReadout};
use dali2rust_domain::registry::{
    DaliSettingsReadPort, DaliSettingsView, PollTargetReadPort, PollTargetSelection, PollerSettingsReadPort,
    PollerSettingsView,
};
use dali2rust_platform::dali::WireActivity;
use dali2rust_platform::firmware::MaintenanceHold;
use dali2rust_test_support::{ActiveRole, RunningOperation, WatchedButtons};

use super::*;
use crate::runtime::poller_worker::PollerCounters;
use crate::runtime::power_cycle::PollerConfig;

const PACING: ButtonPacing = ButtonPacing { period: BUTTON_PERIOD, retry: BUTTON_RETRY, settings_period: BUTTON_SETTINGS_PERIOD };
const FIVE: ButtonKey = (0, 5);
const NINE: ButtonKey = (0, 9);
const RECHECK: Duration = Duration::from_millis(400);
const WAIT: Duration = Duration::from_secs(3);
const A_BUTTON: ButtonReadout = ButtonReadout {
    identity: ButtonIdentity { gtin: None, firmware: None, serial: [0xDB, 0x4B, 0, 0, 0, 0, 0, 9], hardware: None },
    port_mode: None,
    generation: 1,
};
const ARMED: ButtonAnswer = ButtonAnswer::Status(0x08);

fn view(shorts: &[u8], controllers_group: Option<u8>) -> ButtonWatchView {
    let short_addresses = shorts.iter().fold(0, |mask, short| mask | 1 << short);
    let known = ButtonWatchView { short_addresses, controllers_group, ..ButtonWatchView::default() };
    ButtonWatchView { adapter_enabled: true, watched: true, ..known }
}

fn unwatched(shorts: &[u8], controllers_group: Option<u8>) -> ButtonWatchView {
    ButtonWatchView { watched: false, ..view(shorts, controllers_group) }
}

fn read(key: ButtonKey, answer: ButtonAnswer) -> Dali103ButtonStatusReadEvent {
    Dali103ButtonStatusReadEvent { registry_adapter_id: key.0, short_address: key.1, answer, controllers_group: None }
}

struct Asking {
    watch: ButtonWatch,
    now: Instant,
    next_id: u64,
}

impl Asking {
    fn of(shorts: &[u8], controllers_group: Option<u8>) -> Self {
        Self::seeing(&view(shorts, controllers_group))
    }

    fn seeing(view: &ButtonWatchView) -> Self {
        let mut asking = Self { watch: ButtonWatch::default(), now: Instant::now(), next_id: 1 };
        asking.see(view);
        asking
    }

    fn see(&mut self, view: &ButtonWatchView) {
        self.watch.observe(0, view, None, self.clock());
    }

    fn clock(&self) -> (Instant, Instant) {
        (self.now, self.now + BUTTON_SETTINGS_PERIOD)
    }

    fn next_question(&mut self) -> (Question, Duration) {
        let (_, _, at) = self.watch.next_turn().expect("a turn ahead");
        let waited = at.saturating_duration_since(self.now);
        self.now += waited;
        (self.ask().expect("due").question, waited)
    }

    fn settings_told(&mut self) {
        let asked = self.watch.asked.expect("a question on the wire");
        self.watch.settings_read(asked.correlation_id, PACING, self.now);
    }

    fn until_settings(&mut self) -> Duration {
        let mut waited = Duration::ZERO;
        loop {
            let (question, wait) = self.next_question();
            waited += wait;
            if question == Question::Settings {
                return waited;
            }
            self.hear(ARMED);
        }
    }

    fn ask(&mut self) -> Option<Asked> {
        let (key, question) = self.watch.due(self.now)?;
        let searched = question == Question::Status && self.watch.searches_group(key.0, self.now);
        self.next_id += 1;
        self.watch.asked = Some(Asked { correlation_id: self.next_id, at: self.now, key, question, searched, deadline: self.now + QUESTION_GUARD });
        self.watch.asked
    }

    fn hear(&mut self, answer: ButtonAnswer) {
        let asked = self.watch.asked.expect("a question on the wire");
        self.watch.heard(asked.correlation_id, &read(asked.key, answer), PACING, self.now);
    }

    fn lose(&mut self) {
        let asked = self.watch.asked.take().expect("a question on the wire");
        self.watch.lost(asked, PACING, self.now);
    }

    fn asked_again_after(&self) -> Duration {
        let (_, _, at) = self.watch.next_turn().expect("a turn ahead");
        at.saturating_duration_since(self.now)
    }
}

#[test]
fn a_new_button_is_asked_at_once_and_then_once_a_period() {
    let mut asking = Asking::of(&[5], Some(31));
    assert_eq!(asking.ask().map(|asked| asked.key), Some(FIVE));
    assert!(asking.watch.due(asking.now).is_none(), "one question at a time");
    asking.hear(ARMED);
    assert_eq!(asking.asked_again_after(), BUTTON_PERIOD);
    assert!(asking.ask().is_none());
    asking.now += BUTTON_PERIOD;
    assert_eq!(asking.ask().map(|asked| asked.key), Some(FIVE));
}

#[test]
fn a_silent_button_is_asked_three_times_a_second_apart_and_then_as_the_others() {
    let mut asking = Asking::of(&[5], Some(31));
    let mut waits = Vec::new();
    for _ in 0..5 {
        asking.ask().expect("due");
        asking.hear(ButtonAnswer::Silence);
        waits.push(asking.asked_again_after());
        asking.now += asking.asked_again_after();
    }
    assert_eq!(waits, [BUTTON_RETRY, BUTTON_RETRY, BUTTON_PERIOD, BUTTON_PERIOD, BUTTON_PERIOD]);
    asking.ask().expect("due");
    asking.hear(ButtonAnswer::Garbled);
    assert_eq!(asking.asked_again_after(), BUTTON_PERIOD);
    asking.now += BUTTON_PERIOD;
    asking.ask().expect("due");
    asking.hear(ButtonAnswer::Silence);
    assert_eq!(asking.asked_again_after(), BUTTON_RETRY, "an answer starts the count anew");
}

#[test]
fn a_question_the_wire_lost_is_no_silence_and_is_not_repeated_forever() {
    let mut asking = Asking::of(&[5], Some(31));
    let mut waits = Vec::new();
    for _ in 0..4 {
        asking.ask().expect("due");
        asking.lose();
        waits.push(asking.asked_again_after());
        asking.now += asking.asked_again_after();
    }
    assert_eq!(waits, [BUTTON_RETRY, BUTTON_RETRY, BUTTON_PERIOD, BUTTON_RETRY]);
    for wait in [BUTTON_RETRY, BUTTON_RETRY, BUTTON_PERIOD] {
        asking.ask().expect("due");
        asking.hear(ButtonAnswer::Silence);
        assert_eq!(asking.asked_again_after(), wait, "three silences are still owed");
        asking.now += wait;
    }
}

#[test]
fn a_question_nobody_ended_is_given_up_after_the_guard() {
    let mut asking = Asking::of(&[5], Some(31));
    asking.ask().expect("due");
    assert!(asking.watch.expired(asking.now + QUESTION_GUARD - Duration::from_millis(1)).is_none());
    assert_eq!(asking.watch.expired(asking.now + QUESTION_GUARD).map(|asked| asked.key), Some(FIVE));
    assert!(asking.watch.asked.is_none());
}

#[test]
fn a_late_answer_to_another_question_moves_nothing() {
    let mut asking = Asking::of(&[5], Some(31));
    let asked = asking.ask().expect("due");
    asking.watch.heard(asked.correlation_id + 1, &read(FIVE, ARMED), PACING, asking.now);
    assert!(asking.watch.asked.is_some());
}

#[test]
fn a_pause_asks_nobody_and_its_end_asks_each_button_once() {
    let mut asking = Asking::of(&[5, 9], Some(31));
    for _ in 0..2 {
        asking.ask().expect("due");
        asking.hear(ARMED);
    }
    asking.now += BUTTON_PERIOD;
    asking.watch.observe(0, &view(&[5, 9], Some(31)), Some(ButtonPause::QuiescentMode), asking.clock());
    assert!(asking.watch.due(asking.now).is_none());
    assert!(asking.watch.next_at(asking.now, asking.now, RECHECK).is_none(), "a pause wakes nobody");
    asking.now += Duration::from_secs(2);
    asking.watch.observe(0, &view(&[5, 9], Some(31)), None, asking.clock());
    let mut asked = Vec::new();
    while let Some(question) = asking.ask() {
        asked.push(question.key);
        asking.hear(ARMED);
    }
    assert_eq!(asked, [FIVE, NINE]);
}

#[test]
fn a_button_known_to_be_gone_is_asked_once_when_a_pause_ends() {
    let mut asking = Asking::of(&[5], Some(31));
    for wait in [BUTTON_RETRY, BUTTON_RETRY, Duration::ZERO] {
        asking.ask().expect("due");
        asking.hear(ButtonAnswer::Silence);
        asking.now += wait;
    }
    asking.watch.observe(0, &view(&[5], Some(31)), Some(ButtonPause::BusJob), asking.clock());
    asking.watch.observe(0, &view(&[5], Some(31)), None, asking.clock());
    asking.ask().expect("due at once");
    asking.hear(ButtonAnswer::Silence);
    assert_eq!(asking.asked_again_after(), BUTTON_PERIOD);
}

fn scanned(button: Option<ButtonReadout>) -> Dali103ButtonReadEvent {
    Dali103ButtonReadEvent { registry_adapter_id: 0, short_address: 5, button }
}

#[test]
fn a_button_a_scan_read_is_asked_at_once_as_a_new_one() {
    let mut asking = Asking::of(&[5], Some(31));
    for wait in [BUTTON_RETRY, BUTTON_RETRY, Duration::ZERO] {
        asking.ask().expect("due");
        asking.hear(ButtonAnswer::Silence);
        asking.now += wait;
    }
    asking.watch.found_by_a_scan(&scanned(None), PACING, asking.now);
    assert!(asking.ask().is_none(), "proved to be no button");
    asking.watch.found_by_a_scan(&scanned(Some(A_BUTTON)), PACING, asking.now);
    asking.ask().expect("due at once");
    asking.hear(ButtonAnswer::Silence);
    assert_eq!(asking.asked_again_after(), BUTTON_RETRY, "it may be another button, so its silences are its own");
}

#[test]
fn the_group_is_searched_until_a_button_answers_and_then_the_search_rests() {
    let mut asking = Asking::of(&[5], None);
    assert!(asking.ask().expect("due").searched);
    asking.hear(ButtonAnswer::Silence);
    asking.now += BUTTON_RETRY;
    assert!(asking.ask().expect("due").searched, "a silent button proved nothing");
    asking.hear(ARMED);
    asking.now += BUTTON_PERIOD;
    assert!(!asking.ask().expect("due").searched, "every group was taken a minute ago");
    asking.hear(ARMED);
    asking.now += GROUP_SEARCH_REST;
    assert!(asking.ask().expect("due").searched);
}

#[test]
fn a_found_group_the_registry_never_took_is_searched_for_again_soon() {
    let mut asking = Asking::of(&[5, 9], None);
    let asked = asking.ask().expect("due");
    let found = Dali103ButtonStatusReadEvent { controllers_group: Some(31), ..read(asked.key, ARMED) };
    asking.watch.heard(asked.correlation_id, &found, PACING, asking.now);
    assert!(!asking.ask().expect("the other button").searched, "the registry has it in a moment");
    asking.hear(ARMED);
    asking.now += BUTTON_PERIOD;
    assert!(asking.ask().expect("due").searched);
}

#[test]
fn a_known_group_is_never_searched_for_and_a_pause_s_end_ends_the_rest() {
    assert!(!Asking::of(&[5], Some(31)).ask().expect("due").searched);
    let mut asking = Asking::of(&[5], None);
    asking.ask().expect("due");
    asking.hear(ARMED);
    asking.watch.observe(0, &view(&[5], None), Some(ButtonPause::Standby), asking.clock());
    asking.watch.observe(0, &view(&[5], None), None, asking.clock());
    assert!(asking.ask().expect("due").searched);
}

#[test]
fn with_the_watch_off_a_button_is_asked_only_until_the_group_is_found() {
    let mut asking = Asking::seeing(&unwatched(&[5, 9], None));
    let asked = asking.ask().expect("no group yet");
    assert!(asked.searched);
    let found = Dali103ButtonStatusReadEvent { controllers_group: Some(31), ..read(asked.key, ARMED) };
    asking.watch.heard(asked.correlation_id, &found, PACING, asking.now);
    assert!(asking.ask().is_none(), "the registry has the group in a moment");
    asking.see(&unwatched(&[5, 9], Some(31)));
    asking.watch.found_by_a_scan(&scanned(Some(A_BUTTON)), PACING, asking.now);
    asking.now += GROUP_SEARCH_REST;
    assert!(asking.watch.next_turn().is_none());
}

#[test]
fn with_the_watch_off_a_search_that_got_its_answer_rests_and_a_lost_one_does_not() {
    let mut asking = Asking::seeing(&unwatched(&[5], None));
    asking.ask().expect("no group yet");
    asking.lose();
    assert_eq!(asking.asked_again_after(), BUTTON_RETRY, "a lost question said nothing");
    asking.now += BUTTON_RETRY;
    asking.ask().expect("due");
    asking.hear(ARMED);
    assert_eq!(asking.asked_again_after(), GROUP_SEARCH_REST, "every group is taken");
    asking.now += GROUP_SEARCH_REST;
    for wait in [BUTTON_RETRY, BUTTON_RETRY, GROUP_SEARCH_REST] {
        assert!(asking.ask().expect("due").searched);
        asking.hear(ButtonAnswer::Silence);
        assert_eq!(asking.asked_again_after(), wait, "a button that is gone is not asked every minute");
        asking.now += wait;
    }
}

#[test]
fn switching_the_watch_on_asks_each_button_once_at_once() {
    let mut asking = Asking::seeing(&unwatched(&[5, 9], Some(31)));
    assert!(asking.ask().is_none());
    asking.now += BUTTON_PERIOD;
    asking.see(&view(&[5, 9], Some(31)));
    for _ in 0..2 {
        asking.ask().expect("due at once");
        asking.hear(ARMED);
    }
    asking.see(&view(&[5, 9], Some(31)));
    assert!(asking.ask().is_none(), "the switch did not move");
    asking.see(&unwatched(&[5, 9], Some(31)));
    asking.now += BUTTON_PERIOD;
    assert!(asking.ask().is_none());
}

#[test]
fn switching_the_watch_on_ends_the_rest_it_took_while_off() {
    let mut asking = Asking::seeing(&unwatched(&[5], None));
    asking.ask().expect("no group yet");
    asking.hear(ARMED);
    asking.see(&view(&[5], None));
    asking.ask().expect("due at once");
}

#[test]
fn a_button_heard_after_it_was_given_up_is_given_three_quick_questions_again() {
    let mut asking = Asking::of(&[5], Some(31));
    let silent = |asking: &mut Asking, given_up| {
        asking.ask().expect("due");
        asking.hear(ButtonAnswer::Silence);
        asking.see(&ButtonWatchView { given_up, ..view(&[5], Some(31)) });
        let wait = asking.asked_again_after();
        asking.now += wait;
        wait
    };
    let gone = 1 << 5;
    assert_eq!([0, 0, 0].map(|not_yet| silent(&mut asking, not_yet)), [BUTTON_RETRY, BUTTON_RETRY, BUTTON_PERIOD]);
    assert_eq!([gone, gone].map(|gone| silent(&mut asking, gone)), [BUTTON_PERIOD; 2]);
    asking.see(&view(&[5], Some(31)));
    assert_eq!([0, 0, gone].map(|gone| silent(&mut asking, gone)), [BUTTON_RETRY, BUTTON_RETRY, BUTTON_PERIOD]);
}

#[test]
fn a_blocked_question_is_rechecked_later_and_a_distant_one_at_its_time() {
    let mut asking = Asking::of(&[5], Some(31));
    assert_eq!(asking.watch.next_at(asking.now, asking.now, RECHECK), Some(asking.now + RECHECK));
    let rested = asking.now + Duration::from_secs(9);
    assert_eq!(asking.watch.next_at(asking.now, rested, RECHECK), Some(rested), "the background rests first");
    asking.ask().expect("due");
    assert_eq!(asking.watch.next_at(asking.now, asking.now, RECHECK), None, "the answer wakes the poller");
    asking.hear(ARMED);
    assert_eq!(asking.watch.next_at(asking.now, asking.now, RECHECK), Some(asking.now + BUTTON_PERIOD));
}

#[test]
fn a_button_the_registry_dropped_is_not_asked() {
    let mut asking = Asking::of(&[5, 9], Some(31));
    asking.watch.observe(0, &view(&[9], Some(31)), None, asking.clock());
    assert_eq!(asking.ask().map(|asked| asked.key), Some(NINE));
}

#[derive(Default)]
struct Role {
    passive: AtomicBool,
    quiescent: AtomicBool,
}

impl DaliSettingsReadPort for Role {
    fn dali_settings_view(&self) -> DaliSettingsView {
        let application_active = !self.passive.load(Ordering::Relaxed);
        DaliSettingsView { application_active, ..ActiveRole.dali_settings_view() }
    }

    fn quiescent_remaining_ms(&self) -> Option<u32> {
        self.quiescent.load(Ordering::Relaxed).then_some(1)
    }
}

struct NoLamps;

impl PollTargetReadPort for NoLamps {
    fn list_poll_targets(&self, _adapter_id: u8) -> PollTargetSelection {
        PollTargetSelection { targets: Vec::new(), excluded_unbound: 0, adapter_enabled: true }
    }
}

impl PollerSettingsReadPort for NoLamps {
    fn poller_settings_view(&self) -> PollerSettingsView {
        PollerSettingsView::default()
    }
}

struct Segmented {
    watch: ButtonWatch,
    deps: PollerWiring,
    buttons: Arc<WatchedButtons>,
    role: Arc<Role>,
    job: Arc<RunningOperation>,
    commands: BusSubscriberRx,
    events: BusSubscriberRx,
    _host: BusHost,
}

impl Segmented {
    fn with(buttons: WatchedButtons) -> Self {
        let (host, publisher, (commands, events)) = BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_commands(8, &["Dali103ButtonStatusReadCommand"]),
                reg.subscribe_events(8, POLLER_REQUIRED_EVENTS),
            )
        });
        let (buttons, role, job) = (Arc::new(buttons), Arc::new(Role::default()), Arc::new(RunningOperation::default()));
        let deps = PollerWiring {
            publisher,
            read_port: Arc::new(NoLamps),
            buttons: Arc::clone(&buttons) as _,
            operations: Arc::clone(&job) as _,
            correlation: Arc::new(CorrelationIdAllocator::new()),
            bus_id: BusId::default(),
            adapter_count: 2,
            counters: Arc::new(PollerCounters::default()),
            role: Arc::clone(&role) as _,
            interactive: Arc::new(WireActivity::new()),
            hold: Arc::new(MaintenanceHold::new()),
            config: PollerConfig::default(),
        };
        Self { watch: ButtonWatch::default(), deps, buttons, role, job, commands, events, _host: host }
    }

    fn turn(&mut self) {
        observe_buttons(&mut self.watch, &self.deps);
        ask_a_button(&mut self.watch, &self.deps);
    }

    fn told_and_known(&self) -> Option<ButtonPause> {
        let cause = self.told();
        self.buttons.change(|view| view.paused_by = cause);
        cause
    }

    fn told(&self) -> Option<ButtonPause> {
        let Ok(BusFrame::Event(event)) = self.events.recv_timeout(WAIT) else {
            panic!("the pause is a fact somebody waits for");
        };
        let BusEventPayload::ButtonWatchChangedEvent(changed) = &event.payload else {
            panic!("another event");
        };
        assert_eq!(changed.registry_adapter_id, 0);
        changed.paused_by
    }

    fn asked(&self) -> Dali103ButtonStatusReadCommand {
        let Ok(BusFrame::Command(command)) = self.commands.recv_timeout(WAIT) else {
            panic!("a question is on the bus");
        };
        let BusCommandPayload::Dali103ButtonStatusReadCommand(read) = &command.payload else {
            panic!("another command");
        };
        read.clone()
    }

    fn cause(&self) -> Option<ButtonPause> {
        pause_of(&self.deps, 0, self.deps.buttons.button_watch(0).adapter_enabled)
    }
}

#[test]
fn a_button_is_asked_through_the_bus_with_the_search_its_segment_needs() {
    let mut segment = Segmented::with(WatchedButtons::at(&[5], None));
    segment.turn();
    let asked = segment.asked();
    assert_eq!((asked.registry_adapter_id, asked.short_address, asked.find_controllers_group), (0, 5, true));
    assert!(segment.events.try_recv().is_err(), "a segment that was never paused has nothing to tell");
}

#[test]
fn each_cause_pauses_the_queries_and_the_first_of_several_is_named() {
    let segment = Segmented::with(WatchedButtons::at(&[5], Some(31)));
    assert_eq!(segment.cause(), None);
    for job in BUS_JOBS {
        segment.job.set(Some(job));
        assert_eq!(segment.cause(), Some(ButtonPause::BusJob), "{job:?}");
    }
    segment.role.quiescent.store(true, Ordering::Relaxed);
    assert_eq!(segment.cause(), Some(ButtonPause::QuiescentMode));
    segment.buttons.change(|view| view.adapter_enabled = false);
    assert_eq!(segment.cause(), Some(ButtonPause::AdapterDisabled));
    segment.role.passive.store(true, Ordering::Relaxed);
    assert_eq!(segment.cause(), Some(ButtonPause::Standby));
}

#[test]
fn a_firmware_update_is_a_job_on_the_bus_and_a_lamp_s_identification_is_not() {
    let segment = Segmented::with(WatchedButtons::at(&[5], Some(31)));
    segment.job.set(Some(OperationType::CommissioningIdentify));
    assert_eq!(segment.cause(), None);
    segment.deps.hold.engage();
    assert_eq!(segment.cause(), Some(ButtonPause::BusJob));
}

#[test]
fn a_pause_is_told_once_when_it_begins_and_once_when_it_ends() {
    let mut segment = Segmented::with(WatchedButtons::at(&[5], Some(31)));
    segment.role.passive.store(true, Ordering::Relaxed);
    segment.turn();
    segment.turn();
    assert_eq!(segment.told_and_known(), Some(ButtonPause::Standby));
    assert!(segment.watch.asked.is_none());
    segment.role.passive.store(false, Ordering::Relaxed);
    segment.turn();
    assert_eq!(segment.told_and_known(), None);
    assert_eq!(segment.asked().short_address, 5);
    assert!(segment.events.try_recv().is_err());
}

#[test]
fn a_pause_the_registry_missed_is_told_again_after_a_while() {
    let mut segment = Segmented::with(WatchedButtons::at(&[5], Some(31)));
    segment.deps.config.buttons.retry = Duration::ZERO;
    segment.role.passive.store(true, Ordering::Relaxed);
    segment.turn();
    assert_eq!(segment.told(), Some(ButtonPause::Standby));
    segment.turn();
    assert_eq!(segment.told_and_known(), Some(ButtonPause::Standby), "the registry still shows no pause");
    segment.turn();
    assert!(segment.events.try_recv().is_err());
}

#[test]
fn a_segment_without_buttons_tells_and_asks_nothing() {
    let mut segment = Segmented::with(WatchedButtons::at(&[], None));
    segment.role.passive.store(true, Ordering::Relaxed);
    segment.turn();
    assert!(segment.watch.segments.is_empty() && segment.watch.asked.is_none());
}

#[test]
fn the_settings_are_read_every_five_minutes_and_not_at_once() {
    let mut asking = Asking::of(&[5], Some(31));
    assert_eq!(asking.until_settings(), BUTTON_SETTINGS_PERIOD);
    asking.settings_told();
    assert_eq!(asking.until_settings(), BUTTON_SETTINGS_PERIOD);
}

#[test]
fn a_reading_the_wire_lost_is_tried_twice_more_and_then_waits_its_period() {
    let mut asking = Asking::of(&[5], Some(31));
    asking.until_settings();
    let mut waits = Vec::new();
    for _ in 0..4 {
        asking.lose();
        waits.push(asking.until_settings());
    }
    assert_eq!(waits, [BUTTON_RETRY, BUTTON_RETRY, BUTTON_SETTINGS_PERIOD, BUTTON_RETRY]);
}

#[test]
fn a_button_that_lost_its_power_has_its_settings_read_at_once() {
    const RESTARTED: ButtonAnswer = ButtonAnswer::Status(0x08 | STATUS_POWER_CYCLE_SEEN);
    let mut asking = Asking::of(&[5], Some(31));
    asking.ask().expect("due");
    asking.hear(RESTARTED);
    assert_eq!(asking.next_question(), (Question::Status, BUTTON_PERIOD), "an old restart is no news");
    asking.hear(ARMED);
    assert_eq!(asking.next_question(), (Question::Status, BUTTON_PERIOD));
    asking.hear(RESTARTED);
    assert_eq!(asking.next_question(), (Question::Settings, Duration::ZERO));
    asking.settings_told();
    asking.next_question();
    asking.hear(RESTARTED);
    assert_eq!(asking.next_question(), (Question::Status, BUTTON_PERIOD), "one restart, one reading");
}

#[test]
fn a_button_that_came_back_has_its_settings_read_and_a_silent_one_is_not_asked() {
    let mut asking = Asking::of(&[5], Some(31));
    let gone = ButtonWatchView { given_up: 1 << 5, ..view(&[5], Some(31)) };
    asking.see(&gone);
    for _ in 0..10 {
        assert_eq!(asking.next_question().0, Question::Status);
        asking.hear(ButtonAnswer::Silence);
    }
    asking.next_question();
    asking.hear(ARMED);
    asking.see(&view(&[5], Some(31)));
    assert_eq!(asking.next_question(), (Question::Settings, Duration::ZERO));
}

#[test]
fn an_unwatched_or_a_paused_segment_has_no_settings_read() {
    let mut asking = Asking::seeing(&unwatched(&[5], Some(31)));
    asking.now += 2 * BUTTON_SETTINGS_PERIOD;
    assert!(asking.ask().is_none());
    asking.watch.observe(0, &view(&[5], Some(31)), Some(ButtonPause::Standby), asking.clock());
    assert!(asking.ask().is_none());
}

#[test]
fn a_repeated_scan_does_not_put_the_reading_off() {
    let mut asking = Asking::of(&[5], Some(31));
    asking.ask().expect("due");
    asking.hear(ARMED);
    asking.now += BUTTON_SETTINGS_PERIOD / 2;
    asking.watch.found_by_a_scan(&scanned(Some(A_BUTTON)), PACING, asking.now);
    assert_eq!(asking.until_settings(), BUTTON_SETTINGS_PERIOD / 2);
}
