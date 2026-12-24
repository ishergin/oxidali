pub const PRESS_SILENCE_MS: u32 = 200;

#[derive(Debug, Clone, Copy, Default)]
pub struct PressDuty {
    to_listen_ms: u32,
    listens_until_ms: Option<u32>,
    left_to_others_at_ms: Option<u32>,
}

impl PressDuty {
    pub fn listen(&mut self, listen_ms: u32) {
        self.to_listen_ms = listen_ms;
    }

    pub fn tick(&mut self, now_ms: u32) {
        let to_listen_ms = core::mem::take(&mut self.to_listen_ms);
        if to_listen_ms > 0 {
            self.listens_until_ms = Some(now_ms.wrapping_add(to_listen_ms));
            self.left_to_others_at_ms = Some(now_ms);
        }
        self.hear(now_ms);
        if self.left_to_others_at_ms.is_some_and(|at| !is_ahead(at.wrapping_add(PRESS_SILENCE_MS), now_ms)) {
            self.left_to_others_at_ms = None;
        }
    }

    pub fn hear(&mut self, now_ms: u32) {
        if self.listens_until_ms.is_some_and(|until| !is_ahead(until, now_ms)) {
            self.listens_until_ms = None;
        }
    }

    #[must_use]
    pub const fn is_listening(&self) -> bool {
        self.listens_until_ms.is_some()
    }

    #[must_use]
    pub const fn leaves_the_question(&self) -> bool {
        self.left_to_others_at_ms.is_some()
    }

    pub fn event_heard(&mut self, leads: bool, now_ms: u32) {
        self.left_to_others_at_ms = (!leads).then_some(now_ms);
    }

    pub fn question_left(&mut self, now_ms: u32) {
        if self.leaves_the_question() {
            self.left_to_others_at_ms = Some(now_ms);
        }
    }

    pub fn probe_answered(&mut self) {
        self.listens_until_ms = None;
    }
}

const fn is_ahead(until_ms: u32, now_ms: u32) -> bool {
    let left = until_ms.wrapping_sub(now_ms);
    left > 0 && left <= u32::MAX / 2
}
