use dali2rust_button_core::banks::Identity;
use dali2rust_button_core::frame::{Received, Reply, FORWARD_32};
use dali2rust_button_core::time::{Micros, MILLISECOND};
use dali2rust_button_core::update::{Restart, Update, PAGE_BYTES};
use dali2rust_button_core::variables::MASK;
use dali2rust_domain::dali::db4b::IDENTITY_LEN;

use crate::firmware_image::Image;

const GAP: Micros = 10 * MILLISECOND;
const FRAME: Micros = 29 * MILLISECOND;

#[derive(Debug)]
pub struct FirmwareReceiver {
    update: Update,
    identity: Identity,
    slot: Vec<u8>,
    now: Micros,
}

fn identity_of(bytes: &[u8; IDENTITY_LEN]) -> Identity {
    let mut identity = Identity { gtin: [0; 6], firmware: [0; 2], serial: [0; 8], hardware: [0; 2] };
    let (gtin, rest) = bytes.split_at(identity.gtin.len());
    let (firmware, rest) = rest.split_at(identity.firmware.len());
    let (serial, hardware) = rest.split_at(identity.serial.len());
    identity.gtin.copy_from_slice(gtin);
    identity.firmware.copy_from_slice(firmware);
    identity.serial.copy_from_slice(serial);
    identity.hardware.copy_from_slice(hardware);
    identity
}

impl FirmwareReceiver {
    #[must_use]
    pub fn new(identity: &[u8; IDENTITY_LEN]) -> Self {
        Self { update: Update::IDLE, identity: identity_of(identity), slot: Vec::new(), now: 0 }
    }

    #[must_use]
    pub const fn firmware(&self) -> [u8; 2] {
        self.identity.firmware
    }

    pub fn interrupt(&mut self) {
        self.update.interrupt();
    }

    pub fn lose_power(&mut self) {
        self.update = Update::IDLE;
        self.slot.clear();
    }

    // IEC 62386-105 §11.3
    pub fn receive(&mut self, bytes: [u8; 4], short_address: Option<u8>) -> Option<u8> {
        let start = self.now.wrapping_add(GAP);
        self.now = start.wrapping_add(FRAME);
        let frame = Received { data: u32::from_be_bytes(bytes), bits: FORWARD_32, start, end: self.now };
        let reply = self.update.receive(&frame, short_address.unwrap_or(MASK), &self.identity);
        self.program();
        self.restart();
        match reply {
            Reply::Byte(value) => Some(value),
            Reply::None | Reply::Violation => None,
        }
    }

    fn program(&mut self) {
        if let Some(page) = self.update.page().copied() {
            let at = page.index as usize * PAGE_BYTES;
            self.slot.resize(self.slot.len().max(at + PAGE_BYTES), 0);
            self.slot[at..at + PAGE_BYTES].copy_from_slice(&page.data);
            self.update.page_done(page.index, true);
        }
        if let Some(pages) = self.update.pages_to_check() {
            self.slot.truncate(pages as usize * PAGE_BYTES);
            self.update.checked(Image::is_intact(&self.words()));
        }
    }

    fn restart(&mut self) {
        match self.update.restart() {
            Restart::None => return,
            Restart::SameImage => {}
            Restart::NewImage => self.identity.firmware = Image::version(&self.words()),
        }
        self.update = Update::IDLE;
        self.slot.clear();
    }

    fn words(&self) -> Vec<u32> {
        self.slot.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect()
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_button_record::PortMode;
    use dali2rust_domain::dali::dev105::{block_data_frame, block_data_frames, ForwardFrame32};
    use dali2rust_platform::dali::TransferOutcome;

    use crate::device_memory::ButtonSpec;
    use crate::input_device::{DeviceFleet, InputDeviceSpec, InstanceSpec};

    use super::*;

    const START_ALL: [u8; 4] = [0xFF, 0xFB, 0x00, 0x00];
    const RESTART_ALL: [u8; 4] = [0xFF, 0xFB, 0x01, 0x00];
    const FINISH: [u8; 4] = [0xBF, 0xFB, 0x03, 0x00];
    const RUNNING: [u8; 4] = [0xBF, 0xFB, 0x07, 0x00];
    const BLOCK_FAULT: [u8; 4] = [0xBF, 0xFB, 0x08, 0x00];
    const OLD: [u8; 2] = [1, 0];
    const NEW: [u8; 2] = [1, 7];
    const PAGES: usize = 2;
    const YES: TransferOutcome = TransferOutcome::Answer(0xFF);
    const SEVERAL_YES: TransferOutcome = TransferOutcome::CorruptedInWindow;

    fn identity(gtin: [u8; 6], serial: u8) -> [u8; IDENTITY_LEN] {
        let bytes = [&gtin[..], &OLD, &[serial; 8], &Image::HARDWARE].concat();
        bytes.try_into().expect("the identity of bank 0")
    }

    fn fleet(gtins: &[Option<[u8; 6]>]) -> DeviceFleet {
        let device = |(short, gtin): (u8, &Option<[u8; 6]>)| InputDeviceSpec {
            short_address: Some(short),
            random_address: u32::from(short),
            application_controller: false,
            manual_config: None,
            button: gtin.map(|gtin| ButtonSpec { identity: identity(gtin, short), port_mode: PortMode::FourKeys, generation: 1 }),
            instances: vec![InstanceSpec { instance_type: 1, feedback: None }],
        };
        DeviceFleet::new((0..).zip(gtins).map(device).collect())
    }

    fn twice(fleet: &mut DeviceFleet, bytes: [u8; 4]) -> TransferOutcome {
        assert_eq!(fleet.exchange32(bytes), TransferOutcome::NoAnswer);
        fleet.exchange32(bytes)
    }

    fn send(fleet: &mut DeviceFleet, block: u32, bytes: &[u8]) -> TransferOutcome {
        twice(fleet, ForwardFrame32::begin_block(block).as_bytes());
        for index in 0..block_data_frames(bytes) {
            let frame = block_data_frame(bytes, index).expect("a frame of the block");
            assert_eq!(fleet.exchange32(frame.as_bytes()), TransferOutcome::NoAnswer);
        }
        fleet.exchange32(BLOCK_FAULT)
    }

    fn install(fleet: &mut DeviceFleet, image: &Image) {
        twice(fleet, START_ALL);
        for (block, bytes) in (0..).zip(image.package()) {
            assert_eq!(send(fleet, block, &bytes), TransferOutcome::NoAnswer, "block {block}");
        }
        assert_eq!(twice(fleet, FINISH), TransferOutcome::NoAnswer);
        twice(fleet, RESTART_ALL);
    }

    fn version(fleet: &mut DeviceFleet, short: u8) -> Vec<TransferOutcome> {
        fleet.exchange24([0xC1, 0x31, 0x00], false);
        fleet.exchange24([0xC1, 0x30, 0x09], false);
        OLD.map(|_| fleet.exchange24([short << 1 | 1, 0xFE, 0x3C], true)).to_vec()
    }

    fn held(version: [u8; 2]) -> Vec<TransferOutcome> {
        version.map(TransferOutcome::Answer).to_vec()
    }

    #[test]
    fn one_transfer_updates_every_button_and_leaves_a_panel_silent() {
        let mut fleet = fleet(&[Some(Image::GTIN), Some(Image::GTIN), None]);
        assert_eq!(twice(&mut fleet, START_ALL), SEVERAL_YES);
        install(&mut fleet, &Image::new(NEW, PAGES, true));
        assert_eq!((version(&mut fleet, 0), version(&mut fleet, 1)), (held(NEW), held(NEW)));
        assert_eq!(fleet.exchange32(RUNNING), TransferOutcome::NoAnswer);
    }

    #[test]
    fn a_damaged_image_is_not_installed() {
        let mut fleet = fleet(&[Some(Image::GTIN)]);
        install(&mut fleet, &Image::new(NEW, PAGES, true).damaged());
        assert_eq!(version(&mut fleet, 0), held(OLD));
    }

    #[test]
    fn a_device_the_package_is_not_for_leaves_while_the_other_goes_on() {
        let mut fleet = fleet(&[Some(Image::GTIN), Some([0; 6])]);
        twice(&mut fleet, START_ALL);
        assert_eq!(fleet.exchange32(RUNNING), SEVERAL_YES);
        let information = &Image::new(NEW, PAGES, true).package()[0];
        assert_eq!(send(&mut fleet, 0, information), TransferOutcome::NoAnswer);
        assert_eq!(fleet.exchange32(RUNNING), YES);
    }

    #[test]
    fn a_button_taken_off_the_line_forgets_the_transfer() {
        let mut fleet = fleet(&[Some(Image::GTIN)]);
        twice(&mut fleet, START_ALL);
        assert_eq!(fleet.exchange32(RUNNING), YES);
        assert!(fleet.set_on_the_line(0, false) && fleet.set_on_the_line(0, true));
        assert_eq!(fleet.exchange32(RUNNING), TransferOutcome::NoAnswer);
    }

    #[test]
    fn a_frame_between_the_halves_splits_the_pair() {
        let mut fleet = fleet(&[Some(Image::GTIN)]);
        fleet.exchange32(START_ALL);
        fleet.hear_another_length();
        assert_eq!(fleet.exchange32(START_ALL), TransferOutcome::NoAnswer);
        assert_eq!(fleet.exchange32(START_ALL), YES);
    }
}
