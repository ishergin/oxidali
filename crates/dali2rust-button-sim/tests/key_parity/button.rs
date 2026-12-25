use dali2rust_button_record::Settings;
use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::phone::Phone;
use dali2rust_button_sim::tag::Tag;
use dali2rust_gear_model::Gear;

const MILLISECOND: u64 = 1_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const PAGES: usize = 3;
const GENERATION: u16 = 7;
const SHORT_ADDRESS: u8 = 5;
const FORWARD_24: u8 = 24;
const FORWARD_16: u8 = 16;
const INSTANCE_COMMAND: u32 = 0x01_0000;
const EVERY_EVENT: u8 = 0xFF;
const DOUBLE_PRESS: u8 = 1 << 3;
const PUSH: u8 = 1;
const EDGES: u8 = 0b11;
pub const DOUBLE_TIME: u8 = 20;
const SETTLED: u64 = 4 * SECOND;

#[derive(Debug, Clone, Copy)]
pub struct Told {
    pub instance_byte: u8,
    pub info: u8,
}

impl Told {
    // IEC 62386-103 Table 4
    pub const fn instance(&self) -> u8 {
        self.instance_byte >> 2 & 0x1F
    }
}

pub struct Alone {
    pub lamps: Vec<Gear>,
    pub told: Vec<Told>,
    pub sent: Vec<String>,
}

fn at_the_wall(settings: &Settings, double_time: u8) -> Bus {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.buttons[0].chip_mut().tag = Some(Tag::new(true));
    bus.run_for(SECOND);
    bus.set_dtr(0, SHORT_ADDRESS);
    bus.command_twice([0xFD, 0xFE, 0x14]);
    Phone::at(&mut bus, 0, None).tag().leave_settings(GENERATION, settings.bytes());
    bus.run_for(2 * SECOND);
    let filter = if double_time == 0 { EVERY_EVENT & !DOUBLE_PRESS } else { EVERY_EVENT };
    let events = |instance, filter| [(instance, filter, 0x68), (instance, double_time, 0x01)];
    let push = settings.port_mode().has_push().then(|| events(PUSH, EDGES));
    for (instance, value, opcode) in events(0, filter).into_iter().chain(push.into_iter().flatten()) {
        bus.set_dtr(0, value);
        bus.command_twice([SHORT_ADDRESS << 1 | 1, instance, opcode]);
    }
    bus
}

pub struct Button(Bus);

impl Button {
    pub fn at_the_wall(settings: &Settings, double_time: u8) -> Self {
        Self(at_the_wall(settings, double_time))
    }

    pub fn acts_alone(&mut self, lamps: &[Gear], contacts: &[(u8, u64)]) -> Alone {
        self.0.put_lamps(lamps);
        self.0.heard.clear();
        pressed(&mut self.0, contacts)
    }
}

fn pressed(bus: &mut Bus, contacts: &[(u8, u64)]) -> Alone {
    for &(pressed, held_ms) in contacts {
        let now = bus.now;
        bus.buttons[0].set_keys(pressed, now);
        bus.run_for(held_ms * MILLISECOND);
    }
    bus.run_for(SETTLED);
    let heard = || bus.heard.iter().filter_map(|heard| heard.frame);
    let event = |(data, bits): (u32, u8)| {
        let [_, _, instance_byte, info] = data.to_be_bytes();
        (bits == FORWARD_24 && data & INSTANCE_COMMAND == 0).then_some(Told { instance_byte, info })
    };
    let told = heard().filter_map(event).collect();
    let sent = heard().filter(|(_, bits)| *bits == FORWARD_16).map(|(data, _)| format!("{data:04X}")).collect();
    Alone { lamps: bus.lamps().to_vec(), told, sent }
}
