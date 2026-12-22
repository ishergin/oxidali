use std::env;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use dali2rust_button_link::bench::ShortPresses;
use dali2rust_button_link::clock::{AppClock, NOMINAL_SPAN};
use dali2rust_button_link::fast_tx::FastTx;
use dali2rust_button_link::store;
use dali2rust_button_link::time::{reached, Micros};
use dali2rust_button_link::wire::{Board, TxState};
use db4b_firmware::adc::StoreAdc;

mod converter;

use converter::Converter;

const RX: u16 = 1;
const KEY: u16 = 2;
const POWER: u16 = 4;
const TX: u16 = 8;
const ACTIVE: u16 = 16;
const POLL_US: Micros = 4_000;
const SEED: u32 = 0x1_2345;
const CAPTURE_TICKS: u32 = 16;
const FILTER_SAMPLES: u32 = 6;
const REFERENCE_TICKS: u64 = 512;
const US_PER_S: u64 = 1_000_000;
const SAMPLE_BYTES: usize = 6;

struct Sample {
    flags: u16,
    sense: u32,
    reference: u32,
}

impl Sample {
    fn new(bytes: &[u8]) -> Self {
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        Self { flags: word(0), sense: word(2).into(), reference: word(4).into() }
    }

    const fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
}

struct Circuit<'a, W> {
    out: W,
    converter: &'a Converter,
    adc: StoreAdc<&'a Converter>,
    board: Board<ShortPresses>,
    clock: AppClock,
    fast: FastTx,
    tick: u32,
    capture: u32,
    planned: u32,
    reference_us: Micros,
    boot: Micros,
    stable: u32,
    read_at: Micros,
    resets: u32,
    mv: u16,
    running: bool,
    predict: bool,
    active: bool,
}

impl<'a, W: Write> Circuit<'a, W> {
    fn new(converter: &'a Converter, reference_us: Micros, out: W) -> Self {
        Self {
            out,
            converter,
            adc: StoreAdc::new(converter),
            board: Board::new(ShortPresses::default(), 0, false, SEED),
            clock: AppClock::NOMINAL,
            fast: FastTx::NEW,
            tick: 0,
            capture: CAPTURE_TICKS,
            planned: 0,
            reference_us,
            boot: 0,
            stable: 0,
            read_at: 0,
            resets: 0,
            mv: 0,
            running: false,
            predict: false,
            active: false,
        }
    }

    fn power(&mut self, now: Micros, powered: bool) -> io::Result<()> {
        if !powered {
            self.resets += u32::from(self.running);
            self.running = false;
        } else if !self.running {
            self.start(now);
            writeln!(self.out, "boot,{now}")?;
        }
        Ok(())
    }

    fn start(&mut self, now: Micros) {
        self.board = Board::new(ShortPresses::default(), now, false, SEED);
        self.clock = AppClock::NOMINAL;
        self.clock.us = now;
        self.converter.reset();
        self.adc = StoreAdc::new(self.converter);
        self.running = true;
        self.stable = 0;
        self.capture = CAPTURE_TICKS;
        self.boot = now;
        self.read_at = now;
        self.mv = 0;
    }

    fn begin_plan(&mut self, now: Micros) {
        let (frame, length) = self.board.plan_frame();
        self.fast.plan.load(frame, length);
        self.fast.load(&self.clock.fast_timing());
        self.tick = self.clock.ticks_at(now);
        self.fast.begin(self.tick as u16);
    }

    fn echo(&mut self, high: bool) {
        let board = &mut self.board;
        let fast = &mut self.fast;
        if board.tx.state != TxState::Bits || board.drive == high || fast.is_last() {
            return;
        }
        if fast.echo(self.capture as u16) {
            self.tick += u32::from(fast.next.wrapping_sub(fast.at));
            board.tx.due = self.clock.micros(self.tick);
            self.planned += 1;
        }
    }

    fn capture(&mut self, now: Micros, high: bool) -> io::Result<()> {
        let end = u64::from(now - self.boot + 1) * u64::from(NOMINAL_SPAN) * REFERENCE_TICKS;
        if u64::from(self.capture) * US_PER_S < end {
            self.stable = if self.board.high == high { 0 } else { self.stable + 1 };
            if self.stable == FILTER_SAMPLES {
                self.board.rx_edge(now, high);
                self.echo(high);
                writeln!(self.out, "capture,{now},{}", u8::from(high))?;
                self.stable = 0;
            }
            self.capture += CAPTURE_TICKS;
        }
        if self.board.high == high {
            self.board.rx_idle(now);
        }
        Ok(())
    }

    fn inputs(&mut self, now: Micros, sample: &Sample) -> io::Result<()> {
        let elapsed = now - self.boot;
        self.converter.run(elapsed, sample.sense, sample.reference);
        if let Some(mv) = self.adc.service(elapsed) {
            self.mv = mv;
            self.read_at = now;
            writeln!(self.out, "adc,{now},{mv}")?;
        }
        store::apply(&mut self.board, elapsed >= self.reference_us, self.mv, now - self.read_at, now);
        if elapsed % POLL_US == 0 {
            self.board.keys(now, u8::from(sample.has(KEY)));
        }
        Ok(())
    }

    fn step(&mut self, now: Micros, sample: &Sample) -> io::Result<()> {
        let high = if self.predict { !self.board.drive } else { sample.has(RX) };
        if let Some(compare) = self.board.compare().filter(|compare| reached(now, compare.at)) {
            if self.board.tx.state == TxState::Bits && !self.fast.fired() {
                return Err(io::Error::other(format!("Missing compare plan at {now}")));
            }
            self.board.compare_done(compare.at);
        }
        self.capture(now, high)?;
        self.inputs(now, sample)?;
        let transmitting = self.board.tx.state == TxState::Bits;
        self.board.run(now, high);
        if !transmitting && self.board.tx.state == TxState::Bits {
            self.begin_plan(now);
        }
        self.active = !matches!(self.board.tx.state, TxState::Idle | TxState::Recharge);
        Ok(())
    }

    fn update(&mut self, now: Micros, sample: &Sample) -> io::Result<()> {
        let (drive, active) = (self.board.drive, self.active);
        let (state, frames) = (self.board.tx.state, self.board.frames);
        self.power(now, sample.has(POWER))?;
        if self.running {
            self.step(now, sample)?;
        } else {
            self.active = false;
            self.board.drive = false;
        }
        let (board, out) = (&self.board, &mut self.out);
        if board.drive != drive {
            writeln!(out, "drive,{now},{}", u8::from(board.drive))?;
        }
        if self.active != active {
            writeln!(out, "active,{now},{}", u8::from(self.active))?;
        }
        if board.tx.state != state {
            writeln!(out, "state,{now},{}", board.tx.state as u8)?;
        }
        if board.frames > frames {
            writeln!(out, "frame,{now},{},{:06x}", board.rx.last.bits, board.rx.last.data)?;
        }
        self.predict |= board.drive != sample.has(TX) || self.active != sample.has(ACTIVE);
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        writeln!(self.out, "planned,{},{}", self.boot, self.planned)?;
        let Board { tx, rx, frames, application, .. } = &self.board;
        let ending = [
            *frames, rx.errors, tx.sent, tx.collisions, tx.recovered, tx.faults, tx.yielded, application.dropped,
            self.resets, u32::from(self.predict),
        ];
        writeln!(self.out, "result,{}", ending.map(|count| count.to_string()).join(","))
    }
}

fn main() -> io::Result<ExitCode> {
    let Some(reference_us) = env::args().nth(1).and_then(|word| word.parse().ok()).filter(|&delay| delay > 0) else {
        return Ok(ExitCode::from(2));
    };
    let mut samples = Vec::new();
    io::stdin().read_to_end(&mut samples)?;
    if samples.is_empty() || samples.len() % SAMPLE_BYTES != 0 {
        return Ok(ExitCode::from(2));
    }
    let converter = Converter::default();
    let mut circuit = Circuit::new(&converter, reference_us, io::BufWriter::new(io::stdout().lock()));
    for (now, sample) in (0..).zip(samples.chunks_exact(SAMPLE_BYTES)) {
        circuit.update(now, &Sample::new(sample))?;
    }
    circuit.finish()?;
    Ok(ExitCode::SUCCESS)
}
