use crate::settings::KEYS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Place {
    First,
    Second,
    Third,
    Fourth,
}

impl Place {
    const ALL: [Self; KEYS] = [Self::First, Self::Second, Self::Third, Self::Fourth];

    pub fn of(instance: impl Into<usize>) -> Option<Self> {
        Self::ALL.get(instance.into()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::Place;
    use crate::settings::KEYS;

    #[test]
    fn every_key_has_a_place_and_no_other_number_does() {
        for index in 0..KEYS {
            assert_eq!(Place::of(index).map(|place| place as usize), Some(index));
        }
        assert_eq!(Place::of(KEYS), None);
        assert_eq!(Place::of(u8::MAX), None);
    }
}
