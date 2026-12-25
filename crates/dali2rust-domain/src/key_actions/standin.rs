use dali2rust_button_record::{
    Action, Condition, Gesture, NewAction, RecordError, Settings, SettingsWriter, Source, Step, Target, Turn,
};

use super::{KeyAction, KeyCommands, KeyEffect, KeyGesture, KeyStep, KeyTarget, KeyVerb, MAX_KEY_STEPS};
use crate::dali::dev103::ButtonEvent;
use crate::dali::devices::dt8_color::{dim_level_to_srgb_channel, srgb_channel_to_dim_level};

const LIT_AND_COLOURED: usize = 2;
const MIREK_PER_KELVIN: u32 = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standin {
    pub repeats: bool,
    pub condition: Condition,
    pub lit: Vec<Step>,
    pub dark: Vec<Step>,
    pub back: Option<Box<Standin>>,
}

impl Standin {
    #[must_use]
    pub fn always(lit: Vec<Step>) -> Self {
        Self { repeats: false, condition: Condition::Always, lit, dark: Vec::new(), back: None }
    }

    pub fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        let asked = |half: &Self| match half.condition {
            Condition::Lamp(target) => Some(target),
            Condition::Always | Condition::Remembered => None,
        };
        self.halves().flat_map(move |half| asked(half).into_iter().chain(half.steps().filter_map(Step::target)))
    }

    pub fn steps(&self) -> impl Iterator<Item = &Step> + '_ {
        self.lit.iter().chain(&self.dark)
    }

    fn halves(&self) -> impl Iterator<Item = &Self> + '_ {
        std::iter::once(self).chain(self.back.as_deref())
    }

    fn half(&self, forward: bool) -> Option<&Self> {
        if forward {
            return Some(self).filter(|_| self.back.is_none() || self.steps().next().is_some());
        }
        self.back.as_deref()
    }

    fn of_both(forward: Option<Self>, back: Option<Self>) -> Option<Self> {
        let back = back.map(Box::new);
        match forward {
            Some(forward) => Some(Self { back, ..forward }),
            None => back.map(|back| Self { back: Some(back), ..Self::always(Vec::new()) }),
        }
    }
}

impl From<&Action<'_>> for Standin {
    fn from(action: &Action<'_>) -> Self {
        let dark = if action.condition == Condition::Always { Vec::new() } else { action.steps(false).collect() };
        Self { repeats: action.repeats, condition: action.condition, lit: action.steps(true).collect(), dark, back: None }
    }
}

fn converted(value: u32) -> u16 {
    let rounded = MIREK_PER_KELVIN.saturating_add(value / 2).checked_div(value).unwrap_or(0);
    u16::try_from(rounded).unwrap_or(u16::MAX)
}

fn step_of(target: Target, verb: KeyVerb) -> Step {
    match verb {
        KeyVerb::Off => Step::Off(target),
        KeyVerb::LastActive => Step::LastActive(target),
        KeyVerb::Max => Step::Max(target),
        KeyVerb::Min => Step::Min(target),
        KeyVerb::Up => Step::Up(target),
        KeyVerb::Down => Step::Down(target),
        operand => step_with_operand(target, operand),
    }
}

fn step_with_operand(target: Target, verb: KeyVerb) -> Step {
    match verb {
        KeyVerb::StepUp => Step::StepUp(target),
        KeyVerb::StepDown => Step::StepDown(target),
        KeyVerb::OnAndStepUp => Step::OnAndStepUp(target),
        KeyVerb::StepDownAndOff => Step::StepDownAndOff(target),
        KeyVerb::Level(level) => Step::Level(target, level),
        KeyVerb::Scene(scene) => Step::Scene(target, scene),
        KeyVerb::Temperature(kelvin) => Step::Temperature(target, converted(u32::from(kelvin))),
        KeyVerb::Colour(rgb) => Step::Colour(target, rgb.map(srgb_channel_to_dim_level)),
        _ => Step::StopFading(target),
    }
}

fn on_at(level: Option<u8>) -> KeyVerb {
    level.map_or(KeyVerb::LastActive, KeyVerb::Level)
}

struct Plan<'a> {
    targets: Vec<Target>,
    resolve: &'a dyn Fn(KeyTarget) -> Option<Target>,
}

impl Plan<'_> {
    fn each(&self, verbs: &[KeyVerb]) -> Vec<Step> {
        self.targets.iter().flat_map(|target| verbs.iter().map(|verb| step_of(*target, *verb))).collect()
    }

    fn always(&self, verbs: &[KeyVerb]) -> Standin {
        Standin::always(self.each(verbs))
    }

    fn asking_the_first(&self, lit: Vec<Step>, dark: Vec<Step>) -> Option<Standin> {
        let condition = Condition::Lamp(*self.targets.first()?);
        Some(Standin { condition, dark, ..Standin::always(lit) })
    }

    fn toggle(&self, level: Option<u8>) -> Option<Standin> {
        self.asking_the_first(self.each(&[KeyVerb::Off]), self.each(&[on_at(level)]))
    }

    fn dim(&self) -> Option<Standin> {
        let steps: Vec<Step> = self.targets.iter().map(|target| Step::DimAlternate(*target)).collect();
        self.asking_the_first(steps.clone(), steps).map(|standin| Standin { repeats: true, ..standin })
    }

    fn list(&self, steps: &[KeyStep]) -> Vec<Step> {
        let step = |step: &KeyStep| match *step {
            KeyStep::Light { target, verb } => Some(step_of((self.resolve)(target)?, verb)),
            KeyStep::Wait(time) => Some(Step::Pause(time)),
        };
        steps.iter().filter_map(step).collect()
    }

    fn commands(&self, commands: &KeyCommands) -> Standin {
        let condition = match commands.depends_on {
            None => Condition::Always,
            Some(asked) => (self.resolve)(asked).map_or(Condition::Remembered, Condition::Lamp),
        };
        let (lit, dark) = (self.list(&commands.lit), self.list(&commands.dark));
        Standin { repeats: commands.repeats, condition, lit, dark, back: None }
    }

    fn standin(&self, effect: &KeyEffect) -> Option<Standin> {
        let with = |colour, level: Option<u8>| match level {
            Some(level) if self.targets.len() * LIT_AND_COLOURED > MAX_KEY_STEPS => self.always(&[KeyVerb::Level(level)]),
            Some(level) => self.always(&[colour, KeyVerb::Level(level)]),
            None => self.always(&[colour]),
        };
        match effect {
            KeyEffect::Toggle { level } | KeyEffect::OnThenOff { level, .. } | KeyEffect::Night { level, .. } => {
                self.toggle(*level)
            }
            KeyEffect::On { level } => Some(self.always(&[KeyVerb::Level(*level)])),
            KeyEffect::Off | KeyEffect::AllOff => Some(self.always(&[KeyVerb::Off])),
            KeyEffect::Scene { scene } => Some(self.always(&[KeyVerb::Scene(*scene)])),
            KeyEffect::NextScene { scenes } => Some(self.always(&[KeyVerb::Scene(*scenes.first()?)])),
            KeyEffect::Temperature { kelvin, level } => Some(with(KeyVerb::Temperature(*kelvin), *level)),
            KeyEffect::Colour { rgb, level } => Some(with(KeyVerb::Colour(*rgb), *level)),
            KeyEffect::Commands(commands) => Some(self.commands(commands)),
            KeyEffect::Dim => self.dim(),
            KeyEffect::TurnBrightness | KeyEffect::TurnTemperature { .. } | KeyEffect::TurnColour => self.turn(effect),
        }
    }
}

#[must_use]
pub fn standin_of(action: &KeyAction, resolve: &dyn Fn(KeyTarget) -> Option<Target>) -> Option<Standin> {
    let everywhere = match &action.effect {
        KeyEffect::AllOff => true,
        KeyEffect::NextScene { .. } => action.targets.is_empty(),
        _ => false,
    };
    let targets = if everywhere {
        vec![Target::Broadcast]
    } else {
        action.targets.iter().filter_map(|target| resolve(*target)).collect()
    };
    let standin = Plan { targets, resolve }.standin(&action.effect)?;
    let acts = standin.steps().any(|step| step.target().is_some());
    acts.then_some(standin)
}

#[must_use]
pub fn does_the_same(effect: &KeyEffect, standin: &Standin) -> bool {
    let coloured = |step: &Step| matches!(step, Step::Temperature(..) | Step::Colour(..));
    match effect {
        KeyEffect::OnThenOff { .. } | KeyEffect::Night { .. } | KeyEffect::NextScene { .. } | KeyEffect::AllOff => false,
        KeyEffect::TurnTemperature { .. } => false,
        KeyEffect::Temperature { .. } | KeyEffect::Colour { .. } => standin.lit.iter().any(coloured),
        _ => true,
    }
}

#[must_use]
pub fn standin_in(settings: &Settings, instance: u8, gesture: KeyGesture) -> Option<Standin> {
    let held = |source: Source| {
        let mut held = settings.actions().map(|(_, held)| held);
        held.find(|held| (held.instance, held.source) == (instance, source)).map(|held| Standin::from(&held))
    };
    let (forward, back) = sources_of(gesture);
    Standin::of_both(held(forward), back.and_then(held))
}

pub fn with_standin(
    settings: &Settings,
    controllers_group: Option<u8>,
    (instance, gesture): (u8, KeyGesture),
    standin: Option<&Standin>,
) -> Result<Settings, RecordError> {
    let (forward, back) = sources_of(gesture);
    let mut writer = SettingsWriter::new(settings.port_mode())
        .indicators(settings.indicators_fitted())
        .controllers_group(controllers_group)
        .encoder(settings.encoder_reversed(), settings.transitions_per_detent());
    let half = |source| standin.and_then(|standin| standin.half(source == forward));
    let mut waiting: Vec<Source> = std::iter::once(forward).chain(back).collect();
    for (_, held) in settings.actions() {
        let asked = waiting.iter().position(|source| (held.instance, held.source) == (instance, *source));
        let Some(asked) = asked else {
            put(&mut writer, held.instance, held.source, &Standin::from(&held))?;
            continue;
        };
        waiting.remove(asked);
        half(held.source).map_or(Ok(()), |half| put(&mut writer, instance, held.source, half))?;
    }
    for source in waiting {
        half(source).map_or(Ok(()), |half| put(&mut writer, instance, source, half))?;
    }
    writer.finish()
}

fn put(writer: &mut SettingsWriter, instance: u8, source: Source, standin: &Standin) -> Result<(), RecordError> {
    let Standin { repeats, condition, ref lit, ref dark, .. } = *standin;
    writer.action(&NewAction { instance, source, repeats, condition, lit, dark })
}

pub(super) const fn sources_of(gesture: KeyGesture) -> (Source, Option<Source>) {
    match gesture {
        KeyGesture::Button(event) => (source_of(event), None),
        KeyGesture::Turn => (Source::Knob(Turn::Clockwise), Some(Source::Knob(Turn::CounterClockwise))),
        KeyGesture::PushAndTurn => {
            (Source::Knob(Turn::PressedClockwise), Some(Source::Knob(Turn::PressedCounterClockwise)))
        }
    }
}

const fn source_of(event: ButtonEvent) -> Source {
    Source::Key(match event {
        ButtonEvent::Release => Gesture::Released,
        ButtonEvent::Press => Gesture::Pressed,
        ButtonEvent::ShortPress => Gesture::Short,
        ButtonEvent::DoublePress => Gesture::Double,
        ButtonEvent::LongPressStart => Gesture::LongStart,
        ButtonEvent::LongPressRepeat => Gesture::LongRepeat,
        ButtonEvent::LongPressStop => Gesture::LongStop,
        ButtonEvent::ButtonFree => Gesture::Free,
        ButtonEvent::ButtonStuck => Gesture::Stuck,
    })
}

#[must_use]
pub fn gesture_of(source: Source) -> Option<KeyGesture> {
    KeyGesture::all().find(|gesture| {
        let (forward, back) = sources_of(*gesture);
        forward == source || back == Some(source)
    })
}

pub type Adopted<'a> = &'a dyn Fn(Target) -> Option<KeyTarget>;

#[must_use]
pub fn adopted(standin: &Standin, gesture: KeyGesture, place: Adopted<'_>) -> Option<KeyAction> {
    if gesture.is_a_turn() {
        return turn::adopted_turn(standin, place);
    }
    let simple = simple_deed(standin).and_then(|effect| {
        let targets: Option<Vec<KeyTarget>> = standin.lit.iter().map(|step| place(step.target()?)).collect();
        Some(KeyAction { targets: targets?, effect })
    });
    let same = |action: &KeyAction| {
        let back = |target: KeyTarget| standin.lit.iter().filter_map(Step::target).find(|at| place(*at) == Some(target));
        action.check(gesture).is_ok() && standin_of(action, &back).as_ref() == Some(standin)
    };
    simple.filter(same).or_else(|| adopted_list(standin, place).filter(|action| action.check(gesture).is_ok()))
}

fn simple_deed(standin: &Standin) -> Option<KeyEffect> {
    let (first, other) = (*standin.lit.first()?, standin.dark.first().copied());
    let deed = match (first, other) {
        (Step::DimAlternate(_), Some(Step::DimAlternate(_))) => KeyEffect::Dim,
        (Step::Off(_), None) => KeyEffect::Off,
        (Step::Off(_), Some(Step::LastActive(_))) => KeyEffect::Toggle { level: None },
        (Step::Off(_), Some(Step::Level(_, level))) => KeyEffect::Toggle { level: Some(level) },
        (Step::Level(_, level), None) => KeyEffect::On { level },
        (Step::Scene(_, scene), None) => KeyEffect::Scene { scene },
        (Step::Temperature(_, mirek), None) => {
            KeyEffect::Temperature { kelvin: converted(u32::from(mirek)), level: None }
        }
        (Step::Colour(_, channels), None) => KeyEffect::Colour { rgb: channels.map(dim_level_to_srgb_channel), level: None },
        _ => return None,
    };
    Some(deed)
}

fn adopted_list(standin: &Standin, place: Adopted<'_>) -> Option<KeyAction> {
    let list = |steps: &[Step]| -> Option<Vec<KeyStep>> { steps.iter().map(|step| adopted_step(*step, place)).collect() };
    let asked = match standin.condition {
        Condition::Always => None,
        Condition::Lamp(target) => Some(target),
        Condition::Remembered => Some(standin.lit.iter().chain(&standin.dark).find_map(Step::target)?),
    };
    let depends_on = match asked {
        Some(target) => Some(place(target)?),
        None => None,
    };
    let commands =
        KeyCommands { depends_on, lit: list(&standin.lit)?, dark: list(&standin.dark)?, repeats: standin.repeats };
    Some(KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(commands) })
}

fn adopted_step(step: Step, place: Adopted<'_>) -> Option<KeyStep> {
    if let Step::Pause(time) = step {
        return Some(KeyStep::Wait(time));
    }
    let verb = match step {
        Step::Level(_, level) => KeyVerb::Level(level),
        Step::Scene(_, scene) => KeyVerb::Scene(scene),
        Step::Temperature(_, mirek) => KeyVerb::Temperature(converted(u32::from(mirek))),
        Step::Colour(_, channels) => KeyVerb::Colour(channels.map(dim_level_to_srgb_channel)),
        plain => plain_verb(plain)?,
    };
    Some(KeyStep::Light { target: place(step.target()?)?, verb })
}

fn plain_verb(step: Step) -> Option<KeyVerb> {
    const PLAIN: [KeyVerb; 11] = [
        KeyVerb::Off,
        KeyVerb::LastActive,
        KeyVerb::Max,
        KeyVerb::Min,
        KeyVerb::Up,
        KeyVerb::Down,
        KeyVerb::StepUp,
        KeyVerb::StepDown,
        KeyVerb::OnAndStepUp,
        KeyVerb::StepDownAndOff,
        KeyVerb::StopFading,
    ];
    let target = step.target()?;
    PLAIN.into_iter().find(|verb| step_of(target, *verb) == step)
}

mod turn;
