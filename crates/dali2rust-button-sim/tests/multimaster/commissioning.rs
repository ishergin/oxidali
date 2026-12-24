use std::collections::BTreeSet;

use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::line::Meant;
use dali2rust_contracts::msg::{
    DeviceCommandScope, DeviceFirmwareAction, DeviceFirmwareStep, FirmwareBlockOutcome, FirmwareSessionAction,
};
use dali2rust_dali_runtime::runtime::executor::{
    begin_unaddressed_commissioning, commission_next_unaddressed, dev103, dev105, terminate_unaddressed_commissioning,
};
use dali2rust_domain::dali::ses::TransactionPriority;
use dali2rust_domain::dali::DaliApplicationController;

use crate::rig::*;

const OTHERS_DTR_WORK: [Meant; 4] = [(0xA3FF, 16), (0xC300, 16), (0xC108, 16), (0x2905, 16)];
const LIMIT_US: u64 = 60 * SECOND;
const ERRANDS: usize = 480;

fn others_work(rig: &mut Rig, foreign: usize, priorities: &[u8]) {
    for &priority in priorities.iter().cycle().take(ERRANDS) {
        rig.ask(foreign, priority, &OTHERS_DTR_WORK);
    }
}

#[test]
fn buttons_get_their_addresses_beside_a_master_that_never_stops() {
    let mut rig = Rig::default();
    for _ in 0..3 {
        rig.add_button(None, &[]);
    }
    let (master, foreign) = (rig.add_master(21), rig.bus.add_foreign(22));
    others_work(&mut rig, foreign, &[2, 3, 4, 5]);
    let addressed = rig.run(master, LIMIT_US, |c| {
        let mut addressed = Vec::new();
        let count = dev103::commission_control_devices(c, false, 0, &mut |short, random| {
            addressed.push((short, random));
        });
        (count, addressed)
    });
    assert_eq!(addressed.0, Ok(3), "{addressed:?}");
    let shorts: BTreeSet<_> = addressed.1.iter().map(|&(short, _)| short).collect();
    assert_eq!(shorts, BTreeSet::from([0, 1, 2]));
    assert!(rig.bus.foreigners[foreign].is_busy(), "the other master fell silent before the search ended");
}

#[test]
fn a_controller_that_silences_the_others_for_its_search_does_not_silence_itself() {
    let mut rig = Rig::default();
    rig.add_button(None, &[]);
    let master = rig.add_bus_unit(27, None);
    rig.bus.run_for(100 * MILLISECOND);
    let hold = rig.bus.masters[master].hold();
    let count = rig.run(master, LIMIT_US, |c| {
        c.with_wire_hold(hold, |c| dev103::commission_control_devices(c, false, 0, &mut |_, _| {}))
    });
    assert_eq!(count, Ok(1));
    rig.give(master, order(TransactionPriority::UserAction, &[(0x02FE, 16)]));
    rig.finish(SECOND);
    assert_eq!(rig.told()[0].fault, None);
}

#[test]
fn gear_gets_its_addresses_beside_a_master_that_never_stops() {
    let mut rig = Rig::default();
    rig.bus.add_unaddressed_lamps(3);
    let (master, foreign) = (rig.add_master(23), rig.bus.add_foreign(24));
    others_work(&mut rig, foreign, &[2, 3, 4, 5]);
    let found = rig.run(master, LIMIT_US, |c| {
        begin_unaddressed_commissioning(c)?;
        let mut used = Vec::new();
        while let Some(device) = commission_next_unaddressed(c, &used)? {
            used.push(device.short_address);
        }
        terminate_unaddressed_commissioning(c).map(|()| used)
    });
    assert_eq!(found.map(|used| used.len()), Ok(3));
    let shorts: BTreeSet<_> = rig.bus.lamps().iter().filter_map(|lamp| lamp.spec.short_address).collect();
    assert_eq!(shorts.len(), 3);
    assert!(rig.bus.foreigners[foreign].is_busy(), "the other master fell silent before the search ended");
}

fn device(action: DeviceFirmwareAction) -> DeviceFirmwareStep {
    DeviceFirmwareStep::Device { scope: DeviceCommandScope::Broadcast, action }
}

fn whole_block(c: &mut impl DaliApplicationController, number: u32, bytes: &[u8]) -> FirmwareBlockOutcome {
    let mut from = 0;
    loop {
        match dev105::transfer_block(c, number, bytes, from).expect("a block goes out") {
            FirmwareBlockOutcome::Paused { next_frame, .. } => from = next_frame,
            outcome => return outcome,
        }
    }
}

#[test]
fn a_firmware_transfer_arrives_whole_beside_a_master_of_its_priority_that_never_stops() {
    let mut rig = Rig::default();
    let button = rig.add_button(None, &[]);
    let (master, foreign) = (rig.add_master(25), rig.bus.add_foreign(26));
    others_work(&mut rig, foreign, &[5]);
    let blocks = Image::new([2, 0], 3, true).package();
    let outcomes = rig.run(master, LIMIT_US, move |c| {
        c.with_wire_class(Some(TransactionPriority::PeriodicQuery), |c| {
            dev105::run_step(c, device(DeviceFirmwareAction::StartTransfer)).expect("the transfer starts");
            c.pause(std::time::Duration::from_millis(500));
            let sent = (0..).zip(&blocks).map(|(number, block)| whole_block(c, number, block)).collect::<Vec<_>>();
            dev105::run_step(c, DeviceFirmwareStep::Session(FirmwareSessionAction::Finish)).expect("it finishes");
            dev105::run_step(c, device(DeviceFirmwareAction::Restart)).expect("it restarts");
            sent
        })
    });
    assert!(outcomes.iter().all(|&outcome| outcome == FirmwareBlockOutcome::Accepted), "{outcomes:?}");
    assert!(rig.bus.foreigners[foreign].is_busy(), "the other master fell silent before the transfer ended");
    rig.bus.run_for(5 * SECOND);
    assert_eq!(Image::version(rig.bus.buttons[button].image())[0], 2);
}
