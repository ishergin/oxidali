use std::path::PathBuf;
use std::process::Command;

use dali2rust_button_core::banks::Identity;
use dali2rust_button_core::core::{Core, Stored};
use dali2rust_button_core::update::{Restart, PAGES_MAX};
use dali2rust_button_link::image::{
    check, is_intact, Checksum, ImageFault, ImageHeader, Purpose, SoftwareCrc, CRC_WORD, HEADER_OFFSET, HEADER_WORDS,
    IMAGE_ADDRESS, MAGIC, PAGE_WORDS, SLOT_WORDS, VECTOR_WORDS,
};

const HARDWARE: [u8; 2] = [4, 1];
const LENGTH_WORD: usize = VECTOR_WORDS + 1;
const PAGES: u32 = 3;
const PAGE_BYTES: u32 = PAGE_WORDS as u32 * 4;
const IMAGE_BYTES: u32 = PAGES * PAGE_BYTES;
const IMAGE_WORDS: usize = IMAGE_BYTES as usize / 4;
const STACK_TOP: u32 = 0x2000_5000;
const CODE_OFFSET: u32 = HEADER_OFFSET + HEADER_WORDS as u32 * 4;
const SEPARATOR: &str = "--------------------";

fn seal(image: &mut [u32]) {
    let words = image[LENGTH_WORD] as usize / 4;
    image[CRC_WORD] = SoftwareCrc.crc32(&image[..CRC_WORD], &image[CRC_WORD + 1..words]);
}

fn small_image() -> [u32; IMAGE_WORDS] {
    let mut image = core::array::from_fn(|at| at as u32 * 0x0101_0101);
    image[0] = STACK_TOP;
    image[1] = IMAGE_ADDRESS + CODE_OFFSET + 1;
    image[VECTOR_WORDS] = MAGIC;
    image[LENGTH_WORD] = IMAGE_BYTES;
    image[VECTOR_WORDS + 3] = 0;
    seal(&mut image);
    image
}

fn intact_with(word: usize, value: u32) -> bool {
    let mut image = small_image();
    image[word] = value;
    if image[LENGTH_WORD] <= IMAGE_BYTES && image[LENGTH_WORD] as usize / 4 > CRC_WORD {
        seal(&mut image);
    }
    is_intact(&image, &mut SoftwareCrc)
}

#[test]
fn the_crc_leaves_its_own_word_out() {
    let words = [0x3433_3231, 0xDEAD_BEEF, 0x3837_3635];
    assert_eq!(SoftwareCrc.crc32(&words[..1], &words[2..]), 0x9AE0_DAAF);
    assert_ne!(SoftwareCrc.crc32(&words, &[]), 0x9AE0_DAAF);
}

#[test]
fn a_flipped_bit_of_any_word_is_noticed() {
    let mut image = small_image();
    assert!(is_intact(&image, &mut SoftwareCrc));
    for word in 0..IMAGE_WORDS {
        image[word] ^= 1 << (word % 32);
        assert!(!is_intact(&image, &mut SoftwareCrc), "word {word}");
        image[word] ^= 1 << (word % 32);
    }
    assert!(!is_intact(&[0; IMAGE_WORDS], &mut SoftwareCrc));
    assert!(!is_intact(&image[..IMAGE_WORDS - 1], &mut SoftwareCrc), "longer than its memory");
}

#[test]
fn an_implausible_header_is_refused_despite_a_good_crc() {
    assert!(intact_with(0, STACK_TOP - 8) && intact_with(1, IMAGE_ADDRESS + IMAGE_BYTES - 1));
    for stack in [STACK_TOP + 8, 0x2000_0000, STACK_TOP - 4] {
        assert!(!intact_with(0, stack), "stack {stack:x}");
    }
    for entry in [IMAGE_ADDRESS + IMAGE_BYTES + 1, 0x0800_00C1, IMAGE_ADDRESS + CODE_OFFSET - 1, IMAGE_ADDRESS + CODE_OFFSET] {
        assert!(!intact_with(1, entry), "entry {entry:x}");
    }
    assert!(!intact_with(VECTOR_WORDS, MAGIC + 1));
    let too_long = (PAGES_MAX + 1) * PAGE_BYTES;
    for length in [IMAGE_BYTES - 4, 0, PAGE_BYTES, too_long, u32::MAX - PAGE_BYTES + 1] {
        assert!(!intact_with(LENGTH_WORD, length), "length {length:x}");
    }
}

#[test]
fn an_image_runs_on_the_hardware_between_its_limits() {
    let mut image = small_image();
    let versions = |a: [u8; 2], b: [u8; 2]| u32::from_le_bytes([a[0], a[1], b[0], b[1]]);
    image[VECTOR_WORDS + 2] = versions([1, 0], [4, 1]);
    image[VECTOR_WORDS + 3] = versions([4, 3], [0, 0]);
    seal(&mut image);
    let fits = |hardware: [u8; 2]| check(&image, PAGES, hardware, &mut SoftwareCrc).is_ok();
    assert!(fits([4, 1]) && fits([4, 3]));
    assert!(!fits([4, 0]) && !fits([4, 4]) && !fits([3, 2]) && !fits([5, 2]));
}

#[test]
fn a_service_image_starts_from_a_programmer_and_is_never_taken_as_an_update() {
    let mut image = small_image();
    let purpose = |purpose: u8| u32::from_le_bytes([4, 1, purpose, 0]);
    image[VECTOR_WORDS + 2] = u32::from_le_bytes([1, 0, 4, 1]);
    for (marked, taken) in [(0, Ok(())), (Purpose::Service as u8, Err(ImageFault::NotForTheBus)), (0xFF, Err(ImageFault::NotForTheBus))] {
        image[VECTOR_WORDS + 3] = purpose(marked);
        seal(&mut image);
        assert!(is_intact(&image, &mut SoftwareCrc));
        assert_eq!(check(&image, PAGES, HARDWARE, &mut SoftwareCrc), taken, "{marked}");
    }
}

#[test]
fn a_build_states_its_hardware_and_purpose_before_it_is_sealed() {
    let header = ImageHeader::unsealed([4, 2], Purpose::Service);
    assert_eq!((header.hardware_min, header.hardware_max, header.purpose), ([4, 2], [4, 2], 1));
    assert_eq!((header.magic, header.length, header.crc), (MAGIC, 0, 0));
}

struct Package {
    image: Vec<u32>,
    other_hardware: Vec<u32>,
    blocks: Vec<Vec<u8>>,
}

fn words(bytes: &[u8]) -> Vec<u32> {
    let mut slot: Vec<u32> =
        bytes.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect();
    slot.resize(SLOT_WORDS, 0);
    slot
}

fn block(number: usize, line: &str) -> Vec<u8> {
    let (index, data) = line.split_once(' ').expect("a number and its block");
    assert_eq!(usize::from_str_radix(index, 16), Ok(number));
    (0..data.len()).step_by(2).map(|at| u8::from_str_radix(&data[at..at + 2], 16).expect("hex")).collect()
}

fn packed() -> Package {
    let tool = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../hardware/dali-button/v4b/firmware/package_test.py");
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("package-{:?}", std::thread::current().id()));
    std::fs::create_dir_all(&out).expect("a scratch directory");
    let status = Command::new("python3").env("PYTHONDONTWRITEBYTECODE", "1").arg(tool).arg("--fixtures").arg(&out).status();
    assert!(status.expect("python3 runs").success());
    let read = |name: &str| std::fs::read(out.join(name)).expect(name);
    let update = String::from_utf8(read("update.txt")).expect("text");
    let blocks = update.lines().skip_while(|line| *line != SEPARATOR).skip(1);
    Package {
        image: words(&read("image.bin")),
        other_hardware: words(&read("other-hardware.bin")),
        blocks: blocks.enumerate().map(|(number, line)| block(number, line)).collect(),
    }
}

fn pages_of(image: &[u32]) -> u32 {
    ImageHeader::read(image).expect("a header").length / PAGE_BYTES
}

#[test]
fn a_packed_image_is_checked_for_its_length_hardware_and_content() {
    let Package { image, other_hardware, .. } = packed();
    let judge = |image: &[u32], pages: u32| check(image, pages, HARDWARE, &mut SoftwareCrc);
    let pages = pages_of(&image);
    assert_eq!(judge(&image, pages), Ok(()));
    let first_byte = CODE_OFFSET;
    for byte in (first_byte..pages * PAGE_BYTES).step_by(97) {
        let mut flipped = image.clone();
        flipped[byte as usize / 4] ^= 1 << (byte % 32);
        assert_eq!(judge(&flipped, pages), Err(ImageFault::BadCrc), "byte {byte}");
    }
    let mut unmarked = image.clone();
    unmarked[VECTOR_WORDS] ^= 1;
    assert_eq!(judge(&unmarked, pages), Err(ImageFault::BadHeader));
    for wrong in [pages - 1, pages + 1] {
        assert_eq!(judge(&image, wrong), Err(ImageFault::WrongLength));
    }
    let mut longer = image;
    longer[LENGTH_WORD] += PAGE_BYTES;
    seal(&mut longer);
    assert_eq!(judge(&longer, pages), Err(ImageFault::WrongLength));
    assert_eq!(judge(&other_hardware, pages_of(&other_hardware)), Err(ImageFault::WrongHardware));
}

#[test]
fn a_package_passes_the_receiver_and_asks_for_the_new_image() {
    let Package { image, blocks, .. } = packed();
    let gtin = 4_012_345_678_901_u64.to_be_bytes();
    let identity = Identity {
        gtin: [gtin[2], gtin[3], gtin[4], gtin[5], gtin[6], gtin[7]],
        firmware: [1, 1],
        serial: [1; 8],
        hardware: HARDWARE,
    };
    let mut core = Core::new(identity, &Stored::default(), 0, 1);
    let mut slot = vec![0; SLOT_WORDS];
    let pages = pages_of(&image);
    assert_eq!(blocks.len(), pages as usize + 1);
    for (number, bytes) in blocks.iter().enumerate() {
        assert!(core.offer_block(number as u32, bytes), "block {number}");
        if let Some(page) = core.update.page().copied() {
            let first = page.index as usize * PAGE_WORDS;
            slot[first..first + PAGE_WORDS].copy_from_slice(&words(&page.data)[..PAGE_WORDS]);
            core.update.page_done(page.index, true);
        }
    }
    assert!(core.update.install() && core.update.restart() == Restart::None);
    assert_eq!(core.update.pages_to_check(), Some(pages));
    assert!(slot == image);
    core.update.checked(check(&slot, pages, HARDWARE, &mut SoftwareCrc).is_ok());
    assert_eq!(core.update.restart(), Restart::NewImage);
}
