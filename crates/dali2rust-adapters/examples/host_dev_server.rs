use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};


use dali2rust_adapters::dali::transport::sim::{LineFrame, SimDaliTransport};
use dali2rust_adapters::host_node::{
    HostNode, HostOptions, HostSegment, CLUSTER_PEER_PORT_ENV, DATA_DIR_ENV, NEIGHBOUR_HTTP_PORT_ENV, NODE_ADDRESS_ENV,
    NODE_MAC_ENV,
};
use dali2rust_adapters::http::host::{run_blocking, HostServer};
use dali2rust_adapters::{
    build_router_with_bus_and_transport, HardwareDisplay, StackOptions, StaticAsset,
};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_platform::net::{ipv4_text, mac_text};
use dali2rust_test_support::NorFlash;

const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";
const BIND_ADDR_ENV: &str = "DALI2RUST_DEV_SERVER_ADDR";
const PORT_ENV: &str = "PORT";
const DEFAULT_WEB_DIST_GZ: &str = "web/app/dist-gz";
const WEB_DIST_ENV: &str = "DALI2RUST_WEB_DIST_GZ";
const FLEET_ENV: &str = "DALI2RUST_DEV_SERVER_FLEET";
const BENCH_FLEET: &str = "bench";
const BENCH_FLEET_LAYOUT: (u8, u8, u8, u8) = (0, 34, 20, 10);
const BENCH_FLEET_SEED: u32 = 0x0DA1_1000;
const NO_RESERVED_SHORT_ADDRESSES: u64 = 0;
const DEV_SERVER_VERSION: &str = "dev-host";

fn asset_route(rel: &str) -> Option<(&'static str, &'static str)> {
    match rel {
        "index.html.gz" => Some(("/", "text/html")),
        "assets/app.js.gz" => Some(("/assets/app.js", "application/javascript")),
        "assets/app.css.gz" => Some(("/assets/app.css", "text/css")),
        "favicon.svg.gz" => Some(("/favicon.svg", "image/svg+xml")),
        "dali-products.json.gz" => Some(("/dali-products.json", "application/json")),
        _ => None,
    }
}

fn load_web_assets(dist_gz: &Path) -> &'static [StaticAsset] {
    let mut assets = Vec::new();
    for rel in [
        "index.html.gz",
        "assets/app.js.gz",
        "assets/app.css.gz",
        "favicon.svg.gz",
        "dali-products.json.gz",
    ] {
        let Some((route_path, content_type)) = asset_route(rel) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(dist_gz.join(rel)) else {
            continue;
        };
        // SAFETY: one leak per asset at start-up; the composition API takes 'static bytes.
        let gzip_body: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        assets.push(StaticAsset {
            route_path,
            content_type,
            gzip_body,
        });
    }
    // SAFETY: same one-time leak as above; the server owns these for its lifetime.
    Box::leak(assets.into_boxed_slice())
}

fn console_lines(transport: &Arc<Mutex<SimDaliTransport>>) {
    let stdin = std::io::stdin();
    let mut line = String::new();
    let mut frames_seen = 0;
    loop {
        line.clear();
        match stdin.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((verb, args)) = words.split_first() else {
            continue;
        };
        if *verb == "frames" {
            frames_seen = print_new_frames(transport, frames_seen);
            continue;
        }
        match console_command(transport, verb, args) {
            Ok(message) => println!("  {message}"),
            Err(message) => println!("  ? {message}"),
        }
    }
}

const CONSOLE_HELP: &str =
    "press D I | release D I | event D I NAME | unplug D | plug D | controller D on/off | foreign HEX16 | occupancy D I VALUE INFO | frames | trace | line on/off | levels | help";

fn print_new_frames(transport: &Arc<Mutex<SimDaliTransport>>, seen: usize) -> usize {
    let frames = transport.lock().expect("sim transport lock").sent_frames();
    let fresh = frames.get(seen..).unwrap_or_default();
    let text: Vec<String> = fresh.iter().map(|frame| format!("{frame:04X}")).collect();
    println!("  frames {}..{}: {}", seen, frames.len(), if text.is_empty() { "none".into() } else { text.join(" ") });
    frames.len()
}

const BITS_OF_A_HEX_DIGIT: u8 = 4;

fn trace_line(sim: &mut SimDaliTransport) -> String {
    let frames = sim.take_trace();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let ended = |age| now.saturating_sub(age).as_micros();
    let hex = |frame: &LineFrame| format!("{:0digits$X}", frame.value, digits = usize::from(frame.bits / BITS_OF_A_HEX_DIGIT));
    let text: Vec<String> = frames.iter().map(|(frame, age)| format!("{}@{}", hex(frame), ended(*age))).collect();
    format!("trace {}: {}", frames.len(), text.join(" "))
}

fn levels_line(sim: &SimDaliTransport) -> String {
    let lamps = sim.fleet().gears().iter().filter_map(|gear| {
        gear.spec.short_address.map(|short| format!("{short}={}", gear.level))
    });
    format!("levels {}", lamps.collect::<Vec<_>>().join(" "))
}

fn console_command(
    transport: &Arc<Mutex<SimDaliTransport>>,
    verb: &str,
    args: &[&str],
) -> Result<String, String> {
    let mut sim = transport.lock().expect("sim transport lock");
    match verb {
        "press" | "release" => {
            let (device, instance) = two_numbers(args)?;
            let sent = sim.press_button(device, instance, verb == "press");
            Ok(format!("{verb} dev={device} inst={instance}: {sent} event frame(s)"))
        }
        "event" => tell_an_event(&mut sim, args),
        "unplug" | "plug" => plug_or_unplug(&mut sim, verb, args),
        "controller" => enable_the_controller(&mut sim, args),
        "line" => take_line_time(&mut sim, args),
        "foreign" => {
            let raw = args.first().ok_or("foreign needs a 16-bit frame in hex")?;
            let frame = u16::from_str_radix(raw.trim_start_matches("0x"), 16)
                .map_err(|_| "not a 16-bit hex frame".to_string())?;
            let reached = sim.inject_foreign_frame(frame);
            Ok(format!("foreign 0x{frame:04X}: {}",
                       if reached { "delivered" } else { "nothing listening" }))
        }
        "occupancy" => report_occupancy(&mut sim, args),
        "trace" => Ok(trace_line(&mut sim)),
        "levels" => Ok(levels_line(&sim)),
        "help" => Ok(CONSOLE_HELP.to_string()),
        other => Err(format!("unknown command {other:?} — {CONSOLE_HELP}")),
    }
}

fn tell_an_event(sim: &mut SimDaliTransport, args: &[&str]) -> Result<String, String> {
    let (device, instance) = two_numbers(args)?;
    let name = args.get(2).copied().unwrap_or_default();
    let event = ButtonEvent::ALL.into_iter().find(|event| event.name() == name).ok_or("NAME is a button event, such as short_press")?;
    let sent = sim.button_event(device, instance, event);
    Ok(format!("{name} dev={device} inst={instance}: {sent} event frame(s)"))
}

fn report_occupancy(sim: &mut SimDaliTransport, args: &[&str]) -> Result<String, String> {
    let (device, instance) = two_numbers(args)?;
    let value = number(args.get(2), "VALUE")?;
    let info = number(args.get(3), "INFO")?;
    let sent = sim.occupancy_transition(
        device,
        instance,
        u8::try_from(value).map_err(|_| "VALUE is one byte".to_string())?,
        u16::try_from(info).map_err(|_| "INFO is ten bits".to_string())?,
    );
    Ok(format!("occupancy dev={device} inst={instance}: {sent} event frame(s)"))
}

fn plug_or_unplug(sim: &mut SimDaliTransport, verb: &str, args: &[&str]) -> Result<String, String> {
    let device = number(args.first(), "DEVICE")?;
    if sim.input_fleet_mut().set_on_the_line(device, verb == "plug") {
        Ok(format!("{verb} dev={device}"))
    } else {
        Err(format!("no input device {device}"))
    }
}

fn enable_the_controller(sim: &mut SimDaliTransport, args: &[&str]) -> Result<String, String> {
    let device = number(args.first(), "DEVICE")?;
    let state = args.get(1).copied().filter(|state| ["on", "off"].contains(state)).ok_or("controller D on or off")?;
    sim.input_fleet_mut().set_application_active(device, state == "on");
    Ok(format!("controller dev={device} {state}"))
}

fn take_line_time(sim: &mut SimDaliTransport, args: &[&str]) -> Result<String, String> {
    let state = args.first().copied().filter(|state| ["on", "off"].contains(state)).ok_or("line on or off")?;
    sim.take_line_time(state == "on");
    Ok(format!("line {state}"))
}

fn two_numbers(args: &[&str]) -> Result<(usize, usize), String> {
    Ok((number(args.first(), "DEVICE")?, number(args.get(1), "INSTANCE")?))
}

fn number(arg: Option<&&str>, what: &str) -> Result<usize, String> {
    let raw = arg.ok_or_else(|| format!("missing {what} — {CONSOLE_HELP}"))?;
    let (radix, digits) = raw
        .strip_prefix("0x")
        .map_or((10, *raw), |hex| (16, hex));
    usize::from_str_radix(digits, radix).map_err(|_| format!("{what} is not a number: {raw:?}"))
}

fn sim_transport(bench_fleet: bool) -> SimDaliTransport {
    if !bench_fleet {
        return SimDaliTransport::demo_bus();
    }
    let (base, dt6, cct, rgb) = BENCH_FLEET_LAYOUT;
    SimDaliTransport::new(dali2rust_gear_model::bench_fleet(
        base,
        dt6,
        cct,
        rgb,
        BENCH_FLEET_SEED,
        NO_RESERVED_SHORT_ADDRESSES,
    ))
    .with_demo_input_devices()
}

fn refuse(refusal: &str) -> ! {
    eprintln!("dali2rust host dev server: {refusal}");
    std::process::exit(2);
}

fn host_options() -> HostOptions {
    let host = HostOptions::from_lookup(|key| std::env::var(key).ok()).unwrap_or_else(|refusal| refuse(&refusal));
    if host.node.is_some_and(|node| !node.segment.is_on_this_host()) {
        refuse(&format!("{NODE_ADDRESS_ENV} names an address no interface of this host holds"));
    }
    host
}

fn announce_node(node: Option<HostNode>) {
    let Some(node) = node else {
        println!("  cluster: no node (set {NODE_MAC_ENV}, {NEIGHBOUR_HTTP_PORT_ENV} and {CLUSTER_PEER_PORT_ENV} or {NODE_ADDRESS_ENV})");
        return;
    };
    let address = ipv4_text(node.segment.address());
    let datagrams = match node.segment {
        HostSegment::LoopbackPair { peer_port } => format!("datagrams to {address}:{peer_port}"),
        HostSegment::Broadcast { .. } => {
            format!("datagrams to {}", node.segment.broadcast_address().map(ipv4_text).unwrap_or_default())
        }
    };
    println!("  cluster node: mac {} at {address}, {datagrams}, neighbour REST on port {}", mac_text(node.mac), node.neighbour_http_port);
}

fn http_addr() -> String {
    std::env::var(BIND_ADDR_ENV)
        .or_else(|_| std::env::var(PORT_ENV).map(|port| format!("127.0.0.1:{port}")))
        .unwrap_or_else(|_| DEFAULT_BIND_ADDR.to_string())
}

fn print_banner(addr: &str, bench_fleet: bool, web_assets: &[StaticAsset], host: &HostOptions) {
    println!("dali2rust host dev server listening on http://{addr}");
    if bench_fleet {
        println!("  simulated bus: 64 gear (34x DT6, 20x DT8 CCT, 10x DT8 RGB) on shorts 0-63, 3 button devices, an occupancy sensor");
    } else {
        println!("  simulated bus: 4x DT6 LED (short 0-3), DT8 CCT (4), DT8 RGB (5), DT8 RGBWAF 6ch (7),\n                  DT8 CCT + energy/diagnostics banks (8), DT8 + Part 251 luminaire (9),\n                  1 unaddressed");
        println!("  set {FLEET_ENV}={BENCH_FLEET} for a full 64-address segment");
    }
    if web_assets.is_empty() {
        println!("  web UI: not served (run scripts/build_web_ui.sh first)");
    } else {
        println!("  web UI: http://{addr}/ ({} assets)", web_assets.len());
    }
    match &host.data_dir {
        Some(dir) => println!("  persistence: {}", dir.display()),
        None => println!("  persistence: none (set {DATA_DIR_ENV} to keep the registry)"),
    }
    println!("  try: curl http://{addr}/api/v1/health");
    println!("  console (stdin): {CONSOLE_HELP}");
}

fn main() {
    let addr = http_addr();
    let dist_gz =
        std::env::var(WEB_DIST_ENV).unwrap_or_else(|_| DEFAULT_WEB_DIST_GZ.to_string());
    let web_assets = load_web_assets(Path::new(&dist_gz));
    let bench_fleet = std::env::var(FLEET_ENV).is_ok_and(|value| value == BENCH_FLEET);
    let host = host_options();
    let transport = Arc::new(Mutex::new(sim_transport(bench_fleet)));
    let console_transport = Arc::clone(&transport);
    let options = host.apply(StackOptions { web_assets, button_flash: Some(Arc::<NorFlash>::default()), ..StackOptions::default() });
    let (router, ws_hub, runtime) =
        build_router_with_bus_and_transport(DEV_SERVER_VERSION, transport, HardwareDisplay::none(), options);

    let server = HostServer::bind(&addr).expect("bind dev server address");
    let stop = AtomicBool::new(false);
    print_banner(&addr, bench_fleet, web_assets, &host);
    announce_node(host.node);
    std::thread::spawn(move || console_lines(&console_transport));

    let result = run_blocking(&server, Arc::new(router), ws_hub, &stop);
    drop(runtime);
    result.expect("dev server loop");
}
