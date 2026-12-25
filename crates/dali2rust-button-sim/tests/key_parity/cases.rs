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
const DETENT: [(u8, u64); 4] = [(0b01, 20), (0b11, 20), (0b10, 20), (0b00, 20)];

pub const DARK: usize = 0;
pub const STARTS: [([u8; LAMPS], [u8; LAMPS]); 5] = [
    ([0; LAMPS], [100, 120, 80, 60, 40, 200]),
    ([100, 120, 80, 60, 40, 200], [0; LAMPS]),
    ([100, 0, 0, 0, 40, 0], [100, 120, 80, 60, 40, 200]),
    ([0, 120, 80, 60, 0, 200], [100, 120, 80, 60, 40, 200]),
    ([254, 254, 254, 220, 254, 254], [0; LAMPS]),
];

#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,
    pub gesture: KeyGesture,
    pub action: KeyAction,
    pub contacts: Vec<(u8, u64)>,
    pub double_time: u8,
}

impl Case {
    fn on(gesture: KeyGesture, targets: &[KeyTarget], effect: KeyEffect) -> Self {
        let name = format!("{} {effect:?} {targets:?}", gesture.name());
        let double_time = if gesture == KeyGesture::Button(ButtonEvent::DoublePress) { DOUBLE_TIME } else { 0 };
        Self { name, gesture, action: KeyAction { targets: targets.to_vec(), effect }, contacts: contacts_of(gesture), double_time }
    }

    fn list(gesture: KeyGesture, commands: KeyCommands) -> Self {
        Self::on(gesture, &[], KeyEffect::Commands(commands))
    }
}

fn contacts_of(gesture: KeyGesture) -> Vec<(u8, u64)> {
    match gesture {
        KeyGesture::Turn => DETENT.iter().copied().cycle().take(3 * DETENT.len()).chain([(0, 500)]).collect(),
        PRESS => vec![(1, 200), (0, 100)],
        KeyGesture::Button(ButtonEvent::DoublePress) => TWICE.to_vec(),
        KeyGesture::Button(ButtonEvent::ButtonStuck | ButtonEvent::ButtonFree) => vec![(1, 21_000), (0, 100)],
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

fn verbs() -> [KeyVerb; 17] {
    [
        KeyVerb::Off, KeyVerb::LastActive, KeyVerb::Max, KeyVerb::Min, KeyVerb::Up, KeyVerb::Down, KeyVerb::StepUp, KeyVerb::StepDown,
        KeyVerb::OnAndStepUp, KeyVerb::StepDownAndOff, KeyVerb::StopFading, KeyVerb::Level(140), KeyVerb::Scene(2),
        KeyVerb::Temperature(3_000), KeyVerb::Colour([200, 40, 10]), KeyVerb::Level(5), KeyVerb::Temperature(2_000),
    ]
}

fn effects() -> Vec<KeyEffect> {
    let mut effects = vec![KeyEffect::On { level: 50 }, KeyEffect::Off, KeyEffect::Scene { scene: 2 }, KeyEffect::Scene { scene: 5 }];
    for level in [None, Some(150)] {
        effects.push(KeyEffect::Toggle { level });
        effects.push(KeyEffect::Temperature { kelvin: 3_000, level });
        effects.push(KeyEffect::Colour { rgb: [200, 40, 10], level });
    }
    effects
}

fn places() -> [Vec<KeyTarget>; 6] {
    [vec![lamp(0)], vec![lamp(3)], vec![HALL], vec![ALL], vec![lamp(0), lamp(1), lamp(5)], vec![lamp(4), ROOM]]
}

pub fn every_kind() -> Vec<Case> {
    let mut cases = Vec::new();
    for targets in places() {
        cases.extend(effects().into_iter().map(|effect| Case::on(PRESS, &targets, effect)));
        let dim = Case::on(HOLD, &targets, KeyEffect::Dim);
        cases.push(Case { contacts: dim.contacts.repeat(2), ..dim.clone() });
        cases.push(dim);
    }
    cases.extend(GESTURES.map(|event| Case::on(KeyGesture::Button(event), &[HALL], KeyEffect::Toggle { level: Some(90) })));
    for (event, contacts) in [(ButtonEvent::Press, &TWICE[..]), (ButtonEvent::Release, &TWICE), (ButtonEvent::Release, &TWICE[..2])] {
        let edge = Case::on(KeyGesture::Button(event), &[HALL], KeyEffect::Toggle { level: Some(90) });
        cases.push(Case { contacts: contacts.to_vec(), double_time: DOUBLE_TIME, ..edge });
    }
    for verb in verbs() {
        for target in [lamp(3), HALL] {
            let step = vec![light(target, verb)];
            let two = KeyCommands { depends_on: Some(target), dark: vec![light(target, KeyVerb::Level(77))], ..always(step.clone()) };
            cases.push(Case::list(HOLD, KeyCommands { repeats: true, ..always(step) }));
            cases.push(Case::list(PRESS, two));
        }
    }
    cases
}

pub fn lists_with_a_catch() -> Vec<Case> {
    let at = |target, level| light(target, KeyVerb::Level(level));
    let again = |between| Case::list(PRESS, always(vec![at(lamp(1), 90), at(between, 77), at(lamp(1), 140)]));
    let waiting = Case::list(PRESS, always(vec![at(HALL, 60), KeyStep::Wait(LONG_PAUSE_MS), light(HALL, KeyVerb::Off), KeyStep::Wait(PAUSE_MS), at(lamp(5), 33)]));
    let asked = KeyCommands { depends_on: Some(lamp(0)), dark: vec![at(lamp(0), 60), KeyStep::Wait(LONG_PAUSE_MS), at(lamp(4), 70)], ..always(vec![light(lamp(0), KeyVerb::Off)]) };
    let pressed_twice = |case: Case| Case { contacts: case.contacts.repeat(2), ..case };
    vec![again(HALL), again(ALL), again(lamp(2)), pressed_twice(waiting), pressed_twice(Case::list(PRESS, asked))]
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
        let count = self.one_of(&[0, 1, 2, 3, 4]);
        let step = |dice: &mut Self| light(dice.one_of(&places), dice.one_of(&verbs()));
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
    SEEDS.map(list).collect()
}
