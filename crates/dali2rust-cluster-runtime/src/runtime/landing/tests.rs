use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, PublishResult};
use dali2rust_contracts::bus::build_confirmation_envelope_with_product_error;
use dali2rust_contracts::msg::{
    BusCommandPayload, ColorMode, ColorValue, DaliTargetScope, DeliveryStatus, ErrorCode, LevelPreset, LevelTransition, LightSetpoint,
    Origin, PowerState,
};
use dali2rust_contracts::{cluster_correlation, is_cluster_repeat};
use dali2rust_domain::registry::ClusterSettingsView;
use dali2rust_test_support::try_wait_until;

use crate::frame::{Action, LightVerb, RecallScope, RecordRef};

use super::super::execute::tests::{group, group_of, level, rig_with, scene, Parts, Rig, Settings, CHANNEL, SCENE};
use super::super::hold::ForeignHold;
use super::super::incoming::CommandIntake;
use super::*;

const NOW_MS: u32 = u32::MAX - 10;
const PATIENCE: Duration = Duration::from_secs(2);
const LOCAL_GROUP: u8 = 3;
const LOCAL_SCENE: u8 = 9;
const ELSEWHERE: RecordRef = RecordRef { number: CHANNEL.number + 1, ..CHANNEL };
const GROUP_ELSEWHERE: u8 = 4;
const FIRST: u8 = 0;
const SECOND: u8 = 1;
const OWN: Way = Way::Here(Gate::Own);
const HEARD: Way = Way::Here(Gate::Accepting);

fn node() -> Rig {
    let settings = ClusterSettingsView { accept_all_lamps: true, ..ClusterSettingsView::default() };
    rig_with(vec![group(0, LOCAL_GROUP, true), group_of(ELSEWHERE, GROUP_ELSEWHERE), scene(0, LOCAL_SCENE, true)], settings)
}

fn landing(rig: &Rig) -> CommandLanding {
    CommandLanding::new(Arc::clone(&rig.execution), Arc::clone(&rig.counters))
}

fn command(order: u32, action: Action) -> Command {
    Command { action, source: SourceClass::Operator, hold_hcl: true, executed_on_wire: None, chain_depth: 0, order }
}

fn to_channel(verb: LightVerb) -> Action {
    Action::Light { target: Target::Channel(CHANNEL), verb }
}

fn to(channel: RecordRef, verb: LightVerb) -> Action {
    Action::Light { target: Target::Channel(channel), verb }
}

fn at(value: u8) -> Action {
    to_channel(LightVerb::Setpoint(level(value)))
}

fn step() -> Action {
    to_channel(LightVerb::Transition(LevelTransition::StepUp))
}

fn red() -> Option<ColorValue> {
    Some(ColorValue { mode: ColorMode::Rgb, r: u8::MAX, ..ColorValue::default() })
}

fn colour_only() -> LightSetpoint {
    LightSetpoint { power: PowerState::Unknown, level: None, color: red() }
}

fn colour() -> Action {
    to_channel(LightVerb::Setpoint(colour_only()))
}

const fn on() -> LightSetpoint {
    LightSetpoint { power: PowerState::On, level: None, color: None }
}

fn levels(rig: &Rig, count: usize) -> Vec<Option<u8>> {
    let commands = rig.published(count).into_iter();
    commands
        .map(|command| match command.payload {
            BusCommandPayload::DaliSetTargetStateCommand(setpoint) => setpoint.setpoint.level,
            _ => None,
        })
        .collect()
}

#[test]
fn of_two_setpoints_given_at_once_every_node_ends_at_the_one_of_the_higher_node() {
    let (first, second) = (node(), node());
    let (of_first, of_second) = (command(1, at(50)), command(1, at(200)));
    let on_first = landing(&first);
    on_first.land_at(FIRST, &of_first, OWN, NOW_MS);
    on_first.land_at(SECOND, &of_second, HEARD, NOW_MS + 5);
    let on_second = landing(&second);
    on_second.land_at(SECOND, &of_second, OWN, NOW_MS);
    assert_eq!(on_second.land_at(FIRST, &of_first, HEARD, NOW_MS + 5), None);
    assert_eq!(levels(&first, 2), [Some(50), Some(200)]);
    assert_eq!(levels(&second, 1), [Some(200)]);
    assert_eq!(second.read(|c| &c.commands_overtaken_total), 1);
    assert_eq!(first.read(|c| &c.commands_overtaken_total), 0);
}

#[test]
fn a_command_given_after_the_others_were_heard_runs_whatever_the_number_of_its_node() {
    let rig = node();
    let landing = landing(&rig);
    landing.hear(7);
    landing.land_at(SECOND, &command(7, at(50)), HEARD, NOW_MS);
    let next = landing.next_order();
    assert_eq!(next, 8);
    landing.land_at(FIRST, &command(next, at(200)), OWN, NOW_MS + 1);
    assert_eq!(levels(&rig, 2), [Some(50), Some(200)]);
}

#[test]
fn a_node_that_heard_nothing_yet_is_obeyed_once_the_contest_is_over() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(500, at(50)), HEARD, NOW_MS);
    landing.ran_at(0, NOW_MS);
    assert_eq!(landing.land_at(FIRST, &command(1, at(60)), HEARD, NOW_MS.wrapping_add(CONTEST_MS - 1)), None);
    assert!(landing.land_at(FIRST, &command(2, at(70)), HEARD, NOW_MS.wrapping_add(CONTEST_MS)).is_some());
    assert_eq!(levels(&rig, 2), [Some(50), Some(70)]);
}

#[test]
fn a_late_setpoint_of_another_channel_is_none_of_the_newer_one_s_business() {
    let rig = node();
    let landing = landing(&rig);
    let action = to(ELSEWHERE, LightVerb::Setpoint(level(9)));
    landing.land_at(SECOND, &command(5, action), HEARD, NOW_MS);
    assert!(landing.land_at(FIRST, &command(1, at(60)), HEARD, NOW_MS).is_some());
    assert_eq!(levels(&rig, 2), [Some(9), Some(60)]);
}

#[test]
fn a_late_step_is_lost_to_a_newer_level_and_a_step_runs_again_only_after_a_level_that_undid_it() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(5, at(50)), HEARD, NOW_MS);
    assert_eq!(landing.land_at(FIRST, &command(4, step()), HEARD, NOW_MS), None);
    landing.ran_at(0, NOW_MS);
    landing.land_at(FIRST, &command(6, step()), HEARD, NOW_MS);
    forwarded(&landing, 7, step());
    assert_eq!(rig.published(2).len(), 2, "the level and one step");
    let recall = to_channel(LightVerb::Transition(LevelTransition::RecallMaxLevel));
    landing.land_at(SECOND, &command(6, recall), HEARD, NOW_MS);
    assert_eq!(rig.published(2).len(), 2, "the recall and the step after it");
    assert_eq!(rig.read(|c| &c.commands_run_again_total), 1);
}

#[test]
fn a_step_is_not_doubled_behind_a_command_that_may_have_left_the_level_as_it_was() {
    let recall = Action::RecallScene { scene: SCENE, scope: RecallScope::Node };
    for late in [colour(), to_channel(LightVerb::Setpoint(on())), recall] {
        let rig = node();
        let landing = landing(&rig);
        landing.land_at(SECOND, &command(5, step()), HEARD, NOW_MS);
        assert!(landing.land_at(FIRST, &command(4, late.clone()), HEARD, NOW_MS).is_some());
        rig.published(2);
        assert_eq!(rig.read(|c| &c.commands_run_again_total), 0, "{late:?}");
    }
}

#[test]
fn a_colour_and_a_level_run_again_behind_each_other_because_each_stops_the_other_s_fade() {
    for (newer, older, ran) in [(at(50), colour(), [Some(50), None, Some(50)]), (colour(), at(50), [None, Some(50), None])] {
        let rig = node();
        let landing = landing(&rig);
        landing.land_at(SECOND, &command(5, newer), HEARD, NOW_MS);
        landing.land_at(FIRST, &command(4, older), HEARD, NOW_MS);
        assert_eq!(levels(&rig, 3), ran);
    }
}

#[test]
fn lamps_switched_on_without_a_level_are_switched_on_again_behind_an_older_off() {
    let rig = node();
    let landing = landing(&rig);
    let off = LightSetpoint::from_level(0, None);
    landing.land_at(SECOND, &command(5, to_channel(LightVerb::Setpoint(on()))), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(4, to_channel(LightVerb::Setpoint(off))), HEARD, NOW_MS);
    assert_eq!(levels(&rig, 3), [None, Some(0), None]);
}

#[test]
fn a_level_run_again_is_followed_by_the_step_that_came_after_it() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(5, at(50)), HEARD, NOW_MS);
    landing.land_at(SECOND, &command(6, step()), HEARD, NOW_MS);
    let coloured = to_channel(LightVerb::Setpoint(LightSetpoint { color: red(), ..level(120) }));
    landing.land_at(FIRST, &command(4, coloured), HEARD, NOW_MS);
    assert_eq!(levels(&rig, 5), [Some(50), None, Some(120), Some(50), None]);
}

#[test]
fn a_command_run_again_is_followed_by_every_newer_one_that_still_waits() {
    let rig = node();
    let landing = landing(&rig);
    let coloured = |value| to_channel(LightVerb::Setpoint(LightSetpoint { color: red(), ..level(value) }));
    landing.land_at(FIRST, &command(1, to_channel(LightVerb::Setpoint(colour_only()))), OWN, NOW_MS);
    let turn = landing.ran_now();
    landing.land_at(SECOND, &command(3, at(50)), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(4, coloured(120)), Way::Already(turn), NOW_MS);
    landing.land_at(FIRST, &command(2, coloured(9)), Way::Already(turn), NOW_MS);
    assert_eq!(levels(&rig, 6), [None, Some(50), Some(120), Some(9), Some(50), Some(120)]);
}

#[test]
fn commands_of_one_place_stay_in_the_order_they_came_in() {
    let rig = node();
    let landing = landing(&rig);
    let coloured = to_channel(LightVerb::Setpoint(LightSetpoint { color: red(), ..level(120) }));
    landing.land_at(SECOND, &command(0, coloured), HEARD, NOW_MS);
    landing.land_at(SECOND, &command(0, at(50)), HEARD, NOW_MS);
    assert_eq!(levels(&rig, 2), [Some(120), Some(50)]);
    assert_eq!(rig.read(|c| &c.commands_run_again_total), 0);
}

#[test]
fn a_command_run_again_says_so_to_the_line() {
    let rig = node();
    let landing = landing(&rig);
    let recall = to_channel(LightVerb::Transition(LevelTransition::RecallMaxLevel));
    landing.land_at(SECOND, &command(5, recall), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(4, at(80)), HEARD, NOW_MS);
    let repeats: Vec<bool> = rig.published(3).iter().map(|command| is_cluster_repeat(command.meta.correlation_id)).collect();
    assert_eq!(repeats, [false, false, true]);
}

#[test]
fn what_is_over_is_forgotten_without_waiting_for_another_command() {
    let rig = node();
    let landing = landing(&rig);
    forwarded(&landing, 1, at(10));
    landing.prune(NOW_MS.wrapping_add(CONTEST_MS - 1));
    assert_eq!(landing.line().landed.len(), 1);
    landing.prune(NOW_MS.wrapping_add(CONTEST_MS));
    assert!(landing.line().landed.is_empty());
}

#[test]
fn a_command_the_wire_s_owner_runs_is_only_followed_by_what_this_node_ran_after_it() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(3, at(200)), OWN, NOW_MS);
    assert_eq!(landing.land_at(FIRST, &command(3, at(50)), Way::ByAnother, NOW_MS), None);
    assert_eq!(levels(&rig, 2), [Some(200), Some(200)]);
    landing.land_at(FIRST, &command(4, at(70)), Way::ByAnother, NOW_MS);
    landing.ran_now();
    forwarded(&landing, 5, at(90));
    forwarded(&landing, 6, step());
    rig.published(0);
}

#[test]
fn a_command_the_wire_s_owner_runs_may_have_come_after_the_frame_this_node_hears_of_next() {
    for (newer, again) in [(at(90), [Some(90), Some(20)].as_slice()), (step(), &[])] {
        let rig = node();
        let landing = landing(&rig);
        landing.land_at(SECOND, &command(4, at(70)), Way::ByAnother, NOW_MS);
        forwarded(&landing, 5, newer);
        forwarded(&landing, 6, at(20));
        assert_eq!(levels(&rig, again.len()), again);
    }
}

#[test]
fn a_command_the_wire_s_owner_runs_is_remembered_no_longer_than_the_contest() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(6, at(70)), Way::ByAnother, NOW_MS);
    assert!(landing.land_at(FIRST, &command(5, at(50)), HEARD, NOW_MS.wrapping_add(CONTEST_MS)).is_some());
    assert_eq!(levels(&rig, 1), [Some(50)]);
}

#[test]
fn a_command_the_wire_s_owner_runs_after_the_hand_s_is_followed_by_the_hand_s() {
    let rig = node();
    let landing = landing(&rig);
    let turn = landing.ran_now();
    landing.land_at(SECOND, &command(3, at(200)), Way::ByAnother, NOW_MS);
    landing.land_at(FIRST, &command(4, at(50)), Way::Already(turn), NOW_MS);
    assert_eq!(levels(&rig, 1), [Some(50)]);
}

fn forwarded(landing: &CommandLanding, order: u32, action: Action) {
    landing.land_at(FIRST, &command(order, action), Way::Already(landing.ran_now()), NOW_MS);
}

#[test]
fn a_forwarded_command_is_run_again_behind_a_neighbour_s_older_one_that_still_waits() {
    let rig = node();
    let landing = landing(&rig);
    forwarded(&landing, 1, at(10));
    landing.land_at(SECOND, &command(2, at(30)), HEARD, NOW_MS);
    forwarded(&landing, 3, at(20));
    assert_eq!(levels(&rig, 2), [Some(30), Some(20)]);
    landing.ran_at(1, NOW_MS);
    assert_eq!(rig.read(|c| &c.commands_run_again_total), 1);
}

#[test]
fn a_forwarded_command_that_ran_after_a_neighbour_s_is_not_run_again_over_the_next_one_of_the_hand() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(1, at(200)), HEARD, NOW_MS);
    landing.ran_at(0, NOW_MS);
    forwarded(&landing, 2, at(50));
    forwarded(&landing, 3, at(80));
    assert_eq!(levels(&rig, 1), [Some(200)]);
}

#[test]
fn a_command_waiting_to_be_sent_keeps_the_turn_it_had_on_the_wire() {
    let rig = node();
    let landing = landing(&rig);
    let turn = landing.ran_now();
    landing.land_at(SECOND, &command(1, at(200)), HEARD, NOW_MS);
    landing.ran_at(0, NOW_MS);
    landing.land_at(FIRST, &command(2, at(50)), Way::Already(turn), NOW_MS);
    assert_eq!(levels(&rig, 2), [Some(200), Some(50)]);
}

const LATE_MS: u32 = NOW_MS.wrapping_add(2 * CONTEST_MS);

#[test]
fn a_neighbour_s_command_that_waited_long_for_the_line_is_still_followed_by_the_newer_one() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(1, at(200)), HEARD, NOW_MS);
    let turn = landing.ran_now();
    landing.land_at(FIRST, &command(2, at(50)), Way::Already(turn), LATE_MS);
    assert_eq!(levels(&rig, 2), [Some(200), Some(50)]);
}

#[test]
fn the_contest_with_a_command_that_waited_long_counts_from_when_it_ran() {
    let rig = node();
    let landing = landing(&rig);
    let turn = landing.ran_now();
    landing.land_at(SECOND, &command(1, at(200)), HEARD, NOW_MS);
    landing.ran_at(0, LATE_MS);
    landing.land_at(FIRST, &command(2, at(50)), Way::Already(turn), LATE_MS.wrapping_add(CONTEST_MS - 1));
    assert_eq!(levels(&rig, 2), [Some(200), Some(50)]);
}

#[test]
fn a_command_nobody_heard_of_again_is_not_waited_for_without_end() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(5, at(200)), HEARD, NOW_MS);
    let older = command(4, at(50));
    assert_eq!(landing.land_at(FIRST, &older, HEARD, NOW_MS.wrapping_add(LONGEST_QUEUE_MS - 1)), None);
    assert!(landing.land_at(FIRST, &older, HEARD, NOW_MS.wrapping_add(LONGEST_QUEUE_MS)).is_some());
}

#[test]
fn a_command_folded_into_the_next_one_ran_when_that_one_did() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(1, colour()), HEARD, NOW_MS);
    landing.land_at(SECOND, &command(2, at(30)), HEARD, NOW_MS);
    landing.ran_at(1, NOW_MS);
    forwarded(&landing, 3, colour());
    assert_eq!(levels(&rig, 2), [None, Some(30)]);
    assert_eq!(rig.read(|c| &c.commands_run_again_total), 0);
}

#[test]
fn a_command_that_stops_the_schedules_is_not_lost_to_a_newer_one_of_a_schedule() {
    let rig = node();
    let landing = landing(&rig);
    let of_the_schedule = Command { source: SourceClass::Hcl, ..command(5, at(50)) };
    landing.land_at(SECOND, &of_the_schedule, HEARD, NOW_MS);
    landing.land_at(FIRST, &command(4, at(200)), HEARD, NOW_MS);
    let ran: Vec<_> = rig.published(3).into_iter().map(|command| match command.payload {
        BusCommandPayload::DaliSetTargetStateCommand(state) => (state.setpoint.level, state.hold_hcl),
        other => panic!("{other:?}"),
    }).collect();
    assert_eq!(ran, [(Some(50), true), (Some(200), true), (Some(50), true)]);
}

#[test]
fn a_command_the_line_refused_stands_in_nobody_s_way() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(5, at(50)), HEARD, NOW_MS);
    landing.refused(0);
    assert!(landing.land_at(FIRST, &command(4, at(200)), HEARD, NOW_MS).is_some());
    assert_eq!(levels(&rig, 2), [Some(50), Some(200)]);
}

#[test]
fn a_command_displaced_in_the_line_by_the_hand_still_stands_before_an_older_one() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(5, at(50)), HEARD, NOW_MS);
    landing.line().ran(0..=0, NOW_MS);
    assert_eq!(landing.land_at(FIRST, &command(4, at(200)), HEARD, NOW_MS), None);
    assert_eq!(levels(&rig, 1), [Some(50)]);
}

#[test]
fn a_command_the_line_displaced_has_run_and_one_it_refused_has_not() {
    let (parts, settings) = (vec![group(0, LOCAL_GROUP, true)], ClusterSettingsView::default());
    for (code, remembered) in [(ErrorCode::Superseded, vec![Turn::Ran(1)]), (ErrorCode::Conflict, Vec::new())] {
        let rig = rig_with(parts.clone(), settings.clone());
        let (_host, publisher, confirmations) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_confirmations(1));
        let intake = CommandIntake {
            publisher: publisher.clone(),
            bus_id: BusId(1),
            execution: Arc::clone(&rig.execution),
            settings: Arc::new(Settings(settings.clone())),
            parts: Arc::new(Parts(parts.clone())),
            confirmations,
            hold: Arc::new(ForeignHold::new()),
            landing: Arc::new(landing(&rig)),
        };
        intake.landing.land_at(SECOND, &command(5, at(50)), HEARD, NOW_MS);
        let error = Some((code, "told by the line"));
        let answer = build_confirmation_envelope_with_product_error(cluster_correlation(0, false), DeliveryStatus::ExecutionFailed, 0, 0, error);
        assert_eq!(publisher.try_publish(BusChannel::Confirmations, BusFrame::confirmation(answer)), PublishResult::Queued);
        let heard = || {
            intake.drain_confirmations();
            rig.read(|c| &c.commands_rejected_total) == 1
        };
        assert!(try_wait_until(heard, PATIENCE), "{code:?}");
        let turns: Vec<Turn> = intake.landing.line().landed.iter().map(|landed| landed.turn).collect();
        assert_eq!(turns, remembered, "{code:?}");
    }
}

#[test]
fn a_newer_command_to_all_lamps_leaves_an_older_one_to_a_channel_undone_only_where_it_ran() {
    let to_all = |order| command(order, Action::Light { target: Target::All, verb: LightVerb::Setpoint(LightSetpoint::from_level(0, None)) });
    let (taking, refusing) = (node(), rig_with(vec![group(0, LOCAL_GROUP, true)], ClusterSettingsView::default()));
    let on_taking = landing(&taking);
    on_taking.land_at(SECOND, &to_all(5), HEARD, NOW_MS);
    assert_eq!(on_taking.land_at(FIRST, &command(4, at(80)), HEARD, NOW_MS), None);
    assert_eq!(levels(&taking, 1), [Some(0)]);
    let on_refusing = landing(&refusing);
    on_refusing.land_at(SECOND, &to_all(5), HEARD, NOW_MS);
    assert!(on_refusing.land_at(FIRST, &command(4, at(80)), HEARD, NOW_MS).is_some());
    assert_eq!(levels(&refusing, 1), [Some(80)]);
}

#[test]
fn several_newer_commands_run_again_in_their_own_order_and_not_in_the_one_they_arrived_in() {
    let rig = node();
    let landing = landing(&rig);
    let preset = |transition| to_channel(LightVerb::Transition(transition));
    landing.land_at(SECOND, &command(5, preset(LevelTransition::RecallMaxLevel)), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(4, preset(LevelTransition::RecallMinLevel)), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(3, at(80)), HEARD, NOW_MS);
    let presets: Vec<_> = rig
        .published(6)
        .into_iter()
        .map(|command| match command.payload {
            BusCommandPayload::DaliRecallLevelPresetCommand(recall) => Some(recall.preset),
            _ => None,
        })
        .collect();
    let (max, min) = (Some(LevelPreset::MaxLevel), Some(LevelPreset::MinLevel));
    assert_eq!(presets, [max, min, max, None, min, max]);
}

#[test]
fn the_line_never_holds_more_than_its_room() {
    let mut line = LandingLine::new();
    let room = line.landed.capacity();
    for number in 0..=u8::MAX {
        let record = crate::frame::RecordRef { number, ..CHANNEL };
        let action = Action::Light { target: Target::Channel(record), verb: LightVerb::Setpoint(level(1)) };
        let place = Place { order: u32::from(number), node: FIRST };
        line.note(Landed { place, command: command(place.order, action), gate: None, turn: Turn::Ran(0), at_ms: NOW_MS });
    }
    assert_eq!((line.landed.len(), line.landed.capacity()), (RECENT_COMMANDS, room));
}

const LAMPS: [u8; 2] = [LOCAL_GROUP, GROUP_ELSEWHERE];
const NODES: usize = 3;
const PAIR_COURSES: usize = 12;
const CROWD_COURSES: u64 = 1500;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        const MULTIPLIER: u64 = 6_364_136_223_846_793_005;
        const INCREMENT: u64 = 1_442_695_040_888_963_407;
        const UPPER_HALF: u32 = 33;
        self.0 = self.0.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
        (self.0 >> UPPER_HALF) as usize % sides
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Lamp {
    level: String,
    steps: u32,
    colour: String,
}

impl Lamp {
    fn take_level(&mut self, level: String) {
        (self.level, self.steps) = (level, 0);
    }

    fn set(&mut self, setpoint: &LightSetpoint) {
        if let Some(level) = setpoint.dapc_level() {
            self.take_level(level.to_string());
        }
        if setpoint.states_color() {
            self.colour = format!("{:?}", setpoint.color);
        }
    }

    fn obey(&mut self, payload: &BusCommandPayload) {
        match payload {
            BusCommandPayload::DaliSetTargetStateCommand(command) => self.set(&command.setpoint),
            BusCommandPayload::DaliRecallLevelPresetCommand(command) => self.take_level(format!("{:?}", command.preset)),
            BusCommandPayload::DaliStepCommand(_) => self.steps += 1,
            BusCommandPayload::DaliRecallSceneCommand(_) => {
                *self = Self { level: "scene".to_owned(), steps: self.steps, colour: "scene".to_owned() };
            }
            other => panic!("{other:?} is no command of the contest"),
        }
    }
}

fn reaches(payload: &BusCommandPayload, lamp: u8) -> bool {
    let (scope, group) = match payload {
        BusCommandPayload::DaliSetTargetStateCommand(command) => (command.scope, command.group_id),
        BusCommandPayload::DaliRecallLevelPresetCommand(command) => (command.scope, command.group_id),
        BusCommandPayload::DaliRecallSceneCommand(command) => (command.scope, command.group_id),
        BusCommandPayload::DaliStepCommand(command) => (command.scope, command.group_id),
        other => panic!("{other:?} is no command of the contest"),
    };
    scope == DaliTargetScope::Broadcast || group == lamp
}

struct Queued {
    payload: BusCommandPayload,
    number: u32,
    repeat: bool,
    given_by_hand: Option<Action>,
}

impl Queued {
    fn setpoint_over(&self, earlier: &Self) -> Option<LightSetpoint> {
        let (BusCommandPayload::DaliSetTargetStateCommand(own), BusCommandPayload::DaliSetTargetStateCommand(before)) =
            (&self.payload, &earlier.payload)
        else {
            return None;
        };
        let of_one_key = (own.scope, own.group_id, self.repeat) == (before.scope, before.group_id, earlier.repeat);
        let mut both = before.setpoint.clone();
        both.merge_from(&own.setpoint);
        (of_one_key && own.scope != DaliTargetScope::Broadcast).then_some(both)
    }

    fn restates(&self, earlier: &Self) -> bool {
        let BusCommandPayload::DaliSetTargetStateCommand(own) = &self.payload else { return false };
        self.setpoint_over(earlier).is_some_and(|both| both == own.setpoint)
    }

    fn carry(&mut self, earlier: &Self) -> bool {
        let both = self.setpoint_over(earlier).filter(|_| self.given_by_hand.is_some() == earlier.given_by_hand.is_some());
        let (Some(both), BusCommandPayload::DaliSetTargetStateCommand(own)) = (both, &mut self.payload) else { return false };
        own.setpoint = both;
        true
    }

    fn is_a_step(&self) -> bool {
        matches!(self.payload, BusCommandPayload::DaliStepCommand(_))
    }
}

struct Node {
    rig: Rig,
    landing: CommandLanding,
    taken: u32,
    wire: VecDeque<Queued>,
    to_forward: VecDeque<(Action, u32)>,
    heard: Vec<(u8, Command)>,
    lamps: [Lamp; LAMPS.len()],
}

impl Node {
    fn new() -> Self {
        let rig = node();
        let (landing, lamps) = (landing(&rig), Default::default());
        Self { rig, landing, taken: 0, wire: VecDeque::new(), to_forward: VecDeque::new(), heard: Vec::new(), lamps }
    }

    fn forget(&mut self) {
        self.landing = landing(&self.rig);
        self.lamps = Default::default();
    }

    fn queue(&mut self, given_by_hand: Option<&Action>) {
        let queued = self.rig.counters.commands_executed_total.load(Relaxed);
        while self.taken != queued {
            let BusFrame::Command(command) = self.rig.commands.recv_timeout(PATIENCE).expect("a queued command arrives") else {
                panic!("another kind on the command channel");
            };
            let number = cluster_number(command.meta.correlation_id).expect("a command of the cluster");
            let repeat = is_cluster_repeat(command.meta.correlation_id);
            self.wire.push_back(Queued { payload: command.payload.clone(), number, repeat, given_by_hand: given_by_hand.cloned() });
            self.taken = self.taken.wrapping_add(1);
        }
    }

    fn give_by_hand(&mut self, action: &Action) {
        let hand = Stamp { hold_hcl: true, origin: Origin::Api, repeat: false };
        self.rig.execution.execute(action, hand, Gate::Own);
        self.queue(Some(action));
    }

    fn command_the_cluster(&mut self, number: u8, action: Action) -> (u8, Command) {
        let sent = command(self.landing.next_order(), action);
        self.landing.land_at(number, &sent, OWN, NOW_MS);
        self.queue(None);
        (number, sent)
    }

    fn run_one(&mut self, dice: &mut Dice) {
        let Some(front) = self.wire.pop_front() else { return };
        if self.wire.iter().take_while(|later| !later.is_a_step()).any(|later| later.restates(&front)) {
            if front.given_by_hand.is_none() && dice.roll(2) == 0 {
                self.landing.line().ran(front.number..=front.number, NOW_MS);
            }
            return;
        }
        if front.given_by_hand.is_none() && self.wire.front_mut().is_some_and(|next| next.carry(&front)) {
            return;
        }
        for (lamp, group) in self.lamps.iter_mut().zip(LAMPS) {
            if reaches(&front.payload, group) {
                lamp.obey(&front.payload);
            }
        }
        match front.given_by_hand {
            Some(action) => self.to_forward.push_back((action, self.landing.ran_now())),
            None => self.landing.ran_at(front.number, NOW_MS),
        }
        self.queue(None);
    }

    fn forward_one(&mut self, number: u8) -> Option<(u8, Command)> {
        let (action, turn) = self.to_forward.pop_front()?;
        let sent = command(self.landing.next_order(), action);
        self.landing.land_at(number, &sent, Way::Already(turn), NOW_MS);
        self.queue(None);
        Some((number, sent))
    }

    fn hear_one(&mut self, dice: &mut Dice) {
        if self.heard.is_empty() {
            return;
        }
        let (from, command) = self.heard.swap_remove(dice.roll(self.heard.len()));
        self.landing.hear(command.order);
        self.landing.land_at(from, &command, HEARD, NOW_MS);
        self.queue(None);
    }

    fn busy(&self) -> bool {
        !(self.wire.is_empty() && self.to_forward.is_empty() && self.heard.is_empty())
    }
}

struct Crowd {
    nodes: Vec<Node>,
}

impl Crowd {
    fn of(nodes: usize) -> Self {
        Self { nodes: (0..nodes).map(|_| Node::new()).collect() }
    }

    fn tell(&mut self, sent: Option<(u8, Command)>) {
        let Some((from, command)) = sent else { return };
        for (_, node) in self.nodes.iter_mut().enumerate().filter(|(at, _)| *at != usize::from(from)) {
            node.heard.push((from, command.clone()));
        }
    }

    fn step(&mut self, given: &mut Vec<(usize, Action)>, dice: &mut Dice) {
        const DEEDS: usize = 5;
        let at = dice.roll(self.nodes.len());
        let node = &mut self.nodes[at];
        let number = u8::try_from(at).expect("a small crowd");
        let next = given.iter().position(|(of, _)| *of == at);
        let sent = match (dice.roll(DEEDS), next) {
            (0, Some(next)) => Some(node.command_the_cluster(number, given.remove(next).1)),
            (1, Some(next)) => {
                node.give_by_hand(&given.remove(next).1);
                None
            }
            (2, _) => {
                node.hear_one(dice);
                None
            }
            (3, _) => node.forward_one(number),
            _ => {
                node.run_one(dice);
                None
            }
        };
        self.tell(sent);
    }

    fn settle(&mut self, given: &[(usize, Action)], dice: &mut Dice) -> Vec<[Lamp; LAMPS.len()]> {
        const PATIENT_STEPS: usize = 5_000;
        self.nodes.iter_mut().for_each(Node::forget);
        let mut left = given.to_vec();
        for _ in 0..PATIENT_STEPS {
            self.step(&mut left, dice);
            if left.is_empty() && !self.nodes.iter().any(Node::busy) {
                return self.nodes.iter().map(|node| node.lamps.clone()).collect();
            }
        }
        panic!("the nodes never settled after {given:?}");
    }
}

fn contestants() -> Vec<Action> {
    let verbs = [
        LightVerb::Setpoint(level(50)),
        LightVerb::Setpoint(level(200)),
        LightVerb::Setpoint(LightSetpoint::from_level(0, None)),
        LightVerb::Setpoint(colour_only()),
        LightVerb::Setpoint(LightSetpoint { color: red(), ..level(120) }),
        LightVerb::Transition(LevelTransition::RecallMaxLevel),
    ];
    let steps = [to_channel(LightVerb::Transition(LevelTransition::StepUp)), to(ELSEWHERE, LightVerb::Transition(LevelTransition::StepUp))];
    let of_all = |verb: &LightVerb| Action::Light { target: Target::All, verb: verb.clone() };
    let elsewhere = to(ELSEWHERE, LightVerb::Setpoint(level(90)));
    let recalls = [RecallScope::Node, RecallScope::Channel(CHANNEL)].map(|scope| Action::RecallScene { scene: SCENE, scope });
    verbs.iter().map(of_all).chain(verbs.iter().cloned().map(to_channel)).chain(recalls).chain([elsewhere]).chain(steps).collect()
}

fn agree(lamps: &[[Lamp; LAMPS.len()]]) -> bool {
    lamps.windows(2).all(|pair| pair[0] == pair[1])
}

#[test]
fn whatever_two_nodes_command_at_once_and_in_whatever_course_every_wire_ends_the_same() {
    let (mut pair, mut dice) = (Crowd::of(2), Dice(1));
    for (one, other) in contestants().iter().flat_map(|one| contestants().into_iter().map(move |other| (one.clone(), other))) {
        for course in 0..PAIR_COURSES {
            let given = [(0, one.clone()), (1, other.clone())];
            let lamps = pair.settle(&given, &mut dice);
            assert!(agree(&lamps), "course {course} of {given:?}: {lamps:?}");
        }
    }
}

#[test]
fn whatever_three_nodes_command_at_once_every_wire_ends_the_same() {
    const MOST_COMMANDS: usize = 6;
    let (mut crowd, actions) = (Crowd::of(NODES), contestants());
    for seed in 0..CROWD_COURSES {
        let mut dice = Dice(seed);
        let commands = 2 + dice.roll(MOST_COMMANDS - 1);
        let given: Vec<_> = (0..commands).map(|_| (dice.roll(NODES), actions[dice.roll(actions.len())].clone())).collect();
        let lamps = crowd.settle(&given, &mut dice);
        assert!(agree(&lamps), "seed {seed}, {given:?}: {lamps:?}");
    }
}
