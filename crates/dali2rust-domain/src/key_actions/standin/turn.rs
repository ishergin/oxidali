use dali2rust_button_record::{Step, Target};

use super::{Adopted, Plan, Standin};
use crate::key_actions::{KeyAction, KeyEffect, KeyTarget, MAX_KEY_STEPS};

const STEPS_PER_DETENT: usize = 4;
const WARM_WHITE_KELVIN: u16 = 2_700;
const COOL_WHITE_KELVIN: u16 = 6_500;

type Verb = fn(Target) -> Step;

impl Plan<'_> {
    pub(super) fn turn(&self, effect: &KeyEffect) -> Option<Standin> {
        let (forward, back) = match effect {
            KeyEffect::TurnBrightness => (self.brighter()?, self.moved(Step::Down, 1)),
            KeyEffect::TurnTemperature { from_kelvin, to_kelvin } => {
                let times = (MAX_KEY_STEPS / self.targets.len().max(1)).clamp(1, STEPS_PER_DETENT);
                let (cooler, warmer) = (self.moved(Step::Cooler, times), self.moved(Step::Warmer, times));
                if from_kelvin < to_kelvin { (cooler, warmer) } else { (warmer, cooler) }
            }
            _ => (self.moved(Step::HueForward, 1), self.moved(Step::HueBack, 1)),
        };
        Some(Standin { back: Some(Box::new(back)), ..forward })
    }

    fn brighter(&self) -> Option<Standin> {
        let each = |verb: Verb| self.targets.iter().copied().map(verb).collect();
        self.asking_the_first(each(Step::Up), each(Step::OnAndStepUp))
    }

    fn moved(&self, verb: Verb, times: usize) -> Standin {
        let once = self.targets.iter().copied().map(verb);
        Standin::always(once.flat_map(|step| std::iter::repeat_n(step, times)).collect())
    }
}

#[must_use]
pub(super) fn adopted_turn(standin: &Standin, place: Adopted<'_>) -> Option<KeyAction> {
    let back = standin.back.as_deref()?;
    let effect = deed(standin, back)?;
    let mut targets: Vec<KeyTarget> = Vec::new();
    for target in standin.steps().chain(back.steps()).filter_map(Step::target) {
        let target = place(target)?;
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    Some(KeyAction { targets, effect })
}

fn deed(forward: &Standin, back: &Standin) -> Option<KeyEffect> {
    let turns = |ahead: fn(&Step) -> bool, behind: fn(&Step) -> bool| {
        let all = |half: &Standin, moves: fn(&Step) -> bool| half.steps().next().is_some() && half.steps().all(moves);
        all(forward, ahead) && all(back, behind)
    };
    let (warm, cool) = (WARM_WHITE_KELVIN, COOL_WHITE_KELVIN);
    if turns(brightens, dims) {
        Some(KeyEffect::TurnBrightness)
    } else if turns(cools, warms) {
        Some(KeyEffect::TurnTemperature { from_kelvin: warm, to_kelvin: cool })
    } else if turns(warms, cools) {
        Some(KeyEffect::TurnTemperature { from_kelvin: cool, to_kelvin: warm })
    } else {
        let hues = turns(|step| matches!(step, Step::HueForward(_)), |step| matches!(step, Step::HueBack(_)));
        hues.then_some(KeyEffect::TurnColour)
    }
}

const fn brightens(step: &Step) -> bool {
    matches!(step, Step::Up(_) | Step::StepUp(_) | Step::OnAndStepUp(_))
}

const fn dims(step: &Step) -> bool {
    matches!(step, Step::Down(_) | Step::StepDown(_) | Step::StepDownAndOff(_))
}

const fn cools(step: &Step) -> bool {
    matches!(step, Step::Cooler(_))
}

const fn warms(step: &Step) -> bool {
    matches!(step, Step::Warmer(_))
}
