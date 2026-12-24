use core::sync::atomic::{AtomicU32, Ordering};

use dali2rust_dali_phy::{PHY_TICK_US, RX_IDLE_LINE_HIGH_TICKS, TX_HALF_BIT_TICKS};

const REMEMBERED: usize = 16;
const NONE_YET: u32 = u32::MAX;

// IEC 62386-101 Table 16
const FASTEST_HALF_BIT_NS: u32 = 366_700;
const SLOWEST_HALF_BIT_NS: u32 = 466_700;
const TICKS_PER_SAMPLE: u32 = 2 * TX_HALF_BIT_TICKS;
// IEC 62386-101 §7.4.2, §7.4.4
const SHORTEST_COMMAND_LOW_HALF_BITS: u32 = 33;
const LONGEST_ANSWER_LOW_HALF_BITS: u32 = 18;
const SHORTEST_COMMAND_SAMPLES: u16 = samples_of(SHORTEST_COMMAND_LOW_HALF_BITS, FASTEST_HALF_BIT_NS);
const LONGEST_ANSWER_SAMPLES: u16 = samples_of(LONGEST_ANSWER_LOW_HALF_BITS, SLOWEST_HALF_BIT_NS);
const _: () = assert!(LONGEST_ANSWER_SAMPLES < SHORTEST_COMMAND_SAMPLES);

const fn samples_of(half_bits_to_the_last_low: u32, half_bit_ns: u32) -> u16 {
    let ticks = half_bits_to_the_last_low * half_bit_ns / (PHY_TICK_US * 1_000);
    ((ticks + RX_IDLE_LINE_HIGH_TICKS as u32) / TICKS_PER_SAMPLE + 1) as u16
}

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

    pub(super) fn note(&self, sniff_seq: u32, samples: u16) {
        if samples < SHORTEST_COMMAND_SAMPLES {
            self.slot(sniff_seq).store(sniff_seq, Ordering::Release);
        }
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
        short.note(5, LONGEST_ANSWER_SAMPLES);
        assert_eq!(short.others_between(4, 7), 2);
        assert_eq!(short.others_between(5, 7), 2, "the capture before the first frame is not between");
        assert_eq!(short.others_between(4, 5), 0);
        short.note(5 + REMEMBERED as u32, LONGEST_ANSWER_SAMPLES);
        assert_eq!(short.others_between(4, 7), 3, "a newer capture took the place of the old one");
    }

    #[test]
    fn the_fastest_command_is_never_taken_for_an_answer() {
        assert_eq!((LONGEST_ANSWER_SAMPLES, SHORTEST_COMMAND_SAMPLES), (13, 17));
        for (samples, commands) in [(LONGEST_ANSWER_SAMPLES, 0), (16, 0), (SHORTEST_COMMAND_SAMPLES, 1), (18, 1), (19, 1)] {
            let short = ShortCaptures::default();
            short.note(1, samples);
            assert_eq!(short.others_between(0, 1), commands, "{samples} samples");
        }
    }

    #[test]
    fn more_captures_than_are_remembered_and_a_wrapped_number_stay_counted() {
        let short = ShortCaptures::default();
        let last = 3;
        let before = 0_u32.wrapping_sub(20);
        (0..23).for_each(|step| short.note(before.wrapping_add(1 + step), LONGEST_ANSWER_SAMPLES));
        assert_eq!(short.others_between(before, last), 23 - REMEMBERED as u32);
    }
}
