use dali2rust_gear_model::firmware_image::Image;
use dali2rust_test_support::NorFlash;

use super::*;

const NEW: Version = [1, 7];
const PAGES: usize = 4;
const INFORMATION: usize = 0;
const FIRST_PAGE: usize = 1;
const HEADER_BLOCK: usize = 2;
const LAST_PAGE: usize = PAGES;

fn blocks() -> Vec<Vec<u8>> {
    Image::new(NEW, PAGES, true).package()
}

fn judged(blocks: &[Vec<u8>]) -> Result<PackageInfo, PackageFault> {
    inspect(&blocks.concat(), &NorFlash::default())
}

fn resealed(mut block: Vec<u8>, spoil: impl Fn(&mut [u8])) -> Vec<u8> {
    let body = block.len() - CRC_BYTES;
    spoil(&mut block[..body]);
    if body > PAGE_BYTES {
        let data = crc16(&block[BLOCK_DATA]);
        block[BLOCK_DATA_CRC].copy_from_slice(&data.to_be_bytes());
    }
    let crc = crc16(&block[..body]);
    block[body..].copy_from_slice(&crc.to_be_bytes());
    block
}

fn fault_of(block: usize, spoil: impl Fn(&mut [u8])) -> Option<PackageFault> {
    let mut package = blocks();
    package[block] = resealed(package[block].clone(), spoil);
    judged(&package).err()
}

#[test]
fn a_whole_package_says_what_it_brings_and_to_whom() {
    let info = judged(&blocks()).expect("a good package");
    assert_eq!((info.version, info.gtin, info.pages), (NEW, Image::GTIN, PAGES as u32));
    assert_eq!(info.hardware, Span { first: [4, 0], last: Image::HARDWARE });
    assert_eq!(info.image_bytes(), (PAGES * PAGE_BYTES) as u32);
}

#[test]
fn a_package_that_lost_or_gained_a_block_is_refused() {
    let mut package = blocks();
    package.pop();
    assert_eq!(judged(&package), Err(PackageFault::Length));
    let mut package = blocks();
    package.push(package[LAST_PAGE].clone());
    assert_eq!(judged(&package), Err(PackageFault::Length));
    assert_eq!(judged(&[]), Err(PackageFault::Information));
}

#[test]
fn a_damaged_byte_of_any_block_is_refused() {
    for block in INFORMATION..=LAST_PAGE {
        for at in [0, blocks()[block].len() - 1] {
            let mut package = blocks();
            package[block][at] ^= 1;
            assert!(judged(&package).is_err(), "block {block}, byte {at}");
        }
    }
}

#[test]
fn a_block_of_another_session_place_or_size_is_refused() {
    let spoiled = [BLOCK_SESSION.start, BLOCK_NUMBER.end - 1, BLOCK_SIZE.end - 1];
    for at in spoiled {
        assert_eq!(fault_of(FIRST_PAGE, |block| block[at] ^= 1), Some(PackageFault::Block), "byte {at}");
    }
    let mut package = blocks();
    package[LAST_PAGE][BLOCK_DATA_CRC.start] ^= 1;
    let body = package[LAST_PAGE].len() - CRC_BYTES;
    let crc = crc16(&package[LAST_PAGE][..body]).to_be_bytes();
    package[LAST_PAGE][body..].copy_from_slice(&crc);
    assert_eq!(judged(&package), Err(PackageFault::Block));
}

#[test]
fn a_package_of_another_product_is_refused() {
    assert_eq!(fault_of(INFORMATION, |block| block[DEVICE_KEY.start] ^= 1), Some(PackageFault::Product));
}

#[test]
fn an_image_whose_header_or_checksum_is_wrong_is_refused() {
    let header = BLOCK_DATA.start + HEADER_IN_PAGE;
    let faults = [
        (header, PackageFault::ImageHeader),
        (header + HEADER_LENGTH.start, PackageFault::ImageHeader),
        (header + HEADER_VERSION.start, PackageFault::ImageChecksum),
        (header + HEADER_CRC.start, PackageFault::ImageChecksum),
    ];
    for (at, fault) in faults {
        assert_eq!(fault_of(HEADER_BLOCK, |block| block[at] ^= 1), Some(fault), "byte {at}");
    }
    assert_eq!(fault_of(LAST_PAGE, |block| block[BLOCK_DATA.start] ^= 1), Some(PackageFault::ImageChecksum));
}

#[test]
fn a_package_for_hardware_its_image_does_not_run_on_is_refused() {
    let other_hardware = |block: &mut [u8]| block[HARDWARE_AT..HARDWARE_AT + 4].copy_from_slice(&[5, 0, 5, 9]);
    assert_eq!(fault_of(INFORMATION, other_hardware), Some(PackageFault::Hardware));
}

#[test]
fn an_image_for_a_programmer_is_refused() {
    let service = Image::new(NEW, PAGES, true).for_service().package();
    assert_eq!(judged(&service), Err(PackageFault::ServiceImage));
}

#[test]
fn a_button_the_package_is_not_for_is_told_apart_by_its_cause() {
    let mut info = judged(&blocks()).expect("a good package");
    info.serial = Span { first: [1; 8], last: [8; 8] };
    let button = ButtonIdentity { gtin: Some(Image::GTIN), firmware: Some([1, 0]), serial: [5; 8], hardware: Some([4, 1]) };
    assert_eq!(info.suits(&button), Ok(()));
    let misfits = [
        (ButtonIdentity { gtin: Some([9; 6]), ..button }, Misfit::Product),
        (ButtonIdentity { hardware: Some([4, 2]), ..button }, Misfit::Hardware),
        (ButtonIdentity { hardware: Some([3, 9]), ..button }, Misfit::Hardware),
        (ButtonIdentity { firmware: Some([1, 8]), ..button }, Misfit::Firmware),
        (ButtonIdentity { serial: [0; 8], ..button }, Misfit::Serial),
        (ButtonIdentity { serial: [9; 8], ..button }, Misfit::Serial),
        (ButtonIdentity { firmware: Some(NEW), ..button }, Misfit::UpToDate),
        (ButtonIdentity { gtin: None, ..button }, Misfit::Unknown),
    ];
    for (button, misfit) in misfits {
        assert_eq!(info.suits(&button), Err(misfit), "{button:?}");
    }
}

#[test]
fn the_blocks_of_the_largest_package_fill_it_without_a_gap() {
    let last = block_range(PAGES_MAX as u32).expect("the last page");
    assert_eq!(last.end, PACKAGE_BYTES_MAX);
    assert_eq!(block_range(PAGES_MAX as u32 + 1), None);
    for block in 0..PAGES_MAX as u32 {
        let (this, next) = (block_range(block).expect("a block"), block_range(block + 1).expect("the next one"));
        assert_eq!(this.end, next.start, "block {block}");
    }
}
