use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IdSet(u64);

impl IdSet {
    pub const EMPTY: Self = Self(0);

    pub const fn from_mask(mask: u64) -> Self {
        Self(mask)
    }

    pub const fn mask(self) -> u64 {
        self.0
    }

    pub fn one(id: u8) -> Self {
        Self(1u64.checked_shl(u32::from(id)).unwrap_or(0))
    }

    pub fn insert(&mut self, id: u8) {
        self.0 |= Self::one(id).0;
    }

    pub fn contains(self, id: u8) -> bool {
        self.0 & Self::one(id).0 != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn only(self) -> Option<u8> {
        (self.len() == 1).then(|| self.iter().next()).flatten()
    }

    pub fn iter(self) -> impl Iterator<Item = u8> {
        let mut left = self.0;
        core::iter::from_fn(move || {
            let id = u8::try_from(left.trailing_zeros()).ok().filter(|_| left != 0)?;
            left &= left - 1;
            Some(id)
        })
    }
}

impl From<Option<u8>> for IdSet {
    fn from(id: Option<u8>) -> Self {
        id.map_or(Self::EMPTY, Self::one)
    }
}

impl FromIterator<u8> for IdSet {
    fn from_iter<I: IntoIterator<Item = u8>>(ids: I) -> Self {
        ids.into_iter().fold(Self::EMPTY, |set, id| set.union(Self::one(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::IdSet;

    #[test]
    fn a_set_gives_back_what_was_put_in_it_lowest_first() {
        let set: IdSet = [63, 0, 5, 5].into_iter().collect();
        assert_eq!(set.iter().collect::<Vec<_>>(), [0, 5, 63]);
        assert_eq!((set.len(), set.contains(5), set.contains(6)), (3, true, false));
        assert_eq!(IdSet::from_mask(u64::MAX).iter().count(), 64);
        assert_eq!(IdSet::EMPTY.iter().next(), None);
        assert_eq!(set.without([5, 7].into_iter().collect()).iter().collect::<Vec<_>>(), [0, 63]);
    }

    #[test]
    fn a_number_the_set_cannot_hold_is_left_out() {
        assert!(IdSet::one(64).is_empty());
        assert!(!IdSet::from_mask(u64::MAX).contains(64));
    }

    #[test]
    fn only_a_set_of_one_names_its_member() {
        assert_eq!(IdSet::from(Some(7)).only(), Some(7));
        assert_eq!(IdSet::from(None).only(), None);
        assert_eq!([1, 2].into_iter().collect::<IdSet>().only(), None);
    }
}
