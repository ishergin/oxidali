mod support;

use dali2rust_contracts::msg::{KeyAddress, StepKind};
use dali2rust_domain::registry::LevelLimits;
use dali2rust_domain::dali::ses::line_time::{unit_ms, COLOUR_FRAMES};
use dali2rust_domain::key_actions::{KeyAction, KeyEffect, KeyGesture, KeyTarget};
use dali2rust_rules_model::{InputRef, LampRef, LightTarget};
use dali2rust_rules_runtime::{
    ChangeOrigin, Effect, Engine, EngineInput, GroupState, InputEventKind, InputState, KnobAction, LampState, LightVerb, WorldSnapshot,
};
use support::cluster::{known_cluster, world, CHANNEL};

const SHORT: u8 = 5;
const KNOB: u8 = 0;
const PUSH: u8 = 1;
const GROUP: u8 = 3;
const CENTRE: u16 = 512;
const ABSOLUTE_INPUT: u8 = 2;
const REPORT_MS: u64 = 100;
const LEVELS_PER_DETENT: u8 = 8;
const LIMITS: (u16, u16) = (2_700, 6_500);

#[derive(Clone)]
struct Room {
    lamps: Vec<(u8, bool, Option<u8>, Option<u16>)>,
    limits: Vec<(u8, u8, u8)>,
    counts_detents: bool,
    has_push: bool,
    is_absent: bool,
    active: bool,
}

impl Room {
    fn lit(levels: &[(u8, u8)]) -> Self {
        let lamps = levels.iter().map(|(id, level)| (*id, *level > 0, Some(*level), None)).collect();
        Self { lamps, limits: Vec::new(), counts_detents: true, has_push: true, is_absent: false, active: true }
    }

    fn within(self, limits: &[(u8, u8, u8)]) -> Self {
        Self { limits: limits.to_vec(), ..self }
    }

    fn limits_of(&self, id: u8) -> LevelLimits {
        let limits = self.limits.iter().find(|limits| limits.0 == id);
        limits.map_or_else(LevelLimits::default, |&(_, min, max)| LevelLimits::known(Some(min), Some(max)))
    }

    fn at(&self, now_ms: u64) -> WorldSnapshot {
        let lamps = self.lamps.iter().map(|&(id, is_on, level, cct_kelvin)| LampState {
            adapter_id: 0,
            id: u16::from(id),
            is_on,
            level,
            cct_kelvin,
            last_level: level,
            bound: true,
            power_known: level.is_some(),
            limits: self.limits_of(id),
        });
        let any_on = self.lamps.iter().any(|lamp| lamp.1);
        let group = GroupState {
            adapter_id: 0,
            id: u16::from(GROUP),
            any_on,
            all_off: !any_on,
            members: self.lamps.iter().fold(0, |mask, lamp| mask | 1 << lamp.0),
            power_known: true,
        };
        let input = InputState {
            adapter_id: 0,
            short_address: SHORT,
            instance_number: KNOB,
            instance_type: Some(ABSOLUTE_INPUT),
            occupied: None,
            light: None,
            position: None,
            last_event_age_ms: None,
            counts_detents: self.counts_detents,
            has_push: self.has_push,
            is_absent: self.is_absent,
            acts_itself: false,
        };
        let world = WorldSnapshot { controller_active: self.active, ..WorldSnapshot::empty(now_ms) };
        world.with_view(|view| {
            view.lamps.extend(lamps);
            view.groups.push(group);
            view.inputs.push(input);
        })
    }
}

struct Bench {
    engine: Engine,
    room: Room,
    now_ms: u64,
    sent: Vec<(u64, LightTarget, LightVerb)>,
    recentred: usize,
    ingress_full: bool,
    refused: Vec<u64>,
}

impl Bench {
    fn new(room: Room, actions: &[(KeyGesture, KeyEffect)]) -> Self {
        let mut engine = Engine::new(0);
        engine.set_knobs(actions.iter().map(|(gesture, effect)| knob(*gesture, effect.clone())).collect());
        Self { engine, room, now_ms: 10_000, sent: Vec::new(), recentred: 0, ingress_full: false, refused: Vec::new() }
    }

    fn hear(&mut self, input: EngineInput<'_>) {
        let world = self.room.at(self.now_ms);
        for outcome in self.engine.handle(input, &world) {
            assert_eq!(outcome.partial, None);
            let refused: Vec<usize> = if self.ingress_full { (0..outcome.effects.len()).collect() } else { Vec::new() };
            self.engine.published(&outcome, &refused, &world);
            if self.ingress_full {
                self.refused.push(self.now_ms);
                continue;
            }
            for effect in outcome.effects {
                match effect {
                    Effect::Light { target, verb, hold_hcl: true } => self.sent.push((self.now_ms, target, verb)),
                    Effect::KnobRecentre { .. } => self.recentred += 1,
                    other => panic!("{other:?}"),
                }
            }
        }
    }

    fn wait(&mut self, duration: u64) {
        let end = self.now_ms + duration;
        while let Some(due) = self.engine.next_deadline_ms().filter(|due| *due <= end) {
            self.now_ms = due.max(self.now_ms);
            self.hear(EngineInput::Tick);
        }
        self.now_ms = end;
    }

    fn position(&mut self, value: u16) {
        self.hear(event(KNOB, InputEventKind::PositionChanged, value));
        self.wait(REPORT_MS);
    }

    fn verbs(&self) -> Vec<LightVerb> {
        self.sent.iter().map(|(_, _, verb)| *verb).collect()
    }

    fn last(&self) -> Option<LightVerb> {
        self.sent.last().map(|(_, _, verb)| *verb)
    }
}

fn knob(gesture: KeyGesture, effect: KeyEffect) -> KnobAction {
    knob_of(gesture, KeyTarget::Group { adapter_id: 0, id: GROUP }, effect)
}

fn knob_of(gesture: KeyGesture, target: KeyTarget, effect: KeyEffect) -> KnobAction {
    knob_on(gesture, vec![target], effect)
}

fn knob_on(gesture: KeyGesture, targets: Vec<KeyTarget>, effect: KeyEffect) -> KnobAction {
    let action = KeyAction { targets, effect };
    action.check(gesture).expect("a knob may do this");
    let key = KeyAddress { registry_adapter_id: 0, short_address: SHORT, instance_number: KNOB, gesture: gesture.code() };
    KnobAction::of(&key, &action).expect("an action of a knob")
}

fn event(instance: u8, kind: InputEventKind, value: u16) -> EngineInput<'static> {
    EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(SHORT),
        instance_number: Some(instance),
        instance_type: Some(if instance == KNOB { ABSOLUTE_INPUT } else { 1 }),
        instance_groups: [None; 3],
        kind,
        value,
    }
}

fn dimmer(room: Room) -> Bench {
    Bench::new(room, &[(KeyGesture::Turn, KeyEffect::TurnBrightness)])
}

fn white() -> KeyEffect {
    KeyEffect::TurnTemperature { from_kelvin: LIMITS.0, to_kelvin: LIMITS.1 }
}

const fn level(level: u8) -> LightVerb {
    LightVerb::Level { level }
}

fn lamp(id: u8) -> LightTarget {
    LightTarget::Lamp(LampRef { adapter_id: 0, id: u16::from(id) })
}

#[test]
fn a_fast_turn_sends_ten_levels_a_second_at_most_and_the_last_one() {
    let mut bench = dimmer(Room::lit(&[(1, 10), (2, 10)]));
    for detent in 1..=30u16 {
        bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + detent));
        bench.wait(20);
    }
    bench.wait(1_000);
    assert_eq!(bench.last(), Some(level(10 + 30 * LEVELS_PER_DETENT)));
    assert!(bench.sent.len() <= 7, "{:?}", bench.sent);
    assert!(bench.sent.windows(2).all(|pair| pair[1].0 - pair[0].0 >= REPORT_MS), "{:?}", bench.sent);
}

#[test]
fn a_repeated_a_lost_and_an_impossible_position_make_no_jump() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(CENTRE + 1);
    bench.position(CENTRE + 1);
    assert_eq!(bench.verbs(), [level(108)]);
    bench.position(CENTRE + 4);
    assert_eq!(bench.last(), Some(level(132)), "two lost reports are made up for by the next one");
    bench.position(CENTRE + 200);
    assert_eq!(bench.last(), Some(level(132)));
    bench.position(CENTRE + 201);
    assert_eq!(bench.last(), Some(level(140)));
}

#[test]
fn the_first_position_ever_heard_far_from_the_centre_only_tells_where_the_knob_is() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(700);
    assert_eq!(bench.verbs(), []);
    bench.position(699);
    assert_eq!(bench.verbs(), [level(92)]);
}

#[test]
fn a_turn_after_a_pause_starts_from_the_level_the_lamps_have_now() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(CENTRE + 1);
    bench.wait(2_000);
    bench.room = Room::lit(&[(1, 40)]);
    bench.position(CENTRE + 2);
    assert_eq!(bench.verbs(), [level(108), level(48)]);
}

#[test]
fn after_a_pause_one_report_moves_four_detents_at_most() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(CENTRE + 1);
    bench.wait(2_000);
    bench.position(CENTRE + 40);
    assert_eq!(bench.last(), Some(level(132)));
}

#[test]
fn saved_settings_put_the_position_back_to_the_centre() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(CENTRE + 2);
    bench.position(CENTRE + 12);
    let before = bench.sent.len();
    bench.hear(EngineInput::ButtonSettingsChanged { adapter_id: 0, short_address: SHORT });
    bench.position(CENTRE - 1);
    assert_eq!(bench.sent.len(), before + 1);
    assert_eq!(bench.last(), Some(level(92)), "one detent from what the registry says");
}

#[test]
fn a_far_position_is_recentred_when_the_turn_is_over_and_only_by_the_active_controller() {
    for (active, recentred) in [(true, 1), (false, 0)] {
        let mut bench = dimmer(Room { active, ..Room::lit(&[(1, 100)]) });
        bench.position(CENTRE + 255);
        bench.wait(5_000);
        assert_eq!(bench.recentred, 0);
        bench.position(CENTRE + 256);
        bench.wait(1_000);
        assert_eq!(bench.recentred, 0, "the turn may go on");
        bench.wait(5_000);
        assert_eq!(bench.recentred, recentred);
        assert_eq!(bench.engine.next_deadline_ms(), None);
        let before = bench.sent.len();
        bench.position(CENTRE - 1);
        assert_eq!((bench.sent.len(), bench.last()), (before + 1, Some(level(92))));
    }
}

fn reported_every_second(bench: &mut Bench, position: u16) {
    for _ in 0..60 {
        bench.wait(900);
        bench.position(position);
    }
}

#[test]
fn a_position_reported_again_by_the_timer_is_neither_a_turn_nor_the_end_of_a_pause() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(CENTRE + 1);
    reported_every_second(&mut bench, CENTRE + 1);
    bench.room = Room::lit(&[(1, 40)]);
    reported_every_second(&mut bench, CENTRE + 1);
    bench.position(CENTRE + 2);
    assert_eq!(bench.verbs(), [level(108), level(48)]);
    bench.position(CENTRE + 60);
    bench.position(CENTRE + 120);
    bench.position(CENTRE + 180);
    bench.position(CENTRE + 240);
    bench.position(CENTRE + 300);
    reported_every_second(&mut bench, CENTRE + 300);
    assert_eq!(bench.recentred, 1);
}

#[test]
fn the_first_report_after_a_pause_never_turns_the_light_the_other_way() {
    for (before, recentres, after, expected) in [
        (256, 1, 5, Some(132)),
        (256, 1, -5, Some(68)),
        (-256, 1, 5, Some(132)),
        (256, 1, 60, Some(132)),
        (256, 1, 0, None),
        (256, 1, 257, Some(108)),
        (256, 1, 255, Some(92)),
        (8, 0, 2, Some(68)),
        (-8, 0, -2, Some(132)),
        (3, 0, -3, Some(68)),
        (200, 0, 3, None),
        (-200, 0, -1, None),
    ] {
        let mut bench = dimmer(Room::lit(&[(1, 100)]));
        let at = |by: i16| CENTRE.saturating_add_signed(by);
        bench.position(at(before));
        bench.wait(5_000);
        assert_eq!(bench.recentred, recentres);
        bench.sent.clear();
        bench.position(at(after));
        assert_eq!(bench.verbs(), Vec::from_iter(expected.map(level)), "{before} then {after}");
    }
}

fn recentred_at(position: u16) -> Bench {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(position);
    bench.wait(1_600);
    assert_eq!(bench.recentred, 1);
    bench
}

fn verbs_of(bench: &mut Bench, positions: &[i16]) -> Vec<LightVerb> {
    bench.sent.clear();
    positions.iter().for_each(|by| bench.position(CENTRE.saturating_add_signed(*by)));
    bench.verbs()
}

#[test]
fn a_detent_back_before_the_recentre_lands_does_not_cost_the_next_one() {
    let mut bench = recentred_at(CENTRE + 256);
    assert_eq!(verbs_of(&mut bench, &[255, 1, 2]), [level(92), level(100), level(108)]);
}

#[test]
fn the_centre_is_no_start_any_more_after_a_report_only_it_explains() {
    let mut bench = recentred_at(CENTRE + 256);
    assert_eq!(verbs_of(&mut bench, &[3, 1]), [level(124), level(108)]);
}

#[test]
fn a_position_with_two_opposite_readings_moves_nothing_and_the_knob_is_whole_again_once_the_recentre_is_over() {
    let knob = InputRef { adapter_id: 0, device_short_address: SHORT, instance_number: KNOB };
    let answered = [Some(true), Some(false), None];
    for answer in answered {
        let mut bench = recentred_at(CENTRE - 256);
        verbs_of(&mut bench, &[-200, -150, -100, -40]);
        bench.wait(2_000);
        match answer {
            Some(true) => bench.engine.recentre_taken(knob, bench.now_ms),
            Some(false) => bench.engine.recentre_refused(knob, bench.now_ms),
            None => bench.wait(10_000),
        }
        bench.room = Room::lit(&[(1, 100)]);
        assert_eq!(verbs_of(&mut bench, &[-1]), [], "39 forward or one back: {answer:?}");
        assert_eq!(verbs_of(&mut bench, &[-2, -1]), [level(92), level(100)], "{answer:?}");
    }
}

#[test]
fn a_turn_near_the_centre_before_the_recentre_is_answered_goes_the_way_both_readings_agree_on() {
    let mut bench = recentred_at(CENTRE - 256);
    verbs_of(&mut bench, &[-200, -150, -100, -40]);
    bench.wait(2_000);
    assert_eq!(verbs_of(&mut bench, &[-1, -3]), [level(84)]);

    let mut bench = recentred_at(CENTRE - 256);
    verbs_of(&mut bench, &[-200, -150, -100, -40]);
    bench.wait(2_000);
    assert_eq!(verbs_of(&mut bench, &[2]), [level(116)]);
}

#[test]
fn a_button_that_is_gone_is_not_asked_and_one_that_is_back_is() {
    let mut bench = dimmer(Room { is_absent: true, ..Room::lit(&[(1, 100)]) });
    bench.position(1_023);
    bench.wait(86_400_000);
    assert_eq!(bench.recentred, 0);
    bench.room.is_absent = false;
    bench.wait(48_000);
    assert_eq!((bench.recentred, bench.engine.next_deadline_ms()), (1, None));
}

#[test]
fn a_refused_recentre_is_asked_again_more_and_more_rarely_while_the_knob_stays_far() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.ingress_full = true;
    bench.position(1_023);
    bench.wait(600_000);
    let waits: Vec<u64> = bench.refused.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(waits[..7], [1_500, 3_000, 6_000, 12_000, 24_000, 48_000, 48_000]);
    bench.ingress_full = false;
    bench.wait(48_000);
    assert_eq!((bench.recentred, bench.engine.next_deadline_ms()), (1, None));
    let knob = InputRef { adapter_id: 0, device_short_address: SHORT, instance_number: KNOB };
    bench.engine.recentre_refused(knob, bench.now_ms);
    bench.wait(48_000);
    assert_eq!(bench.recentred, 2, "refused by the button after the ingress took it");
    bench.position(CENTRE + 1);
    bench.engine.recentre_refused(knob, bench.now_ms);
    assert_eq!(bench.engine.next_deadline_ms(), None, "it is at the centre");
}

#[test]
fn dark_lamps_light_up_clockwise_and_stay_dark_the_other_way_and_a_turn_never_switches_off() {
    let dark = Room::lit(&[(1, 0), (2, 0)]);
    for (room, second_level) in [(dark.clone(), 16), (dark.within(&[(1, 10, 254), (2, 10, 254)]), 18)] {
        let mut bench = dimmer(room);
        bench.position(CENTRE - 1);
        assert_eq!(bench.verbs(), []);
        bench.wait(2_000);
        bench.position(CENTRE + 1);
        assert_eq!(bench.verbs(), [level(second_level)], "two detents: to the minimum and a step, or two steps from nothing");
    }
    let mut bench = dimmer(Room::lit(&[(1, 10)]));
    bench.position(CENTRE - 1);
    bench.position(CENTRE - 5);
    assert_eq!(bench.verbs(), [level(2), level(1)]);
}

fn levels_at(room: Room, detents: &[i16]) -> Vec<LightVerb> {
    verbs_of(&mut dimmer(room), detents)
}

#[test]
fn a_turn_never_counts_beyond_the_limits_of_the_lamp() {
    let lamp = |level, min, max| Room::lit(&[(1, level)]).within(&[(1, min, max)]);
    assert_eq!(levels_at(lamp(0, 85, 254), &[1, 2, 3]), [85, 93, 101].map(level), "from dark the first click is the minimum");
    assert_eq!(levels_at(lamp(0, 85, 254), &[2, 0, -4, -3]), [93, 85, 93].map(level));
    assert_eq!(levels_at(lamp(100, 85, 254), &[-1, -2, -5, -4]), [92, 85, 93].map(level), "the first click back changes the light");
    assert_eq!(levels_at(lamp(190, 1, 200), &[1, 2, 6, 5]), [198, 200, 192].map(level));
    assert_eq!(levels_at(lamp(10, 85, 254), &[1]), [level(93)], "a lamp told less than its minimum stands at the minimum");
    assert_eq!(levels_at(lamp(254, 1, 220), &[1, 0]), [level(212)]);
}

#[test]
fn a_group_counts_between_the_lowest_minimum_and_the_highest_maximum_that_are_known() {
    let group = |level| Room::lit(&[(1, level), (2, level), (3, level)]).within(&[(1, 85, 200), (2, 30, 210)]);
    assert_eq!(levels_at(group(0), &[1, 2]), [30, 38].map(level));
    assert_eq!(levels_at(group(205), &[1, 2, 1]), [210, 202].map(level));
    let unknown = Room::lit(&[(1, 0)]);
    assert_eq!(levels_at(unknown.clone(), &[1, 2]), [8, 16].map(level));
    assert_eq!(levels_at(unknown.within(&[(1, 255, 0)]), &[1, 2]), [8, 16].map(level));
}

#[test]
fn an_absolute_knob_shares_the_way_between_the_limits() {
    let mut room = Room::lit(&[(1, 100)]).within(&[(1, 85, 200)]);
    room.counts_detents = false;
    let mut bench = dimmer(room);
    for (position, reached) in [(CENTRE, None), (1_023, Some(200)), (500, None), (0, Some(85))] {
        bench.position(position);
        reached.into_iter().for_each(|reached| assert_eq!(bench.last(), Some(level(reached))));
    }
}

#[test]
fn lamps_at_different_levels_keep_their_difference_and_a_dark_one_stays_dark() {
    let mut bench = dimmer(Room::lit(&[(1, 100), (2, 50), (4, 0)]));
    bench.position(CENTRE + 2);
    bench.wait(1_000);
    let sent: Vec<_> = bench.sent.iter().map(|(_, target, verb)| (*target, *verb)).collect();
    assert_eq!(sent, [(lamp(1), level(116)), (lamp(2), level(66))]);
}

fn turned_up(lamps: &[(u8, bool, Option<u8>)], targets: &[u8]) -> Vec<(LightTarget, LightVerb)> {
    let lamps = lamps.iter().map(|&(id, is_on, level)| (id, is_on, level, None)).collect();
    let mut bench = Bench::new(Room { lamps, ..Room::lit(&[]) }, &[]);
    let targets = targets.iter().map(|id| KeyTarget::Lamp { adapter_id: 0, id: *id }).collect();
    bench.engine.set_knobs(vec![knob_on(KeyGesture::Turn, targets, KeyEffect::TurnBrightness)]);
    bench.position(CENTRE + 1);
    bench.wait(1_000);
    bench.sent.iter().map(|(_, target, verb)| (*target, *verb)).collect()
}

#[test]
fn the_first_lamp_of_a_turn_that_is_lit_leaves_the_dark_ones_after_it_dark() {
    let (dark, unread) = ((2, false, Some(0)), (3, false, None));
    let of = [(1, true, Some(100)), dark, unread];
    assert_eq!(turned_up(&of, &[1, 2]), [(lamp(1), level(108))]);
    assert_eq!(turned_up(&of, &[2, 1]), [(lamp(2), level(8)), (lamp(1), level(108))]);
    for nobody_knows in [3, 9] {
        let sent = turned_up(&of, &[nobody_knows, 1, 2]);
        assert_eq!(sent, [(lamp(nobody_knows), LightVerb::DimUp), (lamp(1), level(108))], "it decides nothing");
    }
    assert_eq!(turned_up(&[(1, false, Some(0)), dark], &[1, 2]), [(lamp(1), level(8)), (lamp(2), level(8))]);
    assert_eq!(turned_up(&[(1, true, None), dark], &[1, 2]), [(lamp(1), LightVerb::DimUp)]);
}

fn turned_on_a_channel(own_lamp: Option<bool>, position: u16) -> Vec<LightVerb> {
    let port = known_cluster();
    port.with(|c| {
        c.channels.insert(CHANNEL, None);
        c.linked = vec![(0, GROUP)];
    });
    let lamps: Vec<(u8, u8)> = own_lamp.map(|is_lit| (1, if is_lit { 100 } else { 0 })).into_iter().chain([(2, 0)]).collect();
    let (room, cluster) = (Room::lit(&lamps).at(0), world(&port, 0).cluster);
    let mut now = WorldSnapshot { cluster, ..room };
    now = now.with_view(|view| view.groups.iter_mut().for_each(|group| group.members = own_lamp.map_or(0, |_| 0b10)));
    let mut engine = Engine::new(0);
    let targets = vec![KeyTarget::Channel(CHANNEL), KeyTarget::Lamp { adapter_id: 0, id: 2 }];
    engine.set_knobs(vec![knob_on(KeyGesture::Turn, targets, KeyEffect::TurnBrightness)]);
    let turned = engine.handle(event(KNOB, InputEventKind::PositionChanged, position), &now);
    let verb = |effect: &Effect| match effect {
        Effect::ClusterLight { verb, .. } | Effect::Light { verb, .. } => *verb,
        other => panic!("{other:?}"),
    };
    turned.iter().flat_map(|outcome| outcome.effects.iter().map(verb)).collect()
}

#[test]
fn our_own_lamps_answer_for_a_channel_nobody_knows_and_the_rest_of_it_is_still_dimmed() {
    let lights_up = LightVerb::Step(StepKind::OnAndUp);
    assert_eq!(turned_on_a_channel(Some(true), CENTRE + 1), [LightVerb::DimUp], "its dark lamps and the dark lamp after it stay dark");
    assert_eq!(turned_on_a_channel(Some(false), CENTRE + 1), [lights_up, level(8)]);
    assert_eq!(turned_on_a_channel(None, CENTRE + 1), [lights_up, level(8)]);
    for own_lamp in [Some(true), Some(false), None] {
        assert_eq!(turned_on_a_channel(own_lamp, CENTRE - 1), [LightVerb::DimDown], "a lamp elsewhere may be lit");
    }
}

#[test]
fn many_lamps_take_turns_and_every_one_gets_the_last_level() {
    let levels: Vec<(u8, u8)> = (0..32).map(|id| (id, 50 + id)).collect();
    let mut bench = dimmer(Room::lit(&levels));
    for detent in 1..=10 {
        bench.position(CENTRE + detent);
    }
    bench.position(CENTRE + 10);
    bench.wait(5_000);
    for (id, before) in levels {
        let last = bench.sent.iter().rfind(|(_, target, _)| *target == lamp(id)).map(|(_, _, verb)| *verb);
        assert_eq!(last, Some(level(before + 80)), "lamp {id}");
    }
    let in_the_first_second = bench.sent.iter().filter(|(at, ..)| *at < 11_000).count();
    assert!(in_the_first_second <= 24, "{in_the_first_second} levels a second");
}

#[test]
fn a_turn_without_end_leaves_no_lamp_behind() {
    let levels: Vec<(u8, u8)> = (0..16).map(|id| (id, 50 + id)).collect();
    let mut bench = dimmer(Room::lit(&levels));
    for detent in 1..=20 {
        bench.position(CENTRE + detent);
    }
    for (id, _) in levels {
        assert!(bench.sent.iter().any(|(_, target, _)| *target == lamp(id)), "lamp {id} waits for the end of the turn");
    }
}

#[test]
fn unknown_levels_are_dimmed_by_the_lamps_themselves() {
    let mut room = Room::lit(&[]);
    room.lamps = vec![(1, false, None, None)];
    let mut bench = dimmer(room);
    bench.position(CENTRE + 1);
    bench.position(CENTRE + 2);
    bench.position(CENTRE + 1);
    assert_eq!(bench.verbs(), [LightVerb::Step(StepKind::OnAndUp), LightVerb::DimUp, LightVerb::DimDown]);
}

#[test]
fn lamps_somebody_switches_off_during_a_turn_are_not_lit_by_what_was_left_to_send() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + 1));
    bench.now_ms += 10;
    bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + 2));
    bench.room = Room::lit(&[(1, 0)]);
    let dark = EngineInput::LampChanged {
        adapter_id: 0,
        lamp_id: 1,
        is_on: false,
        level: Some(0),
        was_on: true,
        previous_level: Some(108),
        origin: ChangeOrigin::Unproven,
    };
    bench.hear(dark);
    bench.wait(1_000);
    assert_eq!(bench.verbs(), [level(108)]);
}

fn goes_dark(lamp_id: u16) -> EngineInput<'static> {
    EngineInput::LampChanged { adapter_id: 0, lamp_id, is_on: false, level: Some(0), was_on: true, previous_level: Some(108), origin: ChangeOrigin::Unproven }
}

fn half_sent(mut bench: Bench) -> Bench {
    bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + 1));
    bench.now_ms += 10;
    bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + 3));
    bench
}

#[test]
fn a_lamp_outside_the_group_that_goes_dark_takes_nothing_from_the_turn() {
    let mut bench = half_sent(dimmer(Room::lit(&[(1, 100)])));
    bench.hear(goes_dark(40));
    bench.wait(1_000);
    assert_eq!(bench.last(), Some(level(124)));
}

#[test]
fn a_lamp_of_a_group_switched_off_in_a_turn_stays_dark_and_each_of_the_others_gets_the_last_level() {
    let mut bench = half_sent(dimmer(Room::lit(&[(1, 100), (2, 100), (4, 100)])));
    bench.hear(goes_dark(2));
    bench.wait(1_000);
    let sent: Vec<_> = bench.sent.iter().skip(1).map(|(_, target, verb)| (*target, *verb)).collect();
    assert_eq!(sent, [(lamp(1), level(124)), (lamp(4), level(124))]);
    bench.position(CENTRE + 4);
    bench.wait(1_000);
    assert!(bench.sent.iter().skip(1).all(|(_, target, _)| *target != lamp(2)), "{:?}", bench.sent);
}

#[test]
fn lamps_the_registry_knows_as_dark_are_not_lit_again_before_their_events_are_heard() {
    let mut bench = half_sent(dimmer(Room::lit(&[(1, 100), (2, 100), (4, 100)])));
    bench.room = Room::lit(&[(1, 0), (2, 0), (4, 0)]);
    bench.hear(goes_dark(2));
    bench.wait(1_000);
    assert_eq!(bench.verbs(), [level(108)]);
}

#[test]
fn a_dark_group_the_knob_lit_and_somebody_switched_off_stays_dark() {
    let dark = || Room::lit(&[(1, 0), (2, 0), (4, 0)]);
    let mut bench = half_sent(dimmer(dark()));
    bench.hear(goes_dark(2));
    bench.wait(1_000);
    assert_eq!(bench.verbs(), [level(8)], "one of them is heard, the registry knows the rest");

    for (known, sent) in [(Room::lit(&[(1, 8), (2, 8), (4, 8)]), 2), (dark(), 3)] {
        let mut bench = half_sent(dimmer(dark()));
        bench.room = known;
        bench.wait(200);
        bench.room = dark();
        bench.position(CENTRE + 4);
        assert_eq!(bench.verbs(), [level(8), level(24), level(32)][..sent]);
    }
    let mut bench = half_sent(dimmer(dark()));
    for lamp_id in [1, 2, 4] {
        bench.hear(EngineInput::LampChanged { adapter_id: 0, lamp_id, is_on: true, level: Some(8), was_on: false, previous_level: Some(0), origin: ChangeOrigin::Unproven });
    }
    bench.wait(1_000);
    assert_eq!(bench.verbs(), [level(8)], "lit and dark again before anything was sent");
}

#[test]
fn the_first_lighting_of_a_dark_group_is_not_cut_short_by_a_registry_that_lags() {
    let mut bench = half_sent(dimmer(Room::lit(&[(1, 0), (2, 0), (4, 0)])));
    bench.room = Room::lit(&[(1, 8), (2, 0), (4, 0)]);
    bench.wait(1_000);
    bench.position(CENTRE + 4);
    let group = LightTarget::Group(dali2rust_rules_model::GroupRef { adapter_id: 0, id: u16::from(GROUP) });
    let sent: Vec<_> = bench.sent.iter().map(|(_, target, verb)| (*target, *verb)).collect();
    assert_eq!(sent, [(group, level(8)), (group, level(24)), (group, level(32))]);
}

#[test]
fn a_group_gets_its_last_temperature_and_colour_until_the_last_of_its_lit_lamps_goes_dark() {
    for effect in [white(), KeyEffect::TurnColour] {
        let turned = |dark: &[u16]| {
            let mut room = Room::lit(&[(1, 100), (2, 100), (4, 0)]);
            room.lamps[0].3 = Some(4_000);
            let mut bench = half_sent(Bench::new(room, &[(KeyGesture::Turn, effect.clone())]));
            dark.iter().for_each(|lamp| bench.hear(goes_dark(*lamp)));
            bench.wait(2_000);
            bench.verbs().len()
        };
        assert_eq!([turned(&[]), turned(&[2]), turned(&[1, 2])], [2, 2, 1], "{effect:?}");
    }
}

#[test]
fn a_value_a_full_ingress_refused_is_sent_again_on_the_same_pace_until_it_is_taken() {
    let mut unknown = Room::lit(&[]);
    unknown.lamps = vec![(1, false, None, None)];
    for (room, expected) in [(Room::lit(&[(1, 100)]), level(116)), (unknown, LightVerb::Step(StepKind::OnAndUp))] {
        let mut bench = dimmer(room);
        bench.ingress_full = true;
        bench.position(CENTRE + 2);
        bench.wait(450);
        assert_eq!(bench.refused.len(), 6);
        assert!(bench.refused.windows(2).all(|pair| pair[1] - pair[0] >= REPORT_MS), "{:?}", bench.refused);
        bench.ingress_full = false;
        bench.wait(2_000);
        assert_eq!(bench.verbs(), [expected]);
    }
}

#[test]
fn a_refused_value_is_given_up_after_seconds_and_at_once_by_a_passive_controller() {
    for (active, asked) in [(true, 31), (false, 1)] {
        let mut bench = dimmer(Room { active, ..Room::lit(&[(1, 100)]) });
        bench.ingress_full = true;
        bench.position(CENTRE + 2);
        bench.wait(60_000);
        assert_eq!((bench.refused.len(), bench.engine.next_deadline_ms()), (asked, None));
        bench.ingress_full = false;
        bench.position(CENTRE + 3);
        assert_eq!(bench.verbs(), [level(108)], "the next turn starts from what the lamps have");
    }
}

#[test]
fn a_change_of_another_key_leaves_a_waiting_value_and_a_change_of_this_one_drops_it() {
    let actions = |white: KeyEffect| vec![knob(KeyGesture::Turn, KeyEffect::TurnBrightness), knob(KeyGesture::PushAndTurn, white)];
    for (then, last) in [(actions(KeyEffect::TurnColour), 124), (vec![knob(KeyGesture::PushAndTurn, white())], 108)] {
        let mut bench = Bench::new(Room::lit(&[(1, 100)]), &[]);
        bench.engine.set_knobs(actions(white()));
        let mut bench = half_sent(bench);
        bench.engine.set_knobs(then);
        bench.wait(1_000);
        assert_eq!(bench.last(), Some(level(last)));
    }
}

fn both() -> Bench {
    let mut room = Room::lit(&[(1, 100)]);
    room.lamps[0].3 = Some(4_000);
    Bench::new(room, &[(KeyGesture::Turn, KeyEffect::TurnBrightness), (KeyGesture::PushAndTurn, white())])
}

#[test]
fn a_pushed_turn_is_another_action_until_the_push_ends() {
    let mut bench = both();
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    bench.position(CENTRE + 4);
    assert_eq!(bench.verbs(), [LightVerb::Cct { kelvin: 4_274 }]);
    bench.wait(1_000);
    bench.hear(event(PUSH, InputEventKind::Release, 0));
    bench.position(CENTRE + 5);
    assert_eq!(bench.last(), Some(level(108)));
}

#[test]
fn each_action_starts_from_what_the_lamps_have_now_after_its_own_pause() {
    let mut bench = both();
    bench.position(CENTRE + 1);
    assert_eq!(bench.last(), Some(level(108)));
    bench.wait(600_000);
    bench.room.lamps[0].2 = Some(40);
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    bench.position(CENTRE + 2);
    bench.hear(event(PUSH, InputEventKind::Release, 0));
    bench.wait(300);
    bench.position(CENTRE + 3);
    assert_eq!(bench.last(), Some(level(48)));
}

fn two_dimmers(room: Room, pushed: KeyTarget) -> Bench {
    let mut bench = Bench::new(room, &[]);
    let pushed = knob_of(KeyGesture::PushAndTurn, pushed, KeyEffect::TurnBrightness);
    bench.engine.set_knobs(vec![knob(KeyGesture::Turn, KeyEffect::TurnBrightness), pushed]);
    bench
}

const WHOLE_GROUP: KeyTarget = KeyTarget::Group { adapter_id: 0, id: GROUP };

fn there_and_back(bench: &mut Bench, between_ms: u64, known: Option<Room>) {
    let mut at = |by: u16| {
        bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + by));
        bench.wait(between_ms);
    };
    at(1);
    at(2);
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    let mut at = |by: u16| {
        bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + by));
        bench.wait(between_ms);
    };
    (3..=9).for_each(&mut at);
    bench.hear(event(PUSH, InputEventKind::Release, 0));
    bench.room = known.unwrap_or_else(|| bench.room.clone());
    bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + 10));
    bench.wait(1_000);
}

fn last_for(bench: &Bench, lamp_id: u8) -> Option<LightVerb> {
    let group = LightTarget::Group(dali2rust_rules_model::GroupRef { adapter_id: 0, id: u16::from(GROUP) });
    bench.sent.iter().rfind(|(_, target, _)| [lamp(lamp_id), group].contains(target)).map(|(_, _, verb)| *verb)
}

#[test]
fn two_brightness_actions_of_one_knob_go_on_from_each_other_whatever_the_registry_knows() {
    let known = |levels| Some(Room::lit(levels));
    for (between_ms, group, one) in [
        (0, None, None),
        (10, None, None),
        (40, None, None),
        (100, None, None),
        (100, known(&[(1, 172), (2, 172)]), known(&[(1, 172), (2, 116)])),
        (400, known(&[(1, 172), (2, 172)]), known(&[(1, 172), (2, 116)])),
    ] {
        let mut bench = two_dimmers(Room::lit(&[(1, 100), (2, 100)]), WHOLE_GROUP);
        there_and_back(&mut bench, between_ms, group);
        assert_eq!([1, 2].map(|id| last_for(&bench, id)), [Some(level(180)); 2], "{between_ms} ms, {:?}", bench.sent);

        let mut bench = two_dimmers(Room::lit(&[(1, 100), (2, 100)]), KeyTarget::Lamp { adapter_id: 0, id: 1 });
        there_and_back(&mut bench, between_ms, one);
        let expected = [Some(level(180)), Some(level(124))];
        assert_eq!([1, 2].map(|id| last_for(&bench, id)), expected, "{between_ms} ms, {:?}", bench.sent);
    }
}

#[test]
fn an_action_goes_on_in_a_group_the_other_one_has_just_lit_and_leaves_it_dark_once_it_was_switched_off() {
    let dark = || Room::lit(&[(1, 0), (2, 0)]);
    for (seen_lit, expected) in [(false, vec![level(8), level(16)]), (true, vec![level(8)])] {
        let mut bench = two_dimmers(dark(), WHOLE_GROUP);
        bench.hear(event(PUSH, InputEventKind::Press, 1));
        bench.position(CENTRE + 1);
        bench.hear(event(PUSH, InputEventKind::Release, 0));
        if seen_lit {
            for lamp_id in [1, 2] {
                bench.hear(EngineInput::LampChanged { adapter_id: 0, lamp_id, is_on: true, level: Some(8), was_on: false, previous_level: Some(0), origin: ChangeOrigin::Unproven });
            }
        }
        bench.position(CENTRE + 2);
        assert_eq!(bench.verbs(), expected, "seen lit: {seen_lit}");
    }
}

#[test]
fn an_action_the_other_one_followed_starts_from_the_registry_once_the_turn_is_long_over() {
    let mut bench = two_dimmers(Room::lit(&[(1, 100)]), WHOLE_GROUP);
    there_and_back(&mut bench, 100, None);
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    bench.position(CENTRE + 11);
    bench.hear(event(PUSH, InputEventKind::Release, 0));
    bench.wait(2_000);
    bench.room = Room::lit(&[(1, 40)]);
    bench.position(CENTRE + 12);
    assert_eq!(bench.last(), Some(level(48)));
}

#[test]
fn an_action_keeps_its_own_place_when_the_other_one_drove_something_else() {
    let mut bench = Bench::new(Room::lit(&[(1, 100), (2, 0)]), &[(KeyGesture::Turn, KeyEffect::TurnBrightness), (KeyGesture::PushAndTurn, KeyEffect::TurnColour)]);
    bench.position(CENTRE + 1);
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    bench.position(CENTRE + 2);
    bench.hear(event(PUSH, InputEventKind::Release, 0));
    bench.room = Room::lit(&[(1, 108), (2, 40)]);
    bench.position(CENTRE + 3);
    bench.wait(2_000);
    let colour = LightVerb::Rgb { r: 254, g: 64, b: 0 };
    assert_eq!(bench.verbs(), [level(108), colour, level(116)], "a lamp somebody else lit joins after the pause, not before");
}

fn in_one_go(room: Room, last: u16) -> Bench {
    let mut bench = two_dimmers(room, WHOLE_GROUP);
    let hear = |bench: &mut Bench, by: u16| bench.hear(event(KNOB, InputEventKind::PositionChanged, CENTRE + by));
    hear(&mut bench, 1);
    hear(&mut bench, 4);
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    hear(&mut bench, 5);
    bench.hear(event(PUSH, InputEventKind::Release, 0));
    hear(&mut bench, last);
    bench.wait(2_000);
    bench
}

#[test]
fn what_an_action_still_owed_when_the_other_one_followed_is_not_lost() {
    assert_eq!(in_one_go(Room::lit(&[(1, 240)]), 6).last(), Some(level(254)));
    let mut unknown = Room::lit(&[]);
    unknown.lamps = vec![(1, true, None, None)];
    assert_eq!(in_one_go(unknown, 4).last(), Some(LightVerb::DimUp), "three detents on, one back");
}

#[test]
fn two_temperatures_and_two_colours_of_one_knob_go_on_from_each_other() {
    let narrow = KeyEffect::TurnTemperature { from_kelvin: 6_500, to_kelvin: 3_000 };
    let (cold, colour) = (LightVerb::Cct { kelvin: 3_937 }, LightVerb::Rgb { r: 190, g: 254, b: 0 });
    for (pair, expected) in [([white(), narrow], cold), ([KeyEffect::TurnColour, KeyEffect::TurnColour], colour)] {
        let mut room = Room::lit(&[(1, 100)]);
        room.lamps[0].3 = Some(4_000);
        let [plain, pushed] = pair;
        let mut bench = Bench::new(room, &[(KeyGesture::Turn, plain), (KeyGesture::PushAndTurn, pushed)]);
        bench.position(CENTRE + 1);
        bench.hear(event(PUSH, InputEventKind::Press, 1));
        bench.position(CENTRE + 4);
        bench.hear(event(PUSH, InputEventKind::Release, 0));
        bench.position(CENTRE + 5);
        bench.wait(2_000);
        assert_eq!(bench.last(), Some(expected));
    }
}

#[test]
fn a_push_nobody_ends_is_over_in_twenty_one_seconds() {
    let mut bench = both();
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    bench.wait(21_000);
    bench.position(CENTRE + 1);
    assert_eq!(bench.verbs(), [level(108)]);
}

#[test]
fn a_key_next_to_a_knob_without_a_push_is_not_its_push() {
    let mut bench = both();
    bench.room.has_push = false;
    bench.hear(event(PUSH, InputEventKind::Press, 1));
    bench.position(CENTRE + 1);
    assert_eq!(bench.verbs(), [level(108)]);
}

#[test]
fn a_temperature_goes_on_from_the_lit_lamps_then_from_the_dark_ones_and_only_then_from_its_limit() {
    let first_step = |lamps: &[(u8, bool, Option<u16>)]| {
        let lamps = lamps.iter().map(|&(id, is_on, kelvin)| (id, is_on, Some(if is_on { 100 } else { 0 }), kelvin)).collect();
        let mut bench = Bench::new(Room { lamps, ..Room::lit(&[]) }, &[(KeyGesture::Turn, white())]);
        bench.position(CENTRE + 1);
        bench.last()
    };
    let (from_3000, from_4000) = (first_step(&[(1, true, Some(3_000))]), first_step(&[(1, true, Some(4_000))]));
    assert_ne!(from_3000, from_4000);
    assert_eq!(first_step(&[(1, false, Some(4_000))]), from_4000, "a dark lamp keeps its temperature");
    assert_eq!(first_step(&[(1, false, Some(4_000)), (2, true, Some(3_000))]), from_3000, "a lit lamp comes first");
    assert_eq!(first_step(&[(1, true, None), (2, false, Some(4_000))]), from_4000);
    assert_eq!(first_step(&[(1, true, None), (2, false, None)]), first_step(&[(1, true, Some(LIMITS.0))]), "nobody knows any");
}

#[test]
fn a_temperature_stays_within_its_limits_both_ways_round() {
    for (limits, way, at_the_end) in [(LIMITS, 1i16, 6_500), (LIMITS, -1, 2_700), ((6_500, 2_700), 1, 2_700)] {
        let mut room = Room::lit(&[(1, 100)]);
        room.lamps[0].3 = Some(4_000);
        let white = KeyEffect::TurnTemperature { from_kelvin: limits.0, to_kelvin: limits.1 };
        let mut bench = Bench::new(room, &[(KeyGesture::Turn, white)]);
        for detent in 1..=60 {
            bench.position(CENTRE.saturating_add_signed(way * detent));
        }
        bench.wait(1_000);
        assert_eq!(bench.last(), Some(LightVerb::Cct { kelvin: at_the_end }));
        assert!(bench.sent.windows(2).all(|pair| pair[1].0 - pair[0].0 >= 320), "a temperature takes several frames");
    }
}

#[test]
fn a_colour_goes_round_the_wheel_and_back() {
    let mut bench = Bench::new(Room::lit(&[(1, 100)]), &[(KeyGesture::Turn, KeyEffect::TurnColour)]);
    bench.position(CENTRE + 4);
    bench.wait(1_000);
    assert_eq!(bench.last(), Some(LightVerb::Rgb { r: 254, g: 254, b: 0 }));
    bench.position(CENTRE + 3);
    bench.position(CENTRE - 1);
    bench.wait(1_000);
    assert_eq!(bench.last(), Some(LightVerb::Rgb { r: 254, g: 0, b: 62 }));
}

fn dimmer_with_an_absolute_knob(level: u8) -> Bench {
    dimmer(Room { counts_detents: false, has_push: false, ..Room::lit(&[(1, level)]) })
}

#[test]
fn an_absolute_knob_takes_its_share_of_the_way_and_reaches_both_ends_without_a_jump() {
    let mut bench = dimmer_with_an_absolute_knob(254 / 2);
    bench.position(100);
    assert_eq!(bench.verbs(), [], "the first position only tells where the knob is");
    bench.position(200);
    assert_eq!(bench.last(), Some(level(141)));
    bench.position(1_023 - 5);
    bench.position(1_023);
    assert_eq!(bench.last(), Some(level(254)));
    bench.position(0);
    assert_eq!(bench.last(), Some(level(254)), "a position that wrapped is not a turn");
    let mut bench = dimmer_with_an_absolute_knob(100);
    bench.position(700);
    bench.position(300);
    bench.position(0);
    assert_eq!(bench.last(), Some(level(1)));
}

#[test]
fn another_device_and_another_instance_do_not_move_the_knob() {
    let mut bench = dimmer(Room::lit(&[(1, 100)]));
    bench.position(CENTRE + 1);
    let other = InputRef { adapter_id: 0, device_short_address: SHORT + 1, instance_number: KNOB };
    let EngineInput::InputEvent { instance_groups, kind, value, .. } = event(KNOB, InputEventKind::PositionChanged, 600) else {
        unreachable!("an input event")
    };
    let foreign = EngineInput::InputEvent {
        adapter_id: other.adapter_id,
        short_address: Some(other.device_short_address),
        instance_number: Some(other.instance_number),
        instance_type: Some(ABSOLUTE_INPUT),
        instance_groups,
        kind,
        value,
    };
    bench.hear(foreign);
    bench.position(CENTRE + 2);
    assert_eq!(bench.verbs(), [level(108), level(116)]);
}

fn line_time_ms(frames: u32) -> u64 {
    u64::from(unit_ms(frames))
}

fn colours_of_two_knobs(adapters: [u8; 2]) -> Vec<Vec<u64>> {
    let mut engine = Engine::new(0);
    let of = |(short_address, adapter_id): (u8, u8)| {
        let key = KeyAddress { registry_adapter_id: adapter_id, short_address, instance_number: KNOB, gesture: KeyGesture::Turn.code() };
        let action = KeyAction { targets: vec![KeyTarget::Group { adapter_id, id: short_address }], effect: KeyEffect::TurnColour };
        KnobAction::of(&key, &action).expect("an action of a knob")
    };
    engine.set_knobs([(0, adapters[0]), (1, adapters[1])].map(of).to_vec());
    let mut sent = vec![Vec::new(); 2];
    for step in 0..1_000u16 {
        let world = WorldSnapshot::empty(10_000 + u64::from(step) * 10).with_view(|view| {
            view.inputs.extend([0, 1].map(|short| {
                let input = Room::lit(&[]).at(0).view().inputs[0];
                InputState { adapter_id: adapters[usize::from(short)], short_address: short, ..input }
            }));
        });
        let turned = [0, 1].into_iter().filter(|_| step % 10 == 0).map(|short| EngineInput::InputEvent {
            adapter_id: adapters[usize::from(short)],
            short_address: Some(short),
            instance_number: Some(KNOB),
            instance_type: Some(ABSOLUTE_INPUT),
            instance_groups: [None; 3],
            kind: InputEventKind::PositionChanged,
            value: CENTRE + 1 + step / 10,
        });
        for input in turned.chain([EngineInput::Tick]) {
            for effect in engine.handle(input, &world).into_iter().flat_map(|outcome| outcome.effects) {
                let Effect::Light { target: LightTarget::Group(group), .. } = effect else { panic!("{effect:?}") };
                sent[usize::from(group.id)].push(world.now_ms);
            }
        }
    }
    sent
}

#[test]
fn all_knobs_of_a_line_together_take_half_of_it_at_most_and_none_is_left_out() {
    let sent = colours_of_two_knobs([0, 0]);
    let mut all = sent.concat();
    all.sort_unstable();
    let whole = all.last().expect("colours") - all[0];
    let taken = (all.len() as u64 - 1) * line_time_ms(COLOUR_FRAMES);
    assert!(taken * 2 <= whole, "{taken} of {whole} ms");
    assert!(sent[0].len().abs_diff(sent[1].len()) <= 1, "{sent:?}");
    let apart = colours_of_two_knobs([0, 1]);
    assert_eq!(apart[0].len(), all.len(), "a knob of another line does not slow this one down");
    assert_eq!(apart[1].len(), all.len());
}
