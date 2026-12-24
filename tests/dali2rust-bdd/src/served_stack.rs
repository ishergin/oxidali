use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use dali2rust_adapters::http::host::{run_blocking, HostServer};
use dali2rust_adapters::{build_http_test_stack, BusStackRuntime, DaliRuntimeConfig, HttpTestPorts, WsHub};
use dali2rust_api::http::router::Router;
use dali2rust_bus::BusConfig;
use dali2rust_platform::dali::DaliTransport;
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_test_support::wait_for_tcp_ready;

const SERVER_READY: Duration = Duration::from_secs(2);
const ANY_PORT: u16 = 0;

pub(crate) type Composed = (Router, Arc<WsHub>, Box<BusStackRuntime>);

struct Listener {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

pub(crate) struct ServedStack {
    port: u16,
    router: Arc<Router>,
    ws_hub: Arc<WsHub>,
    listener: Option<Listener>,
    runtime: Option<Box<BusStackRuntime>>,
}

impl ServedStack {
    pub(crate) fn launch<T: DaliTransport + Send + 'static>(
        port: Option<u16>,
        transport: Arc<Mutex<T>>,
        slices: Option<Arc<dyn SliceStore>>,
        ports: HttpTestPorts,
    ) -> Self {
        let config = (BusConfig::default(), DaliRuntimeConfig::default());
        let composed =
            build_http_test_stack("0.1.0-test", transport, config.0, config.1, slices, crate::WEB_TEST_ASSETS, ports);
        Self::serve(port, composed)
    }

    pub(crate) fn serve(port: Option<u16>, (router, ws_hub, runtime): Composed) -> Self {
        let port = port.unwrap_or(ANY_PORT);
        let mut stack = Self { port, router: Arc::new(router), ws_hub, listener: None, runtime: Some(runtime) };
        stack.join_the_network();
        stack
    }

    pub(crate) const fn port(&self) -> u16 {
        self.port
    }

    pub(crate) fn join_the_network(&mut self) {
        let server = HostServer::bind(("127.0.0.1", self.port)).expect("bind a controller's server");
        self.port = server.port();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopping, router, ws_hub) = (Arc::clone(&stop), Arc::clone(&self.router), Arc::clone(&self.ws_hub));
        let thread = thread::spawn(move || {
            let _ = run_blocking(&server, router, ws_hub, &stopping);
        });
        self.listener = Some(Listener { stop, thread });
        wait_for_tcp_ready(self.port, SERVER_READY);
    }

    pub(crate) fn leave_the_network(&mut self) {
        if let Some(listener) = self.listener.take() {
            listener.stop.store(true, Ordering::SeqCst);
            let _ = listener.thread.join();
        }
    }
}

impl std::fmt::Debug for ServedStack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServedStack").field("port", &self.port).finish_non_exhaustive()
    }
}

impl Drop for ServedStack {
    fn drop(&mut self) {
        self.leave_the_network();
        self.runtime = None;
    }
}
