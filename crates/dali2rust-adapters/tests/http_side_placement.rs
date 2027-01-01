use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::{build_router_with_bus_and_transport, HardwareDisplay, StackOptions};
use dali2rust_bsp::rust_heap::{small_objects_go_to_psram_here, PSRAM_FIRST_FROM_BYTES};

const BUILT_FOR_PSRAM: u8 = 1;
const BUILT_BY_THE_GENERAL_RULE: u8 = 0;
const MIN_ROUTER_BYTES: usize = 10_000;
const MAX_BYTES_HANDED_TO_THE_ROUTER: usize = 256;

thread_local! {
    static FREED_BUILT_FOR_PSRAM: Cell<usize> = const { Cell::new(0) };
    static FREED_BUILT_BY_THE_GENERAL_RULE: Cell<usize> = const { Cell::new(0) };
}

struct TaggedByPlacement;

fn with_tag(layout: Layout) -> (Layout, usize) {
    layout.extend(Layout::new::<u8>()).expect("a layout with its tag")
}

fn note_freed(size: usize, tag: u8) {
    if size >= PSRAM_FIRST_FROM_BYTES {
        return;
    }
    let freed = if tag == BUILT_FOR_PSRAM { &FREED_BUILT_FOR_PSRAM } else { &FREED_BUILT_BY_THE_GENERAL_RULE };
    freed.with(|bytes| bytes.set(bytes.get() + size));
}

// SAFETY: every block comes from `System` with the caller's alignment and one byte past the caller's size.
unsafe impl GlobalAlloc for TaggedByPlacement {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (tagged, tag_at) = with_tag(layout);
        let tag = if small_objects_go_to_psram_here() { BUILT_FOR_PSRAM } else { BUILT_BY_THE_GENERAL_RULE };
        // SAFETY: `tagged` is not empty, and the tag's byte is inside the block it describes.
        unsafe {
            let ptr = System.alloc(tagged);
            if !ptr.is_null() {
                ptr.add(tag_at).write(tag);
            }
            ptr
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let (tagged, tag_at) = with_tag(layout);
        // SAFETY: `ptr` is a live block of `alloc` above, so it has the tag's byte and the layout `tagged`.
        unsafe {
            note_freed(layout.size(), ptr.add(tag_at).read());
            System.dealloc(ptr, tagged);
        }
    }
}

#[global_allocator]
static ALLOCATOR: TaggedByPlacement = TaggedByPlacement;

#[test]
fn the_small_objects_only_the_router_holds_are_built_for_psram() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let (router, _ws, _runtime) =
        build_router_with_bus_and_transport("0.1.0-test", transport, HardwareDisplay::none(), StackOptions::default());
    assert!(!small_objects_go_to_psram_here(), "the scope outlived the composition");
    FREED_BUILT_FOR_PSRAM.set(0);
    FREED_BUILT_BY_THE_GENERAL_RULE.set(0);
    drop(router);
    let (for_psram, by_the_general_rule) = (FREED_BUILT_FOR_PSRAM.get(), FREED_BUILT_BY_THE_GENERAL_RULE.get());
    assert!(for_psram > MIN_ROUTER_BYTES, "the router held {for_psram} B");
    assert!(
        by_the_general_rule <= MAX_BYTES_HANDED_TO_THE_ROUTER,
        "{by_the_general_rule} B of the router's small objects were built outside the scope"
    );
}
