use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_contracts::msg::ClusterRecordRef;
use dali2rust_domain::key_actions::indicator::INDICATOR_GESTURES;
use dali2rust_domain::key_actions::{KeyCommands, KeyEffect, KeyStep, KeyTarget, KeyVerb};
use dali2rust_domain::registry::LevelLimits;
use dali2rust_rules_model::{GroupRef, LampRef};

use super::*;
use crate::runtime::cluster_port::{
    ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, ClusterReader, LinkedGroups, OwnParts, RulesClusterPort,
    MAX_OWN_PARTS,
};
use crate::runtime::engine::{ChangeOrigin, GroupState, InputState, LampState};

const HALL: u8 = 6;
const PORCH: u8 = 7;
const GROUP: u8 = 2;
const CHANNEL: u8 = 4;
const PLACE: KeyPlace = KeyPlace { registry_adapter_id: 0, short_address: 5, instance_number: 1 };
const KEY: InputRef = InputRef { adapter_id: 0, device_short_address: 5, instance_number: 1 };

fn lamp(id: u8) -> KeyTarget {
    KeyTarget::Lamp { adapter_id: 0, id }
}

fn toggle(targets: &[KeyTarget]) -> KeyAction {
    KeyAction { targets: targets.to_vec(), effect: KeyEffect::Toggle { level: None } }
}

fn plan(shows: KeyIndicatorShows, action: Option<&KeyAction>) -> IndicatorPlan {
    let [short, ..] = INDICATOR_GESTURES;
    let indicator = KeyIndicator::of(short, shows).expect("an indicator");
    IndicatorPlan::of(&PLACE, &indicator, action, &[0]).expect("a plan")
}

fn following(action: &KeyAction) -> Indicators {
    with(plan(KeyIndicatorShows::Light, Some(action)))
}

fn with(plan: IndicatorPlan) -> Indicators {
    let mut indicators = Indicators::default();
    indicators.set(vec![plan], 0);
    indicators
}

fn powered(states: &[(u8, Option<bool>)]) -> WorldSnapshot {
    let state = |&(id, power): &(u8, Option<bool>)| LampState {
        adapter_id: 0,
        id: u16::from(id),
        is_on: power == Some(true),
        level: None,
        cct_kelvin: None,
        last_level: None,
        bound: true,
        power_known: power.is_some(),
        limits: LevelLimits::default(),
    };
    let button = InputState {
        adapter_id: KEY.adapter_id,
        short_address: KEY.device_short_address,
        instance_number: KEY.instance_number,
        instance_type: Some(1),
        occupied: None,
        light: None,
        position: None,
        last_event_age_ms: None,
        counts_detents: false,
        has_push: false,
        is_absent: false,
        acts_itself: false,
    };
    WorldSnapshot::empty(0).with_view(|view| {
        view.lamps.extend(states.iter().map(state));
        view.inputs.push(button);
    })
}

fn rows(indicators: &Indicators) -> Vec<(InputRef, Option<bool>)> {
    indicators.table().into_iter().map(|row| (row.key, row.lit)).collect()
}

fn driven(indicators: &mut Indicators, world: &WorldSnapshot) -> Option<bool> {
    match indicators.glance(world).drives.as_slice() {
        [] => None,
        [(KEY, on)] => Some(*on),
        other => panic!("{other:?}"),
    }
}

fn made(kind: InputEventKind) -> In<'static> {
    In::InputEvent {
        adapter_id: KEY.adapter_id,
        short_address: Some(KEY.device_short_address),
        instance_number: Some(KEY.instance_number),
        instance_type: Some(1),
        instance_groups: [None; 3],
        kind,
        value: 0,
    }
}

fn lamp_turned(id: u8, is_on: bool) -> In<'static> {
    let (level, previous_level, origin) = (None, None, ChangeOrigin::Outside);
    In::LampChanged { adapter_id: 0, lamp_id: u16::from(id), is_on, level, was_on: !is_on, previous_level, origin }
}

#[test]
fn the_led_is_lit_while_the_next_press_would_turn_the_light_off() {
    let mut indicators = following(&toggle(&[lamp(HALL), lamp(PORCH)]));
    for (states, lit) in [
        ([Some(true), Some(false)], true),
        ([Some(false), Some(true)], false),
        ([None, Some(true)], true),
        ([Some(false), None], false),
    ] {
        driven(&mut indicators, &powered(&[(HALL, Some(false)), (PORCH, Some(false))]));
        let world = powered(&[(HALL, states[0]), (PORCH, states[1])]);
        assert_eq!(driven(&mut indicators, &world).unwrap_or(false), lit, "{states:?}");
    }
}

#[test]
fn the_led_is_driven_only_when_it_has_to_change_and_told_whenever_the_state_does() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let (lit, dark) = (powered(&[(HALL, Some(true))]), powered(&[(HALL, Some(false))]));
    let glance = indicators.glance(&lit);
    assert_eq!((glance.drives, glance.told), (vec![(KEY, true)], vec![(KEY, Some(true))]));
    assert_eq!(indicators.glance(&lit), Glance::default());
    assert_eq!(driven(&mut indicators, &dark), Some(false));
    assert_eq!(rows(&indicators), [(KEY, Some(false))]);
}

#[test]
fn a_light_nobody_knows_is_asked_once_and_its_answer_lights_the_led() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let unread = powered(&[(HALL, None)]);
    let hall = LightTarget::Lamp(LampRef { adapter_id: 0, id: u16::from(HALL) });
    let glance = indicators.glance(&unread);
    assert_eq!((glance.asks, glance.drives, glance.told), (vec![hall], vec![(KEY, false)], vec![(KEY, None)]), "dark until it is known");
    assert_eq!(indicators.glance(&unread).asks, []);
    indicators.hear(&In::LitAnswered { target: hall, lit: Some(true) }, &unread);
    assert!(indicators.is_due(unread.now_ms));
    assert_eq!(driven(&mut indicators, &unread), Some(true));
    indicators.hear(&lamp_turned(HALL, false), &unread);
    assert_eq!(indicators.glance(&unread).asks, [hall], "a lamp that moved since makes the answer old");
}

#[test]
fn a_button_that_lost_its_light_is_told_again_and_only_that_button() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let lit = powered(&[(HALL, Some(true))]);
    driven(&mut indicators, &lit);
    let cycled = |short_address| In::PowerCycled { adapter_id: 0, short_address };
    indicators.hear(&cycled(Some(KEY.device_short_address + 1)), &lit);
    assert_eq!(driven(&mut indicators, &lit), None);
    for input in [cycled(Some(KEY.device_short_address)), cycled(None), In::ControllerActive { active: true }] {
        indicators.hear(&input, &lit);
        assert!(indicators.is_due(lit.now_ms + LIGHT_SETTLES_WITHIN_MS), "{input:?}");
        assert_eq!(driven(&mut indicators, &lit), Some(true), "{input:?}");
    }
}

#[test]
fn an_absent_button_and_a_standing_by_controller_drive_nothing_until_that_is_over() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let lit = powered(&[(HALL, Some(true))]);
    let away = lit.clone().with_view(|view| view.inputs[0].is_absent = true);
    let passive = WorldSnapshot { controller_active: false, ..lit.clone() };
    for world in [&away, &passive] {
        assert_eq!(driven(&mut indicators, world), None);
        assert_eq!(rows(&indicators), [(KEY, Some(true))], "the state is known all the same");
        assert_eq!(driven(&mut indicators, &lit), Some(true));
    }
}

#[test]
fn an_own_state_flips_with_its_gesture_alone_and_starts_dark() {
    let mut indicators = with(plan(KeyIndicatorShows::Own { channel: None }, None));
    let world = powered(&[]);
    assert_eq!(driven(&mut indicators, &world), Some(false));
    for (kind, lit) in [
        (InputEventKind::ShortPress, Some(true)),
        (InputEventKind::DoublePress, None),
        (InputEventKind::LongPressStart, None),
        (InputEventKind::ShortPress, Some(false)),
    ] {
        assert_eq!(indicators.hear(&made(kind), &world), []);
        assert_eq!(driven(&mut indicators, &world), lit, "{kind:?}");
    }
    assert!(indicators.set_own(KEY, true, 0));
    assert_eq!(driven(&mut indicators, &world), Some(true));
    assert!(!indicators.set_own(InputRef { instance_number: 0, ..KEY }, true, 0));
}

#[test]
fn an_indicator_taken_away_leaves_the_led_dark_and_another_gesture_keeps_the_state() {
    let mut indicators = with(plan(KeyIndicatorShows::Own { channel: None }, None));
    let world = powered(&[(HALL, Some(false))]);
    indicators.hear(&made(InputEventKind::ShortPress), &world);
    assert_eq!(driven(&mut indicators, &world), Some(true));
    let by_a_hold = IndicatorPlan { gesture: InputEventKind::LongPressStart, ..plan(KeyIndicatorShows::Own { channel: None }, None) };
    indicators.set(vec![by_a_hold], 0);
    let glance = indicators.glance(&world);
    assert_eq!((glance.drives, glance.told), (Vec::new(), vec![(KEY, Some(true))]));
    indicators.set(Vec::new(), 0);
    assert!(!indicators.is_empty());
    assert_eq!(driven(&mut indicators, &world), Some(false));
    assert!(indicators.is_empty());
}

struct OneChannel(ClusterRead<Option<bool>>);

impl RulesClusterPort for OneChannel {
    fn own_node(&self) -> u8 {
        1
    }

    fn refusal(&self) -> Option<PartialReason> {
        None
    }

    fn lamp(&self, _node: u8, _adapter: u8, _lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
        Err(PartialReason::ClusterTargetUnknown)
    }

    fn lamp_shared(&self, _node: u8, _adapter: u8, _lamp: u8) -> Option<bool> {
        None
    }

    fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]) {
        for (slot, (number, _)) in out.iter_mut().zip(wanted) {
            *slot = self.0.map(|on| ClusterChannelReading { record: ClusterRecordRef { number: *number, ..ClusterRecordRef::default() }, on });
        }
    }

    fn scene(&self, _number: u8) -> ClusterRead<ClusterRecordRef> {
        Err(PartialReason::ClusterTargetUnknown)
    }

    fn input(&self, _node: u8, _input: InputRef) -> ClusterRead<ClusterInputReading> {
        Err(PartialReason::ClusterTargetUnknown)
    }

    fn own_parts(&self, _kind: ClusterRecordKind, _number: u8) -> OwnParts {
        [None; MAX_OWN_PARTS]
    }

    fn part_nodes(&self, _kind: ClusterRecordKind, _number: u8) -> u8 {
        0
    }

    fn linked_groups(&self) -> LinkedGroups {
        let mut linked = LinkedGroups::default();
        linked.link(0, GROUP, CHANNEL);
        linked
    }
}

fn in_a_cluster(read: ClusterRead<Option<bool>>, own_part: Option<bool>) -> WorldSnapshot {
    let any_on = own_part == Some(true);
    let group = GroupState {
        adapter_id: 0,
        id: u16::from(GROUP),
        any_on,
        all_off: !any_on,
        members: 1 << HALL,
        power_known: own_part.is_some(),
    };
    let world = powered(&[(HALL, own_part)]).with_view(|view| view.groups.push(group));
    WorldSnapshot { cluster: Some(ClusterReader(std::sync::Arc::new(OneChannel(read)))), ..world }
}

#[test]
fn a_shared_state_is_the_one_of_the_channel_and_a_press_asks_the_channel_to_change() {
    let mut indicators = with(plan(KeyIndicatorShows::Own { channel: Some(CHANNEL) }, None));
    for (on, verb) in [(Some(true), LightVerb::Off), (Some(false), LightVerb::On { level: None }), (None, LightVerb::On { level: None })] {
        let world = in_a_cluster(Ok(on), None);
        driven(&mut indicators, &world);
        assert_eq!(rows(&indicators), [(KEY, on)]);
        let flips = indicators.hear(&made(InputEventKind::ShortPress), &world);
        let record = ClusterRecordRef { number: CHANNEL, ..ClusterRecordRef::default() };
        let effect = Effect::ClusterLight { target: ClusterTarget::Channel(record), verb, hold_hcl: true };
        assert_eq!(flips.iter().map(|flip| flip.effects.as_slice()).collect::<Vec<_>>(), [[effect]]);
        assert_eq!(rows(&indicators), [(KEY, on)], "the led waits for the channel");
    }
    let unknown = in_a_cluster(Err(PartialReason::ClusterTargetUnknown), None);
    let flips = indicators.hear(&made(InputEventKind::ShortPress), &unknown);
    assert_eq!(flips.iter().map(|flip| (flip.effects.len(), flip.partial)).collect::<Vec<_>>(), [(0, Some(PartialReason::ClusterTargetUnknown))]);
}

#[test]
fn a_channel_nobody_knows_is_judged_by_the_lamps_of_this_node() {
    let mut indicators = following(&toggle(&[KeyTarget::Channel(CHANNEL)]));
    let table = |indicators: &mut Indicators, world: &WorldSnapshot| {
        let asks = indicators.glance(world).asks;
        (rows(indicators)[0].1, asks.len())
    };
    assert_eq!(table(&mut indicators, &in_a_cluster(Ok(Some(false)), Some(true))), (Some(false), 0), "the channel is known");
    assert_eq!(table(&mut indicators, &in_a_cluster(Ok(None), Some(true))), (Some(true), 0));
    let unread = in_a_cluster(Ok(None), None);
    assert_eq!(table(&mut indicators, &unread), (None, 1));
    let group = LightTarget::Group(GroupRef { adapter_id: 0, id: u16::from(GROUP) });
    indicators.hear(&In::LitAnswered { target: group, lit: Some(true) }, &unread);
    assert_eq!(table(&mut indicators, &unread), (Some(true), 0));
}

#[test]
fn a_list_of_commands_is_followed_by_what_it_depends_on_or_by_its_first_known_target() {
    let step = |id| KeyStep::Light { target: lamp(id), verb: KeyVerb::Max };
    let list = |depends_on, lit| {
        let commands = KeyCommands { depends_on, lit, dark: Vec::new(), repeats: false };
        KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(commands) }
    };
    let world = powered(&[(HALL, Some(false)), (PORCH, Some(true))]);
    let lit = |action: &KeyAction| {
        let mut indicators = following(action);
        indicators.glance(&world);
        rows(&indicators)[0].1
    };
    assert_eq!(lit(&list(None, vec![step(PORCH), step(HALL)])), Some(true));
    assert_eq!(lit(&list(Some(lamp(HALL)), vec![step(PORCH)])), Some(false));
    assert_eq!(lit(&list(None, vec![KeyStep::Wait(100)])), None, "no lamps, nothing to show");
    let everything = |effect| lit(&KeyAction { targets: Vec::new(), effect });
    assert_eq!([everything(KeyEffect::AllOff), everything(KeyEffect::NextScene { scenes: vec![1, 2] })], [Some(true); 2]);
}

#[test]
fn a_press_changes_the_shared_state_unless_the_action_of_the_press_switches_it() {
    let channel = KeyTarget::Channel(CHANNEL);
    let list = |depends_on, verb| {
        let lit = vec![KeyStep::Light { target: channel, verb }];
        KeyEffect::Commands(KeyCommands { depends_on, lit, dark: Vec::new(), repeats: false })
    };
    let only_asked = KeyCommands { depends_on: Some(channel), lit: vec![KeyStep::Light { target: lamp(HALL), verb: KeyVerb::Max }], dark: Vec::new(), repeats: false };
    let world = in_a_cluster(Ok(Some(true)), None);
    let flips = |effect: KeyEffect, targets: &[KeyTarget]| {
        let action = KeyAction { targets: targets.to_vec(), effect };
        let mut indicators = with(plan(KeyIndicatorShows::Own { channel: Some(CHANNEL) }, Some(&action)));
        !indicators.hear(&made(InputEventKind::ShortPress), &world).is_empty()
    };
    for (effect, targets, flipped) in [
        (KeyEffect::Toggle { level: None }, [channel].as_slice(), false),
        (KeyEffect::Off, &[lamp(HALL), channel], false),
        (list(None, KeyVerb::Max), &[], false),
        (KeyEffect::Toggle { level: None }, &[lamp(HALL)], true),
        (KeyEffect::Commands(only_asked), &[], true),
        (list(None, KeyVerb::StepUp), &[], true),
        (KeyEffect::Temperature { kelvin: 3_000, level: None }, &[channel], true),
    ] {
        assert_eq!(flips(effect.clone(), targets), flipped, "{effect:?} on {targets:?}");
    }
}

fn at(world: &WorldSnapshot, now_ms: u64) -> WorldSnapshot {
    WorldSnapshot { now_ms, ..world.clone() }
}

#[test]
fn a_command_the_bus_refused_or_the_wire_failed_is_sent_again_after_a_pause() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let lit = powered(&[(HALL, Some(true))]);
    assert_eq!(driven(&mut indicators, &lit), Some(true));
    indicators.sent(Sent::Led(KEY), None, 0);
    assert_eq!(indicators.wait_ms(0, u64::MAX), REFUSED_AGAIN_AFTER_MS);
    assert_eq!(driven(&mut indicators, &at(&lit, REFUSED_AGAIN_AFTER_MS)), Some(true));
    indicators.sent(Sent::Led(KEY), Some(7), 2_000);
    indicators.concluded(6, false, 2_000);
    assert_eq!(driven(&mut indicators, &at(&lit, 2_000)), None, "another command failed");
    indicators.concluded(7, false, 2_000);
    assert_eq!(driven(&mut indicators, &at(&lit, 2_001)), None, "no command before the pause is over");
    assert_eq!(indicators.wait_ms(2_001, u64::MAX), FAILED_AGAIN_AFTER_MS - 1);
    assert_eq!(driven(&mut indicators, &at(&lit, 2_000 + FAILED_AGAIN_AFTER_MS)), Some(true));
    indicators.sent(Sent::Led(KEY), Some(8), 7_000);
    indicators.concluded(8, true, 7_100);
    assert_eq!(driven(&mut indicators, &at(&lit, 100_000)), None);
}

#[test]
fn a_led_left_lit_goes_dark_even_if_the_first_command_for_it_failed() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let lit = powered(&[(HALL, Some(true))]);
    driven(&mut indicators, &lit);
    indicators.set(Vec::new(), 0);
    for correlation_id in [None, Some(7)] {
        assert_eq!(driven(&mut indicators, &at(&lit, 10_000)), Some(false));
        indicators.sent(Sent::Led(KEY), correlation_id, 1_000);
        indicators.concluded(7, false, 1_000);
        assert!(!indicators.is_empty(), "{correlation_id:?}");
    }
    assert_eq!(driven(&mut indicators, &at(&lit, 10_000)), Some(false));
    indicators.sent(Sent::Led(KEY), Some(8), 10_000);
    indicators.concluded(8, true, 10_000);
    assert!(indicators.is_empty());
}

#[test]
fn a_question_without_an_answer_is_asked_again_and_a_silent_lamp_less_often() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let unread = powered(&[(HALL, None)]);
    let hall = LightTarget::Lamp(LampRef { adapter_id: 0, id: u16::from(HALL) });
    assert_eq!(indicators.glance(&unread).asks, [hall]);
    indicators.sent(Sent::Question(hall), Some(7), 0);
    indicators.concluded(7, false, 0);
    assert_eq!(indicators.glance(&at(&unread, 1)).asks, []);
    assert_eq!(indicators.wait_ms(1, u64::MAX), FAILED_AGAIN_AFTER_MS - 1);
    assert_eq!(indicators.glance(&at(&unread, FAILED_AGAIN_AFTER_MS)).asks, [hall]);
    indicators.sent(Sent::Question(hall), Some(8), 5_000);
    indicators.hear(&In::LitAnswered { target: hall, lit: None }, &at(&unread, 5_100));
    assert_eq!(indicators.glance(&at(&unread, 5_100)).asks, [], "the lamp keeps silent");
    assert_eq!(indicators.glance(&at(&unread, 5_000 + ASKED_AGAIN_AFTER_MS)).asks, [hall]);
}

#[test]
fn many_keys_are_lit_and_told_in_turn_and_never_all_at_once() {
    const KEYS: u8 = 20;
    let place = |instance_number| KeyPlace { instance_number, ..PLACE };
    let [press, ..] = INDICATOR_GESTURES;
    let own = KeyIndicator::of(press, KeyIndicatorShows::Own { channel: None }).expect("an indicator");
    let mut indicators = Indicators::default();
    indicators.set((0..KEYS).filter_map(|number| IndicatorPlan::of(&place(number), &own, None, &[0])).collect(), 0);
    let world = powered(&[]).with_view(|view| {
        let button = view.inputs[0];
        view.inputs.extend((0..KEYS).map(|instance_number| InputState { instance_number, ..button }));
    });
    let (mut driven, mut told, mut now_ms) = (0, 0, 0);
    while indicators.is_due(now_ms) {
        let glance = indicators.glance(&at(&world, now_ms));
        assert!(glance.drives.len() <= landing::SENT_AT_ONCE && glance.told.len() <= TOLD_PER_LOOK);
        (driven, told) = (driven + glance.drives.len(), told + glance.told.len());
        for (correlation_id, (key, _)) in (now_ms * 100..).zip(&glance.drives) {
            indicators.sent(Sent::Led(*key), Some(correlation_id), now_ms);
        }
        let busy = indicators.glance(&at(&world, now_ms));
        assert_eq!(busy.drives, [], "the wire is still busy with the first ones");
        told += busy.told.len();
        for (correlation_id, _) in (now_ms * 100..).zip(&glance.drives) {
            indicators.concluded(correlation_id, true, now_ms);
        }
        now_ms += LIGHT_SETTLES_WITHIN_MS;
    }
    assert_eq!((driven, told), (usize::from(KEYS), usize::from(KEYS)));
}

#[test]
fn a_command_nobody_concluded_is_sent_again_in_the_end() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let lit = powered(&[(HALL, Some(true))]);
    driven(&mut indicators, &lit);
    indicators.sent(Sent::Led(KEY), Some(7), 0);
    indicators.send_the_lost_again(60_000);
    assert!(!indicators.is_due(60_000));
    indicators.send_the_lost_again(60_001);
    assert_eq!(driven(&mut indicators, &at(&lit, 60_001)), Some(true));
}

#[test]
fn a_button_that_acts_itself_goes_dark_once_and_is_lit_again_when_it_follows_us() {
    let mut indicators = following(&toggle(&[lamp(HALL)]));
    let lit = powered(&[(HALL, Some(true))]);
    let alone = lit.clone().with_view(|view| view.inputs[0].acts_itself = true);
    assert_eq!(driven(&mut indicators, &alone), None, "nothing of ours to put out");
    assert_eq!(driven(&mut indicators, &lit), Some(true));
    indicators.hear(&In::ButtonSettingsChanged { adapter_id: 0, short_address: KEY.device_short_address }, &alone);
    assert_eq!(driven(&mut indicators, &alone), Some(false));
    assert_eq!(driven(&mut indicators, &alone), None);
    assert_eq!(driven(&mut indicators, &lit), Some(true));
}
