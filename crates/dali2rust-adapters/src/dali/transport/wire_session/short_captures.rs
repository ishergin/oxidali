use core::sync::atomic::{AtomicU32, Ordering};

const REMEMBERED: usize = 16;
const NONE_YET: u32 = u32::MAX;

pub(super) struct ShortCaptures([AtomicU32; REMEMBERED]);

impl Default for ShortCaptures {
    fn default() -> Self {
        Self([const { AtomicU32::new(NONE_YET) }; REMEMBERED])
    }
}

impl ShortCaptures {
    fn slot(&self, sniff_seq: u32) -> &AtomicU32 {
        &self.0[sniff_seq as usize % REMEMBERED]
    }

    pub(super) fn note(&self, sniff_seq: u32) {
        self.slot(sniff_seq).store(sniff_seq, Ordering::Release);
    }

    pub(super) fn others_between(&self, before: u32, last: u32) -> u32 {
        let captured = last.wrapping_sub(before);
        let looked_at = captured.min(REMEMBERED as u32);
        let short = (0..looked_at)
            .map(|back| last.wrapping_sub(back))
            .filter(|&sniff_seq| self.slot(sniff_seq).load(Ordering::Acquire) == sniff_seq)
            .count();
        captured - short as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_capture_known_to_be_short_is_left_out() {
        let short = ShortCaptures::default();
        assert_eq!(short.others_between(4, 4), 0);
        assert_eq!(short.others_between(4, 7), 3, "a capture nobody has read yet may be a forward frame");
        short.note(5);
        assert_eq!(short.others_between(4, 7), 2);
        assert_eq!(short.others_between(5, 7), 2, "the capture before the first frame is not between");
        assert_eq!(short.others_between(4, 5), 0);
        short.note(5 + REMEMBERED as u32);
        assert_eq!(short.others_between(4, 7), 3, "a newer capture took the place of the old one");
    }

    #[test]
    fn more_captures_than_are_remembered_and_a_wrapped_number_stay_counted() {
        let short = ShortCaptures::default();
        let last = 3;
        let before = 0_u32.wrapping_sub(20);
        (0..23).for_each(|step| short.note(before.wrapping_add(1 + step)));
        assert_eq!(short.others_between(before, last), 23 - REMEMBERED as u32);
    }
}
