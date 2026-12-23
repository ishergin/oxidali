use std::env;
use std::io::{self, Read};
use std::process::ExitCode;

use dali2rust_button_link::bench::SHORT_PRESS;
use dali2rust_button_link::clock::AppClock;
use dali2rust_button_link::fast_tx::FastTx;

const FORWARD: (u32, u32) = (1 << 24 | SHORT_PRESS, 25);
const BACKWARD: (u32, u32) = (1 << 8 | 4, 9);
const HANDLING_TICKS: u16 = 150;

fn planned((frame, length): (u32, u32)) -> FastTx {
    let mut fast = FastTx::NEW;
    fast.plan.load(frame, length);
    fast.load(&AppClock::NOMINAL.fast_timing());
    fast.begin(0);
    fast
}

fn forward(delays: impl Iterator<Item = u16>) -> Result<(), u8> {
    let mut fast = planned(FORWARD);
    let mut time = 0;
    let mut delays = delays;
    loop {
        println!("{time}");
        let delay = delays.next().filter(|&delay| delay <= fast.window).ok_or(1)?;
        if !fast.echo(fast.at.wrapping_add(delay)) {
            return Err(2);
        }
        if fast.is_last() {
            return Ok(());
        }
        time += u32::from(fast.next.wrapping_sub(fast.at));
        if !fast.fired() {
            return Err(3);
        }
    }
}

fn backward(delay: u16) -> Result<(), u8> {
    let mut fast = planned(BACKWARD);
    while !fast.is_last() {
        println!("{}", fast.at);
        fast.reply_next();
        if fast.done == 0 && delay != 0 && !fast.reply_adjust(delay, delay + HANDLING_TICKS) {
            return Err(2);
        }
        if !fast.fired() {
            return Err(3);
        }
    }
    println!("{}", fast.at);
    Ok(())
}

fn main() -> io::Result<ExitCode> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let mut delays = input.split_whitespace().map_while(|word| word.parse().ok());
    let verdict = match env::args().nth(1).as_deref() {
        None => forward(delays),
        Some("reply") => delays.next().ok_or(1).and_then(backward),
        Some(_) => Err(1),
    };
    Ok(verdict.map_or_else(ExitCode::from, |()| ExitCode::SUCCESS))
}
