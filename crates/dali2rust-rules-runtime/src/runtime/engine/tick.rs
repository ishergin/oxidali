use super::activate::wake;
use super::counters::bump;
use super::exec::{run, ExecEnv, Job};
use super::hearing::{sun_is_missed, Occasion};
use super::outcome::ActivationOutcome;
use super::wheel::reads_the_clock;

#[inline(never)]
pub(crate) fn service(env: &mut ExecEnv<'_>, out: &mut Vec<ActivationOutcome>) {
    env.vol.light_seen.forget_the_silent(env.world);
    resume_continuations(env, out);
    fire_timers(env, out);
    fire_periods(env, out);
    fire_schedules(env, out);
}

fn resume_continuations(env: &mut ExecEnv<'_>, out: &mut Vec<ActivationOutcome>) {
    let before = env.vol.wheel.last_suspended();
    while let Some(held) = env.vol.wheel.take_due_continuation(env.world.now_ms, before) {
        bump(&mut env.counters.continuations_fired);
        let job = Job::resumed(held, env);
        out.push(run(env, job));
    }
}

fn fire_timers(env: &mut ExecEnv<'_>, out: &mut Vec<ActivationOutcome>) {
    let now = env.world.now_ms;
    for timer in env.vol.wheel.due_timers(now) {
        if env.vol.wheel.take_due_timer(&timer.name, now) {
            wake(env, &Occasion::TimerFired(&timer.name), out);
        }
    }
}

fn fire_periods(env: &mut ExecEnv<'_>, out: &mut Vec<ActivationOutcome>) {
    for period in env.vol.wheel.take_due_periods(env.world.now_ms) {
        wake(env, &Occasion::PeriodOver(&period), out);
    }
}

fn fire_schedules(env: &mut ExecEnv<'_>, out: &mut Vec<ActivationOutcome>) {
    let walked = env.vol.wheel.walk_the_clock(env.world.wall.as_ref());
    if !reads_the_clock(env.book.rules()) {
        return;
    }
    if env.world.wall.is_none() || (walked.is_some() && sun_is_missed(env.book.rules(), env.world)) {
        bump(&mut env.counters.ticks_time_unsynced);
    }
    if let Some(minutes) = walked {
        wake(env, &Occasion::Minutes(minutes), out);
    }
}
