use super::*;

const TIMING: PresenceTiming = PresenceTiming::every_ms(1_000);
const START_MS: u32 = 50_000;

const fn turn(flag: bool, heard: bool, unheard: bool, now_ms: u32) -> HelloTurn {
    HelloTurn { flag, heard, unheard, now_ms, timing: TIMING }
}

fn sent(flag: bool) -> HelloPlan {
    let mut plan = HelloPlan::default();
    plan.note_sent(flag, START_MS);
    plan
}

#[test]
fn a_node_that_has_not_spoken_since_it_began_running_says_hello() {
    assert!(HelloPlan::default().due(turn(false, false, false, START_MS)));
    let mut stopped = sent(true);
    stopped.stop();
    assert!(stopped.due(turn(true, false, false, START_MS + 1)), "leaving running forgets the last hello");
}

#[test]
fn a_changed_setting_is_said_at_once() {
    assert!(sent(false).due(turn(true, false, false, START_MS + 1)));
    assert!(!sent(true).due(turn(true, false, false, START_MS + 1)));
}

#[test]
fn a_heard_hello_is_answered_unless_this_node_spoke_within_a_period() {
    let period_ms = TIMING.pulse_period_ms();
    assert!(!sent(true).due(turn(true, true, false, START_MS + period_ms - 1)), "an answer to an answer would never end");
    assert!(sent(true).due(turn(true, true, false, START_MS + period_ms)));
    assert!(!sent(true).due(turn(true, false, false, START_MS + 10 * period_ms)), "nothing heard, nothing said");
}

#[test]
fn a_live_node_whose_flag_was_never_heard_is_asked_once_a_liveness_window() {
    let liveness_ms = TIMING.liveness_ms();
    assert!(!sent(false).due(turn(false, false, true, START_MS + liveness_ms - 1)));
    assert!(sent(false).due(turn(false, false, true, START_MS + liveness_ms)));
}

#[test]
fn news_heard_within_a_period_of_this_node_s_hello_is_answered_once_the_period_ends() {
    let period_ms = TIMING.pulse_period_ms();
    let mut plan = sent(true);
    plan.hear(true, false);
    assert!(!plan.due(turn(true, false, false, START_MS + period_ms - 1)), "not before the period ends");
    assert!(plan.due(turn(true, false, false, START_MS + period_ms)), "the debt outlives the turn that heard it");
    plan.note_sent(true, START_MS + period_ms);
    assert!(!plan.due(turn(true, false, false, START_MS + 10 * period_ms)), "an answer pays the debt");
}

#[test]
fn a_hello_that_begins_a_run_is_owed_an_answer_even_with_a_known_flag() {
    let period_ms = TIMING.pulse_period_ms();
    let mut plan = sent(true);
    plan.hear(false, false);
    assert!(!plan.due(turn(true, false, false, START_MS + period_ms)), "an answer to this node's hello owes nothing");
    plan.hear(false, true);
    assert!(plan.due(turn(true, false, false, START_MS + period_ms)), "a node that just began has heard nothing of this one");
}
