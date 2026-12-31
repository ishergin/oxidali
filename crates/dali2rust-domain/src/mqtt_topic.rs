const UNICODE_NONCHARACTER_BLOCK: core::ops::RangeInclusive<u32> = 0xFDD0..=0xFDEF;
const UNICODE_PLANE_OFFSET_MASK: u32 = 0xFFFF;
const UNICODE_FIRST_PLANE_END_NONCHARACTER: u32 = 0xFFFE;

#[must_use]
pub fn mqtt_topic_is_exact(topic: &str) -> bool {
    !topic.is_empty() && !topic.chars().any(refused_in_mqtt_topic)
}

fn refused_in_mqtt_topic(c: char) -> bool {
    let code = u32::from(c);
    matches!(c, '+' | '#')
        || c.is_control()
        || UNICODE_NONCHARACTER_BLOCK.contains(&code)
        || code & UNICODE_PLANE_OFFSET_MASK >= UNICODE_FIRST_PLANE_END_NONCHARACTER
}
