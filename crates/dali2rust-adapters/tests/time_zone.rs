use std::sync::{Arc, Mutex, PoisonError};
use std::thread::ThreadId;

use dali2rust_adapters::dali::MockDaliTransport;
use dali2rust_adapters::{build_http_test_stack, BusStackRuntime, DaliRuntimeConfig, HttpTestPorts};
use dali2rust_api::http::router::Router;
use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::BusConfig;
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};
use dali2rust_test_support::FailingSliceWrite;

const TIME: &str = "/api/v1/time";

static ONE_FLASH: Mutex<()> = Mutex::new(());

fn stack_on(slices: Option<Arc<dyn SliceStore>>) -> (Router, Box<BusStackRuntime>) {
    let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
    let (bus, dali) = (BusConfig::default(), DaliRuntimeConfig::default());
    let (router, _hub, runtime) =
        build_http_test_stack("0.1.0-test", transport, bus, dali, slices, &[], HttpTestPorts::default());
    (router, runtime)
}

fn answer(router: &Router, method: &str, body: &str) -> (u16, serde_json::Value) {
    let response = router.dispatch(method, TIME, body.as_bytes());
    let status = response.status;
    (status, serde_json::from_slice(&response.into_body_bytes()).expect("a JSON answer"))
}

fn put_zone(router: &Router, zone: &str) -> (u16, String) {
    let (status, body) = answer(router, "PUT", &format!(r#"{{"timezone":"{zone}"}}"#));
    let word = if status == 200 { &body["timezone"] } else { &body["error"] };
    (status, word.as_str().expect("a zone or a code").to_string())
}

fn zone(router: &Router) -> String {
    answer(router, "GET", "").1["timezone"].as_str().expect("a zone").to_string()
}

fn is(status: u16, word: &str) -> (u16, String) {
    (status, word.to_string())
}

#[derive(Default)]
struct WhoWrites {
    inner: InMemorySliceStore,
    writers: Mutex<Vec<ThreadId>>,
}

impl SliceStore for WhoWrites {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        self.inner.load(key)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        if key == SliceKey::ControllerSettings {
            self.writers.lock().expect("writers lock").push(std::thread::current().id());
        }
        self.inner.begin_write(key)
    }
}

#[test]
fn the_zone_is_written_off_the_thread_that_serves_http_and_once() {
    let _alone = ONE_FLASH.lock().unwrap_or_else(PoisonError::into_inner);
    let slices = Arc::new(WhoWrites::default());
    let (router, runtime) = stack_on(Some(slices.clone()));
    assert_eq!(put_zone(&router, "MSK-3"), is(200, "MSK-3"));
    assert_eq!(put_zone(&router, "MSK-3"), is(200, "MSK-3"));
    let writers = slices.writers.lock().expect("writers lock").clone();
    assert_eq!(writers.len(), 1, "the zone in force was written again");
    assert_ne!(writers[0], std::thread::current().id(), "the HTTP thread wrote the flash");
    drop((router, runtime));
    assert_eq!(zone(&stack_on(Some(slices)).0), "MSK-3");
}

#[test]
fn a_zone_that_cannot_be_stored_is_refused_by_its_cause_and_not_applied() {
    let _alone = ONE_FLASH.lock().unwrap_or_else(PoisonError::into_inner);
    let slices = Arc::new(FailingSliceWrite::over(Arc::new(InMemorySliceStore::new())));
    let (router, _runtime) = stack_on(Some(slices.clone()));
    flash_gate::set_firmware_write_open(true);
    let busy = put_zone(&router, "MSK-3");
    flash_gate::set_firmware_write_open(false);
    assert_eq!((busy, zone(&router)), (is(503, "flash_busy"), "UTC0".into()));
    let another_writer = flash_gate::hold();
    let busy = put_zone(&router, "MSK-3");
    drop(another_writer);
    assert_eq!((busy, zone(&router)), (is(503, "flash_busy"), "UTC0".into()));
    slices.fail_next_write_of(SliceKey::ControllerSettings);
    assert_eq!((put_zone(&router, "MSK-3"), zone(&router)), (is(503, "store_failed"), "UTC0".into()));
    assert_eq!(put_zone(&router, "MSK-3"), is(200, "MSK-3"));
}

#[test]
fn a_zone_longer_than_its_field_is_refused_and_the_longest_one_is_kept_whole() {
    let _alone = ONE_FLASH.lock().unwrap_or_else(PoisonError::into_inner);
    let (router, _runtime) = stack_on(None);
    let longest = format!("CET-1CEST,M3.5.0/2,M10.5.0/3{}", "0".repeat(36));
    assert_eq!(longest.len(), 64);
    assert_eq!(put_zone(&router, &longest), is(200, &longest));
    assert_eq!(put_zone(&router, &format!("{longest}0")), is(422, "invalid_value"));
    assert_eq!(put_zone(&router, ""), is(422, "invalid_value"));
    assert_eq!(zone(&router), longest);
}
