use std::collections::BTreeMap;

use dali2rust_button_core::run::controller_question;
use dali2rust_gear_model::{Gear, GearFleet, GearSpec};

use crate::button::Button;
use crate::foreign::Foreign;
use crate::image::Image;
use crate::line::{Heard, Meant, Monitor, Source, Speaker};
use crate::master::{Master, MasterSetup};

const TRANSMIT_DELAY_US: u64 = 10;
const CAPTURE_DELAY_US: u64 = 22;
const GEAR_ANSWER_US: u64 = 7_000;
const GEAR_SPREAD_US: u64 = 300;
const BACKWARD_BITS: u8 = 8;
const FORWARD_GEAR_BITS: u8 = 16;
const FORWARD_DEVICE_BITS: u8 = 24;
const YES: u32 = 0xFF;
const GEAR_SEED: u32 = 0x00C0_FFEE;

#[derive(Debug)]
pub struct Bus {
    pub now: u64,
    pub buttons: Vec<Button>,
    pub masters: Vec<Master>,
    pub foreigners: Vec<Foreign>,
    pub heard: Vec<Heard>,
    pub merged: Vec<Heard>,
    pub controllers: Vec<u8>,
    pub gear_answer_us: u64,
    pub gear_spread_us: u64,
    sources: BTreeMap<Speaker, Source>,
    monitor: Monitor,
    gear: GearFleet,
    high: bool,
}

impl Default for Bus {
    fn default() -> Self {
        Self {
            now: 1_000_000,
            buttons: Vec::new(),
            masters: Vec::new(),
            foreigners: Vec::new(),
            heard: Vec::new(),
            merged: Vec::new(),
            controllers: Vec::new(),
            gear_answer_us: GEAR_ANSWER_US,
            gear_spread_us: GEAR_SPREAD_US,
            sources: BTreeMap::new(),
            monitor: Monitor::NEW,
            gear: GearFleet::new(Vec::new(), 0, GEAR_SEED),
            high: true,
        }
    }
}

impl Bus {
    pub fn add_button(&mut self, image: &Image) -> usize {
        let index = self.buttons.len();
        let mut button = Button::new(index, image, self.now);
        if self.sources.get(&Speaker::Supply).is_some_and(|supply| supply.low) {
            button.power(self.now, false);
        }
        self.buttons.push(button);
        index
    }

    pub fn add_master(&mut self, setup: MasterSetup) -> usize {
        self.masters.push(Master::new(self.now, self.high, setup));
        self.masters.len() - 1
    }

    pub fn add_foreign(&mut self, seed: u32) -> usize {
        self.foreigners.push(Foreign::new(self.now, self.high, seed));
        self.foreigners.len() - 1
    }

    pub fn add_lamps(&mut self, addresses: &[u8]) {
        let specs = addresses.iter().map(|&short| GearSpec::dt6(Some(short), u32::from(short) << 8)).collect();
        self.set_gear(specs);
    }

    pub fn add_unaddressed_lamps(&mut self, count: usize) {
        self.set_gear((1..=count as u32).map(|serial| GearSpec::dt6(None, serial << 16 | serial)).collect());
    }

    #[must_use]
    pub fn lamps(&self) -> &[Gear] {
        self.gear.gears()
    }

    pub fn add_tunable_white_lamps(&mut self, addresses: &[u8], tc_range: (u16, u16)) {
        let spec = |&short: &u8| GearSpec::dt8(Some(short), u32::from(short) << 8, (true, false, false), tc_range);
        self.set_gear(addresses.iter().map(spec).collect());
    }

    pub fn add_full_colour_lamp(&mut self, address: u8, tc_range: (u16, u16)) {
        self.set_gear(vec![GearSpec::dt8(Some(address), u32::from(address) << 8, (true, true, true), tc_range)]);
    }

    pub fn put_lamps(&mut self, lamps: &[Gear]) {
        self.set_gear(lamps.iter().map(|lamp| lamp.spec.clone()).collect());
        self.gear.gears_mut().clone_from_slice(lamps);
    }

    fn set_gear(&mut self, specs: Vec<GearSpec>) {
        self.gear = GearFleet::new(specs, 0, GEAR_SEED);
    }

    #[must_use]
    pub fn lamp(&self, address: u8) -> &Gear {
        let mut gears = self.gear.gears().iter();
        gears.find(|gear| gear.spec.short_address == Some(address)).expect("a lamp with this address")
    }

    pub fn source(&mut self, speaker: Speaker) -> &mut Source {
        self.sources.entry(speaker).or_default()
    }

    #[must_use]
    pub fn idle_since(&self) -> Option<u64> {
        self.monitor.idle_since()
    }

    pub fn set_power(&mut self, on: bool) {
        let now = self.now;
        self.source(Speaker::Supply).change(now, !on);
        self.settle_line();
        for button in &mut self.buttons {
            button.power(now, on);
        }
    }

    pub fn run_for(&mut self, duration: u64) {
        self.run_until(self.now + duration);
    }

    pub fn run_until(&mut self, end: u64) {
        loop {
            let next = self.next_event();
            if next > end {
                break;
            }
            self.move_clock(next.max(self.now));
            self.settle_line();
            self.listen();
            self.advance_buttons();
            self.advance_masters();
            self.advance_foreigners();
        }
        self.move_clock(self.now.max(end));
    }

    fn move_clock(&mut self, now: u64) {
        self.now = now;
        self.gear.advance_to_ms(now / 1_000);
    }

    fn next_event(&self) -> u64 {
        let lines = self.sources.values().filter_map(Source::next);
        let buttons = self.buttons.iter().map(Button::next);
        let masters = self.masters.iter().map(Master::next);
        let foreigners = self.foreigners.iter().map(Foreign::next);
        let nodes = buttons.chain(masters).chain(foreigners);
        lines.chain(nodes).chain(self.monitor.deadline()).min().unwrap_or(u64::MAX)
    }

    fn settle_line(&mut self) {
        let now = self.now;
        for source in self.sources.values_mut() {
            source.advance(now);
        }
        let high = self.sources.values().all(|source| !source.low);
        if high != self.high {
            self.high = high;
            self.monitor.edge(now, high);
            for button in &mut self.buttons {
                button.edge(now + CAPTURE_DELAY_US, high);
            }
            for master in &mut self.masters {
                master.edge(now + CAPTURE_DELAY_US, high);
            }
            for foreign in &mut self.foreigners {
                foreign.edge(now, high);
            }
        }
        for (&speaker, _) in self.sources.iter().filter(|(_, source)| source.low) {
            self.monitor.note(speaker);
        }
    }

    fn listen(&mut self) {
        let Some(heard) = self.monitor.idle(self.now) else {
            return;
        };
        match heard.frame {
            Some((data, FORWARD_GEAR_BITS)) => self.gear_answers(data as u16, heard.end),
            Some((data, FORWARD_DEVICE_BITS)) => self.controllers_answer(data, heard.end),
            _ => {}
        }
        if heard.frame.is_some_and(|frame| frame.1 != BACKWARD_BITS) && !self.is_meant(&heard) {
            self.merged.push(heard.clone());
        }
        self.heard.push(heard);
    }

    fn is_meant(&self, heard: &Heard) -> bool {
        heard.speakers.iter().any(|&speaker| self.meant(speaker, heard.start) == heard.frame)
    }

    fn meant(&self, speaker: Speaker, start: u64) -> Option<Meant> {
        match speaker {
            Speaker::Button(index) => self.buttons[index].meant(),
            Speaker::Master(index) => self.masters[index].meant_at(start),
            Speaker::Foreign(index) => self.foreigners[index].meant(),
            _ => self.sources.get(&speaker).and_then(|source| source.meant),
        }
    }

    fn controllers_answer(&mut self, frame: u32, end: u64) {
        for (index, group) in self.controllers.clone().into_iter().enumerate() {
            if frame == controller_question(group) {
                let at = end + GEAR_ANSWER_US + index as u64 * GEAR_SPREAD_US;
                self.source(Speaker::Member(index)).frame(at, YES, 8);
            }
        }
    }

    fn gear_answers(&mut self, frame: u16, end: u64) {
        let expects = self.gear.expects_backward(frame);
        self.gear.exchange(frame, expects);
        let (first, spread) = (self.gear_answer_us, self.gear_spread_us);
        for (index, answer) in self.gear.last_answers().to_vec().into_iter().enumerate() {
            let at = end + first + index as u64 * spread;
            self.source(Speaker::Gear(index)).frame(at, u32::from(answer), 8);
        }
    }

    fn advance_buttons(&mut self) {
        let (now, high) = (self.now, self.high);
        for (index, button) in self.buttons.iter_mut().enumerate().filter(|(_, button)| button.next() <= now) {
            let drives = button.advance(now, high);
            let source = self.sources.entry(Speaker::Button(index)).or_default();
            if source.wanted() != drives {
                source.change(now + TRANSMIT_DELAY_US, drives);
            }
        }
    }
    fn advance_masters(&mut self) {
        let now = self.now;
        for (index, master) in self.masters.iter_mut().enumerate().filter(|(_, master)| master.next() <= now) {
            let drives = master.advance(now);
            let source = self.sources.entry(Speaker::Master(index)).or_default();
            if source.wanted() != drives {
                source.change(now + TRANSMIT_DELAY_US, drives);
            }
        }
    }

    fn advance_foreigners(&mut self) {
        let now = self.now;
        for (index, foreign) in self.foreigners.iter_mut().enumerate().filter(|(_, foreign)| foreign.next() <= now) {
            let drives = foreign.advance(now);
            let source = self.sources.entry(Speaker::Foreign(index)).or_default();
            if source.wanted() != drives {
                source.change(now, drives);
            }
        }
    }
}
