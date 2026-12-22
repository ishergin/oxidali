use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use dali2rust_bus::{publish_required, BusChannel, BusFrame, PublishResult, REQUIRED_PUBLISH_BACKOFF_MS};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    ButtonAnswer, ButtonPause, ButtonWatchChangedEvent, Dali103ButtonReadEvent, Dali103ButtonStatusReadCommand, Dali103ButtonStatusReadEvent,
    OperationType, Origin,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::registry::{ButtonWatchView, SILENCES_UNTIL_GONE};

use super::poller_worker::PollerWiring;

pub const POLLER_REQUIRED_EVENTS: &[&str] = &["ButtonWatchChangedEvent"];

pub const BUTTON_PERIOD: Duration = Duration::from_secs(60);
pub const BUTTON_RETRY: Duration = Duration::from_secs(1);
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
}

impl Default for ButtonPacing {
    fn default() -> Self {
        Self { period: BUTTON_PERIOD, retry: BUTTON_RETRY }
    }
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    next_at: Instant,
    silences: u8,
    lost_tries: u8,
    given_up: bool,
}

impl Turn {
    const fn due(at: Instant) -> Self {
        Self { next_at: at, silences: 0, lost_tries: 0, given_up: false }
    }

    fn follow_the_registry(&mut self, given_up: bool) {
        if self.given_up && !given_up {
            self.silences = 0;
        }
        self.given_up = given_up;
    }

    fn heard(&mut self, answer: ButtonAnswer, pacing: ButtonPacing, now: Instant) {
        self.lost_tries = 0;
        self.silences = if answer == ButtonAnswer::Silence { self.silences.saturating_add(1) } else { 0 };
        let ask_soon = (1..SILENCES_UNTIL_GONE).contains(&self.silences);
        self.next_at = now + if ask_soon { pacing.retry } else { pacing.period };
    }

    fn lost(&mut self, pacing: ButtonPacing, now: Instant) {
        self.lost_tries = self.lost_tries.saturating_add(1) % TRIES_LOST_TO_THE_WIRE;
        self.next_at = now + if self.lost_tries == 0 { pacing.period } else { pacing.retry };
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

#[derive(Clone, Copy, Debug)]
struct Asked {
    correlation_id: u64,
    at: Instant,
    key: ButtonKey,
    searched: bool,
    deadline: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct ButtonWatch {
    turns: BTreeMap<ButtonKey, Turn>,
    segments: BTreeMap<u8, Segment>,
    asked: Option<Asked>,
}

impl ButtonWatch {
    fn observe(&mut self, adapter_id: u8, view: &ButtonWatchView, paused_by: Option<ButtonPause>, now: Instant) {
        self.turns.retain(|(adapter, short), _| *adapter != adapter_id || view.lists(*short));
        for short_address in view.listed() {
            let turn = self.turns.entry((adapter_id, short_address)).or_insert(Turn::due(now));
            turn.follow_the_registry(view.gives_up(short_address));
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

    pub(crate) fn found_by_a_scan(&mut self, found: &Dali103ButtonReadEvent, now: Instant) {
        if found.button.is_some() {
            self.turns.insert((found.registry_adapter_id, found.short_address), Turn::due(now));
        }
    }

    fn next_turn(&self) -> Option<(ButtonKey, Instant)> {
        if self.asked.is_some() {
            return None;
        }
        let turns = self.turns.iter().filter_map(|(key, turn)| Some((*key, self.asks_at(key.0, turn)?)));
        turns.min_by_key(|(_, next_at)| *next_at)
    }

    fn asks_at(&self, adapter_id: u8, turn: &Turn) -> Option<Instant> {
        let segment = self.segments.get(&adapter_id).filter(|segment| segment.paused_by.is_none())?;
        if segment.watched {
            return Some(turn.next_at);
        }
        let search_at = segment.search_rests_until.map_or(turn.next_at, |until| turn.next_at.max(until));
        segment.wants_group.then_some(search_at)
    }

    fn due(&self, now: Instant) -> Option<ButtonKey> {
        self.next_turn().filter(|(_, next_at)| *next_at <= now).map(|(key, _)| key)
    }

    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.due(now).is_some()
    }

    pub(crate) fn next_at(&self, now: Instant, rest_until: Instant, blocked_recheck: Duration) -> Option<Instant> {
        let next_at = self.next_turn()?.1.max(rest_until);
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

    fn lost(&mut self, asked: Asked, pacing: ButtonPacing, now: Instant) {
        if let Some(turn) = self.turns.get_mut(&asked.key) {
            turn.lost(pacing, now);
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
        watch.observe(adapter_id, &view, pause_of(deps, adapter_id, view.adapter_enabled), Instant::now());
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
    let Some(key) = watch.due(now) else {
        return;
    };
    let searched = watch.searches_group(key.0, now);
    let correlation_id = deps.correlation.next_id();
    let asked = Asked { correlation_id, at: now, key, searched, deadline: now + QUESTION_GUARD };
    let read = Dali103ButtonStatusReadCommand {
        registry_adapter_id: key.0,
        short_address: key.1,
        find_controllers_group: searched,
    };
    let envelope =
        command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, deps.bus_id.0, Some(Origin::Poller), read);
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
