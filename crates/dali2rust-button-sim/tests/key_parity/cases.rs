use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::{KeyAction, KeyCommands, KeyEffect, KeyGesture, KeyStep, KeyTarget, KeyVerb};

use crate::button::DOUBLE_TIME;
use crate::controller::LAMPS;

const SEEDS: std::ops::RangeInclusive<u32> = 1..=48;
const PAUSE_MS: u16 = 50;
const LONG_PAUSE_MS: u16 = 1_000;
const HALL: KeyTarget = KeyTarget::Group { adapter_id: 0, id: 3 };
const ROOM: KeyTarget = KeyTarget::Group { adapter_id: 0, id: 4 };
const ALL: KeyTarget = KeyTarget::All { adapter_id: 0 };
const PRESS: KeyGesture = KeyGesture::Button(ButtonEvent::ShortPress);
const HOLD: KeyGesture = KeyGesture::Button(ButtonEvent::LongPressStart);
const GESTURES: [ButtonEvent; 8] = [
    ButtonEvent::Release, ButtonEvent::Press, ButtonEvent::DoublePress, ButtonEvent::LongPressStart,
    ButtonEvent::LongPressRepeat, ButtonEvent::LongPressStop, ButtonEvent::ButtonFree, ButtonEvent::ButtonStuck,
];
const TWICE: [(u8, u64); 4] = [(1, 100), (0, 100), (1, 100), (0, 100)];
const STUCK: [(u8, u64); 2] = [(1, 21_000), (0, 100)];
const FORWARD: [u8; 4] = [0b01, 0b11, 0b10, 0b00];
const BACK: [u8; 4] = [0b10, 0b11, 0b01, 0b00];
const CONTACT_MS: u64 = 80;
const DETENTS: usize = 3;
const TARGETS_AT_FULL_PACE: usize = 2;
const PUSH: u8 = 0b100;
const WARM: u16 = 2_700;
const COOL: u16 = 6_500;
// IEC 62386-102 Table 7
const SIXTEEN_MINUTES: u8 = 0x4F;

#[derive(Debug, Clone, Copy)]
pub struct Start {
    pub levels: [u8; LAMPS],
    pub before: [u8; LAMPS],
    pub coloured: bool,
    pub extended_fade_time: u8,
}

const LEVELS: [u8; LAMPS] = [100, 120, 80, 60, 40, 200];
pub const DARK: Start = Start { levels: [0; LAMPS], before: LEVELS, coloured: false, extended_fade_time: 0 };
const LIT: Start = Start { levels: LEVELS, ..DARK };
const FIRST_LIT: Start = Start { levels: [100, 0, 0, 0, 40, 0], ..DARK };
const FIRST_DARK: Start = Start { levels: [0, 120, 80, 60, 0, 200], ..DARK };
const STARTS: [Start; 8] = [
    DARK,
    LIT,
    FIRST_LIT,
    FIRST_DARK,
    Start { levels: [254, 254, 254, 220, 254, 254], ..DARK },
    Start { coloured: true, ..FIRST_LIT },
    Start { extended_fade_time: SIXTEEN_MINUTES, ..FIRST_LIT },
    Start { extended_fade_time: SIXTEEN_MINUTES, coloured: true, ..FIRST_DARK },
];

#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,
    pub gesture: KeyGesture,
    pub action: KeyAction,
    pub contacts: Vec<(u8, u64)>,
    pub double_time: u8,
    pub starts: Vec<Start>,
    pub unbound: Option<u8>,
    pub is_simpler: bool,
}

impl Case {
    fn on(gesture: KeyGesture, targets: &[KeyTarget], effect: KeyEffect) -> Self {
        let name = format!("{} {effect:?} {targets:?}", gesture.name());
        let double_time = if gesture == KeyGesture::Button(ButtonEvent::DoublePress) { DOUBLE_TIME } else { 0 };
        let is_simpler = matches!(effect, KeyEffect::AllOff | KeyEffect::TurnTemperature { .. });
        let action = KeyAction { targets: targets.to_vec(), effect };
        Self { name, gesture, action, contacts: contacts_of(gesture), double_time, starts: STARTS.to_vec(), unbound: None, is_simpler }
    }

    fn by(self, contacts: Vec<(u8, u64)>) -> Self {
        Self { name: format!("{} by {contacts:?}", self.name), contacts, ..self }
    }

    fn twice(self) -> Self {
        let contacts = self.contacts.repeat(2);
        self.by(contacts)
    }

    fn without(self, lamp: u8) -> Self {
        Self { name: format!("{}, lamp {lamp} is not bound", self.name), unbound: Some(lamp), is_simpler: true, ..self }
    }

    fn list(gesture: KeyGesture, commands: KeyCommands) -> Self {
        Self::on(gesture, &[], KeyEffect::Commands(commands))
    }
}

fn contacts_of(gesture: KeyGesture) -> Vec<(u8, u64)> {
    match gesture {
        PRESS => vec![(1, 200), (0, 100)],
        KeyGesture::Button(ButtonEvent::DoublePress) => TWICE.to_vec(),
        KeyGesture::Button(ButtonEvent::ButtonStuck | ButtonEvent::ButtonFree) => STUCK.to_vec(),
        _ => vec![(1, 1_300), (0, 100)],
    }
}

const fn lamp(id: u8) -> KeyTarget {
    KeyTarget::Lamp { adapter_id: 0, id }
}

const fn light(target: KeyTarget, verb: KeyVerb) -> KeyStep {
    KeyStep::Light { target, verb }
}

fn always(lit: Vec<KeyStep>) -> KeyCommands {
    KeyCommands { depends_on: None, lit, dark: Vec::new(), repeats: false }
}

const fn verb_after(verb: Option<KeyVerb>) -> Option<KeyVerb> {
    let Some(verb) = verb else { return Some(KeyVerb::Off) };
    Some(match verb {
        KeyVerb::Off => KeyVerb::LastActive,
        KeyVerb::LastActive => KeyVerb::Max,
        KeyVerb::Max => KeyVerb::Min,
        KeyVerb::Min => KeyVerb::Up,
        KeyVerb::Up => KeyVerb::Down,
        KeyVerb::Down => KeyVerb::StepUp,
        KeyVerb::StepUp => KeyVerb::StepDown,
        KeyVerb::StepDown => KeyVerb::OnAndStepUp,
        KeyVerb::OnAndStepUp => KeyVerb::StepDownAndOff,
        KeyVerb::StepDownAndOff => KeyVerb::StopFading,
        KeyVerb::StopFading => KeyVerb::Level(140),
        KeyVerb::Level(_) => KeyVerb::Scene(2),
        KeyVerb::Scene(_) => KeyVerb::Temperature(3_000),
        KeyVerb::Temperature(_) => KeyVerb::Colour([200, 40, 10]),
        KeyVerb::Colour(_) => return None,
    })
}

fn verbs() -> Vec<KeyVerb> {
    let each_kind = std::iter::successors(verb_after(None), |verb| verb_after(Some(*verb)));
    each_kind.chain([KeyVerb::Level(5), KeyVerb::Temperature(2_000)]).collect()
}

fn effect_after(effect: Option<&KeyEffect>) -> Option<KeyEffect> {
    let Some(effect) = effect else { return Some(KeyEffect::Toggle { level: None }) };
    Some(match effect {
        KeyEffect::Toggle { .. } => KeyEffect::On { level: 50 },
        KeyEffect::On { .. } => KeyEffect::Off,
        KeyEffect::Off => KeyEffect::Scene { scene: 2 },
        KeyEffect::Scene { .. } => KeyEffect::Temperature { kelvin: 3_000, level: None },
        KeyEffect::Temperature { .. } => KeyEffect::Colour { rgb: [200, 40, 10], level: None },
        KeyEffect::Colour { .. } => KeyEffect::AllOff,
        KeyEffect::AllOff => KeyEffect::Dim,
        KeyEffect::Dim => KeyEffect::Commands(always(Vec::new())),
        KeyEffect::Commands(_) => KeyEffect::OnThenOff { level: None, seconds: 60 },
        KeyEffect::OnThenOff { .. } => KeyEffect::Night { level: None, night_level: 9, from_min: 0, to_min: 1 },
        KeyEffect::Night { .. } => KeyEffect::NextScene { scenes: vec![2, 5] },
        KeyEffect::NextScene { .. } => KeyEffect::TurnBrightness,
        KeyEffect::TurnBrightness => KeyEffect::TurnTemperature { from_kelvin: WARM, to_kelvin: COOL },
        KeyEffect::TurnTemperature { .. } => KeyEffect::TurnColour,
        KeyEffect::TurnColour => return None,
    })
}

fn cases_of(effect: &KeyEffect) -> Vec<Case> {
    let pressed = |effect: KeyEffect| at_each_place(|targets| vec![Case::on(PRESS, targets, effect.clone())]);
    match effect {
        KeyEffect::Toggle { .. } => [None, Some(150)].into_iter().flat_map(|level| pressed(KeyEffect::Toggle { level })).collect(),
        KeyEffect::Temperature { kelvin, .. } => {
            [None, Some(150)].into_iter().flat_map(|level| pressed(KeyEffect::Temperature { kelvin: *kelvin, level })).collect()
        }
        KeyEffect::Colour { rgb, .. } => {
            [None, Some(150)].into_iter().flat_map(|level| pressed(KeyEffect::Colour { rgb: *rgb, level })).collect()
        }
        KeyEffect::On { .. } | KeyEffect::Off => pressed(effect.clone()),
        KeyEffect::Scene { .. } => [2, 5].into_iter().flat_map(|scene| pressed(KeyEffect::Scene { scene })).collect(),
        KeyEffect::AllOff => vec![Case::on(PRESS, &[], KeyEffect::AllOff)],
        KeyEffect::Dim => at_each_place(|targets| {
            let hold = Case::on(HOLD, targets, KeyEffect::Dim);
            vec![hold.clone(), hold.twice()]
        }),
        KeyEffect::Commands(_) => lists_of_one_command(),
        KeyEffect::TurnBrightness => turns(effect),
        KeyEffect::TurnTemperature { from_kelvin, to_kelvin } => {
            let backwards = KeyEffect::TurnTemperature { from_kelvin: *to_kelvin, to_kelvin: *from_kelvin };
            [effect, &backwards].into_iter().flat_map(turns).collect()
        }
        KeyEffect::OnThenOff { .. } | KeyEffect::Night { .. } | KeyEffect::NextScene { .. } | KeyEffect::TurnColour => Vec::new(),
    }
}

fn at_each_place(cases: impl Fn(&[KeyTarget]) -> Vec<Case>) -> Vec<Case> {
    places().iter().flat_map(|targets| cases(targets)).collect()
}

fn lists_of_one_command() -> Vec<Case> {
    let of = |(verb, target)| {
        let step = vec![light(target, verb)];
        let two = KeyCommands { depends_on: Some(target), dark: vec![light(target, KeyVerb::Level(77))], ..always(step.clone()) };
        [Case::list(HOLD, KeyCommands { repeats: true, ..always(step) }), Case::list(PRESS, two)]
    };
    verbs().into_iter().flat_map(|verb| [(verb, lamp(3)), (verb, HALL)]).flat_map(of).collect()
}

fn places() -> [Vec<KeyTarget>; 6] {
    [vec![lamp(0)], vec![lamp(3)], vec![HALL], vec![ALL], vec![lamp(0), lamp(1), lamp(5)], vec![lamp(4), ROOM]]
}

fn turned(contacts: [u8; 4], push: u8) -> impl Iterator<Item = (u8, u64)> {
    contacts.into_iter().cycle().take(DETENTS * contacts.len()).map(move |contact| (contact | push, CONTACT_MS))
}

fn is_the_same_turn(effect: &KeyEffect, targets: &[KeyTarget], start: &Start) -> bool {
    let is_lit = |lamp: usize| start.levels[lamp] > 0;
    let all_are_dark = !(0..LAMPS).any(is_lit);
    let first_is_lit = is_lit(if targets[0] == lamp(4) { 4 } else { 0 });
    match effect {
        KeyEffect::TurnBrightness if targets == [HALL] => !all_are_dark,
        KeyEffect::TurnBrightness => targets.len() == 1 || first_is_lit || all_are_dark,
        _ => !start.coloured && targets.len() <= TARGETS_AT_FULL_PACE,
    }
}

fn turns(effect: &KeyEffect) -> Vec<Case> {
    let by = |gesture, targets: &[KeyTarget], push: u8, ways: &[[u8; 4]]| {
        let contacts = ways.iter().flat_map(|contacts| turned(*contacts, push));
        let contacts = [(push, 100)].into_iter().chain(contacts).chain([(push, 200), (0, 500)]).collect();
        let case = Case::on(gesture, targets, effect.clone()).by(contacts);
        Case { starts: case.starts.iter().filter(|start| is_the_same_turn(effect, targets, start)).copied().collect(), ..case }
    };
    let one_way = at_each_place(|targets| [FORWARD, BACK].map(|way| by(KeyGesture::Turn, targets, 0, &[way])).to_vec());
    let there_and_back = [HALL, lamp(1), lamp(3)].map(|target| by(KeyGesture::Turn, &[target], 0, &[FORWARD, BACK, BACK]));
    one_way.into_iter().chain(there_and_back).chain([by(KeyGesture::PushAndTurn, &[HALL], PUSH, &[FORWARD])]).collect()
}

fn every_gesture() -> Vec<Case> {
    let toggle = |event| Case::on(KeyGesture::Button(event), &[HALL], KeyEffect::Toggle { level: Some(90) });
    let edges = [(ButtonEvent::Press, &TWICE[..]), (ButtonEvent::Release, &TWICE), (ButtonEvent::Release, &TWICE[..2])];
    let edges = edges.map(|(event, contacts)| Case { double_time: DOUBLE_TIME, ..toggle(event).by(contacts.to_vec()) });
    let freed = toggle(ButtonEvent::Release).by(STUCK.to_vec());
    GESTURES.map(toggle).into_iter().chain(edges).chain([freed]).collect()
}

fn on_a_lamp_not_bound() -> Vec<Case> {
    let targets = [lamp(0), lamp(1), lamp(5)];
    let effects = [KeyEffect::Toggle { level: Some(150) }, KeyEffect::On { level: 50 }, KeyEffect::Off, KeyEffect::Scene { scene: 2 }];
    let hold = Case::on(HOLD, &targets, KeyEffect::Dim);
    let pressed = effects.map(|effect| Case::on(PRESS, &targets, effect));
    pressed.into_iter().chain([hold.clone(), hold.twice()]).map(|case| case.without(0)).collect()
}

pub fn every_kind() -> Vec<Case> {
    let kinds = std::iter::successors(effect_after(None), |effect| effect_after(Some(effect)));
    kinds.flat_map(|effect| cases_of(&effect)).chain(every_gesture()).chain(on_a_lamp_not_bound()).collect()
}

pub fn lists_with_a_catch() -> Vec<Case> {
    let at = |target, level| light(target, KeyVerb::Level(level));
    let again = |between| Case::list(PRESS, always(vec![at(lamp(1), 90), at(between, 77), at(lamp(1), 140)]));
    let waiting = Case::list(PRESS, always(vec![at(HALL, 60), KeyStep::Wait(LONG_PAUSE_MS), light(HALL, KeyVerb::Off), KeyStep::Wait(PAUSE_MS), at(lamp(5), 33)]));
    let asked = KeyCommands { depends_on: Some(lamp(0)), dark: vec![at(lamp(0), 60), KeyStep::Wait(LONG_PAUSE_MS), at(lamp(4), 70)], ..always(vec![light(lamp(0), KeyVerb::Off)]) };
    let stopped = Case::list(PRESS, always(vec![at(HALL, 140), KeyStep::Wait(PAUSE_MS), light(HALL, KeyVerb::StopFading), at(lamp(5), 33)]));
    vec![again(HALL), again(ALL), again(lamp(2)), waiting.twice(), Case::list(PRESS, asked).twice(), stopped]
}

pub fn after_a_restart() -> Vec<Case> {
    let of_its_own = |targets: &[KeyTarget]| [None, Some(150)].map(|level| Case::on(PRESS, targets, KeyEffect::Toggle { level })).to_vec();
    let list = |asked| {
        let step = |verb| vec![light(lamp(3), verb), light(HALL, verb)];
        Case::list(PRESS, KeyCommands { depends_on: Some(asked), dark: step(KeyVerb::Level(77)), ..always(step(KeyVerb::Off)) })
    };
    let of_known_lamps = |case: &Case| case.action.targets != [ALL];
    let toggles = at_each_place(of_its_own).into_iter().filter(of_known_lamps);
    let toggles = toggles.map(|case| if case.action.targets == [HALL] { case.twice() } else { case });
    let cases = toggles.chain([lamp(0), lamp(1), HALL].map(list));
    cases.map(|case| Case { starts: vec![LIT, FIRST_LIT, FIRST_DARK, DARK], ..case }).collect()
}

pub fn two_keys() -> [Case; 2] {
    let list = always(vec![light(lamp(0), KeyVerb::Level(60)), light(lamp(5), KeyVerb::Level(33))]);
    [Case::on(PRESS, &[HALL], KeyEffect::Toggle { level: Some(90) }), Case::list(PRESS, list)]
}

struct Dice(u32);

impl Dice {
    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        of[(self.0 >> 8) as usize % of.len()]
    }

    fn steps(&mut self) -> Vec<KeyStep> {
        let places = [lamp(0), lamp(1), lamp(2), lamp(3), lamp(5), HALL, ROOM, ALL];
        let (verbs, count) = (verbs(), self.one_of(&[0, 1, 2, 3, 4]));
        let step = |dice: &mut Self| light(dice.one_of(&places), dice.one_of(&verbs));
        let first = step(self);
        let later = (0..count).map(|_| if self.one_of(&[0, 1, 2, 3, 4, 5]) == 0 { KeyStep::Wait(PAUSE_MS) } else { step(self) });
        std::iter::once(first).chain(later).collect()
    }
}

pub fn lists_of_chance() -> Vec<Case> {
    let list = |seed: u32| {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
        let depends_on = dice.one_of(&[None, Some(lamp(0)), Some(HALL)]);
        let (lit, dark) = (dice.steps(), if depends_on.is_some() { dice.steps() } else { Vec::new() });
        Case::list(PRESS, KeyCommands { depends_on, lit, dark, repeats: false })
    };
    SEEDS.map(list).zip(STARTS.iter().cycle()).map(|(case, start)| Case { starts: vec![*start], ..case }).collect()
}
