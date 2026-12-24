use std::cell::Cell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

const FIRST_DRAW: u32 = 0x9E37_79B9;

thread_local! {
    static DRAWS: Cell<u32> = const { Cell::new(FIRST_DRAW) };
}

pub fn seed_draws(seed: u32) {
    DRAWS.set(seed.wrapping_mul(FIRST_DRAW) | 1);
}

pub fn draw() -> u32 {
    let mut state = DRAWS.get();
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    DRAWS.set(state);
    state
}

#[derive(Debug)]
struct Dismissed;

#[derive(Debug)]
enum Report {
    Sleeps(u64),
    Rests,
    Ended,
}

#[derive(Debug)]
pub struct Berth {
    now: AtomicU64,
    reports: SyncSender<Report>,
    turns: Mutex<Receiver<()>>,
}

impl Berth {
    #[must_use]
    pub fn now(&self) -> u64 {
        self.now.load(Ordering::Relaxed)
    }

    pub fn set_now(&self, now: u64) {
        self.now.store(now, Ordering::Relaxed);
    }

    pub fn sleep_until(&self, at: u64) {
        self.give_way(Report::Sleeps(at));
    }

    fn give_way(&self, report: Report) {
        let told = self.reports.send(report);
        let turn = self.turns.lock().unwrap_or_else(PoisonError::into_inner).recv();
        if told.is_err() || turn.is_err() {
            resume_unwind(Box::new(Dismissed));
        }
    }
}

pub type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

#[derive(Debug)]
pub struct Actor<S> {
    berth: Arc<Berth>,
    reports: Receiver<Report>,
    turns: Option<SyncSender<()>>,
    jobs: Option<Sender<Job<S>>>,
    thread: Option<JoinHandle<()>>,
    wake: Option<u64>,
}

fn act<S>(berth: &Arc<Berth>, seed: u32, build: impl FnOnce() -> S, jobs: &Receiver<Job<S>>) {
    seed_draws(seed);
    berth.give_way(Report::Rests);
    let mut stage = build();
    loop {
        match jobs.try_recv() {
            Ok(job) => job(&mut stage),
            Err(TryRecvError::Empty) => berth.give_way(Report::Rests),
            Err(TryRecvError::Disconnected) => return,
        }
    }
}

fn perform(berth: &Berth, play: impl FnOnce()) {
    let played = catch_unwind(AssertUnwindSafe(play));
    let _ = berth.reports.send(Report::Ended);
    if let Err(payload) = played {
        resume_unwind(payload);
    }
}

#[derive(Debug)]
pub struct Stage {
    berth: Arc<Berth>,
    reports: Receiver<Report>,
    turns: SyncSender<()>,
}

impl Stage {
    #[must_use]
    pub fn new(now: u64) -> Self {
        let (told, reports) = sync_channel(1);
        let (turns, turn) = sync_channel(1);
        let berth = Arc::new(Berth { now: AtomicU64::new(now), reports: told, turns: Mutex::new(turn) });
        Self { berth, reports, turns }
    }

    #[must_use]
    pub fn berth(&self) -> Arc<Berth> {
        Arc::clone(&self.berth)
    }

    pub fn open<S: 'static>(self, seed: u32, build: impl FnOnce() -> S + Send + 'static) -> Actor<S> {
        let Self { berth, reports, turns } = self;
        let (jobs, queue) = channel();
        let own = Arc::clone(&berth);
        let thread = std::thread::spawn(move || perform(&own, || act(&own, seed, build, &queue)));
        let mut actor =
            Actor { berth, reports, turns: Some(turns), jobs: Some(jobs), thread: Some(thread), wake: None };
        actor.hear_report();
        actor
    }
}

impl<S: 'static> Actor<S> {
    pub fn start(&mut self, now: u64, job: Job<S>) {
        let jobs = self.jobs.as_ref().expect("an actor takes jobs until it is dropped");
        assert!(jobs.send(job).is_ok(), "the actor lives");
        self.wake.get_or_insert(now);
    }

    #[must_use]
    pub const fn wake(&self) -> Option<u64> {
        self.wake
    }

    pub fn advance(&mut self, now: u64) {
        self.berth.set_now(now);
        if self.wake.is_none_or(|wake| now < wake) {
            return;
        }
        let turns = self.turns.as_ref().expect("an actor has turns until it is dropped");
        assert!(turns.send(()).is_ok(), "the actor lives");
        self.hear_report();
    }

    fn hear_report(&mut self) {
        match self.reports.recv() {
            Ok(Report::Sleeps(at)) => self.wake = Some(at),
            Ok(Report::Rests) => self.wake = None,
            Ok(Report::Ended) | Err(_) => self.fail(),
        }
    }

    fn fail(&mut self) {
        let thread = self.thread.take().expect("a thread that ended was not joined yet");
        match thread.join() {
            Err(payload) => resume_unwind(payload),
            Ok(()) => panic!("the actor left its stage"),
        }
    }
}

impl<S> Drop for Actor<S> {
    fn drop(&mut self) {
        self.turns = None;
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor() -> Actor<Arc<Berth>> {
        let stage = Stage::new(0);
        let berth = stage.berth();
        stage.open(1, move || berth)
    }

    #[test]
    fn a_job_runs_only_in_its_own_time() {
        let mut actor = actor();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        actor.start(5, Box::new(move |berth| {
            for wait in [10, 20] {
                log.lock().expect("log").push(berth.now());
                berth.sleep_until(berth.now() + wait);
            }
            log.lock().expect("log").push(berth.now());
        }));
        let mut now = 0;
        while let Some(wake) = actor.wake() {
            now = wake.max(now);
            actor.advance(now);
        }
        assert_eq!(*seen.lock().expect("log"), [5, 15, 35]);
    }

    #[test]
    #[should_panic(expected = "said on the stage")]
    fn a_failure_on_the_stage_reaches_the_test() {
        let mut actor = actor();
        actor.start(0, Box::new(|_| panic!("said on the stage")));
        actor.advance(0);
    }

    #[test]
    fn an_actor_dropped_in_its_sleep_ends_its_thread() {
        let mut actor = actor();
        let held = Arc::new(());
        let own = Arc::clone(&held);
        actor.start(0, Box::new(move |berth| {
            let _kept = own;
            berth.sleep_until(u64::MAX);
        }));
        actor.advance(0);
        assert_eq!(Arc::strong_count(&held), 2);
        drop(actor);
        assert_eq!(Arc::strong_count(&held), 1);
    }
}
