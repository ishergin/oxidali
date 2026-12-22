use dali2rust_button_record::{Action, Condition, Source, Step, KEYS};

use crate::frame::{Reply, FORWARD_16, FORWARD_24};
use crate::lamps::{hue_after, level_query, lit_by_level, lit_by_presence, presence_query, unit, Course, LampMemory, Lit, Unit};
use crate::outbox::{Outcome, Transmit, KEY_COMMAND_PRIORITY, TRANSACTION_PRIORITY};
use crate::settings::Settings;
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
    verdict: Verdict,
    lit: Option<bool>,
    up: bool,
    hue: u8,
    until: Timer,
}

impl Session {
    const NEW: Self = Self { verdict: Verdict::Open, lit: None, up: false, hue: 0, until: Timer::STOPPED };

    fn restart(&mut self) {
        *self = Self { up: self.up, hue: self.hue, ..Self::NEW };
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
    at: u8,
    instance: u8,
    continues: bool,
    lit: bool,
    stage: Stage,
    wait: Timer,
    since: Micros,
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

    const fn is_waiting_for_time(&self, now: Micros) -> bool {
        self.wait.is_running() && !self.wait.expired(now)
    }

    fn enter(&mut self, stage: Stage, now: Micros) {
        self.stage = stage;
        self.since = now;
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
        self.attempts < MAX_ATTEMPTS && now.wrapping_sub(self.since) < MAX_AGE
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
    pub dropped: u16,
}

fn steps_at(action: &Action<'_>, lit: bool, step: u8) -> (Option<Step>, Option<Step>) {
    let mut steps = action.steps(lit).skip(usize::from(step));
    (steps.next(), steps.next())
}

impl Runner {
    pub const NEW: Self = Self {
        runs: [None; RUNS], sessions: [Session::NEW; KEYS], memory: LampMemory::EMPTY, next_id: 0, dropped: 0,
    };

    pub fn clear(&mut self) {
        self.runs = [None; RUNS];
        for session in &mut self.sessions {
            session.restart();
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.runs[0].is_none()
    }

    pub fn pressed(&mut self, instance: usize) {
        self.sessions[instance].restart();
    }

    pub fn turned(&mut self, instance: usize, now: Micros) {
        let session = &mut self.sessions[instance];
        if !session.until.is_running() || session.until.expired(now) {
            session.restart();
        }
        session.until = Timer::until(now.wrapping_add(TURN_PAUSE));
    }

    pub fn expire(&mut self, now: Micros) {
        for session in &mut self.sessions {
            if session.until.take_expired(now) {
                session.restart();
            }
        }
    }

    pub fn start(&mut self, at: u8, action: &Action<'_>, repeated: bool, now: Micros) {
        let index = usize::from(action.instance);
        if self.sessions[index].verdict == Verdict::Theirs {
            return;
        }
        let turned = matches!(action.source, Source::Knob(_));
        let continues = repeated || turned;
        if continues && self.waits_already(at) {
            return;
        }
        self.cut_pause(action.instance, now);
        let run = Run {
            id: self.next_id, at, instance: action.instance, continues, lit: true,
            stage: Stage::Controller { silent: false }, wait: Timer::STOPPED, since: now, attempts: 0,
        };
        self.next_id = self.next_id.wrapping_add(1);
        match self.runs.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => *slot = Some(run),
            None => self.dropped = self.dropped.wrapping_add(1),
        }
    }

    fn waits_already(&self, at: u8) -> bool {
        self.runs.iter().flatten().filter(|run| run.at == at && !run.in_transaction()).count() > 1
    }

    fn cut_pause(&mut self, instance: u8, now: Micros) {
        self.keep(|run| run.instance != instance || !run.is_waiting_for_time(now));
    }

    fn keep(&mut self, kept: impl Fn(&Run) -> bool) {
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
        self.keep(|run| may_act(run.instance));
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
            Stage::Controller { .. } => self.ask_controller(&run, &action, settings, now),
            Stage::Level | Stage::Presence => ask_lamp(&run, &action),
            Stage::Steps { step, frame, opening } => {
                let (current, following) = steps_at(&action, run.lit, step);
                match current {
                    None => self.finished(&run, &action),
                    Some(Step::Pause(time)) => self.pause(run.id, step, time, now),
                    Some(current) => self.send(&run, unit(current, following, self.course(&run)), frame, opening),
                }
            }
        }
    }

    fn course(&self, run: &Run) -> Course {
        let session = &self.sessions[usize::from(run.instance)];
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

    fn pause(&mut self, id: u8, step: u8, time: u16, now: Micros) -> Move {
        if let Some(run) = self.find(id) {
            run.wait = Timer::until(now.wrapping_add(Micros::from(time) * MILLISECOND));
            run.enter(Stage::Steps { step: step + 1, frame: 0, opening: false }, now.wrapping_add(Micros::from(time) * MILLISECOND));
        }
        Move::Again
    }

    fn finished(&mut self, run: &Run, action: &Action<'_>) -> Move {
        let left = action.steps(run.lit).filter_map(|step| step.leaves_on()).last();
        if let (Some(on), Some(target)) = (left, action.asked()) {
            self.memory.remember(target, on);
            self.sessions[usize::from(run.instance)].lit = Some(on);
        }
        Move::Done
    }

    fn ask_controller(&mut self, run: &Run, action: &Action<'_>, settings: &Settings, now: Micros) -> Move {
        let session = &mut self.sessions[usize::from(run.instance)];
        let Some(group) = settings.controllers_group() else {
            session.verdict = Verdict::Ours;
            return self.act(run, action, now);
        };
        match session.verdict {
            Verdict::Ours => self.act(run, action, now),
            Verdict::Theirs => Move::Done,
            Verdict::Open => Move::Send(Transmit {
                data: controller_question(group), bits: FORWARD_24, priority: QUESTION_PRIORITY, expects_answer: true,
            }),
        }
    }

    fn act(&mut self, run: &Run, action: &Action<'_>, now: Micros) -> Move {
        let known = self.sessions[usize::from(run.instance)].lit.filter(|_| run.continues);
        match (action.condition, known) {
            (Condition::Always, _) => self.decide(run, true, false, now),
            (_, Some(lit)) => self.decide(run, lit, false, now),
            (Condition::Remembered, None) => {
                let lit = action.asked().is_some_and(|target| self.memory.is_on(target));
                self.decide(run, lit, false, now);
            }
            (Condition::Lamp(_), None) => {
                if let Some(run) = self.find(run.id) {
                    run.enter(Stage::Level, now);
                }
            }
        }
        Move::Again
    }

    fn decide(&mut self, run: &Run, lit: bool, opening: bool, now: Micros) {
        let session = &mut self.sessions[usize::from(run.instance)];
        if session.lit.is_none() {
            session.up = !lit || !session.up;
        }
        session.lit = Some(lit);
        if let Some(run) = self.find(run.id) {
            run.lit = lit;
            run.enter(Stage::Steps { step: 0, frame: 0, opening }, now);
        }
    }

    pub fn transmitted(&mut self, id: u8, settings: &Settings, outcome: Outcome, now: Micros) -> Option<Shown> {
        let run = *self.find(id)?;
        let Outcome::Sent(answer) = outcome else {
            if !self.find(id).is_some_and(|run| run.lost(now)) {
                self.dropped = self.dropped.wrapping_add(1);
                self.drop_run(id);
            }
            return None;
        };
        let action = settings.action_at(run.at)?;
        match run.stage {
            Stage::Controller { silent } => self.controller_answered(&run, silent, answer, now),
            Stage::Level => {
                let lit = action.asked().map_or(Lit::Remembered, |target| lit_by_level(target, answer));
                self.lamp_answered(&run, &action, lit, now);
            }
            Stage::Presence => self.lamp_answered(&run, &action, lit_by_presence(answer), now),
            Stage::Steps { step, frame, opening } => return self.frame_sent(&run, &action, (step, frame, opening), now),
        }
        None
    }

    fn controller_answered(&mut self, run: &Run, silent: bool, answer: Reply, now: Micros) {
        let index = usize::from(run.instance);
        match (answer, silent) {
            (Reply::None, false) => {
                if let Some(run) = self.find(run.id) {
                    run.enter(Stage::Controller { silent: true }, now);
                }
            }
            (Reply::None, true) => self.sessions[index].verdict = Verdict::Ours,
            (Reply::Byte(_) | Reply::Violation, _) => {
                self.sessions[index].verdict = Verdict::Theirs;
                self.keep(|other| other.instance != run.instance || !matches!(other.stage, Stage::Controller { .. }));
            }
        }
    }

    fn lamp_answered(&mut self, run: &Run, action: &Action<'_>, lit: Lit, now: Micros) {
        match lit {
            Lit::Known(lit) => self.decide(run, lit, true, now),
            Lit::Remembered => {
                let lit = action.asked().is_some_and(|target| self.memory.is_on(target));
                self.decide(run, lit, true, now);
            }
            Lit::AskPresence => {
                if let Some(run) = self.find(run.id) {
                    run.stage = Stage::Presence;
                }
            }
        }
    }

    fn frame_sent(
        &mut self, run: &Run, action: &Action<'_>, (step, frame, opening): (u8, u8, bool), now: Micros,
    ) -> Option<Shown> {
        let (current, following) = steps_at(action, run.lit, step);
        let current = current?;
        let sent = unit(current, following, self.course(run));
        let kept = self.find(run.id)?;
        if frame + 1 < sent.len() {
            kept.stage = Stage::Steps { step, frame: frame + 1, opening };
            return None;
        }
        kept.enter(Stage::Steps { step: step + sent.steps, frame: 0, opening: false }, now);
        let session = &mut self.sessions[usize::from(run.instance)];
        session.hue = hue_after(&current, session.hue);
        let last = if sent.steps > 1 { following.unwrap_or(current) } else { current };
        let raised = matches!(last, Step::DimAlternate(_)) && session.up;
        let on = last.leaves_on().or(raised.then_some(true))?;
        if let Some(target) = last.target() {
            self.memory.remember(target, on);
            session.lit = if action.asked() == Some(target) { Some(on) } else { session.lit };
        }
        Some(Shown { instance: run.instance, on })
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
