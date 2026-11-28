use crate::runtime::face::reconcile::elapsed_ms;

pub const FACE_PUBLISH_RATE_PER_S: u32 = 40;

pub const FACE_PUBLISH_BURST: u32 = 8;

const MS_PER_S: u32 = 1_000;

#[derive(Debug, Clone, Copy)]
pub(crate) struct PublishBucket {
    tokens_milli: u32,
    at_ms: u32,
}

impl PublishBucket {
    pub(crate) const fn full(now_ms: u32) -> Self {
        Self { tokens_milli: FACE_PUBLISH_BURST * MS_PER_S, at_ms: now_ms }
    }

    pub(crate) fn refill(&mut self, now_ms: u32) {
        let earned = elapsed_ms(now_ms, self.at_ms).saturating_mul(FACE_PUBLISH_RATE_PER_S);
        self.tokens_milli = self.tokens_milli.saturating_add(earned).min(FACE_PUBLISH_BURST * MS_PER_S);
        self.at_ms = now_ms;
    }

    pub(crate) const fn holds(&self, publishes: u32) -> bool {
        self.tokens_milli >= publishes * MS_PER_S
    }

    pub(crate) fn spend(&mut self) {
        self.tokens_milli = self.tokens_milli.saturating_sub(MS_PER_S);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_bucket_spends_its_burst_and_then_earns_the_named_rate() {
        let mut bucket = PublishBucket::full(0);
        for _ in 0..FACE_PUBLISH_BURST {
            assert!(bucket.holds(1));
            bucket.spend();
        }
        assert!(!bucket.holds(1), "a burst is bounded");
        bucket.refill(MS_PER_S / FACE_PUBLISH_RATE_PER_S);
        assert!(bucket.holds(1) && !bucket.holds(2), "one publish earned per 1/rate s");
        bucket.refill(10 * MS_PER_S);
        assert!(bucket.holds(FACE_PUBLISH_BURST) && !bucket.holds(FACE_PUBLISH_BURST + 1), "never more than the burst");
    }
}
