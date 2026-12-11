use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_adapters::{build_router_with_bus_and_transport, HardwareDisplay, StackOptions};
use dali2rust_api::http::handlers::static_assets::StaticAsset;

static WEB_UI: [StaticAsset; 1] =
    [StaticAsset { route_path: "/index.html", content_type: "text/html", gzip_body: &[] }];

#[test]
fn the_composed_stack_wires_a_handler_to_every_route() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let options = StackOptions { web_assets: &WEB_UI, ..StackOptions::default() };
    let (router, _ws, _runtime) =
        build_router_with_bus_and_transport("0.1.0-test", transport, HardwareDisplay::none(), options);
    assert!(router.unwired_routes().is_empty(), "routes without a handler: {:?}", router.unwired_routes());
}
