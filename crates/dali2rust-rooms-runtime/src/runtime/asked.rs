use dali2rust_domain::rooms::{LampSet, Sight};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lights {
    Lamps(LampSet),
    Channel(u8),
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    lights: Lights,
    lit: bool,
    until_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Asked(Vec<Entry>);

impl Asked {
    pub(crate) fn note(&mut self, lights: Lights, lit: bool, until_ms: u64) {
        self.forget(lights);
        self.0.push(Entry { lights, lit, until_ms });
    }

    pub(crate) fn forget(&mut self, lights: Lights) {
        for entry in &mut self.0 {
            if let (Lights::Lamps(held), Lights::Lamps(told)) = (&mut entry.lights, lights) {
                *held = held.without(&told);
            }
        }
        self.0.retain(|entry| match entry.lights {
            Lights::Lamps(held) => !held.is_empty(),
            Lights::Channel(_) => entry.lights != lights,
        });
    }

    pub(crate) fn seen_over(&mut self, mut sight: Sight, now_ms: u64) -> Sight {
        self.0.retain(|entry| entry.until_ms > now_ms);
        for entry in &self.0 {
            match entry.lights {
                Lights::Lamps(lamps) => {
                    sight.unknown = sight.unknown.without(&lamps);
                    sight.lit = if entry.lit { sight.lit.or(&lamps) } else { sight.lit.without(&lamps) };
                }
                Lights::Channel(number) => {
                    sight.unknown_channels.retain(|other| *other != number);
                    sight.lit_channels.retain(|other| *other != number);
                    sight.lit_channels.extend(entry.lit.then_some(number));
                }
            }
        }
        sight
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::rooms::RoomLamp;

    use super::*;

    const NOW: u64 = 1_000;
    const LATER: u64 = 3_000;

    fn lamps(ids: &[u8]) -> LampSet {
        ids.iter().map(|id| RoomLamp { adapter_id: 0, id: *id }).collect()
    }

    fn lit(ids: &[u8]) -> Sight {
        Sight { lit: lamps(ids), ..Sight::default() }
    }

    #[test]
    fn a_lamp_is_believed_by_the_command_until_its_time_is_over() {
        let mut asked = Asked::default();
        asked.note(Lights::Lamps(lamps(&[1, 2])), false, LATER);
        assert_eq!(asked.seen_over(lit(&[1, 3]), NOW), lit(&[3]));
        assert_eq!(asked.seen_over(lit(&[1, 3]), LATER - 1), lit(&[3]));
        assert_eq!(asked.seen_over(lit(&[1, 3]), LATER), lit(&[1, 3]));
        assert_eq!(asked.seen_over(lit(&[1, 3]), NOW), lit(&[1, 3]), "what is over does not come back");
    }

    #[test]
    fn a_commanded_lamp_is_not_unknown() {
        let mut asked = Asked::default();
        asked.note(Lights::Lamps(lamps(&[1])), true, LATER);
        asked.note(Lights::Lamps(lamps(&[2])), false, LATER);
        let unread = Sight { unknown: lamps(&[1, 2, 3]), ..Sight::default() };
        assert_eq!(asked.seen_over(unread, NOW), Sight { unknown: lamps(&[3]), ..lit(&[1]) });
    }

    #[test]
    fn the_later_command_wins_for_the_lamps_it_names() {
        let mut asked = Asked::default();
        asked.note(Lights::Lamps(lamps(&[1, 2])), true, LATER);
        asked.note(Lights::Lamps(lamps(&[2])), false, NOW + 1);
        assert_eq!(asked.seen_over(Sight::default(), NOW), lit(&[1]));
        assert_eq!(asked.seen_over(lit(&[2]), NOW + 1), lit(&[1, 2]), "the first command does not answer for lamp 2 again");
    }

    #[test]
    fn a_lamp_somebody_else_moved_is_seen_as_it_is() {
        let mut asked = Asked::default();
        asked.note(Lights::Lamps(lamps(&[1, 2])), true, LATER);
        asked.forget(Lights::Lamps(lamps(&[1])));
        assert_eq!(asked.seen_over(Sight::default(), NOW), lit(&[2]));
    }

    #[test]
    fn a_channel_is_believed_and_forgotten_alone() {
        let (mut asked, hall) = (Asked::default(), Lights::Channel(4));
        let seen = |lit: &[u8], unknown: &[u8]| Sight { lit_channels: lit.to_vec(), unknown_channels: unknown.to_vec(), ..Sight::default() };
        asked.note(hall, true, LATER);
        asked.note(Lights::Channel(5), false, LATER);
        assert_eq!(asked.seen_over(seen(&[5, 6], &[4]), NOW), seen(&[6, 4], &[]));
        asked.forget(hall);
        assert_eq!(asked.seen_over(seen(&[5], &[4]), NOW), seen(&[], &[4]));
    }
}
