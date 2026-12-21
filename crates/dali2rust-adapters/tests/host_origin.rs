use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dali2rust_adapters::http::host::{run_blocking, HostServer};
use dali2rust_adapters::http::Router;
use dali2rust_platform::dali::SnifferTap;
use dali2rust_ws_runtime::{WsCounters, WsHub, WsHubConfig};

fn pipelined_requests(port: u16) -> std::io::Result<String> {
    let mut client = TcpStream::connect(("127.0.0.1", port))?;
    client.set_read_timeout(Some(Duration::from_secs(5)))?;
    client.write_all(concat!(
        "GET /missing HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /missing HTTP/1.1\r\nHost: 192.0.2.1\r\nConnection: close\r\n\r\n",
    ).as_bytes())?;
    let mut replies = String::new();
    client.read_to_string(&mut replies)?;
    Ok(replies)
}

#[test]
fn wildcard_listener_checks_the_destination_on_each_request() {
    let server = HostServer::bind("0.0.0.0:0").unwrap();
    let (tap, _rx) = SnifferTap::new(8);
    let hub = WsHub::new(
        WsHubConfig::default(), Arc::new(WsCounters::default()), tap, dali2rust_bsp::log_ring::global(),
    );
    let stop = AtomicBool::new(false);
    let replies = std::thread::scope(|scope| {
        let worker = scope.spawn(|| run_blocking(&server, Arc::new(Router::new()), hub, &stop));
        let result = pipelined_requests(server.port());
        stop.store(true, Ordering::Release);
        worker.join().unwrap().unwrap();
        result.unwrap()
    });
    let codes: Vec<_> = replies.split("HTTP/1.1 ").skip(1).map(|s| &s[..3]).collect();
    assert_eq!(codes, ["404", "403"], "{replies}");
}
