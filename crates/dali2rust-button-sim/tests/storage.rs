use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::image::{Image, FACTORY_KEY};

const PAGES: usize = 3;
const PAGE_WORDS: usize = 32;
// IEC 62386-105 §11.3.3.1
const PROGRAMMING_LIMIT_US: u64 = 300_000;
const STEP_US: u64 = 500;
const START_US: u64 = 1_000_000;

fn page_of(block: &[u8]) -> Vec<u32> {
    let data = &block[block.len() - 2 - PAGE_WORDS * 4..block.len() - 2];
    data.chunks_exact(4).map(|word| word.iter().rev().fold(0, |sum, byte| sum << 8 | u32::from(*byte))).collect()
}

fn wait_for_page(bus: &mut Bus, number: usize, block: &[u8]) {
    let page = page_of(block);
    let received = bus.now;
    while bus.buttons[0].chip().slots[1][(number - 1) * PAGE_WORDS..][..PAGE_WORDS] != page {
        assert!(bus.now < received + PROGRAMMING_LIMIT_US, "block {number} is not stored");
        bus.run_for(STEP_US);
    }
}

#[test]
fn a_block_is_stored_within_the_limit() {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.run_for(START_US);
    bus.start_transfer(0x7F);
    let blocks = Image::new([2, 0], PAGES, true).package(FACTORY_KEY);
    for (number, block) in blocks.iter().enumerate() {
        bus.send_block_data(number, block);
        if number > 0 {
            wait_for_page(&mut bus, number, block);
        }
    }
}
