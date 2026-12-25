use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::controller::Answer;
use dali2rust_button_sim::image::Image;

const PAGES: usize = 3;
const PAGE_WORDS: usize = 32;
// IEC 62386-105 §11.3.3.1
const PROGRAMMING_LIMIT_US: u64 = 300_000;
const STEP_US: u64 = 500;
const START_US: u64 = 1_000_000;
const UNADDRESSED: u8 = 0x7F;
const QUERY_RESTART_ENABLED: u32 = 0xFFFB_0600;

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
    bus.start_transfer(UNADDRESSED);
    let blocks = Image::new([2, 0], PAGES, true).package();
    for (number, block) in blocks.iter().enumerate() {
        bus.send_block_data(number, block);
        if number > 0 {
            wait_for_page(&mut bus, number, block);
        }
    }
}

fn runs(bus: &Bus) -> u8 {
    Image::version(bus.buttons[0].image())[0]
}

fn holds_a_ready_image(bus: &mut Bus) -> bool {
    bus.query(QUERY_RESTART_ENABLED, 32) != Answer::None
}

#[test]
fn a_button_that_cannot_store_its_choice_runs_on_and_takes_the_next_restart() {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.run_for(START_US);
    bus.start_transfer(UNADDRESSED);
    for (number, block) in Image::new([2, 0], PAGES, true).package().iter().enumerate() {
        assert!(bus.send_block(number, block));
        bus.run_for(PROGRAMMING_LIMIT_US);
    }
    assert_eq!(bus.finish_transfer(), Answer::None);
    bus.buttons[0].chip_mut().stores_the_choice = false;
    bus.restart_firmware(UNADDRESSED);
    assert_eq!((runs(&bus), holds_a_ready_image(&mut bus)), (1, true));
    bus.buttons[0].chip_mut().stores_the_choice = true;
    bus.restart_firmware(UNADDRESSED);
    assert_eq!((runs(&bus), holds_a_ready_image(&mut bus)), (2, false));
}
