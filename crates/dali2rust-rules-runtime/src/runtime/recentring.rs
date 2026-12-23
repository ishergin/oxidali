use dali2rust_contracts::msg::{ConfirmationEnvelope, DeliveryStatus};
use dali2rust_rules_model::InputRef;

use super::cluster_pending::CLUSTER_ANSWER_POLL_MS;
use super::engine::{ActivationOutcome, Effect, RECENTRE_LANDS_WITHIN_MS};

#[derive(Debug, Clone, Copy)]
struct Asked {
    correlation_id: u64,
    knob: InputRef,
    at_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Recentring(Vec<Asked>);

impl Recentring {
    pub(crate) fn sent(&mut self, outcome: &ActivationOutcome, refused: &[usize], correlation_id: u64, at_ms: u64) {
        if let (Some(Effect::KnobRecentre { input }), true) = (outcome.effects.first(), refused.is_empty()) {
            self.0.retain(|asked| asked.knob != *input);
            self.0.push(Asked { correlation_id, knob: *input, at_ms });
        }
    }

    pub(crate) fn wait_ms(&self, due_in_ms: u64) -> u64 {
        if self.0.is_empty() { due_in_ms } else { due_in_ms.min(CLUSTER_ANSWER_POLL_MS) }
    }

    pub(crate) fn answered(&mut self, confirmation: &ConfirmationEnvelope) -> Option<(InputRef, bool)> {
        let at = self.0.iter().position(|asked| asked.correlation_id == confirmation.meta.correlation_id)?;
        let asked = self.0.swap_remove(at);
        Some((asked.knob, confirmation.status == DeliveryStatus::Ok))
    }

    pub(crate) fn unanswered(&mut self, now_ms: u64) -> Vec<InputRef> {
        let is_late = |asked: &Asked| now_ms.saturating_sub(asked.at_ms) > RECENTRE_LANDS_WITHIN_MS;
        let late = self.0.iter().filter(|asked| is_late(asked)).map(|asked| asked.knob).collect();
        self.0.retain(|asked| !is_late(asked));
        late
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_rules_model::TriggerKind;

    use super::*;

    #[test]
    fn a_recentre_nobody_answered_is_told_once_and_a_newer_one_of_the_same_knob_takes_its_place() {
        let knob = |device_short_address| InputRef { adapter_id: 0, device_short_address, instance_number: 0 };
        let recentre = |short| ActivationOutcome {
            rule: String::new(),
            dry: false,
            effects: vec![Effect::KnobRecentre { input: knob(short) }],
            partial: None,
            trigger_kind: TriggerKind::InputPositionChange.name(),
            depth: 0,
        };
        let mut recentring = Recentring::default();
        recentring.sent(&recentre(1), &[], 7, 0);
        recentring.sent(&recentre(2), &[0], 8, 0);
        recentring.sent(&recentre(2), &[], 9, 0);
        recentring.sent(&recentre(1), &[], 10, 1);
        assert_eq!(recentring.wait_ms(u64::MAX), CLUSTER_ANSWER_POLL_MS);
        assert_eq!(recentring.unanswered(RECENTRE_LANDS_WITHIN_MS), []);
        assert_eq!(recentring.unanswered(RECENTRE_LANDS_WITHIN_MS + 1), [knob(2)]);
        assert_eq!(recentring.unanswered(RECENTRE_LANDS_WITHIN_MS + 2), [knob(1)]);
        assert_eq!((recentring.unanswered(u64::MAX), recentring.wait_ms(5)), (Vec::new(), 5));
    }
}
