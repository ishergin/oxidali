pub const SOURCE_ID_UNSPECIFIED: u16 = 0;

pub const CORRELATION_NONE: u64 = 0;

const RULES_CHAIN_TAG: u64 = 0x5255_4C45 << RULES_CHAIN_TAG_SHIFT;
const RULES_ECHO_TAG: u64 = 0x5255_4C46 << RULES_CHAIN_TAG_SHIFT;
const RULES_CHAIN_TAG_SHIFT: u32 = 32;
const RULES_CHAIN_TAG_MASK: u64 = 0xFFFF_FFFF << RULES_CHAIN_TAG_SHIFT;
const RULES_CHAIN_DEPTH_SHIFT: u32 = 24;
const RULES_CHAIN_SEQUENCE_MASK: u32 = 0x00FF_FFFF;

#[must_use]
pub const fn rules_chain_correlation(depth: u8, sequence: u32) -> u64 {
    RULES_CHAIN_TAG | ((depth as u64) << RULES_CHAIN_DEPTH_SHIFT) | (sequence & RULES_CHAIN_SEQUENCE_MASK) as u64
}

#[must_use]
pub const fn rules_chain_depth(correlation_id: u64) -> Option<u8> {
    if correlation_id & RULES_CHAIN_TAG_MASK != RULES_CHAIN_TAG {
        return None;
    }
    Some((correlation_id >> RULES_CHAIN_DEPTH_SHIFT) as u8)
}

#[must_use]
pub const fn rules_echo_correlation(depth: u8) -> u64 {
    RULES_ECHO_TAG | ((depth as u64) << RULES_CHAIN_DEPTH_SHIFT)
}

#[must_use]
pub const fn rule_command_depth(correlation_id: u64) -> Option<u8> {
    match correlation_id & RULES_CHAIN_TAG_MASK {
        RULES_CHAIN_TAG | RULES_ECHO_TAG => Some((correlation_id >> RULES_CHAIN_DEPTH_SHIFT) as u8),
        _ if correlation_id == CORRELATION_NONE => None,
        _ => Some(0),
    }
}

#[must_use]
pub const fn awaits_a_confirmation(correlation_id: u64) -> bool {
    correlation_id != CORRELATION_NONE && correlation_id & RULES_CHAIN_TAG_MASK != RULES_ECHO_TAG
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!([command, echo, 42, CORRELATION_NONE].map(rule_command_depth), [Some(3), Some(3), Some(0), None]);
        assert_eq!([command, echo, 42, CORRELATION_NONE].map(awaits_a_confirmation), [true, false, true, false]);
        assert_eq!(rules_chain_depth(echo), None, "an echo is no command to forward");
    }
}
