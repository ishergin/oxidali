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
pub const DOUBLE_TIME: u8 = 20;
const SETTLED: u64 = 4 * SECOND;

#[derive(Debug, Clone, Copy)]
pub struct Told {
    pub at_ms: u64,
    pub instance_byte: u8,
    pub info: u8,
}

pub struct Alone {
    pub lamps: Vec<Gear>,
    pub told: Vec<Told>,
    pub sent: Vec<String>,
}

fn at_the_wall(settings: &Settings, lamps: &[Gear], double_time: u8) -> Bus {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.buttons[0].chip_mut().tag = Some(Tag::new(true));
    bus.run_for(SECOND);
    bus.set_dtr(0, SHORT_ADDRESS);
    bus.command_twice([0xFD, 0xFE, 0x14]);
    for (value, opcode) in [(EVERY_EVENT, 0x68), (double_time, 0x01)] {
        bus.set_dtr(0, value);
        bus.command_twice([SHORT_ADDRESS << 1 | 1, 0, opcode]);
    }
    Phone::at(&mut bus, 0, None).tag().leave_settings(GENERATION, settings.bytes());
    bus.run_for(2 * SECOND);
    bus.put_lamps(lamps);
    bus.heard.clear();
    bus
}

pub fn acts_alone(settings: &Settings, lamps: &[Gear], contacts: &[(u8, u64)], double_time: u8) -> Alone {
    let mut bus = at_the_wall(settings, lamps, double_time);
    let start = bus.now;
    for &(pressed, held_ms) in contacts {
        let now = bus.now;
        bus.buttons[0].set_keys(pressed, now);
        bus.run_for(held_ms * MILLISECOND);
    }
    bus.run_for(SETTLED);
    let heard = || bus.heard.iter().filter_map(|heard| Some((heard.end, heard.frame?)));
    let event = |(end, (data, bits)): (u64, (u32, u8))| {
        let [_, _, instance_byte, info] = data.to_be_bytes();
        let at_ms = (end - start) / MILLISECOND;
        (bits == FORWARD_24 && data & INSTANCE_COMMAND == 0).then_some(Told { at_ms, instance_byte, info })
    };
    let told = heard().filter_map(event).collect();
    let sent = heard().filter(|(_, (_, bits))| *bits == FORWARD_16).map(|(_, (data, _))| format!("{data:04X}")).collect();
    Alone { lamps: bus.lamps().to_vec(), told, sent }
}
