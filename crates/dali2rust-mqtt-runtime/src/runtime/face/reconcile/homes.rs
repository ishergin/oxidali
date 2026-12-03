use super::{elapsed_ms, FACE_RECHECK_MS};

#[derive(Default)]
pub(super) struct HomesStatement {
    stated: Option<u8>,
    refused_ms: Option<u32>,
}

impl HomesStatement {
    pub(super) fn forget(&mut self) {
        self.stated = None;
    }

    pub(super) fn due(&self, homes: u8, now_ms: u32) -> bool {
        self.stated != Some(homes) && self.refused_ms.is_none_or(|at_ms| elapsed_ms(now_ms, at_ms) >= FACE_RECHECK_MS)
    }

    pub(super) fn note(&mut self, homes: u8, queued: bool, now_ms: u32) -> bool {
        let first_refusal = !queued && self.refused_ms.is_none();
        if queued {
            self.stated = Some(homes);
            self.refused_ms = None;
        } else {
            self.refused_ms = Some(now_ms);
        }
        first_refusal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOMES: u8 = 0b101;

    #[test]
    fn a_refused_statement_waits_one_recheck_before_it_is_tried_again() {
        let mut homes = HomesStatement::default();
        assert!(homes.due(HOMES, 0), "nothing stated yet");
        homes.note(HOMES, false, 0);
        assert!(!homes.due(HOMES, FACE_RECHECK_MS - 1), "the next pass does not repeat a refused publish");
        assert!(homes.due(HOMES, FACE_RECHECK_MS), "one recheck later it is tried again");
    }

    #[test]
    fn only_the_first_refusal_of_a_streak_is_reported_and_an_accepted_one_ends_the_streak() {
        let mut homes = HomesStatement::default();
        assert!(homes.note(HOMES, false, 0), "the first refusal");
        assert!(!homes.note(HOMES, false, FACE_RECHECK_MS), "the same streak");
        assert!(!homes.note(HOMES, true, 2 * FACE_RECHECK_MS), "accepted");
        assert!(!homes.due(HOMES, 2 * FACE_RECHECK_MS), "stated: nothing left to say");
        assert!(homes.due(HOMES | 0b10, 2 * FACE_RECHECK_MS), "another mask is due at once after an accepted one");
        assert!(homes.note(HOMES | 0b10, false, 3 * FACE_RECHECK_MS), "a new streak reports again");
    }

    #[test]
    fn a_forgotten_statement_is_due_again() {
        let mut homes = HomesStatement::default();
        homes.note(HOMES, true, 0);
        homes.forget();
        assert!(homes.due(HOMES, 1));
    }
}
