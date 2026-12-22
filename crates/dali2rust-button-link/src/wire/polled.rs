use super::{Application, Board};
use crate::time::Micros;

const GLITCH_US: Micros = 24;
const KEY_SCAN_US: Micros = 64;

impl<A: Application> Board<A> {
    fn sample_line(&mut self, now: Micros, raw: bool) -> bool {
        if raw != self.raw {
            self.raw = raw;
            self.raw_at = now;
        }
        if raw == self.high || now.wrapping_sub(self.raw_at) < GLITCH_US {
            return false;
        }
        self.high = raw;
        self.edge_width = self.raw_at.wrapping_sub(self.edge_at);
        self.edge_at = self.raw_at;
        true
    }

    pub fn step(&mut self, now: Micros, raw: bool, pressed: u8) {
        let previous = self.edge_at;
        let edge = self.sample_line(now, raw);
        if edge && !raw {
            self.first_echo(now);
        }
        let end = if edge || self.raw != self.high { self.raw_at } else { now };
        self.receive_timeout(end.wrapping_sub(previous), self.high != edge);
        if edge {
            self.receive_edge(self.edge_at.wrapping_sub(previous));
        }
        self.run(now, raw);
        if now % KEY_SCAN_US == 0 {
            self.keys(now, pressed);
        }
    }
}
