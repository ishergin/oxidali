use dali2rust_gear_model::firmware_image::Image;
use dali2rust_test_support::NorFlash;

use super::*;

const OLD: [u8; 2] = [1, 1];
const NEW: [u8; 2] = [1, 7];
const PAGES: usize = 300;
const LAST_PAGE: u32 = PAGES as u32;

struct Bench {
    flash: Arc<NorFlash>,
    store: PackageStore,
}

impl Bench {
    fn new() -> Self {
        Self::on(Arc::default())
    }

    fn on(flash: Arc<NorFlash>) -> Self {
        Self { store: PackageStore::open(Arc::clone(&flash) as _), flash }
    }

    fn restarted(self) -> Self {
        self.flash.restore_the_power();
        Self::on(self.flash)
    }

    fn seal(&self, bytes: &[u8]) -> Result<PackageInfo, UploadFault> {
        self.store.seal(bytes.len(), self.flash.crc32(0, bytes))
    }

    fn holding(version: [u8; 2]) -> Self {
        let bench = Self::new();
        let bytes = package(version);
        send(&bench.store, &bytes, 0..parts(&bytes));
        bench.seal(&bytes).expect("a good package");
        bench.store.keep_the_upload().expect("kept");
        bench
    }

    fn version(&self) -> Option<[u8; 2]> {
        self.store.info().map(|info| info.version)
    }
}

fn package(version: [u8; 2]) -> Vec<u8> {
    Image::new(version, PAGES, true).package().concat()
}

fn parts(bytes: &[u8]) -> usize {
    bytes.len().div_ceil(PACKAGE_PART_BYTES)
}

fn send(store: &PackageStore, bytes: &[u8], order: impl IntoIterator<Item = usize>) {
    for part in order {
        let start = part * PACKAGE_PART_BYTES;
        let end = bytes.len().min(start + PACKAGE_PART_BYTES);
        store.put_part(part, &bytes[start..end]).expect("a part");
    }
}

fn block(store: &PackageStore, number: u32) -> Option<Vec<u8>> {
    let mut out = [0; BLOCK_BYTES_MAX];
    store.read_block(0, number, &mut out).map(|length| out[..length].to_vec())
}

#[test]
fn parts_in_any_order_and_sent_twice_make_the_package_served_by_blocks() {
    let bench = Bench::new();
    let bytes = package(NEW);
    send(&bench.store, &bytes, (0..parts(&bytes)).rev());
    send(&bench.store, &bytes, [1, 0]);
    assert_eq!(bench.seal(&bytes).map(|info| info.version), Ok(NEW));
    assert_eq!((bench.version(), block(&bench.store, 0)), (None, None), "offered before it is stored");
    bench.store.keep_the_upload().expect("kept");
    let bench = bench.restarted();
    let blocks = Image::new(NEW, PAGES, true).package();
    for number in [0, 1, LAST_PAGE] {
        assert_eq!(block(&bench.store, number).as_ref(), Some(&blocks[number as usize]), "block {number}");
    }
    assert_eq!(block(&bench.store, LAST_PAGE + 1), None);
}

#[test]
fn a_missing_part_and_a_short_one_are_told_before_the_package_is_judged() {
    let bench = Bench::new();
    let bytes = package(NEW);
    send(&bench.store, &bytes, [0, 2]);
    assert_eq!(bench.seal(&bytes), Err(UploadFault::PartsMissing));
    send(&bench.store, &bytes, [1]);
    bench.store.put_part(0, &bytes[..PACKAGE_PART_BYTES - 1]).expect("a short part");
    assert_eq!(bench.seal(&bytes), Err(UploadFault::PartsMissing));
    assert_eq!(bench.store.seal(0, 0), Err(UploadFault::PartsMissing));
    assert_eq!(bench.store.seal(usize::MAX, 0), Err(UploadFault::PartsMissing));
}

#[test]
fn a_part_that_is_not_one_is_refused() {
    let store = Bench::new().store;
    assert_eq!(store.put_part(PARTS_MAX, &[0]), Err(UploadFault::PartNumber));
    assert_eq!(store.put_part(usize::MAX, &[0]), Err(UploadFault::PartNumber));
    assert_eq!(store.put_part(0, &[]), Err(UploadFault::PartLength));
    assert_eq!(store.put_part(0, &[0; PACKAGE_PART_BYTES + 1]), Err(UploadFault::PartLength));
}

#[test]
fn a_damaged_upload_is_refused_and_leaves_the_stored_package() {
    let bench = Bench::holding(OLD);
    let mut bytes = package(NEW);
    send(&bench.store, &bytes, 0..parts(&bytes));
    bytes[PACKAGE_PART_BYTES] ^= 1;
    assert_eq!(bench.seal(&bytes), Err(UploadFault::Checksum));
    assert!(!bench.store.has_an_upload(), "a refused upload keeps its memory");
    send(&bench.store, &bytes, 0..parts(&bytes));
    assert_eq!(bench.seal(&bytes), Err(UploadFault::Package(PackageFault::Block)));
    assert!(!bench.store.has_an_upload(), "a refused upload keeps its memory");
    assert!(bench.store.keep_the_upload().is_err(), "an unchecked upload was stored");
    assert_eq!(bench.version(), Some(OLD));
    assert_eq!(bench.restarted().version(), Some(OLD));
}

#[test]
fn a_part_that_changes_after_the_check_is_not_stored() {
    let bench = Bench::holding(OLD);
    let bytes = package(NEW);
    send(&bench.store, &bytes, 0..parts(&bytes));
    bench.seal(&bytes).expect("a good package");
    send(&bench.store, &bytes, [0]);
    assert!(bench.store.keep_the_upload().is_err());
    assert_eq!(bench.version(), Some(OLD));
}

#[test]
fn a_package_the_power_left_half_written_is_never_offered() {
    let size = package(NEW).len();
    for written in [0, 1, size / 2, size, size + HEADER_BYTES - 1] {
        let bench = Bench::holding(OLD);
        let bytes = package(NEW);
        send(&bench.store, &bytes, 0..parts(&bytes));
        bench.seal(&bytes).expect("a good package");
        bench.flash.cut_the_power_after(written);
        assert!(bench.store.keep_the_upload().is_err(), "{written} B written");
        assert_ne!(bench.version(), Some(NEW));
        let offered = bench.restarted().version();
        assert!(offered.is_none() || offered == Some(OLD) && written == 0, "{written} B written: {offered:?}");
    }
}

#[test]
fn an_erase_the_power_cut_never_leaves_a_mixed_package() {
    let bytes = package(NEW);
    for whole_before in 0..=bytes.len().div_ceil(SECTOR_BYTES as usize) {
        for erased in [0, 1, HEADER_BYTES, SECTOR_BYTES as usize / 2] {
            let bench = Bench::holding(OLD);
            send(&bench.store, &bytes, 0..parts(&bytes));
            bench.seal(&bytes).expect("a good package");
            bench.flash.cut_the_power_inside_an_erase(whole_before, erased);
            assert!(bench.store.keep_the_upload().is_err(), "erase {whole_before}, {erased} B");
            let expected = (whole_before == 0 && erased == 0).then_some(OLD);
            assert_eq!(bench.restarted().version(), expected, "erase {whole_before}, {erased} B");
        }
    }
}

#[test]
fn a_package_that_decays_in_flash_is_not_offered_after_a_restart() {
    let bench = Bench::holding(NEW);
    bench.flash.flip_a_bit(DATA_OFFSET + SECTOR_BYTES);
    assert_eq!(bench.restarted().version(), None);
}

#[test]
fn a_deleted_package_stays_deleted() {
    let bench = Bench::holding(NEW);
    bench.store.delete().expect("deleted");
    assert_eq!((bench.version(), block(&bench.store, 1)), (None, None));
    assert_eq!(bench.restarted().version(), None);
}

#[test]
fn a_new_package_takes_the_place_of_the_stored_one() {
    let bench = Bench::holding(OLD);
    let bytes = package(NEW);
    send(&bench.store, &bytes, 0..parts(&bytes));
    bench.seal(&bytes).expect("a good package");
    bench.store.keep_the_upload().expect("kept");
    assert_eq!((bench.version(), bench.restarted().version()), (Some(NEW), Some(NEW)));
}
