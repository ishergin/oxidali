use super::{MasterOff, MasterOn, Place, Stage, Stages};
use crate::rooms::presence::Glow;
use crate::rooms::{Column, RoomLight, Sight};

const MS_A_SECOND: u32 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Out,
    NightLight,
    Light,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageNow {
    pub glow: Glow,
    pub has_a_night_light: bool,
    pub is_to_be_lit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub after_ms: u32,
    pub stage: usize,
    pub act: Act,
}

const NOTHING_THERE: StageNow = StageNow { glow: Glow::Dark, has_a_night_light: false, is_to_be_lit: false };

impl RoomLight {
    fn for_a_master(&self, sight: &Sight, is_at_night: bool) -> StageNow {
        let column = if is_at_night { Column::Night } else { Column::Usual };
        StageNow {
            glow: self.glow(sight, false),
            has_a_night_light: self.has(Column::Night),
            is_to_be_lit: self.has(column) && !self.is_all_lit_in(column, sight),
        }
    }
}

impl Stage {
    #[must_use]
    pub fn now(&self, room: Option<&RoomLight>, sight: &Sight, is_at_night: bool) -> StageNow {
        match self.place {
            Place::Room(_) => room.map_or(NOTHING_THERE, |light| light.for_a_master(sight, is_at_night)),
            Place::Light(target) => {
                let sight = &sight.of_those_that_answer();
                let glow = target.channel().map_or_else(|| sight.glow_of(&self.lamps), |number| sight.glow_of_the_channel(number));
                let is_whole = target.channel().is_some() || self.lamps.without(&sight.lit).is_empty();
                StageNow { glow, has_a_night_light: false, is_to_be_lit: glow != Glow::Lit || !is_whole }
            }
        }
    }

    fn goes_out(&self, now: &StageNow) -> bool {
        match self.off {
            MasterOff::LeaveAlone => false,
            MasterOff::Off => now.glow != Glow::Dark,
            MasterOff::NightLightFirst { .. } => now.glow != Glow::Dark || now.has_a_night_light,
        }
    }

    #[must_use]
    pub const fn is_lit_by_its_master(&self) -> bool {
        !matches!(self.on, MasterOn::LeaveAlone)
    }

    #[must_use]
    pub const fn is_put_out_by_its_master(&self) -> bool {
        !matches!(self.off, MasterOff::LeaveAlone)
    }

    fn out_at(&self, now: &StageNow, turn: Turn) -> Vec<Turn> {
        match self.off {
            MasterOff::NightLightFirst { seconds } if now.has_a_night_light => {
                let out = Turn { after_ms: turn.after_ms + u32::from(seconds) * MS_A_SECOND, ..turn };
                vec![Turn { act: Act::NightLight, ..turn }, out]
            }
            _ => vec![turn],
        }
    }
}

impl Stages {
    #[must_use]
    pub fn goes_dark(&self, now: &[StageNow]) -> bool {
        let is_any = |asked: fn(&Stage, bool) -> bool| self.0.iter().zip(now).any(|(stage, now)| asked(stage, now.glow == Glow::Lit));
        let is_one_to_put_out = is_any(|stage, is_lit| is_lit && stage.is_lit_by_its_master() && stage.is_put_out_by_its_master());
        let is_one_to_light = is_any(|stage, is_lit| !is_lit && stage.is_lit_by_its_master());
        is_one_to_put_out || (!is_one_to_light && is_any(|stage, _| stage.is_put_out_by_its_master()))
    }

    #[must_use]
    pub fn burns(&self, now: &[StageNow]) -> bool {
        self.0.iter().zip(now).any(|(stage, now)| stage.is_lit_by_its_master() && now.glow == Glow::Lit)
    }

    #[must_use]
    pub fn puts_a_light_out(&self, now: &[StageNow]) -> bool {
        self.0.iter().zip(now).any(|(stage, now)| stage.is_put_out_by_its_master() && now.glow == Glow::Lit)
    }

    #[must_use]
    pub fn out_in_turn(&self, now: &[StageNow], in_any_case: bool) -> Vec<Turn> {
        let goes_out = |at: &usize| self.0[*at].goes_out(&now[*at]);
        let in_turn = self.in_turn((0..self.0.len()).filter(goes_out), Act::Out);
        let last_ms = in_turn.last().map_or(0, |turn| turn.after_ms);
        let mut turns: Vec<Turn> = in_turn.into_iter().flat_map(|turn| self.0[turn.stage].out_at(&now[turn.stage], turn)).collect();
        if in_any_case {
            let is_left = |at: &usize| self.0[*at].is_put_out_by_its_master() && !goes_out(at);
            turns.extend((0..self.0.len()).filter(is_left).map(|stage| Turn { after_ms: last_ms, stage, act: Act::Out }));
        }
        turns.sort_by_key(|turn| turn.after_ms);
        turns
    }

    #[must_use]
    pub fn lit_in_turn(&self, now: &[StageNow]) -> Vec<Turn> {
        let is_lit = |at: &usize| self.0[*at].is_lit_by_its_master() && now[*at].is_to_be_lit;
        self.in_turn((0..self.0.len()).rev().filter(is_lit), Act::Light)
    }

    #[must_use]
    pub fn back_in_turn(&self, moved: &[(usize, Act)]) -> Vec<Turn> {
        let in_turn = self.in_turn(moved.iter().rev().map(|(stage, _)| *stage), Act::Back);
        in_turn.into_iter().zip(moved.iter().rev()).map(|(turn, (_, act))| Turn { act: *act, ..turn }).collect()
    }

    fn in_turn(&self, order: impl Iterator<Item = usize>, act: Act) -> Vec<Turn> {
        let (mut after_ms, mut before) = (0, None);
        let turn = |stage: usize| {
            after_ms += before.replace(stage).map_or(0, |before| u32::from(self.0[stage.min(before)].pause_ms));
            Turn { after_ms, stage, act }
        };
        order.map(turn).collect()
    }
}
