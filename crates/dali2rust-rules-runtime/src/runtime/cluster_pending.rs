use dali2rust_contracts::msg::{ConfirmationEnvelope, DeliveryStatus, RulesPartialCause};

pub const MAX_PENDING_CLUSTER_COMMANDS: usize = 16;
pub const CLUSTER_ANSWER_WINDOW_MS: u64 = 3_000;
pub const CLUSTER_ANSWER_POLL_MS: u64 = 20;
const SUPERSEDED: &str = "superseded";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    correlation_id: u64,
    rule: String,
    activation: u64,
    of: usize,
    sent_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sent {
    pub activation: u64,
    pub of: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LateRefusal {
    pub rule: String,
    pub cause: RulesPartialCause,
    pub sole: bool,
}

#[derive(Debug, Default)]
pub(crate) struct PendingCluster {
    rows: Vec<Pending>,
    refused: Vec<(u64, usize)>,
}

impl PendingCluster {
    pub(crate) fn sent(&mut self, correlation_id: u64, rule: &str, sent: Sent, now_ms: u64) {
        if self.rows.len() >= MAX_PENDING_CLUSTER_COMMANDS {
            self.rows.remove(0);
        }
        let Sent { activation, of } = sent;
        self.rows.push(Pending { correlation_id, rule: rule.to_owned(), activation, of, sent_at_ms: now_ms });
    }

    pub(crate) fn expire(&mut self, now_ms: u64) {
        self.rows.retain(|row| now_ms.saturating_sub(row.sent_at_ms) <= CLUSTER_ANSWER_WINDOW_MS);
        let rows = &self.rows;
        self.refused.retain(|(activation, _)| rows.iter().any(|row| row.activation == *activation));
    }

    pub(crate) fn wait_ms(&self, due_in_ms: u64) -> u64 {
        if self.rows.is_empty() {
            due_in_ms
        } else {
            due_in_ms.min(CLUSTER_ANSWER_POLL_MS)
        }
    }

    pub(crate) fn answer(&mut self, confirmation: &ConfirmationEnvelope) -> Option<LateRefusal> {
        let at = self.rows.iter().position(|row| row.correlation_id == confirmation.meta.correlation_id)?;
        let row = self.rows.remove(at);
        let cause = refusal_cause(confirmation)?;
        let refused = self.count_refusal(row.activation);
        Some(LateRefusal { rule: row.rule, cause, sole: row.of > 0 && refused == row.of })
    }

    fn count_refusal(&mut self, activation: u64) -> usize {
        let at = self.refused.iter().position(|(held, _)| *held == activation).unwrap_or_else(|| {
            self.refused.push((activation, 0));
            self.refused.len() - 1
        });
        self.refused[at].1 += 1;
        self.refused[at].1
    }
}

fn refusal_cause(confirmation: &ConfirmationEnvelope) -> Option<RulesPartialCause> {
    match confirmation.status {
        DeliveryStatus::Ok => None,
        DeliveryStatus::DeliveryRejected => Some(RulesPartialCause::ClusterNotRunning),
        DeliveryStatus::ExecutionFailed | DeliveryStatus::TimedOut => {
            let named = confirmation.confirmation.error.as_ref().map(|error| error.message.as_str());
            match named {
                Some(SUPERSEDED) => None,
                Some(name) => Some(RulesPartialCause::from_name(name).unwrap_or(RulesPartialCause::ClusterSendFailed)),
                None => Some(RulesPartialCause::ClusterSendFailed),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::bus::{build_confirmation_envelope, build_confirmation_envelope_with_product_error};
    use dali2rust_contracts::msg::{ErrorCode, CLUSTER_BUSY};
    use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;

    use super::*;

    const ALONE: Sent = Sent { activation: 1, of: 1 };
    const MIXED: Sent = Sent { activation: 2, of: 0 };

    fn refused(corr: u64, cause: &str) -> ConfirmationEnvelope {
        build_confirmation_envelope_with_product_error(
            corr,
            DeliveryStatus::ExecutionFailed,
            0,
            SOURCE_ID_UNSPECIFIED,
            Some((ErrorCode::Conflict, cause)),
        )
    }

    #[test]
    fn a_refused_command_names_its_rule_and_cause_once() {
        let mut table = PendingCluster::default();
        table.sent(7, "far", ALONE, 0);
        let late = table.answer(&refused(7, CLUSTER_BUSY)).expect("a refusal");
        assert_eq!(late, LateRefusal { rule: "far".into(), cause: RulesPartialCause::ClusterBusy, sole: true });
        assert_eq!(table.answer(&refused(7, CLUSTER_BUSY)), None, "answered once");
    }

    #[test]
    fn an_accepted_a_superseded_or_a_foreign_answer_names_nothing() {
        let mut table = PendingCluster::default();
        table.sent(7, "far", MIXED, 0);
        table.sent(8, "far", MIXED, 0);
        assert_eq!(table.answer(&build_confirmation_envelope(7, DeliveryStatus::Ok, 0, SOURCE_ID_UNSPECIFIED)), None);
        assert_eq!(table.answer(&refused(8, SUPERSEDED)), None);
        assert_eq!(table.answer(&refused(9, CLUSTER_BUSY)), None);
    }

    #[test]
    fn a_rejected_delivery_means_no_cluster_worker_and_an_unknown_name_a_failed_send() {
        let mut table = PendingCluster::default();
        table.sent(1, "a", ALONE, 0);
        table.sent(2, "a", ALONE, 0);
        let rejected = build_confirmation_envelope(1, DeliveryStatus::DeliveryRejected, 0, SOURCE_ID_UNSPECIFIED);
        assert_eq!(table.answer(&rejected).map(|l| l.cause), Some(RulesPartialCause::ClusterNotRunning));
        assert_eq!(table.answer(&refused(2, "elsewhere")).map(|l| l.cause), Some(RulesPartialCause::ClusterSendFailed));
    }

    #[test]
    fn the_table_is_bounded_and_forgets_answers_that_never_came() {
        let mut table = PendingCluster::default();
        for corr in 0..=MAX_PENDING_CLUSTER_COMMANDS as u64 {
            table.sent(corr, "a", ALONE, 0);
        }
        assert_eq!(table.answer(&refused(0, CLUSTER_BUSY)), None, "the oldest made room");
        table.expire(CLUSTER_ANSWER_WINDOW_MS + 1);
        assert_eq!(table.answer(&refused(1, CLUSTER_BUSY)), None, "expired");
    }

    #[test]
    fn an_activation_whose_every_cluster_command_is_refused_later_is_refused_not_partial() {
        let mut table = PendingCluster::default();
        let both = Sent { activation: 5, of: 2 };
        table.sent(1, "pair", both, 0);
        table.sent(2, "pair", both, 0);
        assert_eq!(table.answer(&refused(1, CLUSTER_BUSY)).map(|l| l.sole), Some(false), "one of two still out");
        assert_eq!(table.answer(&refused(2, CLUSTER_BUSY)).map(|l| l.sole), Some(true), "both refused");
    }

    #[test]
    fn a_pending_answer_shortens_the_wait_so_the_confirmations_are_read_before_they_overflow() {
        let mut table = PendingCluster::default();
        assert_eq!(table.wait_ms(1_000), 1_000);
        table.sent(1, "a", ALONE, 0);
        assert_eq!(table.wait_ms(1_000), CLUSTER_ANSWER_POLL_MS);
        assert_eq!(table.wait_ms(5), 5);
    }
}
