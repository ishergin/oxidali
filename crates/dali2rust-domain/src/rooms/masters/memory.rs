use super::lit_light::{as_one_or_each, LitLight};
use crate::rooms::{Brightness, Column, LampSet, Levels, RoomLamp, RoomLight, RoomTarget, Sight};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Was {
    Dark,
    Lit(Option<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsure {
    ByTheTable(Column),
    LeftAlone(Column),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AsItWas {
    lamps: Vec<(RoomLamp, Was)>,
    channels: Vec<(u8, Was)>,
}

impl Unsure {
    const fn column(self) -> Column {
        match self {
            Self::ByTheTable(column) | Self::LeftAlone(column) => column,
        }
    }

    const fn is_lit(self) -> bool {
        matches!(self, Self::ByTheTable(_))
    }
}

impl AsItWas {
    pub fn keeps(&mut self, lamps: &LampSet, sight: &Sight, levels: &[(RoomLamp, Brightness)]) {
        let new = lamps.without(&self.lamp_set()).without(&sight.unknown);
        let level_of = |lamp: RoomLamp| levels.iter().find(|(one, _)| *one == lamp).and_then(|(_, level)| level.known());
        let was = |lamp: RoomLamp| if sight.lit.contains(lamp) { Was::Lit(level_of(lamp)) } else { Was::Dark };
        self.lamps.extend(new.iter().map(|lamp| (lamp, was(lamp))));
    }

    pub fn keeps_dark(&mut self, lamps: &LampSet) {
        self.keeps(lamps, &Sight::default(), &[]);
    }

    pub fn keeps_channels(&mut self, channels: &[u8], sight: &Sight) {
        for number in channels {
            if self.channel(*number).is_none() && !sight.unknown_channels.contains(number) {
                let is_lit = sight.lit_channels.contains(number);
                self.channels.push((*number, if is_lit { Was::Lit(None) } else { Was::Dark }));
            }
        }
    }

    pub fn takes(&mut self, kept: &Self, lamps: &LampSet, channels: &[u8]) {
        self.forget(lamps);
        self.lamps.extend(kept.lamps.iter().filter(|(lamp, _)| lamps.contains(*lamp)));
        channels.iter().for_each(|number| self.forget_channel(*number));
        self.channels.extend(kept.channels.iter().filter(|(number, _)| channels.contains(number)));
    }

    pub fn stay_dark(&mut self, lamps: &LampSet, channels: &[u8]) {
        self.forget(lamps);
        self.lamps.extend(lamps.iter().map(|lamp| (lamp, Was::Dark)));
        channels.iter().for_each(|number| self.forget_channel(*number));
        self.channels.extend(channels.iter().map(|number| (*number, Was::Dark)));
    }

    pub fn forget(&mut self, lamps: &LampSet) {
        self.lamps.retain(|(lamp, _)| !lamps.contains(*lamp));
    }

    pub fn forget_channel(&mut self, number: u8) {
        self.channels.retain(|(one, _)| *one != number);
    }

    pub fn forget_everything(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub fn lamp_set(&self) -> LampSet {
        self.lamps.iter().map(|(lamp, _)| *lamp).collect()
    }

    fn lamp(&self, lamp: RoomLamp) -> Option<Was> {
        self.lamps.iter().find(|(one, _)| *one == lamp).map(|(_, was)| *was)
    }

    #[must_use]
    pub fn channel(&self, number: u8) -> Option<Was> {
        self.channels.iter().find(|(one, _)| *one == number).map(|(_, was)| *was)
    }

    #[must_use]
    pub fn dark_lamps(&self) -> LampSet {
        self.lamps.iter().filter(|(_, was)| *was == Was::Dark).map(|(lamp, _)| *lamp).collect()
    }

    #[must_use]
    pub fn knows(&self, lamps: &LampSet, channels: &[u8]) -> bool {
        self.lamps.iter().any(|(lamp, _)| lamps.contains(*lamp)) || channels.iter().any(|number| self.channel(*number).is_some())
    }

    #[must_use]
    pub fn knows_a_light(&self, lamps: &LampSet, channels: &[u8]) -> bool {
        let was_lit = |was: &Was| *was != Was::Dark;
        self.lamps.iter().any(|(lamp, was)| lamps.contains(*lamp) && was_lit(was))
            || channels.iter().any(|number| self.channel(*number).is_some_and(|was| was_lit(&was)))
    }

    fn those(&self, (lamps, channels): (&LampSet, &[u8]), is_asked: impl Fn(Option<Was>) -> bool) -> Sight {
        let lit = lamps.iter().filter(|lamp| is_asked(self.lamp(*lamp))).collect();
        Sight { lit, lit_channels: channels.iter().copied().filter(|number| is_asked(self.channel(*number))).collect(), ..Sight::default() }
    }

    #[must_use]
    pub fn lights_nothing(&self, lamps: &LampSet, channels: &[u8]) -> bool {
        let lit = self.those((lamps, channels), |was| was != Some(Was::Dark));
        lit.lit.is_empty() && lit.lit_channels.is_empty()
    }

    #[must_use]
    pub fn or(&self, others: &Self) -> Self {
        let known = self.lamp_set();
        let lamps = others.lamps.iter().filter(|(lamp, _)| !known.contains(*lamp));
        let channels = self.channels.iter().chain(&others.channels);
        Self { lamps: self.lamps.iter().chain(lamps).copied().collect(), channels: channels.copied().collect() }
    }

    #[must_use]
    pub fn levels(&self, lamps: &LampSet) -> Levels {
        let level = |(lamp, was): &(RoomLamp, Was)| match was {
            Was::Lit(Some(level)) if lamps.contains(*lamp) => Some((*lamp, *level)),
            Was::Lit(_) | Was::Dark => None,
        };
        Levels::known(self.lamps.iter().filter_map(level))
    }

    #[must_use]
    pub fn of_a_room(&self, light: &RoomLight, unsure: Unsure) -> Levels {
        let (lamps, channels) = (light.lamps(), light.channels());
        let burnt = self.those((&lamps, &channels), |was| matches!(was, Some(Was::Lit(_))));
        let unknown = self.those((&lamps, &channels), |was| was.is_none() && unsure.is_lit());
        let as_it_burnt = self.levels(&lamps).or(light.levels_by_the_table(&burnt, unsure.column(), false));
        as_it_burnt.or(light.levels_of_the_column(&unknown, unsure.column()))
    }

    #[must_use]
    pub fn of_a_light(&self, (target, lamps): (RoomTarget, &LampSet), unsure: Unsure) -> Vec<LitLight> {
        let channels: Vec<u8> = target.channel().into_iter().collect();
        let was_lit = self.those((lamps, &channels), |was| was.map_or(unsure.is_lit(), |was| was != Was::Dark));
        if target.channel().is_some() {
            return was_lit.lit_channels.iter().map(|_| (target, None)).collect();
        }
        let level = |lamp| if let Some(Was::Lit(level)) = self.lamp(lamp) { level.map(Brightness::Level) } else { None };
        as_one_or_each(target, lamps, |lamp| was_lit.lit.contains(lamp).then(|| level(lamp)))
    }
}
