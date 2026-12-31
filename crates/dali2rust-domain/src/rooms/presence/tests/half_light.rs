use super::*;
use crate::rooms::{LampSet, RoomLamp};

const HALF: u64 = 30 * SECOND;
const LEFT: u64 = NOW + MINUTE;
const HALVED: u64 = LEFT + USUAL_HOLD;
const DARK: u64 = HALVED + FADE as u64 + HALF;

const fn at(id: u8) -> RoomLamp {
    RoomLamp { adapter_id: 0, id }
}

fn levels(ids: &[u8]) -> Levels {
    Levels { lamps: ids.iter().map(|id| (at(*id), 200)).collect(), channels: Vec::new() }
}

fn emptied() -> Hall {
    let mut hall = Hall::lit_by_a_sensor(&[pir(0)]);
    hall.0.does.half_light_s = 30;
    hall.hears(&pir(0), Heard::Nobody, LEFT);
    hall
}

fn halved() -> Hall {
    let mut hall = emptied();
    assert_eq!(hall.goes_out_at(), Some(HALVED));
    assert!(hall.0.takes_half_the_light_first());
    hall.0.halves(levels(&[1, 2]), FADE, HALVED);
    hall
}

fn dark() -> Hall {
    let mut hall = halved();
    hall.0.goes_out(levels(&[1, 2, 3]), DARK);
    hall.glows(Glow::Dark, DARK + SECOND);
    hall
}

#[test]
fn half_the_light_burns_its_time_after_the_lamps_have_faded_and_only_once() {
    let hall = halved();
    assert!(hall.0.is_half_lit());
    assert_eq!(hall.goes_out_at(), Some(DARK));
    assert!(!hall.0.takes_half_the_light_first(), "the next is the dark");
}

#[test]
fn a_room_without_a_half_light_or_with_lamps_nobody_knows_goes_out_at_once() {
    let mut hall = emptied();
    hall.0.does.half_light_s = 0;
    assert!(!hall.0.takes_half_the_light_first());
    let mut hall = emptied();
    hall.glows(Glow::Unknown, HALVED);
    assert!(!hall.0.takes_half_the_light_first());
    let mut hall = emptied();
    hall.0.goes_out(Levels::default(), HALVED);
    assert!(!hall.0.takes_half_the_light_first(), "a lamp that did not go out is told once more, not dimmed");
}

#[test]
fn anybody_brings_the_light_back_from_the_half() {
    for heard in [Heard::Somebody, Heard::StillSomebody] {
        let mut hall = halved();
        assert_eq!(hall.0.ends_the_half_light(HALVED + SECOND), None, "nobody yet");
        hall.hears(&pir(0), heard, HALVED + 2 * SECOND);
        assert_eq!(hall.0.ends_the_half_light(HALVED + 2 * SECOND), Some(levels(&[1, 2])));
        assert!(!hall.0.is_half_lit());
    }
    let mut hall = halved();
    hall.0.loses(|_| true, HALVED + SECOND);
    assert_eq!(hall.0.ends_the_half_light(HALVED + SECOND), Some(levels(&[1, 2])), "nobody knows whether it is empty");
}

#[test]
fn a_sensor_that_never_says_nobody_brings_the_light_back_from_the_half() {
    let mut hall = Hall::lit_by_a_sensor(&[only_motion()]);
    hall.0.halves(levels(&[1, 2]), FADE, NOW + USUAL_HOLD);
    assert_eq!(hall.0.ends_the_half_light(NOW + USUAL_HOLD + SECOND), None, "nobody yet");
    let moved_at = NOW + USUAL_HOLD + 3 * SECOND;
    hall.hears(&only_motion(), Heard::Somebody, moved_at);
    assert_eq!(hall.0.ends_the_half_light(moved_at), Some(levels(&[1, 2])));
    assert_eq!(hall.goes_out_at(), Some(moved_at + USUAL_HOLD));
}

#[test]
fn a_lamp_somebody_took_in_the_half_light_is_left_to_them() {
    let mut hall = halved();
    let touched_at = HALVED + 5 * SECOND;
    hall.0.is_touched_in(&LampSet::one(at(2)), touched_at);
    assert!(hall.0.is_half_light_touched());
    assert_eq!(hall.goes_out_at(), None);
    assert_eq!(hall.0.ends_the_half_light(touched_at + SECOND - 1), None, "the hand may not have finished");
    hall.0.is_touched_in(&LampSet::one(at(3)), touched_at + SECOND - 1);
    assert_eq!(hall.0.ends_the_half_light(touched_at + SECOND), None);
    assert_eq!(hall.0.ends_the_half_light(touched_at + 2 * SECOND), Some(levels(&[1])));
    assert_eq!(hall.goes_out_at(), Some(touched_at + SECOND - 1 + USUAL_HOLD), "counted from the hand");
}

#[test]
fn a_hand_that_puts_out_or_lights_forgets_the_half() {
    for end in [Presence::is_put_out, Presence::is_touched, Presence::is_put_out_with_the_house, Presence::takes_over] {
        let mut hall = halved();
        end(&mut hall.0, HALVED + SECOND);
        assert!(!hall.0.is_half_lit());
        assert_eq!(hall.0.leaves_the_half_light(), None);
    }
}

#[test]
fn whoever_comes_within_a_minute_of_the_dark_gets_the_same_light() {
    let mut hall = dark();
    assert!(hall.hears(&pir(0), Heard::Somebody, DARK + MINUTE));
    let back = hall.0.comes_back(DARK + MINUTE).expect("the light comes back");
    assert_eq!(back.lamps, levels(&[1, 2, 3]).lamps, "what the half remembered, then what burnt");
    assert_eq!(hall.0.comes_back(DARK + MINUTE), None, "once");
    let mut hall = dark();
    hall.hears(&pir(0), Heard::Somebody, DARK + MINUTE + 1);
    assert_eq!(hall.0.comes_back(DARK + MINUTE + 1), None, "a minute is over");
}

#[test]
fn a_light_put_out_by_hand_or_still_burning_does_not_come_back() {
    let mut hall = dark();
    hall.0.is_put_out(DARK + 2 * SECOND);
    assert_eq!(hall.0.comes_back(DARK + 3 * SECOND), None);
    let mut hall = halved();
    hall.0.goes_out(levels(&[1]), DARK);
    assert_eq!(hall.0.comes_back(DARK + OURS_FOR_MS), None, "the lamps did not go out");
    let mut hall = dark();
    hall.0.loses(|_| true, DARK + 2 * SECOND);
    hall.0.was_told_before(&pir(0), Heard::Somebody, DARK + 2 * SECOND);
    assert_eq!(hall.0.comes_back(DARK + 3 * SECOND), None, "they sit in the dark");
}

#[test]
fn a_light_whose_levels_nobody_knew_does_not_come_back_as_nothing() {
    let mut hall = emptied();
    hall.0.goes_out(Levels::default(), HALVED);
    hall.glows(Glow::Dark, HALVED + SECOND);
    hall.hears(&pir(0), Heard::Somebody, HALVED + 2 * SECOND);
    assert_eq!(hall.0.comes_back(HALVED + 2 * SECOND), None);
    assert!(hall.0.may_light(HALVED + 2 * SECOND), "the table says what to light");
}

#[test]
fn whoever_moves_while_the_lamps_are_going_out_gets_the_light_back() {
    let mut hall = halved();
    hall.0.goes_out(levels(&[1]), DARK);
    hall.hears(&pir(0), Heard::Somebody, DARK + SECOND);
    assert!(hall.0.comes_back(DARK + SECOND).is_some(), "the registry has not heard of the dark yet");
    hall.0.is_lit_again(FADE, DARK + SECOND);
    hall.glows(Glow::Dark, DARK + 2 * SECOND);
    hall.glows(Glow::Lit, DARK + 3 * SECOND);
    assert!(hall.0.guards_the_light(DARK + 3 * SECOND), "the dark and the light were both ours");
    hall.glows(Glow::Dark, DARK + 4 * SECOND);
    assert!(!hall.0.may_light(DARK + 5 * MINUTE), "and this dark is not");
}

#[test]
fn a_dark_that_comes_too_late_is_somebody_elses() {
    let mut hall = halved();
    hall.0.goes_out(levels(&[1]), DARK);
    hall.0.is_lit_again(FADE, DARK + SECOND);
    hall.glows(Glow::Dark, DARK + SECOND + OURS_FOR_MS);
    assert!(!hall.0.may_light(DARK + 5 * MINUTE));
}

#[test]
fn a_light_made_by_hand_is_by_hand_again_when_it_comes_back() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.turns_to(Column::Night, NOW);
    hall.0.is_touched(NOW);
    hall.glows(Glow::Lit, NOW + 100);
    hall.hears(&pir(0), Heard::Nobody, LEFT);
    hall.0.goes_out(levels(&[1]), HALVED);
    hall.glows(Glow::Dark, HALVED + SECOND);
    let moved_at = HALVED + 2 * SECOND;
    hall.hears(&pir(0), Heard::Somebody, moved_at);
    assert!(hall.0.comes_back(moved_at).is_some());
    hall.0.is_lit_again(FADE, moved_at);
    hall.glows(Glow::Lit, moved_at + SECOND);
    hall.hears(&pir(0), Heard::Nobody, moved_at + MINUTE);
    assert_eq!(hall.goes_out_at(), Some(moved_at + MINUTE + USUAL_HOLD), "not the two minutes of the night");
}

#[test]
fn a_nightlight_the_sensor_lit_is_its_own_again_when_the_light_comes_back() {
    let mut hall = Hall::with(&[pir(0)]);
    hall.hears(&pir(0), Heard::Somebody, NOW);
    hall.0.lights(FADE, true, NOW);
    hall.glows(Glow::Lit, NOW + 100);
    hall.hears(&pir(0), Heard::Nobody, LEFT);
    hall.0.goes_out(levels(&[1]), HALVED);
    hall.glows(Glow::Dark, HALVED + SECOND);
    assert!(!hall.0.minds_nightlights());
    hall.hears(&pir(0), Heard::Somebody, HALVED + 2 * SECOND);
    assert!(hall.0.comes_back(HALVED + 2 * SECOND).is_some());
    assert!(hall.0.minds_nightlights());
}
