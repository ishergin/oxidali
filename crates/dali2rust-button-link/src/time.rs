pub use dali2rust_button_core::time::{reached, Micros, MILLISECOND, SECOND};

#[must_use]
pub const fn sooner(now: Micros, one: Micros, other: Micros) -> Micros {
    if reached(now, one) || reached(now, other) {
        now
    } else if one.wrapping_sub(now) < other.wrapping_sub(now) {
        one
    } else {
        other
    }
}

#[must_use]
pub const fn newer(sequence: u32, than: u32) -> bool {
    sequence != than && reached(sequence, than)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sooner_of_two_deadlines_is_never_in_the_past() {
        let now = u32::MAX - 10;
        assert_eq!(sooner(now, 5, 20), 5);
        assert_eq!(sooner(now, 20, 5), 5);
        assert_eq!(sooner(now, now, 5), now);
        assert_eq!(sooner(now, 5, now.wrapping_sub(1)), now);
    }

    #[test]
    fn a_sequence_is_newer_across_its_wrap() {
        assert!(newer(0, u32::MAX));
        assert!(!newer(u32::MAX, 0));
        assert!(!newer(7, 7));
    }
}
