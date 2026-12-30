use std::sync::Arc;

use dali2rust_views::coalesce::BurstCoalescer as SharedCoalescer;
use dali2rust_views::ws::coalesce_key;
use dali2rust_contracts::msg::EventEnvelope;

pub(crate) type BurstCoalescer = SharedCoalescer<Arc<EventEnvelope>>;

pub(crate) fn push_envelope(buffer: &mut BurstCoalescer, envelope: Arc<EventEnvelope>) {
    let key = coalesce_key(&envelope);
    buffer.push(key, envelope);
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::bus::event_envelope;
    use dali2rust_contracts::msg::{
        fixed_text_64, GroupChangedEvent, Origin, RulesActivationEvent, VirtualLampChangedEvent,
    };

    fn group_env(group_id: u8, order: u8) -> Arc<EventEnvelope> {
        let renamed = GroupChangedEvent { adapter_id: 0, group_id };
        Arc::new(event_envelope(0, u64::from(order), 0, Some(Origin::Internal), renamed))
    }

    fn lamp_changed_env(lamp: u8) -> Arc<EventEnvelope> {
        Arc::new(event_envelope(
            0,
            1,
            0,
            Some(Origin::Internal),
            VirtualLampChangedEvent {
                adapter_id: 0,
                virtual_lamp_id: lamp,
            },
        ))
    }

    fn orders(c: &mut BurstCoalescer) -> Vec<u64> {
        c.drain().map(|e| e.meta.correlation_id).collect()
    }

    #[test]
    fn last_wins_moves_the_survivor_to_its_last_write_position() {
        let mut c = BurstCoalescer::new();
        push_envelope(&mut c, group_env(1, 10));
        push_envelope(&mut c, lamp_changed_env(2));
        push_envelope(&mut c, group_env(1, 20));
        assert_eq!(c.take_superseded(), 1);
        assert_eq!(orders(&mut c), vec![1, 20]);
    }

    #[test]
    fn distinct_keys_all_survive_in_order() {
        let mut c = BurstCoalescer::new();
        push_envelope(&mut c, group_env(1, 10));
        push_envelope(&mut c, group_env(2, 11));
        push_envelope(&mut c, lamp_changed_env(1));
        assert_eq!(c.take_superseded(), 0);
        assert_eq!(c.drain().count(), 3);
    }

    #[test]
    fn same_ids_different_kinds_never_merge() {
        let mut c = BurstCoalescer::new();
        push_envelope(&mut c, group_env(1, 10));
        push_envelope(&mut c, lamp_changed_env(1));
        assert_eq!(c.take_superseded(), 0);
        assert_eq!(c.drain().count(), 2);
    }

    fn activation_env(rule_name: &str, effects: u8) -> Arc<EventEnvelope> {
        Arc::new(event_envelope(
            0,
            u64::from(effects),
            0,
            Some(Origin::Rules),
            RulesActivationEvent {
                rule_name: fixed_text_64(rule_name),
                dry: false,
                effects,
                partial: 0,
                trigger_to_publish_ms: 1,
            },
        ))
    }

    #[test]
    fn every_rule_firing_stays_its_own_frame_in_the_burst_buffer() {
        let shared_prefix = "hall motion turns the corridor lights on at night";
        let mut c = BurstCoalescer::new();
        push_envelope(&mut c, activation_env("night", 1));
        push_envelope(&mut c, group_env(1, 10));
        push_envelope(&mut c, activation_env("night", 2));
        push_envelope(&mut c, activation_env(&shared_prefix[..40], 3));
        push_envelope(&mut c, activation_env(&shared_prefix[..44], 4));
        assert_eq!(c.take_superseded(), 0, "a firing supersedes nothing");
        assert_eq!(orders(&mut c), vec![1, 10, 2, 3, 4]);
    }

    #[test]
    fn superseded_count_matches_replacements_and_resets() {
        let mut c = BurstCoalescer::new();
        for order in 0..5 {
            push_envelope(&mut c, group_env(7, order));
        }
        assert_eq!(c.take_superseded(), 4);
        assert_eq!(c.take_superseded(), 0);
        assert_eq!(c.drain().count(), 1);
    }

}
