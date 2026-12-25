use dali2rust_button_record::{Action, Condition, Gesture, Source, Step, Target, KEYS};

use crate::frame::{Reply, FORWARD_16, FORWARD_24};
use crate::lamps::{hue_after, leaves_unsaid, level_query, lit_by_level, lit_by_presence, presence_query, unit, Course, LampMemory, Lit, Unit};
use crate::outbox::{Outcome, Transmit, KEY_COMMAND_PRIORITY, TRANSACTION_PRIORITY};
use crate::place::Place;
use crate::settings::Settings;
use crate::statistics::{count, RunCounts};
use crate::time::{Micros, Timer, MILLISECOND, SECOND};

pub const RUNS: usize = 6;
const QUESTION_PRIORITY: u8 = 5;
const MAX_ATTEMPTS: u8 = 20;
const MAX_AGE: Micros = 3 * SECOND;
const TURN_PAUSE: Micros = 500 * MILLISECOND;
// IEC 62386-101 §9.2
const OPENING_FRAMES: u8 = 7;

const GROUP_ADDRESS: u8 = 0x81;
const DEVICE_LEVEL: u8 = 0xFE;
const QUERY_APPLICATION_CONTROLLER_ENABLED: u8 = 0x3D;

#[must_use]
pub const fn controller_question(group: u8) -> u32 {
    u32::from_be_bytes([0, GROUP_ADDRESS | group << 1, DEVICE_LEVEL, QUERY_APPLICATION_CONTROLLER_ENABLED])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Open,
    Ours,
    Theirs,
}

#[derive(Debug, Clone, Copy)]
struct Session {
    incoming: u8,
    executing: u8,
    verdict: Verdict,
    lit: Option<(Target, bool)>,
    dimmed_off_by: Option<u8>,
    up: bool,
    directed: bool,
    acted: bool,
    hue: u8,
    until: Timer,
}

impl Session {
    const NEW: Self = Self {
        incoming: 0, executing: 0,
        verdict: Verdict::Open, lit: None, dimmed_off_by: None, up: false, directed: false, acted: false, hue: 0, until: Timer::STOPPED,
    };

    fn restart(&mut self) {
        *self = Self { up: self.up, hue: self.hue, ..Self::NEW };
    }

    fn select(&mut self, gesture: u8) {
        if self.executing != gesture {
            *self = Self {
                executing: gesture, incoming: self.incoming, until: self.until,
                up: self.up, hue: self.hue, ..Self::NEW
            };
        }
    }

    fn known(&self, at: u8, asked: Option<Target>) -> Option<bool> {
        let sure = self.dimmed_off_by.is_none_or(|by| by == at);
        self.lit.filter(|_| sure).filter(|&(target, _)| Some(target) == asked).map(|(_, lit)| lit)
    }

    fn direct(&mut self, lit: bool) {
        self.up = if self.directed { self.up } else { !lit || !self.up };
        self.directed = true;
    }

    fn left(&mut self, asked: Option<Target>, target: Target, on: bool) {
        let held = asked.or(self.lit.map(|(held, _)| held));
        if on && asked.is_some() || held == Some(target) {
            self.lit = held.map(|held| (held, on));
            self.dimmed_off_by = None;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Controller { silent: bool },
    Level,
    Presence,
    Steps { step: u8, frame: u8, opening: bool },
}

#[derive(Debug, Clone, Copy)]
struct Run {
    id: u8,
    gesture: u8,
    at: u8,
    instance: Place,
    continues: bool,
    repeats: bool,
    lit: bool,
    stage: Stage,
    wait: Timer,
    since: Option<Micros>,
    attempts: u8,
}

impl Run {
    const fn in_transaction(&self) -> bool {
        match self.stage {
            Stage::Presence => true,
            Stage::Steps { frame, opening, .. } => frame > 0 || opening,
            Stage::Controller { .. } | Stage::Level => false,
        }
    }

    fn is_over(&self, action: &Action<'_>) -> bool {
        matches!(self.stage, Stage::Steps { step, .. } if steps_at(action, self.lit, step).0.is_none())
    }

    const fn expendable(&self, instance: Place) -> u8 {
        match self.stage {
            _ if self.repeats => 0,
            Stage::Steps { step: 1.., .. } => 3,
            _ if self.instance as u8 == instance as u8 => 1,
            _ => 2,
        }
    }

    const fn is_waiting_for_time(&self, now: Micros) -> bool {
        self.wait.is_running() && !self.wait.expired(now)
    }

    fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.since = None;
        self.attempts = 0;
    }

    // IEC 62386-101 §9.2
    fn lost(&mut self, now: Micros) -> bool {
        self.stage = match self.stage {
            Stage::Presence | Stage::Steps { opening: true, .. } => Stage::Level,
            Stage::Steps { step, .. } => Stage::Steps { step, frame: 0, opening: false },
            kept => kept,
        };
        self.attempts = self.attempts.saturating_add(1);
        self.attempts < MAX_ATTEMPTS && now.wrapping_sub(*self.since.get_or_insert(now)) < MAX_AGE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub instance: u8,
    pub on: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Runner {
    runs: [Option<Run>; RUNS],
    sessions: [Session; KEYS],
    memory: LampMemory,
    next_id: u8,
    pub counts: RunCounts,
}

fn steps_at(action: &Action<'_>, lit: bool, step: u8) -> (Option<Step>, Option<Step>) {
    let mut steps = action.steps(lit).skip(usize::from(step));
    (steps.next(), steps.next())
}

impl Runner {
    pub const NEW: Self = Self {
        runs: [None; RUNS], sessions: [Session::NEW; KEYS], memory: LampMemory::EMPTY, next_id: 0,
        counts: RunCounts { answers: 0, silences: 0, executed: 0, discarded: 0 },
    };

    pub fn clear(&mut self) {
        self.runs.iter().flatten().for_each(|_| count(&mut self.counts.discarded));
        self.runs = [None; RUNS];
        for session in &mut self.sessions {
            session.restart();
        }
    }

    #[must_use]
    pub fn wants_the_line(&self, now: Micros) -> bool {
        self.ready(now).is_some()
    }

    pub fn pressed(&mut self, instance: usize) {
        let Some(session) = self.sessions.get_mut(instance) else {
            return;
        };
        let waiting = || self.runs.iter().flatten().filter(|run| run.instance as usize == instance);
        let mut next = session.incoming.wrapping_add(1);
        while next == session.executing || waiting().any(|run| run.gesture == next) {
            next = next.wrapping_add(1);
        }
        session.incoming = next;
    }

    pub fn turned(&mut self, instance: usize, now: Micros) {
        let Some(session) = self.sessions.get(instance) else {
            return;
        };
        if !session.until.is_running() || session.until.expired(now) {
            self.pressed(instance);
        }
        if let Some(session) = self.sessions.get_mut(instance) {
            session.until = Timer::until(now.wrapping_add(TURN_PAUSE));
        }
    }

    pub fn expire(&mut self, now: Micros) {
        for session in &mut self.sessions {
            session.until.take_expired(now);
        }
    }

    pub fn start(&mut self, at: u8, action: &Action<'_>, repeated: bool, now: Micros) {
        let Some(instance) = Place::of(action.instance) else {
            return;
        };
        let session = self.session(instance);
        let gesture = session.incoming;
        if gesture == session.executing && session.verdict == Verdict::Theirs {
            return;
        }
        let continues = repeated || matches!(action.source, Source::Knob(_));
        let repeats = continues || action.source == Source::Key(Gesture::LongRepeat);
        if repeats && self.waits_already(at, gesture, action) {
            return;
        }
        self.cut_pause(instance, now);
        self.make_room(instance);
        let run = Run {
            id: self.free_id(), gesture, at, instance, continues, repeats, lit: true,
            stage: Stage::Controller { silent: false }, wait: Timer::STOPPED, since: None, attempts: 0,
        };
        if let Some(slot) = self.runs.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(run);
        }
    }

    fn session(&mut self, instance: Place) -> &mut Session {
        &mut self.sessions[instance as usize]
    }

    fn free_id(&mut self) -> u8 {
        while self.find(self.next_id).is_some() {
            self.next_id = self.next_id.wrapping_add(1);
        }
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        id
    }

    fn make_room(&mut self, instance: Place) {
        if self.runs.iter().any(Option::is_none) {
            return;
        }
        let waiting = self.runs.iter().flatten().filter(|run| !run.in_transaction());
        if let Some(id) = waiting.min_by_key(|run| run.expendable(instance)).map(|run| run.id) {
            count(&mut self.counts.discarded);
            self.drop_run(id);
        }
    }

    fn waits_already(&self, at: u8, gesture: u8, action: &Action<'_>) -> bool {
        let same = |run: &&Run| run.at == at && run.gesture == gesture && !run.in_transaction() && !run.is_over(action);
        self.runs.iter().flatten().filter(same).count() > 1
    }

    fn cut_pause(&mut self, instance: Place, now: Micros) {
        self.keep(|run| run.instance != instance || !run.is_waiting_for_time(now));
    }

    fn keep(&mut self, kept: impl Fn(&Run) -> bool) {
        if self.runs.iter().flatten().all(&kept) {
            return;
        }
        let mut runs = [None; RUNS];
        for (slot, run) in runs.iter_mut().zip(self.runs.into_iter().flatten().filter(kept)) {
            *slot = Some(run);
        }
        self.runs = runs;
    }

    fn drop_run(&mut self, id: u8) {
        self.keep(|run| run.id != id);
    }

    fn find(&mut self, id: u8) -> Option<&mut Run> {
        self.runs.iter_mut().flatten().find(|run| run.id == id)
    }

    #[must_use]
    pub fn open_transaction(&self) -> Option<u8> {
        self.runs.iter().flatten().find(|run| run.in_transaction()).map(|run| run.id)
    }

    fn ready(&self, now: Micros) -> Option<Run> {
        let runs = || self.runs.iter().flatten();
        let first = |run: &&Run| runs().find(|other| other.instance == run.instance).map(|other| other.id) == Some(run.id);
        runs().filter(first).find(|run| !run.is_waiting_for_time(now)).copied()
    }

    pub fn next(
        &mut self, settings: &Settings, now: Micros, may_act: impl Fn(u8) -> bool,
    ) -> Option<(u8, Transmit)> {
        self.keep(|run| may_act(run.instance as u8));
        while let Some(run) = self.open_transaction().and_then(|id| self.find(id).copied()).or_else(|| self.ready(now)) {
            match self.transmit(run, settings, now) {
                Move::Send(transmit) => return Some((run.id, transmit)),
                Move::Again => {}
                Move::Done => self.drop_run(run.id),
            }
        }
        None
    }

    fn transmit(&mut self, run: Run, settings: &Settings, now: Micros) -> Move {
        let Some(action) = settings.action_at(run.at) else {
            return Move::Done;
        };
        match run.stage {
            Stage::Controller { .. } => self.ask_controller(&run, &action, settings),
            Stage::Level | Stage::Presence => ask_lamp(&run, &action),
            Stage::Steps { step, frame, opening } => {
                let (current, following) = steps_at(&action, run.lit, step);
                match current {
                    None => {
                        self.conclude(&run, &action, step);
                        Move::Done
                    }
                    Some(Step::Pause(time)) => {
                        self.conclude(&run, &action, step);
                        self.pause(&run, step, time, now)
                    }
                    Some(current) => self.send(&run, unit(current, following, self.course(&run)), frame, opening),
                }
            }
        }
    }

    fn course(&self, run: &Run) -> Course {
        let session = &self.sessions[run.instance as usize];
        Course { up: session.up, lit: run.lit, hue: session.hue }
    }

    fn send(&mut self, run: &Run, unit: Unit, frame: u8, opening: bool) -> Move {
        if opening && unit.len() > OPENING_FRAMES {
            if let Some(run) = self.find(run.id) {
                run.stage = Stage::Steps { step: 0, frame: 0, opening: false };
            }
            return Move::Again;
        }
        let priority = if frame > 0 || opening { TRANSACTION_PRIORITY } else { KEY_COMMAND_PRIORITY };
        unit.frame(frame).map_or(Move::Done, |data| {
            Move::Send(Transmit { data, bits: unit.bits, priority, expects_answer: false })
        })
    }

    fn pause(&mut self, run: &Run, step: u8, time: u16, now: Micros) -> Move {
        if self.runs.iter().flatten().any(|other| other.instance == run.instance && other.id != run.id) {
            return Move::Done;
        }
        if let Some(run) = self.find(run.id) {
            run.wait = Timer::until(now.wrapping_add(Micros::from(time) * MILLISECOND));
            run.enter(Stage::Steps { step: step + 1, frame: 0, opening: false });
        }
        Move::Again
    }

    fn conclude(&mut self, run: &Run, action: &Action<'_>, sent: u8) {
        if let Some(asked) = action.asked() {
            if leaves_unsaid(action.steps(run.lit).take(usize::from(sent)), asked) {
                self.memory.remember(asked, !run.lit);
            }
        }
    }

    // IEC 62386-101 §9.2
    pub fn interrupted(&mut self, now: Micros) {
        if let Some(id) = self.open_transaction() {
            self.lost(id, now);
        }
    }

    fn lost(&mut self, id: u8, now: Micros) {
        if !self.find(id).is_some_and(|run| run.lost(now)) {
            count(&mut self.counts.discarded);
            self.drop_run(id);
        }
    }

    fn ask_controller(&mut self, run: &Run, action: &Action<'_>, settings: &Settings) -> Move {
        let session = self.session(run.instance);
        session.select(run.gesture);
        let Some(group) = settings.controllers_group() else {
            session.verdict = Verdict::Ours;
            return self.act(run, action);
        };
        match session.verdict {
            Verdict::Ours => self.act(run, action),
            Verdict::Theirs => Move::Done,
            Verdict::Open => Move::Send(Transmit {
                data: controller_question(group), bits: FORWARD_24, priority: QUESTION_PRIORITY, expects_answer: true,
            }),
        }
    }

    fn act(&mut self, run: &Run, action: &Action<'_>) -> Move {
        let known = self.session(run.instance).known(run.at, action.asked()).filter(|_| run.continues);
        match (action.condition, known) {
            (Condition::Always, _) => self.decide(run, action, true, false),
            (_, Some(lit)) => self.decide(run, action, lit, false),
            (Condition::Remembered, None) => self.decide(run, action, self.remembered(action), false),
            (Condition::Lamp(_), None) => {
                if let Some(run) = self.find(run.id) {
                    run.enter(Stage::Level);
                }
            }
        }
        Move::Again
    }

    fn remembered(&self, action: &Action<'_>) -> bool {
        action.asked().is_some_and(|target| self.memory.is_on(target))
    }

    fn decide(&mut self, run: &Run, action: &Action<'_>, lit: bool, opening: bool) {
        let session = self.session(run.instance);
        if action.steps(lit).any(|step| matches!(step, Step::DimAlternate(_))) {
            session.direct(lit);
        }
        if let Some(target) = action.asked() {
            session.lit = Some((target, lit));
            session.dimmed_off_by = None;
        }
        if let Some(run) = self.find(run.id) {
            run.lit = lit;
            let steps = Stage::Steps { step: 0, frame: 0, opening };
            if opening { run.stage = steps } else { run.enter(steps) }
        }
    }

    pub fn transmitted(&mut self, id: u8, settings: &Settings, outcome: Outcome, now: Micros) -> Option<Shown> {
        let run = *self.find(id)?;
        let Outcome::Sent(answer) = outcome else {
            self.lost(id, now);
            return None;
        };
        let action = settings.action_at(run.at)?;
        match run.stage {
            Stage::Controller { silent } => self.controller_answered(&run, silent, answer),
            Stage::Level => {
                let lit = action.asked().map_or(Lit::Remembered, |target| lit_by_level(target, answer));
                self.lamp_answered(&run, &action, lit);
            }
            Stage::Presence => self.lamp_answered(&run, &action, lit_by_presence(answer)),
            Stage::Steps { step, frame, opening } => return self.frame_sent(&run, &action, (step, frame, opening)),
        }
        None
    }

    fn controller_answered(&mut self, run: &Run, silent: bool, answer: Reply) {
        count(if answer == Reply::None { &mut self.counts.silences } else { &mut self.counts.answers });
        match (answer, silent) {
            (Reply::None, false) => {
                if let Some(run) = self.find(run.id) {
                    run.enter(Stage::Controller { silent: true });
                }
            }
            (Reply::None, true) => self.session(run.instance).verdict = Verdict::Ours,
            (Reply::Byte(_) | Reply::Violation, _) => {
                self.session(run.instance).verdict = Verdict::Theirs;
                self.keep(|other| other.instance != run.instance || other.gesture != run.gesture
                    || !matches!(other.stage, Stage::Controller { .. }));
            }
        }
    }

    fn lamp_answered(&mut self, run: &Run, action: &Action<'_>, lit: Lit) {
        match lit {
            Lit::Known(lit) => self.decide(run, action, lit, true),
            Lit::Remembered => self.decide(run, action, self.remembered(action), true),
            Lit::AskPresence => {
                if let Some(run) = self.find(run.id) {
                    run.stage = Stage::Presence;
                }
            }
        }
    }

    fn frame_sent(
        &mut self, run: &Run, action: &Action<'_>, (step, frame, opening): (u8, u8, bool),
    ) -> Option<Shown> {
        let (current, following) = steps_at(action, run.lit, step);
        let current = current?;
        let sent = unit(current, following, self.course(run));
        let kept = self.find(run.id)?;
        if frame + 1 < sent.len() {
            kept.stage = Stage::Steps { step, frame: frame + 1, opening };
            return None;
        }
        kept.enter(Stage::Steps { step: step + sent.steps, frame: 0, opening: false });
        if !core::mem::replace(&mut self.session(run.instance).acted, true) {
            count(&mut self.counts.executed);
        }
        let second = following.filter(|_| sent.steps > 1);
        [Some(current), second].into_iter().flatten().filter_map(|step| self.step_done(run, action, step)).last()
    }

    fn step_done(&mut self, run: &Run, action: &Action<'_>, step: Step) -> Option<Shown> {
        let session = self.session(run.instance);
        session.hue = hue_after(&step, session.hue);
        let raised = matches!(step, Step::DimAlternate(_)) && session.up || matches!(step, Step::OnAndStepUp(_));
        let scene = matches!(step, Step::Scene(..)).then_some(!run.lit || action.condition == Condition::Always);
        let target = step.target()?;
        if matches!(step, Step::StepDownAndOff(_)) {
            session.dimmed_off_by = Some(run.at);
        }
        let on = step.leaves_on().or(raised.then_some(true)).or(scene)?;
        self.memory.remember(target, on);
        self.session(run.instance).left(action.asked(), target, on);
        scene.is_none().then_some(Shown { instance: run.instance as u8, on })
    }
}

enum Move {
    Send(Transmit),
    Again,
    Done,
}

fn ask_lamp(run: &Run, action: &Action<'_>) -> Move {
    action.asked().map_or(Move::Done, |target| {
        let (frame, priority) = if run.stage == Stage::Presence {
            (presence_query(target), TRANSACTION_PRIORITY)
        } else {
            (level_query(target), KEY_COMMAND_PRIORITY)
        };
        Move::Send(Transmit { data: u32::from(frame), bits: FORWARD_16, priority, expects_answer: true })
    })
}
