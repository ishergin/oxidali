use crate::time::Micros;
use crate::wire::{Application, Board, Frame};

pub const CAPTURE_COUNT: usize = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct CaptureRecord {
    pub at_us: Micros,
    pub frame: Frame,
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Listener<A> {
    pub written: u32,
    pub overwritten: u32,
    pub overruns: u32,
    pub history: [CaptureRecord; CAPTURE_COUNT],
    pub board: Board<A>,
}

impl<A: Application> Listener<A> {
    pub const fn new(application: A, initial_high: bool, seed: u32) -> Self {
        let mut board = Board::new(application, 0, false, seed);
        board.high = initial_high;
        Self {
            written: 0,
            overwritten: 0,
            overruns: 0,
            history: [CaptureRecord { at_us: 0, frame: Frame { data: 0, bits: 0 } }; CAPTURE_COUNT],
            board,
        }
    }

    pub fn record(&mut self, frames_before: u32, at_us: Micros) {
        if self.board.frames == frames_before {
            return;
        }
        if let Some(record) = self.history.get_mut(self.written as usize % CAPTURE_COUNT) {
            *record = CaptureRecord { at_us, frame: self.board.rx.last };
        }
        if self.written >= CAPTURE_COUNT as u32 || self.overwritten != 0 {
            self.overwritten = self.overwritten.wrapping_add(1);
        }
        self.written = self.written.wrapping_add(1);
    }
}
