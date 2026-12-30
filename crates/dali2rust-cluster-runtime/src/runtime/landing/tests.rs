use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use dali2rust_bus::BusFrame;
use dali2rust_contracts::msg::{
    BusCommandPayload, ColorMode, ColorValue, LevelPreset, LevelTransition, LightSetpoint, PowerState,
};
use dali2rust_domain::registry::ClusterSettingsView;

use crate::frame::{LightVerb, RecallScope, SourceClass};

use super::super::execute::tests::{group, level, rig_with, scene, Rig, CHANNEL, SCENE};
use super::*;

const NOW_MS: u32 = u32::MAX - 10;
const PATIENCE: Duration = Duration::from_secs(2);
const LOCAL_GROUP: u8 = 3;
const LOCAL_SCENE: u8 = 9;
const FIRST: u8 = 0;
const SECOND: u8 = 1;
const OWN: Way = Way::Here(Gate::Own);
const HEARD: Way = Way::Here(Gate::Accepting);

fn node() -> Rig {
    let settings = ClusterSettingsView { accept_all_lamps: true, ..ClusterSettingsView::default() };
    rig_with(vec![group(0, LOCAL_GROUP, true), scene(0, LOCAL_SCENE, true)], settings)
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
    assert_eq!(landing.land_at(FIRST, &command(1, at(60)), HEARD, NOW_MS.wrapping_add(CONTEST_MS - 1)), None);
    assert!(landing.land_at(FIRST, &command(2, at(70)), HEARD, NOW_MS.wrapping_add(CONTEST_MS)).is_some());
    assert_eq!(levels(&rig, 2), [Some(50), Some(70)]);
}

#[test]
fn a_late_setpoint_of_another_channel_is_none_of_the_newer_one_s_business() {
    let rig = node();
    let landing = landing(&rig);
    let elsewhere = crate::frame::RecordRef { number: CHANNEL.number + 1, ..CHANNEL };
    let action = Action::Light { target: Target::Channel(elsewhere), verb: LightVerb::Setpoint(level(9)) };
    landing.land_at(SECOND, &command(5, action), Way::ByAnother, NOW_MS);
    assert!(landing.land_at(FIRST, &command(1, at(60)), HEARD, NOW_MS).is_some());
    assert_eq!(levels(&rig, 1), [Some(60)]);
}

#[test]
fn a_late_step_is_lost_to_a_newer_level_and_a_step_is_never_run_twice() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(5, at(50)), HEARD, NOW_MS);
    assert_eq!(landing.land_at(FIRST, &command(4, step()), HEARD, NOW_MS), None);
    landing.land_at(FIRST, &command(6, step()), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(7, step()), Way::Already, NOW_MS);
    let recall = to_channel(LightVerb::Transition(LevelTransition::RecallMaxLevel));
    landing.land_at(SECOND, &command(5, recall), HEARD, NOW_MS);
    assert_eq!(rig.published(3).len(), 3, "the level, one step, the recall");
    assert_eq!(rig.read(|c| &c.commands_run_again_total), 0);
}

#[test]
fn a_command_the_wire_s_owner_runs_is_only_followed_by_what_this_node_ran_after_it() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(SECOND, &command(3, at(200)), OWN, NOW_MS);
    assert_eq!(landing.land_at(FIRST, &command(3, at(50)), Way::ByAnother, NOW_MS), None);
    assert_eq!(levels(&rig, 2), [Some(200), Some(200)]);
    landing.land_at(FIRST, &command(4, at(70)), Way::ByAnother, NOW_MS);
    rig.published(0);
}

#[test]
fn a_forwarded_command_is_run_again_only_after_a_neighbour_s_command_crossed_it() {
    let rig = node();
    let landing = landing(&rig);
    landing.land_at(FIRST, &command(1, at(10)), Way::Already, NOW_MS);
    landing.land_at(FIRST, &command(2, at(20)), Way::Already, NOW_MS);
    rig.published(0);
    landing.land_at(SECOND, &command(3, at(30)), HEARD, NOW_MS);
    landing.land_at(FIRST, &command(4, at(40)), Way::Already, NOW_MS);
    assert_eq!(levels(&rig, 2), [Some(30), Some(40)]);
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
        line.note(Landed { place, command: command(place.order, action), way: OWN, at_ms: NOW_MS });
    }
    assert_eq!((line.landed.len(), line.landed.capacity()), (RECENT_COMMANDS, room));
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Lamp {
    level: String,
    colour: String,
}

impl Lamp {
    fn obey(&mut self, payload: &BusCommandPayload) {
        match payload {
            BusCommandPayload::DaliSetTargetStateCommand(command) => self.set(&command.setpoint),
            BusCommandPayload::DaliRecallLevelPresetCommand(command) => self.level = format!("{:?}", command.preset),
            BusCommandPayload::DaliRecallSceneCommand(_) => {
                *self = Self { level: "scene".to_owned(), colour: "scene".to_owned() };
            }
            other => panic!("{other:?} is no command of the contest"),
        }
    }

    fn set(&mut self, setpoint: &LightSetpoint) {
        if let Some(level) = setpoint.dapc_level() {
            self.level = level.to_string();
        }
        if setpoint.states_color() {
            self.colour = format!("{:?}", setpoint.color);
        }
    }
}

struct Contest {
    rig: Rig,
    taken: u32,
}

#[derive(Clone, Copy)]
enum Turn<'a> {
    OnWire(&'a Command),
    Land(u8, &'a Command, Way),
}

impl Contest {
    fn published(&mut self) -> Vec<BusCommandPayload> {
        let queued = self.rig.counters.commands_executed_total.load(Relaxed);
        let count = queued.wrapping_sub(core::mem::replace(&mut self.taken, queued));
        (0..count)
            .map(|_| match self.rig.commands.recv_timeout(PATIENCE).expect("a queued command arrives") {
                BusFrame::Command(command) => command.payload.clone(),
                other => panic!("{other:?} on the command channel"),
            })
            .collect()
    }

    fn after(&mut self, turns: &[Turn<'_>]) -> Lamp {
        let landing = landing(&self.rig);
        for turn in turns {
            match turn {
                Turn::OnWire(command) => drop(self.rig.execution.execute(&command.action, Stamp::of(command), Gate::Own)),
                Turn::Land(node, command, way) => drop(landing.land_at(*node, command, *way, NOW_MS)),
            }
        }
        let mut lamp = Lamp::default();
        self.published().iter().for_each(|payload| lamp.obey(payload));
        lamp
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
    let of_all = |verb: &LightVerb| Action::Light { target: Target::All, verb: verb.clone() };
    let recalls = [RecallScope::Node, RecallScope::Channel(CHANNEL)].map(|scope| Action::RecallScene { scene: SCENE, scope });
    verbs.iter().map(of_all).chain(verbs.iter().cloned().map(to_channel)).chain(recalls).collect()
}

fn courses<'a>(own: (u8, &'a Command), other: (u8, &'a Command)) -> Vec<Vec<Turn<'a>>> {
    let (ran, run) = (Turn::Land(own.0, own.1, Way::Already), Turn::Land(own.0, own.1, OWN));
    let heard = Turn::Land(other.0, other.1, HEARD);
    let mut courses = vec![vec![run, heard], vec![heard, run], vec![Turn::OnWire(own.1), ran, heard]];
    if own.1.order > other.1.order {
        courses.push(vec![Turn::OnWire(own.1), heard, ran]);
    }
    courses
}

#[test]
fn whatever_two_nodes_command_at_once_and_in_whatever_course_every_wire_ends_the_same() {
    let mut contest = Contest { rig: node(), taken: 0 };
    for (one, other) in contestants().iter().flat_map(|one| contestants().into_iter().map(move |other| (one.clone(), other))) {
        for (of_first, of_second) in [(1, 1), (1, 2), (2, 1)] {
            let (first, second) = (command(of_first, one.clone()), command(of_second, other.clone()));
            let bystander = [Turn::Land(FIRST, &first, HEARD), Turn::Land(SECOND, &second, HEARD)];
            let wanted = contest.after(&bystander);
            let reversed = vec![bystander[1], bystander[0]];
            let of_the_first = courses((FIRST, &first), (SECOND, &second));
            let of_the_second = courses((SECOND, &second), (FIRST, &first));
            for (at, course) in of_the_first.into_iter().chain(of_the_second).chain([reversed]).enumerate() {
                assert_eq!(contest.after(&course), wanted, "course {at} of {first:?} against {second:?}");
            }
        }
    }
}
