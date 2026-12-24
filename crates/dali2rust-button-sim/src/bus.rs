use std::collections::BTreeMap;

use dali2rust_button_core::run::controller_question;
use dali2rust_gear_model::{Gear, GearFleet, GearSpec};

use crate::button::Button;
use crate::image::Image;
use crate::line::{Heard, Monitor, Source, Speaker};

const TRANSMIT_DELAY_US: u64 = 10;
const CAPTURE_DELAY_US: u64 = 22;
const GEAR_ANSWER_US: u64 = 7_000;
const GEAR_SPREAD_US: u64 = 300;
const FORWARD_GEAR_BITS: u8 = 16;
const FORWARD_DEVICE_BITS: u8 = 24;
const YES: u32 = 0xFF;
const GEAR_SEED: u32 = 0x00C0_FFEE;

#[derive(Debug)]
pub struct Bus {
    pub now: u64,
    pub buttons: Vec<Button>,
    pub heard: Vec<Heard>,
    pub controllers: Vec<u8>,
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
            heard: Vec::new(),
            controllers: Vec::new(),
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

    pub fn add_lamps(&mut self, addresses: &[u8]) {
        let specs = addresses.iter().map(|&short| GearSpec::dt6(Some(short), u32::from(short) << 8)).collect();
        self.set_gear(specs);
    }

    pub fn add_tunable_white_lamps(&mut self, addresses: &[u8], tc_range: (u16, u16)) {
        let spec = |&short: &u8| GearSpec::dt8(Some(short), u32::from(short) << 8, (true, false, false), tc_range);
        self.set_gear(addresses.iter().map(spec).collect());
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
            self.now = next.max(self.now);
            self.settle_line();
            self.listen();
            self.advance_buttons();
        }
        self.now = self.now.max(end);
    }

    fn next_event(&self) -> u64 {
        let lines = self.sources.values().filter_map(Source::next);
        let buttons = self.buttons.iter().map(Button::next);
        lines.chain(buttons).chain(self.monitor.deadline()).min().unwrap_or(u64::MAX)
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
        self.heard.push(heard);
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
        self.gear.advance_to_ms(self.now / 1_000);
        let expects = self.gear.expects_backward(frame);
        self.gear.exchange(frame, expects);
        for (index, answer) in self.gear.last_answers().to_vec().into_iter().enumerate() {
            let at = end + GEAR_ANSWER_US + index as u64 * GEAR_SPREAD_US;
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
}
