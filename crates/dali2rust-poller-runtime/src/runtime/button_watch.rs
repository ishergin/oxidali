use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use dali2rust_bus::{publish_required, BusChannel, BusFrame, PublishResult, REQUIRED_PUBLISH_BACKOFF_MS};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, ButtonAnswer, ButtonPause, ButtonWatchChangedEvent, Dali103ButtonReadEvent, Dali103ButtonSettingsReadCommand,
    Dali103ButtonStatusReadCommand, Dali103ButtonStatusReadEvent, OperationType, Origin,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::bus_unit::STATUS_POWER_CYCLE_SEEN;
use dali2rust_domain::registry::{ButtonWatchView, SILENCES_UNTIL_GONE};

use super::poller_worker::PollerWiring;

pub const POLLER_REQUIRED_EVENTS: &[&str] = &["ButtonWatchChangedEvent"];

pub const BUTTON_PERIOD: Duration = Duration::from_secs(60);
pub const BUTTON_RETRY: Duration = Duration::from_secs(1);
pub const BUTTON_SETTINGS_PERIOD: Duration = Duration::from_secs(5 * 60);
const GROUP_SEARCH_REST: Duration = Duration::from_secs(60 * 60);
const QUESTION_GUARD: Duration = Duration::from_secs(2 * 60);
const TRIES_LOST_TO_THE_WIRE: u8 = 3;
const PAUSE_PUBLISH_BUDGET_MS: u32 = 25;

const BUS_JOBS: [OperationType; 3] = [
    OperationType::Discovery,
    OperationType::CommissioningAddressChange,
    OperationType::CommissioningReplaceDevice,
];

type ButtonKey = (u8, u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonPacing {
    pub period: Duration,
    pub retry: Duration,
    pub settings_period: Duration,
}

impl Default for ButtonPacing {
    fn default() -> Self {
        Self { period: BUTTON_PERIOD, retry: BUTTON_RETRY, settings_period: BUTTON_SETTINGS_PERIOD }
    }
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    next_at: Instant,
    silences: u8,
    lost_tries: u8,
    given_up: bool,
    settings_at: Instant,
    settings_lost: u8,
    power_cycle_seen: bool,
}

impl Turn {
    const fn due(at: Instant, settings_at: Instant) -> Self {
        Self {
            next_at: at,
            silences: 0,
            lost_tries: 0,
            given_up: false,
            settings_at,
            settings_lost: 0,
            power_cycle_seen: true,
        }
    }

    fn follow_the_registry(&mut self, given_up: bool, now: Instant) {
        if self.given_up && !given_up {
            self.silences = 0;
            self.settings_at = now;
        }
        self.given_up = given_up;
    }

    fn heard(&mut self, answer: ButtonAnswer, pacing: ButtonPacing, now: Instant) {
        self.lost_tries = 0;
        if let ButtonAnswer::Status(status) = answer {
            let seen = status & STATUS_POWER_CYCLE_SEEN != 0;
            if seen && !self.power_cycle_seen {
                self.settings_at = now;
            }
            self.power_cycle_seen = seen;
        }
        self.silences = if answer == ButtonAnswer::Silence { self.silences.saturating_add(1) } else { 0 };
        let ask_soon = (1..SILENCES_UNTIL_GONE).contains(&self.silences);
        self.next_at = now + if ask_soon { pacing.retry } else { pacing.period };
    }

    fn lost(&mut self, question: Question, pacing: ButtonPacing, now: Instant) {
        let (tries, next_at, period) = match question {
            Question::Status => (&mut self.lost_tries, &mut self.next_at, pacing.period),
            Question::Settings => (&mut self.settings_lost, &mut self.settings_at, pacing.settings_period),
        };
        *tries = tries.saturating_add(1) % TRIES_LOST_TO_THE_WIRE;
        *next_at = now + if *tries == 0 { period } else { pacing.retry };
    }

    fn settings_told(&mut self, pacing: ButtonPacing, now: Instant) {
        self.settings_lost = 0;
        self.settings_at = now + pacing.settings_period;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Segment {
    watched: bool,
    paused_by: Option<ButtonPause>,
    known_paused_by: Option<ButtonPause>,
    told: Option<(Option<ButtonPause>, Instant)>,
    wants_group: bool,
    search_rests_until: Option<Instant>,
}

impl Segment {
    fn owes_the_registry_a_word(&self, repeat: Duration, now: Instant) -> bool {
        let just_told = self.told.is_some_and(|(cause, at)| cause == self.paused_by && now < at + repeat);
        self.known_paused_by != self.paused_by && !just_told
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    Status,
    Settings,
}

#[derive(Clone, Copy, Debug)]
struct Asked {
    correlation_id: u64,
    at: Instant,
    key: ButtonKey,
    question: Question,
    searched: bool,
    deadline: Instant,
}

impl Asked {
    fn command(&self) -> BusCommandPayload {
        let (registry_adapter_id, short_address) = self.key;
        match self.question {
            Question::Status => {
                let find_controllers_group = self.searched;
                Dali103ButtonStatusReadCommand { registry_adapter_id, short_address, find_controllers_group }.into()
            }
            Question::Settings => Dali103ButtonSettingsReadCommand { registry_adapter_id, short_address }.into(),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ButtonWatch {
    turns: BTreeMap<ButtonKey, Turn>,
    segments: BTreeMap<u8, Segment>,
    asked: Option<Asked>,
}

impl ButtonWatch {
    fn observe(
        &mut self,
        adapter_id: u8,
        view: &ButtonWatchView,
        paused_by: Option<ButtonPause>,
        (now, settings_at): (Instant, Instant),
    ) {
        self.turns.retain(|(adapter, short), _| *adapter != adapter_id || view.lists(*short));
        for short_address in view.listed() {
            let turn = self.turns.entry((adapter_id, short_address)).or_insert(Turn::due(now, settings_at));
            turn.follow_the_registry(view.gives_up(short_address), now);
        }
        let segment = self.segments.entry(adapter_id).or_default();
        segment.wants_group = view.controllers_group.is_none();
        segment.known_paused_by = view.paused_by;
        let resumed = segment.paused_by.is_some() && paused_by.is_none();
        let switched_on = view.watched && !segment.watched;
        (segment.paused_by, segment.watched) = (paused_by, view.watched);
        if resumed || switched_on {
            segment.search_rests_until = None;
            self.ask_every_button_of(adapter_id, now);
        }
    }

    fn ask_every_button_of(&mut self, adapter_id: u8, now: Instant) {
        let on_adapter = self.turns.iter_mut().filter(|((adapter, _), _)| *adapter == adapter_id);
        on_adapter.for_each(|(_, turn)| turn.next_at = now);
    }

    pub(crate) fn found_by_a_scan(&mut self, found: &Dali103ButtonReadEvent, pacing: ButtonPacing, now: Instant) {
        if found.button.is_some() {
            let key = (found.registry_adapter_id, found.short_address);
            let settings_at = self.turns.get(&key).map_or(now + pacing.settings_period, |turn| turn.settings_at);
            self.turns.insert(key, Turn::due(now, settings_at));
        }
    }

    fn next_turn(&self) -> Option<(ButtonKey, Question, Instant)> {
        if self.asked.is_some() {
            return None;
        }
        let status = |(key, turn): (&ButtonKey, &Turn)| Some((*key, Question::Status, self.asks_at(key.0, turn)?));
        let settings = |(key, turn): (&ButtonKey, &Turn)| Some((*key, Question::Settings, self.reads_settings_at(key.0, turn)?));
        let turns = self.turns.iter().filter_map(status).chain(self.turns.iter().filter_map(settings));
        turns.min_by_key(|(_, _, next_at)| *next_at)
    }

    fn reads_settings_at(&self, adapter_id: u8, turn: &Turn) -> Option<Instant> {
        let segment = self.segments.get(&adapter_id)?;
        let answers = turn.silences == 0 && !turn.given_up;
        (segment.watched && segment.paused_by.is_none() && answers).then_some(turn.settings_at)
    }

    fn asks_at(&self, adapter_id: u8, turn: &Turn) -> Option<Instant> {
        let segment = self.segments.get(&adapter_id).filter(|segment| segment.paused_by.is_none())?;
        if segment.watched {
            return Some(turn.next_at);
        }
        let search_at = segment.search_rests_until.map_or(turn.next_at, |until| turn.next_at.max(until));
        segment.wants_group.then_some(search_at)
    }

    fn due(&self, now: Instant) -> Option<(ButtonKey, Question)> {
        self.next_turn().filter(|(_, _, next_at)| *next_at <= now).map(|(key, question, _)| (key, question))
    }

    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.due(now).is_some()
    }

    pub(crate) fn next_at(&self, now: Instant, rest_until: Instant, blocked_recheck: Duration) -> Option<Instant> {
        let next_at = self.next_turn()?.2.max(rest_until);
        Some(if next_at <= now { now + blocked_recheck } else { next_at })
    }

    fn searches_group(&self, adapter_id: u8, now: Instant) -> bool {
        let rested = |segment: &Segment| segment.search_rests_until.is_none_or(|until| until <= now);
        self.segments.get(&adapter_id).is_some_and(|segment| segment.wants_group && rested(segment))
    }

    fn take_asked(&mut self, correlation_id: u64) -> Option<Asked> {
        self.asked.take_if(|asked| asked.correlation_id == correlation_id)
    }

    fn heard(
        &mut self,
        corr: u64,
        read: &Dali103ButtonStatusReadEvent,
        pacing: ButtonPacing,
        now: Instant,
    ) -> Option<Instant> {
        let asked = self.take_asked(corr)?;
        let watched = self.segments.get(&asked.key.0).is_some_and(|segment| segment.watched);
        let period = if watched { pacing.period } else { GROUP_SEARCH_REST };
        if let Some(turn) = self.turns.get_mut(&asked.key) {
            turn.heard(read.answer, ButtonPacing { period, ..pacing }, now);
        }
        let segment = self.segments.get_mut(&asked.key.0);
        if let Some(segment) = segment.filter(|_| asked.searched && read.answer != ButtonAnswer::Silence) {
            let rest = if read.controllers_group.is_none() { GROUP_SEARCH_REST } else { pacing.retry };
            segment.search_rests_until = Some(now + rest);
        }
        Some(asked.at)
    }

    fn settings_read(&mut self, corr: u64, pacing: ButtonPacing, now: Instant) -> Option<Instant> {
        let asked = self.take_asked(corr)?;
        if let Some(turn) = self.turns.get_mut(&asked.key) {
            turn.settings_told(pacing, now);
        }
        Some(asked.at)
    }

    fn lost(&mut self, asked: Asked, pacing: ButtonPacing, now: Instant) {
        if let Some(turn) = self.turns.get_mut(&asked.key) {
            turn.lost(asked.question, pacing, now);
        }
    }

    fn expired(&mut self, now: Instant) -> Option<Asked> {
        self.asked.take_if(|asked| asked.deadline <= now)
    }
}

fn pause_of(deps: &PollerWiring, adapter_id: u8, adapter_enabled: bool) -> Option<ButtonPause> {
    let busy = |job: &OperationType| deps.operations.has_active_operation(*job, adapter_id);
    if !deps.role.dali_settings_view().application_active {
        Some(ButtonPause::Standby)
    } else if !adapter_enabled {
        Some(ButtonPause::AdapterDisabled)
    } else if deps.role.quiescent_remaining_ms().is_some() {
        Some(ButtonPause::QuiescentMode)
    } else {
        (deps.hold.engaged() || BUS_JOBS.iter().any(busy)).then_some(ButtonPause::BusJob)
    }
}

#[inline(never)]
pub(crate) fn observe_buttons(watch: &mut ButtonWatch, deps: &PollerWiring) {
    for adapter_id in 0..deps.adapter_count {
        let view = deps.buttons.button_watch(adapter_id);
        if view.short_addresses == 0 {
            watch.turns.retain(|(adapter, _), _| *adapter != adapter_id);
            continue;
        }
        let now = Instant::now();
        let settings_at = now + deps.config.buttons.settings_period;
        watch.observe(adapter_id, &view, pause_of(deps, adapter_id, view.adapter_enabled), (now, settings_at));
        tell_a_moved_pause(watch, deps, adapter_id);
    }
}

fn tell_a_moved_pause(watch: &mut ButtonWatch, deps: &PollerWiring, adapter_id: u8) {
    let now = Instant::now();
    let owes = |segment: &&mut Segment| segment.owes_the_registry_a_word(deps.config.buttons.retry, now);
    let Some(segment) = watch.segments.get_mut(&adapter_id).filter(owes) else {
        return;
    };
    let moved = ButtonWatchChangedEvent { registry_adapter_id: adapter_id, paused_by: segment.paused_by };
    let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, deps.bus_id.0, Some(Origin::Poller), moved);
    let outcome = publish_required(
        &deps.publisher,
        BusChannel::Events,
        BusFrame::event(envelope),
        &REQUIRED_PUBLISH_BACKOFF_MS,
        PAUSE_PUBLISH_BUDGET_MS,
        "button-watch",
    );
    if outcome.queued {
        log::info!("poller: button queries on adapter {adapter_id}: paused by {:?}", segment.paused_by);
        segment.told = Some((segment.paused_by, now));
    }
}

#[inline(never)]
pub(crate) fn ask_a_button(watch: &mut ButtonWatch, deps: &PollerWiring) {
    let now = Instant::now();
    let Some((key, question)) = watch.due(now) else {
        return;
    };
    let searched = question == Question::Status && watch.searches_group(key.0, now);
    let correlation_id = deps.correlation.next_id();
    let asked = Asked { correlation_id, at: now, key, question, searched, deadline: now + QUESTION_GUARD };
    let envelope = command_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        deps.bus_id.0,
        Some(Origin::Poller),
        asked.command(),
    );
    if deps.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)) == PublishResult::Queued {
        watch.asked = Some(asked);
    } else {
        watch.lost(asked, deps.config.buttons, now);
    }
}

pub(crate) fn note_button_answer(
    watch: &mut ButtonWatch,
    deps: &PollerWiring,
    corr: u64,
    read: &Dali103ButtonStatusReadEvent,
) -> Option<Instant> {
    watch.heard(corr, read, deps.config.buttons, Instant::now())
}

pub(crate) fn note_settings_read(watch: &mut ButtonWatch, deps: &PollerWiring, corr: u64) -> Option<Instant> {
    watch.settings_read(corr, deps.config.buttons, Instant::now())
}

pub(crate) fn note_no_answer(watch: &mut ButtonWatch, deps: &PollerWiring, corr: u64) -> Option<Instant> {
    let asked = watch.take_asked(corr)?;
    watch.lost(asked, deps.config.buttons, Instant::now());
    Some(asked.at)
}

pub(crate) fn give_up_a_lost_question(watch: &mut ButtonWatch, deps: &PollerWiring) -> Option<(u64, Instant)> {
    let now = Instant::now();
    let asked = watch.expired(now)?;
    watch.lost(asked, deps.config.buttons, now);
    Some((asked.correlation_id, asked.at))
}

#[cfg(test)]
impl ButtonWatch {
    pub(crate) fn asked_now(&self) -> Option<u64> {
        self.asked.map(|asked| asked.correlation_id)
    }

    pub(crate) fn asked_earlier(&mut self, by: Duration) {
        if let Some(asked) = &mut self.asked {
            asked.at -= by;
            asked.deadline -= by;
        }
    }
}

#[cfg(test)]
mod tests;
