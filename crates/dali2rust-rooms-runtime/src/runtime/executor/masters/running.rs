use std::collections::VecDeque;

use dali2rust_contracts::rules_chain_depth;
use dali2rust_domain::rooms::masters::{Act, AsItWas, Due, MasterPass, Place, Stage, Stages, Was};
use dali2rust_domain::rooms::night::{NightCause, RoomSet};
use dali2rust_domain::rooms::{Brightness, LampSet, RoomLamp, RoomTarget};

use crate::runtime::asked::Lights;
use crate::runtime::executor::by_hcl::{Light, Told};

pub(in crate::runtime::executor) type Asker = (NightCause, u64);

#[derive(Default)]
pub(in crate::runtime::executor) struct Masters {
    pub(super) running: Vec<Running>,
    pub(super) was: AsItWas,
    pub(super) steps: VecDeque<(Light, Option<u64>)>,
    pub(super) nights: (RoomSet, bool),
}

#[derive(Default)]
pub(super) struct Reach {
    pub(super) lamps: LampSet,
    pub(super) channels: Vec<u8>,
}

pub(super) struct Running {
    pub(super) pass: MasterPass,
    pub(super) by: Asker,
    pub(super) memory: Memory,
    pub(super) before: AsItWas,
    pub(super) nightlights: Vec<RoomTarget>,
    pub(super) waited: Reach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Memory {
    Unused,
    Written,
    Read,
}

pub(super) struct ItsTurn {
    at: usize,
    pub(super) due: Due,
    pub(super) cause: Option<u64>,
    pub(super) in_any_case: bool,
    pub(super) memory: Memory,
    pub(super) is_moved_whole: bool,
}

impl Running {
    pub(super) fn of(pass: MasterPass, by: Asker, memory: Memory) -> Self {
        Self { pass, by, memory, before: AsItWas::default(), nightlights: Vec::new(), waited: Reach::default() }
    }

    pub(super) fn turned_back(self, by: Asker, now_ms: u64) -> Self {
        let act = |stage: &Stage| match self.before.knows(&stage.lamps, &stage.channels) {
            true => Some(Act::Back),
            false => (stage.is_lit_by_its_master() && self.waited.covers(stage)).then_some(Act::Light),
        };
        let pass = self.pass.turned_back(act, now_ms);
        Self { pass, by, memory: Memory::Read, ..self }
    }

    fn takes_over_the_way(&mut self, from: &Self) {
        from.pass.stages_on_the_way().for_each(|stage| self.before.takes(&from.before, &stage.lamps, &stage.channels));
        self.nightlights.extend(&from.nightlights);
    }
}

impl Reach {
    fn of<'a>(stages: impl Iterator<Item = &'a Stage>) -> Self {
        let mut reach = Self::default();
        for stage in stages {
            reach.lamps = reach.lamps.or(&stage.lamps);
            reach.channels.extend(&stage.channels);
        }
        reach
    }

    fn covers(&self, stage: &Stage) -> bool {
        stage.lamps.without(&self.lamps).is_empty() && self.others_of(&stage.channels).is_empty()
    }

    pub(super) fn meets(&self, stage: &Stage) -> bool {
        !self.lamps.and(&stage.lamps).is_empty() || self.channels.iter().any(|number| stage.channels.contains(number))
    }

    pub(super) fn others_of(&self, channels: &[u8]) -> Vec<u8> {
        channels.iter().copied().filter(|number| !self.channels.contains(number)).collect()
    }
}

impl Masters {
    pub(in crate::runtime::executor) fn stop(&mut self) {
        self.running.clear();
        self.steps.clear();
    }

    pub(in crate::runtime::executor) fn are_at_work(&self) -> bool {
        !self.running.is_empty() || self.has_steps()
    }

    pub(in crate::runtime::executor) fn has_steps(&self) -> bool {
        !self.steps.is_empty()
    }

    pub(in crate::runtime::executor) fn first_step(&self) -> Option<(Light, Option<u64>)> {
        self.steps.front().copied()
    }

    pub(in crate::runtime::executor) fn the_first_is_told(&mut self, lamp_by_lamp: &[(RoomLamp, u8)]) {
        let Some((_, cause)) = self.steps.pop_front() else { return };
        for (lamp, level) in lamp_by_lamp.iter().rev() {
            self.steps.push_front((((*lamp).into(), Told::At(Brightness::Level(*level))), cause));
        }
    }

    pub(in crate::runtime::executor) fn next_at_ms(&self) -> Option<u64> {
        self.running.iter().filter_map(|one| one.pass.next_at_ms()).min()
    }

    pub(in crate::runtime::executor) fn sees_a_step(&mut self, lights: Lights, is_lit: bool) {
        match lights {
            _ if !is_lit => {}
            Lights::Lamps(lamps) => self.was.forget(&lamps.without(&self.on_the_way().lamps)),
            Lights::Channel(number) if self.on_the_way().channels.contains(&number) => {}
            Lights::Channel(number) => self.was.forget_channel(number),
        }
    }

    pub(super) fn on_the_way(&self) -> Reach {
        Reach::of(self.running.iter().flat_map(|one| one.pass.stages_on_the_way()))
    }

    pub(super) fn on_the_way_of(&self, master: u8) -> Reach {
        Reach::of(self.running.iter().filter(|one| one.pass.master == master).flat_map(|one| one.pass.stages_on_the_way()))
    }

    pub(super) fn recall_those_on_the_way(&mut self, stages: &Stages) {
        let lit = Reach::of(stages.iter().filter(|stage| stage.is_lit_by_its_master()));
        for one in &self.running {
            for Stage { lamps, channels, .. } in one.pass.stages_on_the_way().filter(|stage| lit.meets(stage)) {
                if one.before.knows_a_light(lamps, channels) {
                    self.was.takes(&one.before, lamps, channels);
                } else if !self.was.knows_a_light(lamps, channels) {
                    self.was.takes(&AsItWas::default(), lamps, channels);
                }
            }
        }
    }

    pub(in crate::runtime::executor) fn leave_the_night_to_a_hand(&mut self, rooms: RoomSet, is_the_house: bool) {
        self.running.iter_mut().for_each(|one| one.pass.begun = one.pass.begun.without(rooms, is_the_house));
    }

    pub(in crate::runtime::executor) fn stop_lighting(&mut self) {
        self.running.retain(|one| one.pass.is_going_dark);
        self.steps.retain(|((_, told), _)| *told == Told::Off);
        self.leave(|stage| matches!(stage.place, Place::Room(_)));
    }

    pub(super) fn leave(&mut self, is_left: impl Fn(&Stage) -> bool) {
        self.running.iter_mut().for_each(|one| one.pass.leave(&is_left));
    }

    pub(super) fn take(&mut self, master: u8) -> Option<Running> {
        let at = self.running.iter().position(|one| one.pass.master == master)?;
        Some(self.running.swap_remove(at))
    }

    pub(super) fn of(&mut self, master: u8) -> Option<&mut Running> {
        self.running.iter_mut().find(|one| one.pass.master == master)
    }

    pub(super) fn whose_turn_it_is(&mut self, its: &ItsTurn) -> Option<&mut Running> {
        self.running.get_mut(its.at)
    }

    pub(super) fn begin(&mut self, mut running: Running) {
        self.running.iter().for_each(|one| running.takes_over_the_way(one));
        if let Some(same) = self.of(running.pass.master) {
            same.pass.only_ends_the_night_lights();
        }
        let mine = Reach::of(running.pass.stages_it_moves());
        let places: Vec<Place> = running.pass.stages_it_moves().map(|stage| stage.place).collect();
        for one in &mut self.running {
            let both_go_dark = running.pass.is_going_dark && one.pass.is_going_dark;
            let is_taken = |stage: &Stage| if both_go_dark { mine.covers(stage) } else { mine.meets(stage) };
            one.pass.leave(|stage| places.contains(&stage.place) || is_taken(stage));
        }
        self.running.push(running);
    }

    pub(super) fn due(&mut self, now_ms: u64) -> Option<ItsTurn> {
        let first = self.running.iter_mut().enumerate().filter(|(_, one)| one.pass.next_at_ms().is_some_and(|at_ms| at_ms <= now_ms));
        let (at, one) = first.min_by_key(|(_, one)| one.pass.next_at_ms())?;
        let (_, correlation_id) = one.by;
        let cause = rules_chain_depth(correlation_id).map(|_| correlation_id);
        let due = one.pass.due(now_ms)?;
        let is_moved_whole = due.was_put_out || one.waited.covers(&due.stage);
        Some(ItsTurn { at, due, cause, in_any_case: one.pass.in_any_case, memory: one.memory, is_moved_whole })
    }

    pub(super) fn taken_over(&self, its: &ItsTurn, (lamps, channels): (&LampSet, &[u8])) -> Option<&AsItWas> {
        self.running.get(its.at).map(|one| &one.before).filter(|before| before.knows(lamps, channels))
    }

    pub(super) fn remember(&mut self, its: &ItsTurn, lamps: &LampSet, channels: &[u8]) {
        let is_out = its.due.act == Act::Out && its.memory == Memory::Written;
        let Some(one) = self.running.get(its.at).filter(|_| is_out) else { return };
        let lamps = &lamps.without(&one.waited.lamps.and(&one.before.dark_lamps()));
        let is_told = |number: &u8| one.before.channel(*number) != Some(Was::Dark) || !one.waited.channels.contains(number);
        self.was.takes(&one.before, lamps, &channels.iter().copied().filter(is_told).collect::<Vec<u8>>());
    }

    pub(super) fn remembers_a_light(&self, stages: &Stages) -> bool {
        let is_known = |stage: &Stage| self.was.knows_a_light(&stage.lamps, &stage.channels);
        stages.iter().any(|stage| stage.is_lit_by_its_master() && is_known(stage))
    }
}
