use crate::msg::RuntimeSource;

pub const SOURCE_ID_UNSPECIFIED: u16 = 0;

pub const CORRELATION_NONE: u64 = 0;

const RULES_CHAIN_TAG: u64 = 0x5255_4C45 << TAG_SHIFT;
const RULES_ECHO_TAG: u64 = 0x5255_4C46 << TAG_SHIFT;
const TAG_SHIFT: u32 = 32;
const TAG_MASK: u64 = 0xFFFF_FFFF << TAG_SHIFT;
const RULES_CHAIN_DEPTH_SHIFT: u32 = 24;
const RULES_CHAIN_SEQUENCE_MASK: u32 = 0x00FF_FFFF;

#[must_use]
pub const fn rules_chain_correlation(depth: u8, sequence: u32) -> u64 {
    RULES_CHAIN_TAG | ((depth as u64) << RULES_CHAIN_DEPTH_SHIFT) | (sequence & RULES_CHAIN_SEQUENCE_MASK) as u64
}

#[must_use]
pub const fn rules_chain_depth(correlation_id: u64) -> Option<u8> {
    if correlation_id & TAG_MASK != RULES_CHAIN_TAG {
        return None;
    }
    Some((correlation_id >> RULES_CHAIN_DEPTH_SHIFT) as u8)
}

#[must_use]
pub const fn rules_echo_correlation(depth: u8) -> u64 {
    RULES_ECHO_TAG | ((depth as u64) << RULES_CHAIN_DEPTH_SHIFT)
}

#[must_use]
pub const fn rule_depth_behind(source: RuntimeSource, correlation_id: u64) -> Option<u8> {
    match (source, correlation_id & TAG_MASK) {
        (RuntimeSource::Rules | RuntimeSource::Rooms, RULES_CHAIN_TAG | RULES_ECHO_TAG) => {
            Some((correlation_id >> RULES_CHAIN_DEPTH_SHIFT) as u8)
        }
        (RuntimeSource::Rules, _) if correlation_id != CORRELATION_NONE => Some(0),
        _ => None,
    }
}

#[must_use]
pub const fn mass_correlation(source: RuntimeSource, command: u64) -> u64 {
    match rule_depth_behind(source, command) {
        Some(depth) => rules_echo_correlation(depth),
        None => CORRELATION_NONE,
    }
}

#[must_use]
pub const fn awaits_a_confirmation(correlation_id: u64) -> bool {
    correlation_id != CORRELATION_NONE && correlation_id & TAG_MASK != RULES_ECHO_TAG
}

const CLUSTER_TAG: u64 = 0x434C_5553 << TAG_SHIFT;
const CLUSTER_REPEAT_TAG: u64 = 0x434C_5552 << TAG_SHIFT;

#[must_use]
pub const fn cluster_correlation(number: u32, repeat: bool) -> u64 {
    let tag = if repeat { CLUSTER_REPEAT_TAG } else { CLUSTER_TAG };
    tag | number as u64
}

#[must_use]
#[expect(clippy::cast_possible_truncation, reason = "the tag fills the upper half")]
pub const fn cluster_number(correlation_id: u64) -> Option<u32> {
    match correlation_id & TAG_MASK {
        CLUSTER_TAG | CLUSTER_REPEAT_TAG => Some(correlation_id as u32),
        _ => None,
    }
}

#[must_use]
pub const fn is_cluster_repeat(correlation_id: u64) -> bool {
    correlation_id & TAG_MASK == CLUSTER_REPEAT_TAG
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cluster_correlation_carries_its_number_and_tells_a_repeat() {
        for repeat in [false, true] {
            let id = cluster_correlation(u32::MAX, repeat);
            assert_eq!((cluster_number(id), is_cluster_repeat(id)), (Some(u32::MAX), repeat));
            assert_eq!((rules_chain_depth(id), rule_depth_behind(RuntimeSource::Rules, id)), (None, Some(0)));
            assert!(awaits_a_confirmation(id));
        }
        let of_a_rule = rules_chain_correlation(1, 9);
        assert_eq!((cluster_number(of_a_rule), is_cluster_repeat(of_a_rule)), (None, false));
        assert_eq!(cluster_number(CORRELATION_NONE), None);
    }

    #[test]
    fn a_rules_correlation_carries_its_depth_and_no_other_id_does() {
        let id = rules_chain_correlation(4, 0x0123_4567);
        assert_ne!(id, CORRELATION_NONE);
        assert_eq!(rules_chain_depth(id), Some(4));
        assert_eq!(rules_chain_depth(rules_chain_correlation(0, u32::MAX)), Some(0));
        assert_eq!(rules_chain_depth(CORRELATION_NONE), None);
        assert_eq!(rules_chain_depth(42), None);
        assert_eq!(rules_chain_depth(0x434C_5553 << 32 | 9), None);
    }

    #[test]
    fn an_echo_tells_its_depth_and_asks_for_no_confirmation() {
        let (command, echo) = (rules_chain_correlation(3, 0), rules_echo_correlation(3));
        assert_ne!(command, echo);
        let behind = |source| [command, echo, 42, CORRELATION_NONE].map(|id| rule_depth_behind(source, id));
        assert_eq!(behind(RuntimeSource::Rules), [Some(3), Some(3), Some(0), None]);
        assert_eq!(behind(RuntimeSource::Rooms), [Some(3), Some(3), None, None], "a key may ask for a room too");
        assert_eq!(behind(RuntimeSource::Api), [None; 4]);
        assert_eq!([command, echo, 42, CORRELATION_NONE].map(awaits_a_confirmation), [true, false, true, false]);
        assert_eq!(rules_chain_depth(echo), None, "an echo is no command to forward");
    }
}
