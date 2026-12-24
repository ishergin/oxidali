use std::sync::{Arc, Mutex};

use dali2rust_button_core::settings::SettingsWriter;
use dali2rust_button_record::{Condition, Gesture, NewAction, PortMode, Source, Step};
use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::foreign::Errand;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::line::{Heard, Meant, Speaker, HALF_BIT_US};
use dali2rust_button_sim::master::{Controller, MasterSetup};
use dali2rust_button_sim::phone::Phone;
use dali2rust_button_sim::tag::Tag;
use dali2rust_domain::dali::controller::{LineWait, WireFault};
use dali2rust_domain::dali::dev103::bus_unit::{BusUnitNvm, FACTORY_NVM};
use dali2rust_domain::dali::frame::ForwardFrame;
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;

pub const MILLISECOND: u64 = 1_000;
pub const SECOND: u64 = 1_000 * MILLISECOND;
pub const BACKWARD_BITS: u8 = 8;
pub const LATEST_INNER_SETTLE_US: u64 = 14_800;
const PPM_STEP: u32 = 61;
const PPM_SPAN: u32 = 200;
const PAGES: usize = 3;
const GENERATION: u16 = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub class: TransactionPriority,
    pub frames: Vec<Meant>,
    pub asks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub master: usize,
    pub order: Order,
    pub asked: u64,
    pub finished: u64,
    pub fault: Option<String>,
}

#[derive(Debug, Default)]
pub struct Rig {
    pub bus: Bus,
    pub told: Arc<Mutex<Vec<Told>>>,
    pub ordered: usize,
    pub waited: usize,
}

pub fn order(class: TransactionPriority, frames: &[Meant]) -> Order {
    Order { class, frames: frames.to_vec(), asks: false }
}

pub fn question(class: TransactionPriority, frame: Meant) -> Order {
    Order { class, frames: vec![frame], asks: true }
}

pub fn send(c: &mut Controller, (data, bits): Meant, asks: bool) -> Result<(), String> {
    let bytes = data.to_be_bytes();
    match bits {
        16 => c.send_raw_observed(ForwardFrame(data as u16), asks).map(drop).map_err(told),
        24 => c.send_frame24([bytes[1], bytes[2], bytes[3]], asks).map(drop).map_err(told),
        _ => c.send_frame32(bytes, asks).map(drop).map_err(|fault| format!("{fault:?}")),
    }
}

fn send_pair(c: &mut Controller, (data, bits): Meant) -> Result<(), String> {
    let bytes = data.to_be_bytes();
    match bits {
        16 => c.send_raw_pair(ForwardFrame(data as u16), false).map(drop).map_err(told),
        24 => c.send_frame24_twice([bytes[1], bytes[2], bytes[3]]).map_err(told),
        _ => c.send_frame32_twice(bytes, false).map(drop).map_err(|fault| format!("{fault:?}")),
    }
}

fn told(fault: impl WireFault) -> String {
    format!("{fault:?}")
}

pub fn carry_out(c: &mut Controller, order: &Order) -> Result<(), String> {
    let unit = |c: &mut Controller| {
        let mut rest = order.frames.as_slice();
        while let Some((&frame, after)) = rest.split_first() {
            if after.first() == Some(&frame) {
                send_pair(c, frame)?;
                rest = &after[1..];
            } else {
                send(c, frame, order.asks)?;
                rest = after;
            }
        }
        Ok(())
    };
    c.with_wire_class(Some(order.class), |c| {
        c.with_line_wait(line_wait(order.class), |c| if order.frames.len() == 1 { unit(c) } else { c.unit(unit) })
    })
}

fn line_wait(class: TransactionPriority) -> LineWait {
    if class == TransactionPriority::UserAction { LineWait::WholeCommand } else { LineWait::SinceTheLastFrame }
}

// IEC 62386-101 §9.2, Table 22
pub fn is_transaction(run: &[&Heard]) -> bool {
    run[1..].iter().all(|heard| heard.idle_before <= LATEST_INNER_SETTLE_US)
}

impl Rig {
    pub fn give(&mut self, master: usize, order: Order) {
        let (now, told) = (self.bus.now, Arc::clone(&self.told));
        let (berth, hold) = (self.bus.masters[master].berth(), self.bus.masters[master].hold());
        self.ordered += 1;
        self.bus.masters[master].start(now, move |c| {
            let fault = c.with_wire_hold(hold, |c| carry_out(c, &order)).err();
            told.lock().expect("told").push(Told { master, order, asked: now, finished: berth.now(), fault });
        });
    }

    pub fn run<T: Send + 'static>(
        &mut self,
        master: usize,
        limit: u64,
        job: impl FnOnce(&mut Controller) -> T + Send + 'static,
    ) -> T {
        let result = Arc::new(Mutex::new(None));
        let (now, kept) = (self.bus.now, Arc::clone(&result));
        self.bus.masters[master].start(now, move |c| *kept.lock().expect("result") = Some(job(c)));
        let end = now + limit;
        while self.bus.masters[master].is_busy() {
            assert!(self.bus.now < end, "the job is still running after {limit} us\n{}", self.trace(now));
            self.bus.run_for(MILLISECOND);
        }
        let done = result.lock().expect("result").take();
        done.expect("a job that ended left its result")
    }

    pub fn told(&self) -> Vec<Told> {
        self.told.lock().expect("told").clone()
    }

    pub fn is_busy(&self) -> bool {
        self.bus.masters.iter().any(|master| master.is_busy()) || self.bus.foreigners.iter().any(|f| f.is_busy())
    }

    pub fn finish(&mut self, limit: u64) {
        let end = self.bus.now + limit;
        while self.is_busy() {
            assert!(self.bus.now < end, "the masters are still busy after {limit} us");
            self.bus.run_for(10 * MILLISECOND);
        }
        self.bus.run_for(100 * MILLISECOND);
    }

    pub fn add_master(&mut self, seed: u32) -> usize {
        let clock_ppm = i64::from(seed.wrapping_mul(PPM_STEP) % PPM_SPAN) - i64::from(PPM_SPAN / 2);
        self.bus.add_master(MasterSetup { seed, clock_ppm, ..MasterSetup::default() })
    }

    pub fn add_bus_unit(&mut self, seed: u32, group: Option<u8>) -> usize {
        let device_groups = group.map_or(0, |group| 1 << group);
        let bus_unit = Some(BusUnitNvm { short_address: Some(seed as u8), device_groups, ..FACTORY_NVM });
        self.bus.add_master(MasterSetup { seed, bus_unit, ..MasterSetup::default() })
    }

    pub fn add_button(&mut self, group: Option<u8>, steps: &[Step]) -> usize {
        let index = self.bus.add_button(&Image::new([1, 0], PAGES, true));
        self.bus.buttons[index].chip_mut().tag = Some(Tag::new(true));
        self.bus.run_for(SECOND);
        let mut writer = SettingsWriter::new(PortMode::FourKeys).controllers_group(group);
        let source = Source::Key(Gesture::Short);
        let action =
            NewAction { instance: 0, source, repeats: false, condition: Condition::Always, lit: steps, dark: &[] };
        if !steps.is_empty() {
            writer.action(&action).expect("room");
        }
        let settings = writer.finish().expect("valid");
        Phone::at(&mut self.bus, index, None).tag().leave_settings(GENERATION, settings.bytes());
        self.bus.run_for(2 * SECOND);
        index
    }

    pub fn press(&mut self, button: usize, down: bool) {
        let now = self.bus.now;
        self.bus.buttons[button].set_keys(u8::from(down), now);
    }

    pub fn ask(&mut self, foreign: usize, priority: u8, frames: &[Meant]) {
        let now = self.bus.now;
        self.bus.foreigners[foreign].ask(now, Errand { priority, frames: frames.to_vec() });
    }

    pub fn wait_for(&mut self, frame: Meant, limit: u64) -> Heard {
        let (from, end) = (self.waited, self.bus.now + limit);
        loop {
            if let Some(at) = self.bus.heard[from..].iter().position(|heard| heard.frame == Some(frame)) {
                self.waited = from + at + 1;
                return self.bus.heard[from + at].clone();
            }
            assert!(self.bus.now < end, "{frame:x?} was not heard in {limit} us:\n{}", self.trace(0));
            self.bus.run_for(100);
        }
    }

    pub fn cut_in_after(&mut self, frame: Meant, delay: u64, rude: Meant) {
        self.cut_in_at_speed((frame, delay), rude, HALF_BIT_US);
    }

    pub fn cut_in_at_speed(&mut self, (frame, delay): (Meant, u64), rude: Meant, half_bit_us: u64) {
        let at = self.wait_for(frame, SECOND).end + delay;
        self.bus.source(Speaker::Controller).frame_at_speed(at, rude, half_bit_us);
        self.bus.run_until(at);
    }

    pub fn frames(&self) -> Vec<Meant> {
        self.forward().iter().filter_map(|heard| heard.frame).collect()
    }

    pub fn by(&self, speaker: Speaker) -> Vec<&Heard> {
        self.forward().into_iter().filter(|heard| heard.speakers == [speaker]).collect()
    }

    pub fn forward(&self) -> Vec<&Heard> {
        let is_forward = |heard: &&Heard| {
            heard.frame.is_some_and(|(_, bits)| bits != BACKWARD_BITS) || self.overlaid(heard).is_some()
        };
        self.bus.heard.iter().filter(is_forward).collect()
    }

    pub fn overlaid(&self, heard: &Heard) -> Option<Meant> {
        if heard.frame.is_some() || heard.speakers.len() < 2 {
            return None;
        }
        let meant = |speaker: &Speaker| match speaker {
            Speaker::Master(index) => self.bus.masters[*index].meant_at(heard.start),
            _ => None,
        };
        let first = meant(&heard.speakers[0])?;
        heard.speakers.iter().all(|speaker| meant(speaker) == Some(first)).then_some(first)
    }

    pub fn runs(&self, speaker: Speaker, frames: &[Meant]) -> Vec<Vec<&Heard>> {
        let is_whole = |run: &&[&Heard]| {
            run.iter().zip(frames).all(|(heard, &frame)| {
                heard.speakers.contains(&speaker) && (heard.frame == Some(frame) || self.overlaid(heard) == Some(frame))
            })
        };
        self.forward().windows(frames.len()).filter(is_whole).map(<[_]>::to_vec).collect()
    }

    pub fn find(&self, speaker: Speaker, frames: &[Meant], from: u64, until: u64) -> bool {
        let runs = self.runs(speaker, frames);
        runs.iter().any(|run| is_transaction(run) && run[0].start >= from && run[run.len() - 1].start <= until)
    }

    pub fn trace(&self, from: u64) -> String {
        let line = |heard: &Heard| {
            format!("{} idle {:>7} {:x?} {:?}\n", heard.start, heard.idle_before, heard.frame, heard.speakers)
        };
        self.bus.heard.iter().filter(|heard| heard.start >= from).map(line).collect()
    }
}
