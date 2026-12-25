pub const PRESS_SILENCE_MS: u32 = 200;
pub const QUESTIONS_WITHIN_MS: u32 = 2 * PRESS_SILENCE_MS;

#[derive(Debug, Clone, Copy)]
struct Left {
    event_ms: u32,
    last_ms: u32,
}

impl Left {
    const fn at(now_ms: u32) -> Self {
        Self { event_ms: now_ms, last_ms: now_ms }
    }

    const fn is_over(&self, now_ms: u32) -> bool {
        !is_ahead(self.last_ms.wrapping_add(PRESS_SILENCE_MS), now_ms) || !is_ahead(self.event_ms.wrapping_add(QUESTIONS_WITHIN_MS), now_ms)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PressDuty {
    to_listen_ms: u32,
    listens_until_ms: Option<u32>,
    left: Option<Left>,
}

impl PressDuty {
    pub fn listen(&mut self, listen_ms: u32) {
        self.to_listen_ms = listen_ms;
    }

    pub fn tick(&mut self, now_ms: u32) {
        let to_listen_ms = core::mem::take(&mut self.to_listen_ms);
        if to_listen_ms > 0 {
            self.listens_until_ms = Some(now_ms.wrapping_add(to_listen_ms));
            self.left = Some(Left::at(now_ms));
        }
        self.hear(now_ms);
        self.left = self.left.filter(|left| !left.is_over(now_ms));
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
        self.left.is_some()
    }

    pub fn event_heard(&mut self, leads: bool, now_ms: u32) {
        self.left = (!leads).then_some(Left::at(now_ms));
    }

    pub fn question_left(&mut self, now_ms: u32) {
        if let Some(left) = &mut self.left {
            left.last_ms = now_ms;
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
