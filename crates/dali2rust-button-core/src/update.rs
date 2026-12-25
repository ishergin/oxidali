use dali2rust_button_record::bank::crc16;

use crate::banks::Identity;
use crate::frame::{Received, Reply, SendTwice, FORWARD_32};
use crate::time::Micros;
use crate::variables::MASK;

pub const PAGE_BYTES: usize = 128;
pub const PAGES_MAX: u32 = 736;

const BITMAP_WORDS: usize = (PAGES_MAX / u32::BITS) as usize;
const OVERHEAD: usize = 17;
const BLOCK_BYTES: usize = PAGE_BYTES + OVERHEAD;
const DATA_AT: usize = 0x0F;
const INFO_BYTES: usize = 0x3D;

const DEVICE_KEY: [u8; 16] = *b"DB4B\x01\x01\0\0\0\0\0\0\0\0\0\0";

const STANDARD: u8 = 0xFB;
const SESSION: u8 = 0xBF;
const BEGIN_BLOCK: u8 = 0xCB;
const BLOCK_DATA: u8 = 0xBD;
const BROADCAST: u8 = 0xFF;
const BROADCAST_UNADDRESSED: u8 = 0xFD;
const CANCEL_SUPPORTED: u8 = 0b1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Restart {
    #[default]
    None,
    SameImage,
    NewImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub index: u32,
    pub data: [u8; PAGE_BYTES],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    None,
    Receiving,
    Storing,
    Checking,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Unknown,
    Wanted,
    Intact,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carrier {
    Bus,
    Phone,
}

#[derive(Debug, Clone, Copy)]
pub struct Update {
    carrier: Option<Carrier>,
    restart_enabled: bool,
    twice: SendTwice,
    session: [u8; 8],
    total: u32,
    block: u32,
    received: u16,
    buffer: [u8; BLOCK_BYTES],
    accepted: bool,
    pending: Option<Page>,
    programmed: [u32; BITMAP_WORDS],
    verdict: Verdict,
    restart: Restart,
}

impl Update {
    pub const IDLE: Self = Self {
        carrier: None,
        restart_enabled: false,
        twice: SendTwice::NEW,
        session: [0; 8],
        total: 0,
        block: 0,
        received: 0,
        buffer: [0; BLOCK_BYTES],
        accepted: false,
        pending: None,
        programmed: [0; BITMAP_WORDS],
        verdict: Verdict::Unknown,
        restart: Restart::None,
    };

    pub fn interrupt(&mut self) {
        self.twice.interrupt();
    }

    pub(crate) fn expire(&mut self, now: Micros) {
        self.twice.expire(now);
    }

    pub fn receive(&mut self, frame: &Received, own_address: u8, identity: &Identity) -> Reply {
        self.expire(frame.end);
        let twice = self.twice.completes(frame);
        if frame.bits != FORWARD_32 {
            return Reply::None;
        }
        let running = self.carrier == Some(Carrier::Bus);
        let [address, one, two, three] = frame.data.to_be_bytes();
        match address {
            BEGIN_BLOCK if running && twice => self.begin_block(u32::from_be_bytes([0, one, two, three])),
            BLOCK_DATA if running => self.block_data(&[one, two, three], identity),
            SESSION if running && one == STANDARD && three == 0 => return self.session_command(two, twice),
            _ if running || one != STANDARD || three != 0 => {}
            _ if is_addressed(address, own_address) => return self.device_command(two, twice),
            _ => {}
        }
        Reply::None
    }

    fn device_command(&mut self, opcode: u8, twice: bool) -> Reply {
        match opcode {
            0x00 if twice => {
                *self = Self { carrier: Some(Carrier::Bus), restart_enabled: self.restart_enabled, ..Self::IDLE };
                Reply::yes_if(true)
            }
            0x01 if twice && self.restart_enabled => {
                self.restart_enabled = false;
                let new = matches!(self.verdict, Verdict::Wanted | Verdict::Intact);
                self.restart = if new { Restart::NewImage } else { Restart::SameImage };
                Reply::None
            }
            0x02 if twice => {
                self.restart_enabled = true;
                Reply::None
            }
            0x05 => Reply::Byte(CANCEL_SUPPORTED),
            0x06 => Reply::yes_if(self.restart_enabled),
            _ => Reply::None,
        }
    }

    fn session_command(&mut self, opcode: u8, twice: bool) -> Reply {
        match opcode {
            0x03 if twice => self.finish(),
            0x04 if twice => {
                *self = Self { restart: Restart::SameImage, ..Self::IDLE };
                Reply::None
            }
            0x07 => Reply::yes_if(true),
            0x08 => Reply::yes_if(!self.accepted),
            _ => Reply::None,
        }
    }

    // IEC 62386-105 §11.3.2.2
    fn finish(&mut self) -> Reply {
        let complete = self.total > 0 && (0..self.total).all(|page| self.is_programmed(page) || self.waits(page));
        if complete {
            self.carrier = None;
            self.restart_enabled = true;
            self.verdict = Verdict::Wanted;
        }
        Reply::yes_if(!complete)
    }

    pub fn offer_block(&mut self, number: u32, bytes: &[u8], identity: &Identity) -> bool {
        let expected = match self.carrier {
            None => number == 0,
            Some(carrier) => carrier == Carrier::Phone,
        };
        if !expected {
            return false;
        }
        self.begin_block(number);
        if bytes.len() == self.block_size() {
            self.buffer[..bytes.len()].copy_from_slice(bytes);
            self.block_complete(identity);
        }
        if self.accepted {
            self.carrier = Some(Carrier::Phone);
        }
        self.accepted
    }

    pub fn install(&mut self) -> bool {
        let complete = self.carrier == Some(Carrier::Phone) && self.finish() == Reply::None;
        if complete {
            self.restart_enabled = false;
            self.restart = Restart::NewImage;
        }
        complete
    }

    fn begin_block(&mut self, number: u32) {
        self.block = number;
        self.received = 0;
        self.accepted = false;
    }

    fn block_data(&mut self, bytes: &[u8; 3], identity: &Identity) {
        if self.received == 0 {
            self.accepted = false;
        }
        for &byte in bytes {
            let at = usize::from(self.received);
            if at >= self.block_size() {
                return;
            }
            self.buffer[at] = byte;
            self.received += 1;
            if at + 1 == self.block_size() {
                return self.block_complete(identity);
            }
        }
    }

    const fn block_size(&self) -> usize {
        if self.block == 0 { INFO_BYTES } else { BLOCK_BYTES }
    }

    fn block_complete(&mut self, identity: &Identity) {
        let bytes = &self.buffer[..self.block_size()];
        let (body, crc) = bytes.split_at(bytes.len() - 2);
        let intact = crc16(body).to_be_bytes() == *crc;
        if self.block == 0 {
            self.information(intact, identity);
        } else if intact {
            self.data_block();
        }
    }

    // IEC 62386-105 §9.6.2.1
    fn information(&mut self, intact: bool, identity: &Identity) {
        let info = self.buffer;
        let total = u32::from_be_bytes([0, info[2], info[3], info[4]]);
        if !(intact && fits(&info, total, identity)) {
            self.carrier = self.carrier.filter(|&carrier| carrier == Carrier::Phone);
            return;
        }
        self.begin_block(1);
        self.accepted = true;
        self.verdict = Verdict::Unknown;
        if self.session != info[0x23..0x2B] || self.total != total {
            self.session.copy_from_slice(&info[0x23..0x2B]);
            self.total = total;
            self.programmed = [0; BITMAP_WORDS];
            self.pending = None;
        }
    }

    // IEC 62386-105 §9.6.2.2
    fn data_block(&mut self) {
        let block = &self.buffer;
        let number = u32::from_be_bytes([0, block[0x0A], block[0x0B], block[0x0C]]);
        let data = &block[DATA_AT..DATA_AT + PAGE_BYTES];
        let ours = usize::from(u16::from_be_bytes([block[0], block[1]])) == PAGE_BYTES
            && block[0x02..0x0A] == self.session
            && number == self.block
            && number <= self.total
            && crc16(data).to_be_bytes() == block[0x0D..0x0F];
        if !ours {
            return;
        }
        let index = number - 1;
        if self.is_programmed(index) || self.waits(index) {
            self.accepted = true;
        } else if self.pending.is_none() {
            let mut page = Page { index, data: [0; PAGE_BYTES] };
            page.data.copy_from_slice(data);
            self.pending = Some(page);
            self.accepted = true;
        }
    }

    fn waits(&self, page: u32) -> bool {
        self.pending.is_some_and(|pending| pending.index == page)
    }

    #[must_use]
    pub const fn progress(&self) -> Progress {
        match (self.carrier.is_some(), self.pending.is_some(), self.verdict) {
            (true, false, _) => Progress::Receiving,
            (true, true, _) => Progress::Storing,
            (false, _, Verdict::Wanted) => Progress::Checking,
            (false, _, Verdict::Intact) if matches!(self.restart, Restart::NewImage) => Progress::Ready,
            _ => Progress::None,
        }
    }

    pub fn not_started(&mut self) {
        (self.restart, self.restart_enabled) = (Restart::None, true);
    }

    fn is_programmed(&self, page: u32) -> bool {
        let word = self.programmed.get((page / u32::BITS) as usize);
        word.is_some_and(|word| word >> (page % u32::BITS) & 1 != 0)
    }

    #[must_use]
    pub const fn page(&self) -> Option<&Page> {
        self.pending.as_ref()
    }

    pub fn page_done(&mut self, index: u32, written: bool) {
        if !self.waits(index) {
            return;
        }
        self.pending = None;
        if written {
            if let Some(word) = self.programmed.get_mut((index / u32::BITS) as usize) {
                *word |= 1 << (index % u32::BITS);
            }
        } else {
            self.checked(false);
        }
    }

    #[must_use]
    pub fn pages_to_check(&self) -> Option<u32> {
        (self.verdict == Verdict::Wanted && self.pending.is_none()).then_some(self.total)
    }

    pub fn checked(&mut self, intact: bool) {
        if self.verdict == Verdict::Wanted {
            self.verdict = if intact { Verdict::Intact } else { Verdict::Refused };
        }
        if self.verdict == Verdict::Refused {
            self.programmed = [0; BITMAP_WORDS];
        }
    }

    #[must_use]
    pub fn restart(&self) -> Restart {
        match (self.restart, self.verdict) {
            (Restart::NewImage, Verdict::Wanted) => Restart::None,
            (Restart::NewImage, Verdict::Refused | Verdict::Unknown) => Restart::SameImage,
            (restart, _) => restart,
        }
    }
}

fn fits(info: &[u8; BLOCK_BYTES], total: u32, identity: &Identity) -> bool {
    let within = |value: &[u8], from: usize| {
        let size = value.len();
        info[from..from + size] <= *value && *value <= info[from + size..from + 2 * size]
    };
    info[..2] == [INFO_BYTES as u8, 0]
        && info[0x05..0x0B] == identity.gtin
        && within(&identity.hardware, 0x0B)
        && within(&identity.firmware, 0x0F)
        && within(&identity.serial, 0x13)
        && info[0x2B..0x3B] == DEVICE_KEY
        && (1..=PAGES_MAX).contains(&total)
}

const fn is_addressed(address: u8, own: u8) -> bool {
    match address {
        BROADCAST => true,
        BROADCAST_UNADDRESSED => own == MASK,
        _ => address & 0x81 == 1 && address >> 1 == own,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Identity =
        Identity { gtin: [1, 2, 3, 4, 5, 6], firmware: [1, 0], serial: [9; 8], hardware: [1, 0] };
    const START: u32 = 0x0BFB_0000;
    const RESTART: u32 = 0x0BFB_0100;
    const FINISH: u32 = 0xBFFB_0300;
    const CANCEL: u32 = 0xBFFB_0400;
    const RUNNING: u32 = 0xBFFB_0700;
    const FAULT: u32 = 0xBFFB_0800;
    const YES: Reply = Reply::Byte(0xFF);
    const KEY: [u8; 8] = *b"sessionk";

    struct Bench {
        update: Update,
        now: u32,
    }

    impl Bench {
        fn new() -> Self {
            Self { update: Update::IDLE, now: 0 }
        }

        fn send(&mut self, data: u32) -> Reply {
            let frame = Received { data, bits: FORWARD_32, start: self.now, end: self.now + 27_500 };
            self.now += 41_000;
            self.update.receive(&frame, 5, &IDENTITY)
        }

        fn twice(&mut self, data: u32) -> Reply {
            assert_eq!(self.send(data), Reply::None);
            self.send(data)
        }

        fn block(&mut self, number: u32, bytes: &[u8]) -> Reply {
            self.twice(0xCB00_0000 | number);
            for chunk in bytes.chunks(3) {
                let at = |index: usize| chunk.get(index).copied().unwrap_or(0);
                self.send(u32::from_be_bytes([BLOCK_DATA, at(0), at(1), at(2)]));
            }
            self.send(FAULT)
        }

        fn started(total: u16) -> Self {
            let mut bench = Self::new();
            assert_eq!(bench.twice(START), YES);
            assert_eq!(bench.block(0, &information(total, |_| {})), Reply::None);
            bench
        }

        fn write(&mut self) -> u32 {
            let index = self.update.page().expect("a page waits").index;
            self.update.page_done(index, true);
            index
        }
    }

    fn sealed(mut bytes: Vec<u8>) -> Vec<u8> {
        let crc = crc16(&bytes);
        bytes.extend(crc.to_be_bytes());
        bytes
    }

    fn information(total: u16, change: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
        let [high, low] = total.to_be_bytes();
        let mut bytes = vec![0x3D, 0, 0, high, low];
        bytes.extend(IDENTITY.gtin);
        bytes.extend([0, 0, 2, 0, 0, 0, 9, 9]);
        bytes.extend([0; 8]);
        bytes.extend([0xFF; 8]);
        bytes.extend(KEY);
        bytes.extend(DEVICE_KEY);
        change(&mut bytes);
        sealed(bytes)
    }

    fn data(number: u16, fill: u8, key: [u8; 8]) -> Vec<u8> {
        let content = [fill; PAGE_BYTES];
        let mut bytes = vec![0, PAGE_BYTES as u8];
        bytes.extend(key);
        bytes.push(0);
        bytes.extend(number.to_be_bytes());
        bytes.extend(crc16(&content).to_be_bytes());
        bytes.extend(content);
        sealed(bytes)
    }

    #[test]
    fn a_whole_transfer_ends_in_a_restart_into_the_checked_image() {
        let mut bench = Bench::started(2);
        assert_eq!(bench.block(1, &data(1, 0xAA, KEY)), Reply::None);
        assert_eq!(bench.write(), 0);
        assert_eq!(bench.twice(FINISH), YES, "a block is missing");
        assert_eq!(bench.block(2, &data(2, 0xBB, KEY)), Reply::None);
        bench.write();
        assert_eq!(bench.twice(FINISH), Reply::None);
        assert_eq!(bench.send(RUNNING), Reply::None);
        bench.twice(RESTART);
        assert_eq!(bench.update.restart(), Restart::None, "not before the image is checked");
        assert_eq!(bench.update.pages_to_check(), Some(2));
        bench.update.checked(true);
        assert_eq!(bench.update.restart(), Restart::NewImage);
    }

    #[test]
    fn the_last_block_counts_as_received_while_its_page_is_written() {
        for (written, expected) in [(true, Restart::NewImage), (false, Restart::SameImage)] {
            let mut bench = Bench::started(1);
            bench.block(1, &data(1, 1, KEY));
            assert_eq!(bench.twice(FINISH), Reply::None);
            assert_eq!(bench.update.pages_to_check(), None, "the page is not in the flash yet");
            bench.twice(RESTART);
            assert_eq!(bench.update.restart(), Restart::None);
            bench.update.page_done(0, written);
            assert_eq!(bench.update.pages_to_check(), written.then_some(1));
            bench.update.checked(true);
            assert_eq!(bench.update.restart(), expected);
        }
    }

    #[test]
    fn a_refused_image_restarts_the_running_one() {
        let mut bench = Bench::started(1);
        bench.block(1, &data(1, 1, KEY));
        bench.write();
        bench.twice(FINISH);
        bench.update.checked(false);
        bench.twice(RESTART);
        assert_eq!(bench.update.restart(), Restart::SameImage);
    }

    #[test]
    fn a_damaged_or_foreign_block_is_a_fault_and_is_not_programmed() {
        let mut bench = Bench::started(2);
        let mut damaged = data(1, 1, KEY);
        damaged[40] ^= 1;
        assert_eq!(bench.block(1, &damaged), YES);
        assert_eq!(bench.block(1, &data(1, 1, *b"stranger")), YES);
        assert_eq!(bench.block(2, &data(1, 1, KEY)), YES, "announced and carried numbers differ");
        assert_eq!(bench.block(3, &data(3, 1, KEY)), YES, "beyond the announced total");
        assert!(bench.update.page().is_none());
        assert_eq!(bench.block(1, &data(1, 1, KEY)), Reply::None);
    }

    #[test]
    fn information_for_another_product_ends_the_process() {
        let changes: [fn(&mut Vec<u8>); 7] = [
            |b| b[1] = 1,
            |b| b[0x05] = 0,
            |b| b[0x0B] = 1 + IDENTITY.hardware[0],
            |b| b[0x11] = 0,
            |b| b[0x1B..0x23].fill(8),
            |b| b[0x2B] = b'X',
            |b| b[0x02] = 1,
        ];
        for (at, change) in changes.iter().enumerate() {
            let mut bench = Bench::new();
            bench.twice(START);
            bench.block(0, &information(2, change));
            assert_eq!(bench.send(RUNNING), Reply::None, "change {at}");
        }
    }

    #[test]
    fn a_repeated_block_is_acknowledged_without_a_second_write() {
        let mut bench = Bench::started(2);
        bench.block(1, &data(1, 1, KEY));
        bench.write();
        assert_eq!(bench.block(1, &data(1, 1, KEY)), Reply::None);
        assert!(bench.update.page().is_none());
        assert_eq!(bench.block(0, &information(2, |_| {})), Reply::None);
        assert!(bench.update.is_programmed(0), "the same session keeps what it has written");
    }

    #[test]
    fn a_block_that_finds_the_previous_one_unwritten_is_a_fault() {
        let mut bench = Bench::started(2);
        assert_eq!(bench.block(1, &data(1, 1, KEY)), Reply::None);
        assert_eq!(bench.block(2, &data(2, 2, KEY)), YES);
        bench.write();
        assert_eq!(bench.block(2, &data(2, 2, KEY)), Reply::None);
    }

    #[test]
    fn a_page_that_failed_to_program_is_missing_at_the_end() {
        let mut bench = Bench::started(1);
        bench.block(1, &data(1, 1, KEY));
        bench.update.page_done(0, false);
        assert_eq!(bench.twice(FINISH), YES);
    }

    #[test]
    fn cancelling_restarts_the_running_image() {
        let mut bench = Bench::started(2);
        bench.twice(CANCEL);
        assert_eq!(bench.send(RUNNING), Reply::None);
        assert_eq!(bench.update.restart(), Restart::SameImage);
    }

    #[test]
    fn blocks_offered_over_nfc_take_the_same_path() {
        let mut update = Update::IDLE;
        assert!(!update.offer_block(1, &data(1, 1, KEY), &IDENTITY), "nothing before the information block");
        assert!(update.offer_block(0, &information(1, |_| {}), &IDENTITY));
        assert!(!update.offer_block(1, &data(1, 1, KEY)[..80], &IDENTITY));
        assert!(update.offer_block(1, &data(1, 1, KEY), &IDENTITY));
        assert!(update.install());
        assert_eq!(update.restart(), Restart::None, "the page is not written yet");
        update.page_done(0, true);
        update.checked(true);
        assert_eq!(update.restart(), Restart::NewImage);
    }

    fn verified() -> Bench {
        let mut bench = Bench::started(1);
        bench.block(1, &data(1, 1, KEY));
        bench.write();
        bench.twice(FINISH);
        bench.update.checked(true);
        bench
    }

    #[test]
    fn a_verdict_ends_with_the_next_information_block() {
        for key in [KEY, *b"another1"] {
            let mut bench = verified();
            assert!(bench.update.offer_block(0, &information(1, |bytes| bytes[0x23..0x2B].copy_from_slice(&key)), &IDENTITY));
            bench.update.offer_block(1, &data(1, 0xEE, key), &IDENTITY);
            assert!(!bench.update.offer_block(0, &information(1, |bytes| bytes[0x05] = 0), &IDENTITY));
            bench.twice(RESTART);
            assert_ne!(bench.update.restart(), Restart::NewImage);
        }
        let mut bench = verified();
        bench.twice(RESTART);
        assert_eq!(bench.update.restart(), Restart::NewImage);
        bench.update.offer_block(0, &information(1, |bytes| bytes[0x23] = 0), &IDENTITY);
        assert_eq!(bench.update.restart(), Restart::SameImage);
    }

    #[test]
    fn a_phone_cannot_disturb_a_transfer_over_the_bus() {
        let mut bench = Bench::started(2);
        bench.twice(0xCB00_0001);
        let block = data(1, 1, KEY);
        for (at, chunk) in block.chunks(3).enumerate() {
            if at == 20 {
                assert!(!bench.update.offer_block(0, &information(2, |_| {}), &IDENTITY));
                assert!(!bench.update.offer_block(1, &block, &IDENTITY));
                assert!(!bench.update.install());
            }
            let at = |index: usize| chunk.get(index).copied().unwrap_or(0);
            bench.send(u32::from_be_bytes([BLOCK_DATA, at(0), at(1), at(2)]));
        }
        assert_eq!(bench.send(FAULT), Reply::None);
        assert_eq!(bench.write(), 0);
        assert_eq!(bench.send(RUNNING), YES);
    }

    #[test]
    fn a_refused_information_block_from_a_phone_changes_nothing() {
        let mut update = Update::IDLE;
        assert!(update.offer_block(0, &information(1, |_| {}), &IDENTITY));
        assert!(!update.offer_block(0, &information(1, |bytes| bytes[0x05] = 0), &IDENTITY));
        assert!(update.offer_block(1, &data(1, 1, KEY), &IDENTITY));
        assert!(update.install());
    }

    // IEC 62386-105 §9.6.2.1
    #[test]
    fn block_1_may_follow_the_information_block_at_once() {
        let mut bench = Bench::started(1);
        for (at, chunk) in data(1, 1, KEY).chunks(3).enumerate() {
            let byte = |index: usize| chunk.get(index).copied().unwrap_or(0);
            assert_eq!(bench.send(u32::from_be_bytes([BLOCK_DATA, byte(0), byte(1), byte(2)])), Reply::None);
            if at == 0 {
                assert_eq!(bench.send(FAULT), YES, "the block is not whole");
            }
        }
        assert_eq!(bench.send(FAULT), Reply::None);
        assert_eq!(bench.write(), 0);
    }

    #[test]
    fn blocks_are_counted_past_a_byte() {
        let mut bench = Bench::started(PAGES_MAX as u16);
        assert_eq!(bench.block(300, &data(300, 1, KEY)), Reply::None);
        assert_eq!(bench.write(), 299);
        assert_eq!(bench.block(735, &data(735, 1, KEY)), Reply::None);
        assert_eq!(bench.write(), 734);
    }

    #[test]
    fn a_transfer_starts_by_every_address_that_reaches_the_device() {
        let start = |address: u32, own: u8, interrupted: bool| {
            let mut update = Update::IDLE;
            let mut send = |at: u32| {
                let frame = Received { data: address << 24 | 0xFB_0000, bits: FORWARD_32, start: at, end: at + 27_500 };
                if interrupted {
                    update.interrupt();
                }
                update.receive(&frame, own, &IDENTITY)
            };
            send(0);
            send(41_000) == YES
        };
        for (address, own, expected) in [(0xFF, 5, true), (0xFD, 0xFF, true), (0xFD, 5, false), (0x0B, 5, true),
            (0x0A, 5, false), (0xFC, 0xFF, false), (0x7F, 63, true)] {
            assert_eq!(start(address, own, false), expected, "{address:02x} for {own}");
        }
        assert!(!start(0xFF, 5, true));
    }

    #[test]
    fn another_session_or_size_starts_from_nothing() {
        for (total, key) in [(2, *b"another1"), (3, KEY)] {
            let mut bench = Bench::started(2);
            bench.block(1, &data(1, 1, KEY));
            bench.write();
            bench.block(0, &information(total, |bytes| bytes[0x23..0x2B].copy_from_slice(&key)));
            assert_eq!(bench.block(1, &data(1, 2, key)), Reply::None);
            assert_eq!(bench.write(), 0);
        }
    }

    #[test]
    fn a_restart_is_enabled_for_one_restart() {
        let mut bench = Bench::new();
        bench.twice(0x0BFB_0200);
        bench.twice(RESTART);
        assert_eq!(bench.send(0x0BFB_0600), Reply::None);
        let mut update = Update::IDLE;
        assert!(update.offer_block(0, &information(1, |_| {}), &IDENTITY));
        assert!(update.offer_block(1, &data(1, 1, KEY), &IDENTITY));
        assert!(update.install());
        assert!(!update.restart_enabled);
    }

    #[test]
    fn an_image_whose_start_was_not_stored_waits_for_another_restart() {
        let mut bench = verified();
        bench.twice(RESTART);
        assert_eq!((bench.update.restart(), bench.update.progress()), (Restart::NewImage, Progress::Ready));
        bench.update.not_started();
        assert_eq!((bench.update.restart(), bench.update.progress()), (Restart::None, Progress::None));
        assert_eq!(bench.send(0x0BFB_0600), YES);
        bench.twice(RESTART);
        assert_eq!(bench.update.restart(), Restart::NewImage);
    }

    #[test]
    fn a_refused_image_has_to_be_sent_again() {
        let mut bench = Bench::started(1);
        bench.block(1, &data(1, 1, KEY));
        bench.write();
        bench.twice(FINISH);
        bench.update.checked(false);
        assert!(bench.update.offer_block(0, &information(1, |_| {}), &IDENTITY));
        assert!(!bench.update.install(), "its first page is gone");
    }

    #[test]
    fn a_restart_needs_to_be_enabled_and_commands_wait_for_their_mode() {
        let mut bench = Bench::new();
        bench.twice(RESTART);
        assert_eq!(bench.update.restart(), Restart::None);
        assert_eq!(bench.send(FAULT), Reply::None);
        assert_eq!(bench.send(0x0BFB_0500), Reply::Byte(1));
        assert_eq!(bench.send(0x0BFB_0600), Reply::None);
        bench.twice(0x0BFB_0200);
        assert_eq!(bench.send(0x0BFB_0600), YES);
        assert_eq!(bench.send(0x0DFB_0600), Reply::None, "another address");
        assert_eq!(bench.send(0xFDFB_0600), Reply::None, "an addressed unit");
        bench.twice(0xFFFB_0100);
        assert_eq!(bench.update.restart(), Restart::SameImage);
        let mut bench = Bench::started(1);
        assert_eq!(bench.send(0x0BFB_0500), Reply::None);
    }
}
