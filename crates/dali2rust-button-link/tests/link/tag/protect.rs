use dali2rust_button_link::tag::{Password, Tag, TagResult};

use super::chip::{Chip, FIELD_ON};
use super::text::complete;
use super::SECOND;

const FACTORY: Password = [0; 8];
const SECRET: Password = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

fn protect(tag: &mut Tag<Chip, true>, password: Password) -> TagResult {
    assert!(tag.request_protection(password));
    complete(tag);
    tag.result()
}

fn is_guarded(chip: &Chip) -> bool {
    [(0, 0xA1), (5, 0x0F), (6, 5), (7, 0xFF), (9, 0xFF), (0x0D, 1), (0x0F, 1)]
        .iter()
        .all(|&(register, value): &(usize, u8)| chip.registers[register] == value)
}

#[test]
fn protection_needs_the_password() {
    let mut tag = Tag::new(Chip::new(0));
    let factory = tag.bus.registers;
    tag.bus.password = SECRET;
    assert_eq!(protect(&mut tag, FACTORY), TagResult::Locked);
    assert_eq!((tag.is_protected(), tag.bus.control, tag.bus.counts.static_writes), (false, 0, 0));
    assert_eq!(tag.bus.registers, factory);
    assert_eq!(protect(&mut tag, SECRET), TagResult::Ok);
    assert_eq!((tag.is_protected(), tag.bus.control, tag.bus.counts.static_writes), (true, 0, 5));
    assert!(is_guarded(&tag.bus));
    assert_eq!(protect(&mut tag, SECRET), TagResult::Ok);
    assert_eq!((tag.bus.counts.static_writes, tag.bus.counts.writes), (5, 0));
}

#[test]
fn a_foreign_layout_and_a_field_keep_the_registers() {
    for (register, value) in [(5, 0x10), (7, 0x40), (9, 0x7F)] {
        let mut tag = Tag::new(Chip::new(0));
        tag.bus.registers[register] = value;
        assert_eq!(protect(&mut tag, FACTORY), TagResult::Occupied);
        assert_eq!((tag.bus.counts.static_writes, tag.bus.control), (0, 0));
    }
    let mut tag = Tag::new(Chip::new(0));
    tag.bus.field = FIELD_ON;
    assert_eq!((protect(&mut tag, FACTORY), tag.bus.counts.static_writes), (TagResult::RfActive, 0));
}

#[test]
fn a_register_that_does_not_take_its_value_is_an_error() {
    let mut tag = Tag::new(Chip::new(0));
    tag.bus.faults.stuck_register = true;
    assert_eq!(protect(&mut tag, FACTORY), TagResult::IoError);
    assert_eq!((tag.bus.counts.static_writes, tag.bus.control), (1, 0));
}

fn interrupted_after(passes: u32, commit: bool) {
    let mut tag = Tag::new(Chip::new(0));
    tag.bus.byte_us = 200;
    tag.bus.faults.commit_on_cancel = commit;
    assert!(tag.request_protection(FACTORY));
    for _ in 0..passes {
        if tag.is_pending() {
            tag.bus.at = tag.service(tag.bus.at);
        }
    }
    if tag.is_pending() {
        tag.cancel_low_power(tag.bus.at);
        complete(&mut tag);
    }
    assert!(!tag.bus.powered && tag.bus.control == 0);
    tag.bus.at = tag.bus.at.wrapping_add(SECOND);
    assert_eq!(protect(&mut tag, FACTORY), TagResult::Ok, "after {passes} passes");
    assert!(is_guarded(&tag.bus));
}

#[test]
fn a_low_supply_at_any_step_of_the_protection_is_made_good() {
    for passes in 0..1_500 {
        interrupted_after(passes, false);
        interrupted_after(passes, true);
    }
}
