use std::env;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use dali2rust_button_link::bench::ShortPresses;
use dali2rust_button_link::time::{reached, Micros};
use dali2rust_button_link::wire::Board;

const FILTER_US: Micros = 24;
const KEY_SAMPLE_US: Micros = 4_000;
const KEY_HELD_US: std::ops::Range<Micros> = 24_000..50_000;
const SEED: u32 = 0x1_2345;

struct Mode {
    filter_us: Micros,
    key: bool,
    echo_is_ideal: bool,
}

impl Mode {
    fn named(name: &str) -> Option<Self> {
        let mode = Self { filter_us: FILTER_US, key: false, echo_is_ideal: false };
        match name {
            "rx" => Some(mode),
            "filtered" => Some(Self { filter_us: 0, ..mode }),
            "tx" => Some(Self { key: true, ..mode }),
            "ideal" => Some(Self { key: true, echo_is_ideal: true, ..mode }),
            _ => None,
        }
    }
}

struct Replay {
    board: Board<ShortPresses>,
    mode: Mode,
    raw: bool,
    raw_since: Micros,
    next: Micros,
}

impl Replay {
    fn new(mode: Mode) -> Self {
        let board = Board::new(ShortPresses::default(), 0, true, SEED);
        Self { board, mode, raw: true, raw_since: 0, next: 0 }
    }

    fn sample(&mut self, now: Micros, high: bool) {
        if high != self.raw {
            self.raw = high;
            self.raw_since = now;
        }
        let board = &mut self.board;
        let edge = high != board.high && now - self.raw_since >= self.mode.filter_us;
        let keys = now % KEY_SAMPLE_US == 0;
        if !edge && !keys && !reached(now, self.next) {
            return;
        }
        if let Some(compare) = board.compare().filter(|compare| reached(now, compare.at)) {
            board.compare_done(compare.at);
        }
        if edge {
            board.rx_edge(now, high);
        }
        if high == board.high {
            board.rx_idle(now);
        }
        if keys {
            board.keys(now, u8::from(self.mode.key && KEY_HELD_US.contains(&now)));
        }
        board.run(now, high);
        self.next = board.deadline(now);
    }

    fn step(&mut self, now: Micros, shown: Micros, high: bool, out: &mut impl Write) -> io::Result<()> {
        let (drive, state, frames) = (self.board.drive, self.board.tx.state, self.board.frames);
        self.sample(now, high && !(self.mode.echo_is_ideal && drive));
        let board = &self.board;
        if board.drive != drive {
            writeln!(out, "drive,{shown},{}", u8::from(board.drive))?;
        }
        if board.tx.state != state {
            writeln!(out, "state,{shown},{}", board.tx.state as u8)?;
        }
        if board.frames != frames {
            writeln!(out, "frame,{shown},{},{:06x}", board.rx.last.bits, board.rx.last.data)?;
        }
        Ok(())
    }
}

fn replay(mode: Mode, phase: Micros, step: Micros) -> io::Result<ExitCode> {
    let mut samples = Vec::new();
    io::stdin().read_to_end(&mut samples)?;
    if samples.iter().any(|sample| !b"01".contains(sample)) {
        return Ok(ExitCode::from(2));
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut replay = Replay::new(mode);
    for (now, sample) in (0..).step_by(step as usize).zip(samples) {
        replay.step(now, now + phase, sample == b'1', &mut out)?;
    }
    let Board { tx, rx, frames, .. } = &replay.board;
    let ending = [*frames, rx.errors, tx.sent, tx.collisions, tx.recovered, tx.faults, tx.yielded];
    writeln!(out, "result,{}", ending.map(|count| count.to_string()).join(","))?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> io::Result<ExitCode> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [mode, phase, step] = &arguments[..] else {
        return Ok(ExitCode::from(2));
    };
    match (Mode::named(mode), phase.parse(), step.parse()) {
        (Some(mode), Ok(phase), Ok(step)) if step > 0 => replay(mode, phase, step),
        _ => Ok(ExitCode::from(2)),
    }
}
