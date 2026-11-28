use crate::frame::{Frame, Hello};
use crate::presence::{elapsed_ms, PresenceTiming};

use super::{NodeSender, Reading};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HelloTurn {
    pub(crate) flag: bool,
    pub(crate) heard: bool,
    pub(crate) unheard: bool,
    pub(crate) now_ms: u32,
    pub(crate) timing: PresenceTiming,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HelloPlan {
    sent: Option<(bool, u32)>,
    owed: bool,
}

impl HelloPlan {
    pub(crate) fn due(&self, turn: HelloTurn) -> bool {
        let Some((flag, at_ms)) = self.sent else {
            return true;
        };
        let since_ms = elapsed_ms(turn.now_ms, at_ms);
        let answers = (turn.heard || self.owed) && since_ms >= turn.timing.pulse_period_ms();
        let asks = turn.unheard && since_ms >= turn.timing.liveness_ms();
        flag != turn.flag || answers || asks
    }

    pub(crate) fn hear(&mut self, news: bool, starts_run: bool) {
        self.owed |= news || starts_run;
    }

    pub(crate) fn note_sent(&mut self, flag: bool, now_ms: u32) {
        self.sent = Some((flag, now_ms));
        self.owed = false;
    }

    pub(crate) fn stop(&mut self) {
        *self = Self::default();
    }
}

impl NodeSender<'_> {
    pub(super) fn exchange_hellos(&mut self, reading: &Reading, running: bool, now_ms: u32) -> bool {
        let heard = self.ports.presence.take_hello_heard() && running;
        let run = self.ports.presence.take_run_hello_heard() && running;
        let news = self.ports.presence.take_hello_news() && running;
        self.hello.hear(news, run);
        self.say_hello(reading, (running, heard), now_ms);
        run
    }

    fn say_hello(&mut self, reading: &Reading, (running, heard): (bool, bool), now_ms: u32) {
        if !running {
            return self.hello.stop();
        }
        let unheard = self.ports.presence.face_flag_unheard(now_ms);
        let turn = HelloTurn { flag: reading.ha_face, heard, unheard, now_ms, timing: self.ports.presence.timing() };
        if self.hello.due(turn) {
            self.send(reading, &Frame::Hello(Hello { ha_face: reading.ha_face }));
            self.hello.note_sent(reading.ha_face, now_ms);
        }
    }
}
