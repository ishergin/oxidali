# Oxidali

**English** | [Русский](README.RU.md)

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Hardware: CERN-OHL-P-2.0](https://img.shields.io/badge/hardware-CERN--OHL--P--2.0-blue.svg)](hardware/LICENSE)

Oxidali is a DALI-2 lighting controller: Rust firmware for the Waveshare ESP32-P4-ETH, a 3D-printed
DIN-rail enclosure, and the tooling to build, simulate and test it. The controller
drives one DALI line through its own interrupt-driven PHY. It keeps a registry of
control gear and input devices, and serves a REST and WebSocket API, an embedded web UI
and a Home Assistant bridge. Scheduling covers human-centric lighting (HCL) and a small
rules engine. Two controllers can share one line as an active/standby pair, and several
controllers on one Ethernet segment work together as a cluster.

Inside the code the project keeps its working name, `dali2rust`: in crate names, the
`DALI2RUST_*` variables and the Home Assistant manufacturer string.

<p align="center">
  <img src="hardware/photos/installed-in-cabinet.jpg" alt="Two Oxidali controllers, an active/standby pair, on a DIN rail in a distribution cabinet next to a DALI gateway, a Wiren Board controller and a LAN switch" width="55%">
  &nbsp;
  <img src="hardware/photos/device-on-rail.jpg" alt="Close-up of the enclosure with the OLED status screen" width="34%">
</p>

## Features

**DALI line**
- Its own PHY: a GPTimer interrupt bit-bangs the line with Manchester coding and
  collision detection. It runs at CLIC level 5 from IRAM only.
- Multi-master aware. The controller shares the line with foreign masters: it
  arbitrates, retries after a collision and treats a contended answer as routine. A
  sniffer decodes foreign frames and keeps the registry in step with them.
- IEC 62386-101 transactions and frame priorities: background reads never delay an
  operator's command.
- Control gear per IEC 62386-102: DT6 LED gear, DT7 switching gear (Part 208; its
  thresholds and error hold-off over REST) and DT8 colour gear (colour temperature and
  RGBWAF). Memory bank 0 and the DiiA banks of Parts
  251–253 (luminaire data, energy, diagnostics) are read; the luminaire data in bank 1
  is also written, once the gear has proved its identity.
- Input devices per IEC 62386-103: push buttons (301), absolute inputs (302),
  occupancy sensors (303), light sensors (304) and panel indicators (332). The
  controller receives and types their 24-bit events, reads and writes a device's manual
  configuration (Part 333) and switches a unit's built-in application controller on or
  off.
- The controller is itself a partial Part 103 bus unit: it answers device queries,
  takes part in another controller's commissioning, announces its start with
  `POWER NOTIFICATION` once that is enabled, sends no forward frame while another
  controller holds quiescent mode and answers `IDENTIFY DEVICE` on its screen. What is
  missing is in the
  [conformance gaps](documentation/reference/iec62386-conformance-gaps.md) (§8).
- Commissioning: three scan modes, random addressing, `IDENTIFY DEVICE`, readdressing
  and gear replacement.

**Model and integrations**
- A persistent registry of physical devices, virtual lamps, groups and scenes. Group
  and scene changes are applied as tracked operations.
- Rooms: one table of the brightness of a room's lights, usual and at night, led by keys
  and by room sensors (DALI and MQTT); a night that the house begins and ends by itself;
  master switches that put out and light several rooms and lamps in order.
- Key actions: a key of an input device is given what it does without writing a rule.
- A bus-powered DALI-2 key-input board of our own
  ([`hardware/dali-button/`](hardware/dali-button/README.md)), set up over NFC and updated
  over the bus; not yet proved on hardware.
- A REST API (`/api/v1/*`) and a WebSocket push channel (`/api/v1/ws`). A long job
  answers `202` with an operation id that the client can poll.
- An embedded web UI (Preact + TypeScript) served from flash. Its screens cover the
  dashboard, physical devices, virtual lamps, input devices, rooms, master switches,
  groups, scenes, HCL, rules and the cluster; operations, statistics, a DALI console and sniffer, the log,
  diagnostics and firmware; the settings of the poller, display, DALI, time, Home
  Assistant, redundancy and the cluster; and gear policies.
- Home Assistant over MQTT discovery: lights, groups, a scene selector and input-device
  events, each under the controller's device or the cluster's device.
- HCL schedules: colour-temperature and level curves, sunrise and sunset, SNTP time and
  time zones, and manual override tracking.
- A rules engine with its own small language. Rules react to input-device events, time
  of day and the sun, lamp, group and scene changes, timers, HTTP calls and MQTT
  messages, and reach the cluster's lamps, channels, scenes and inputs; they are
  compiled on the device and can be dry-run.
- Gear policies: the power-on and system-failure levels, which decide what the light
  does without a controller, are written to every gear on request and, once that is
  switched on, after every successful scan, with exceptions per device.
- Active/standby redundancy. The two units arbitrate roles on the DALI line (DiiA Part
  351) and replicate configuration over HTTP.
- Firmware updates over Ethernet: the controller pulls the image from a URL and rolls
  back if the new image does not prove itself healthy.
- A status screen on an SSD1306 OLED with four pages, rotation and a screen saver,
  set at runtime, and runtime counters (DALI, bus, network, memory, operations, input
  devices, HCL, rules, MQTT, WebSocket, cluster) at `/api/v1/stats`.

**Cluster**
- Up to eight nodes on one Ethernet segment, each a controller or an active/standby
  pair, act as one lighting system. They talk directly over UDP broadcast, with no
  broker between them
  ([ADR-035](documentation/architecture/decisions/ADR-035-cluster-of-installations-over-udp.md)).
  The cluster is off until a node is given a cluster name and switched on, and every
  node must run the same firmware version.
- A channel is a numbered record whose parts are DALI groups on the nodes' lines; a
  cluster scene's parts are their DALI scenes. A command to either reaches every node,
  and each node with a part executes it on its own line. What one node executes — a
  command to a group whose part sends, to all lamps when the node sends to all, or a
  recall of a scene whose part sends — is forwarded to the cluster for each source the
  node forwards: the operator and Home Assistant by default, HCL and rules once enabled.
  Once the foreign master is enabled, the wire's owner forwards what it hears another
  master send.
- A virtual lamp marked as a cluster lamp can be commanded from any node. Lamp and
  channel state and input-device events travel between nodes.
- Control → Cluster edits channels and scenes, with their parts and lamps on every node,
  as one draft with one Apply; an edit to another node's record, parts or lamps is
  relayed to that node over HTTP and tracked as an operation.
- In Home Assistant each node publishes its own entities. One node, the face, also
  publishes the cluster's channels and scene selector, and the next live node set to
  show the cluster takes over when it falls silent
  ([ADR-037](documentation/architecture/decisions/ADR-037-every-node-publishes-its-own.md)).
- What is built is in [`status.md`](documentation/product-design/status.md) (stage I6,
  in Russian).

**Engineering**
- The whole product stack runs on a desktop against a simulated DALI line, through the
  same composition code as the firmware. Two such hosts form a cluster over loopback,
  and a whole cluster runs on an isolated Linux network segment
  ([`tools/cluster-sim`](tools/cluster-sim/README.md)).
- There are unit tests, crate integration tests on the real bus path, and a black-box
  BDD suite of more than a thousand cucumber scenarios that drive the host stack over
  HTTP, WebSocket and the MQTT broker.
- A hardware-in-the-loop toolkit (`tools/hil`) validates the firmware on real boards,
  including optical tests in which a calibrated USB camera checks what each lamp really
  shows ([below](#hardware-in-the-loop-and-bench-instruments)).

## Web UI

The controller serves this UI from its flash. The screenshots come from two host dev
servers joined as a cluster, each running the same stack on a simulated line.

<table>
  <tr>
    <td width="50%"><img src="documentation/images/ui-dashboard.webp" alt="Dashboard with DALI bus health, bus load and adapter counters"></td>
    <td width="50%"><img src="documentation/images/ui-virtual-lamps.webp" alt="Virtual lamps with their bindings, Home Assistant and cluster switches, level and colour"></td>
  </tr>
  <tr>
    <td align="center">Dashboard: bus health, load and counters</td>
    <td align="center">Virtual lamps: bindings, cluster flag, live state</td>
  </tr>
  <tr>
    <td width="50%"><img src="documentation/images/ui-device.webp" alt="Device card of a DT8 colour-temperature gear with its level, colour temperature and status"></td>
    <td width="50%"><img src="documentation/images/ui-scene.webp" alt="Scene matrix with per-lamp level and colour temperature"></td>
  </tr>
  <tr>
    <td align="center">A device card: DT8 colour temperature, level, status</td>
    <td align="center">A scene: per-lamp level and colour, desired against applied</td>
  </tr>
  <tr>
    <td width="50%"><img src="documentation/images/ui-hcl-schedules.webp" alt="List of HCL schedules with their targets and next point"></td>
    <td width="50%"><img src="documentation/images/ui-hcl-curve.webp" alt="HCL day curve of level and colour temperature with its points"></td>
  </tr>
  <tr>
    <td align="center">HCL schedules</td>
    <td align="center">An HCL day curve anchored to sunrise and sunset</td>
  </tr>
  <tr>
    <td width="50%"><img src="documentation/images/ui-cluster.webp" alt="Control → Cluster with a channel open: its group parts on two controllers, their lamps and how many are lit"></td>
    <td width="50%"><img src="documentation/images/ui-rules.webp" alt="Rules editor: a rule document, the list of rules with when each last fired, and the live input-events panel"></td>
  </tr>
  <tr>
    <td align="center">A cluster channel: its parts on two controllers</td>
    <td align="center">Rules: one text document, compiled on the device</td>
  </tr>
</table>

## Hardware

| Part | Role |
| --- | --- |
| [Waveshare ESP32-P4-ETH](https://www.waveshare.com/esp32-p4-eth.htm) | Main board: dual-core RISC-V ESP32-P4, 32 MB PSRAM, 32 MB flash, 100 Mbit Ethernet (no radio) |
| Waveshare PoE Module (B) | Optional: powers the board from the Ethernet cable |
| Waveshare Pico-DALI2 | DALI transceiver on the board's Pico-format 2×20 header |
| SSD1306 0.96″ 128×64 I²C OLED | Status screen |
| 2-pole 5.08 mm pluggable terminal block (2EDGV header + 2EDGK plug) | External DALI connector |
| 3D-printed enclosure | Five parts on a TS35 DIN rail |

The line also needs a DALI bus power supply.

| Signal | ESP32-P4 GPIO | Header |
| --- | --- | --- |
| DALI TX (the Pico-DALI2 inverts it) | 14 | pin 9 / Pico GP6 |
| DALI RX | 17 | pin 5 / Pico GP3 |
| DALI high-voltage receive tap (unused, never driven) | 18 | pin 4 / Pico GP2 |
| OLED SDA | 33 | — |
| OLED SCL | 32 | — |

The pin map lives in
[`crates/dali2rust-bsp/src/esp32p4/pins.rs`](crates/dali2rust-bsp/src/esp32p4/pins.rs).

### Enclosure

- FreeCAD model: [`hardware/enclosure/dali2rust-case.FCStd`](hardware/enclosure/dali2rust-case.FCStd),
  driven by a `Params` spreadsheet.
- STEP, STL and 3MF files for each part and for the assembly are in
  [`hardware/enclosure/export/`](hardware/enclosure/export/).
- The body is printed in ABS-GF. The part that carries the DIN-rail catch spring is
  printed in unfilled ABS or ASA.

<table>
  <tr>
    <td><img src="hardware/photos/parts.jpg" alt="Printed enclosure parts, the OLED in the front cover and the ESP32-P4-ETH"></td>
    <td><img src="hardware/photos/parts-with-dali-phy.jpg" alt="Enclosure parts with the Pico-DALI2 mounted under the main board and the DALI plug"></td>
    <td><img src="hardware/photos/assembly-open.jpg" alt="The board stack seated in the body, with the PoE module and the DALI terminal block"></td>
  </tr>
  <tr>
    <td align="center">Printed parts and the main board</td>
    <td align="center">With the Pico-DALI2 and the DALI plug</td>
    <td align="center">Board stack in the body</td>
  </tr>
</table>

## Architecture

### The system

<p align="center">
  <img src="documentation/images/system-overview.excalidraw.svg" alt="System overview: clients on the local network, the Oxidali controller, the DALI line with gear, input devices, other masters and an optional standby, and the other Oxidali nodes of a cluster, reached over UDP in one Ethernet segment" width="100%">
</p>

### Inside the controller: components and what they do

Everything that wants to change the world publishes a typed command on an in-memory
bus. Exactly one worker owns each command kind: only `DaliWorker` touches the wire, and
only the registry worker writes the registry.

<p align="center">
  <img src="documentation/images/firmware-components.excalidraw.svg" alt="Firmware components: ingress modules, the cluster among them, publish typed commands on a bounded bus; the cluster reaches other Oxidali nodes over UDP and HTTP; workers own the DALI wire, the registry, the table of rooms, operations, state fan-out and the display; the PHY interrupt drives the Pico-DALI2" width="100%">
</p>

The cluster sits on the same bus as one more module. Its sender and receiver carry
commands, records, state and input events between controllers over UDP, and its relay
hands an edit to the node that owns the record. Each runtime slice is a crate of its
own: the DALI worker, registry, operations, state fan-out, display, HCL, poller,
WebSocket hub, MQTT bridge, rules, rooms, redundancy, OTA, button firmware update and
cluster. The crates and
their roles are listed in [01 §Crates](documentation/architecture/01-overview.md#crates).

### One request, end to end

```mermaid
sequenceDiagram
  autonumber
  participant C as Client
  participant H as HTTP handler
  participant B as Bus
  participant W as DaliWorker
  participant L as DALI line
  participant F as State-fanout projector
  participant R as Registry worker
  participant O as WebSocket / MQTT

  C->>H: PUT /api/v1/adapters/{adapter_id}/virtual-lamps/{lamp_id}/target-state
  H->>H: validate, build a typed command
  H->>B: publish (never blocks)
  B->>W: route to the owner
  W->>L: forward frames inside a transaction
  L-->>W: answer, silence or collision (retried)
  W->>B: applied event + confirmation
  B-->>H: confirmation into the request's slot
  H-->>C: 200 (409 refused by a gate or superseded, 503 undelivered or failed, 504 on timeout)
  B->>F: applied event
  F->>B: runtime update command
  B->>R: commit (the only writer)
  R->>B: runtime-state-changed event
  B->>O: fan-out
  O-->>C: WebSocket frame, MQTT state
```

On the host, the same composition runs over a simulated transport: the BDD suite over
`MockDaliTransport` with scripted answers, the dev server below over `SimDaliTransport`,
a model of real gear. The architecture documents start at
[`documentation/architecture/01-overview.md`](documentation/architecture/01-overview.md),
and the decisions behind them are the [ADRs](documentation/architecture/decisions/README.md).

The system and component drawings are Excalidraw SVGs with the scene embedded: open one at
[excalidraw.com](https://excalidraw.com) to edit it.

## Quick start

macOS on Apple silicon is the tested host. The host triple `aarch64-apple-darwin` is
written into the `justfile` (`default_host`) and the cargo aliases. On another host,
pass `default_host=<triple>` to `just` and put your triple in the `cargo run` commands;
the `cargo bdd` alias keeps the Apple one, so run the suite with `just bdd`.

### Prerequisites

```bash
git clone https://github.com/ishergin/oxidali.git && cd oxidali
# Rust itself: https://rustup.rs
rustup toolchain install    # the nightly and components rust-toolchain.toml pins, host builds included
cargo install ldproxy espflash --locked
brew install just    # or: cargo install just --locked
```

ESP-IDF v5.5.3 and its tools, the libclang bindgen uses among them, are downloaded by
the first firmware build into `.embuild/` and need `git` and Python 3. Node.js 22 is
needed to rebuild the web UI and by the merge gates (`just verify`, `just ci`); the built
UI is committed.

### 1. Run it without hardware

The composed product stack on a simulated line (nine DT6 and DT8 gear and one
unaddressed unit), serving the committed web UI at http://127.0.0.1:8080/:

```bash
DALI2RUST_WEB_DIST_GZ=crates/dali2rust-firmware/assets/web \
  cargo run --target aarch64-apple-darwin -p dali2rust-adapters --example host_dev_server
```

```bash
curl http://127.0.0.1:8080/api/v1/health
```

The server's stdin is a console that plays a foreign master and a wall panel: `press`,
`release`, `event`, `foreign`, `occupancy`, `unplug`, `plug`. Set `DALI2RUST_DEV_SERVER_FLEET=bench` for a full
64-address line. Two such servers on one machine form a cluster over loopback; the
variables are in
[10 §Host dev server](documentation/architecture/10-build-release-and-tooling.md#host-dev-server).
To work on the UI with hot reload, see [`web/app/README.md`](web/app/README.md):

```bash
cd web/app && npm ci && npm run dev    # http://localhost:5173, proxies /api to :8080
```

### 2. Run the tests

```bash
just check     # type-check every host crate, test targets included
just test      # unit and integration tests
just bdd       # the black-box BDD suite
just ci        # everything a change must pass: clippy, tests, BDD, gates, ESP type-checks
```

`just verify` and `just ci` type-check and test the web UI too, so run
`(cd web/app && npm ci)` once before them.

### 3. Build and flash the firmware

```bash
cargo fw                 # build the ESP32-P4 image
just p4-isr-iram-check   # check the linked interrupt path
```

For an installation, follow the [flashing runbook](tools/hil/README.md#flashing).
`hil flash` checks the embedded UI, build settings and linked image. Provision a new
board over the wire. After DHCP assigns an address, open the IP shown on the OLED
at `http://<address>/`. Use the device hostname only where it resolves on your LAN.
The controller checks the request host and has no login. Keep it on a trusted network.

For later updates, the [Firmware screen](documentation/product-design/web-ui/firmware.md)
accepts the URL of an application image that the controller can download.

## Hardware-in-the-loop and bench instruments

[`tools/hil`](tools/hil/README.md) is a pytest suite that drives a real controller on a
real DALI line and checks every effect through an oracle that does not trust the
firmware's own report:

- the controller's REST and WebSocket API and its serial console;
- a second DALI master on the same line (for example a Wiren Board WB-MDALI3) as an
  independent sniffer and a foreign master;
- **optical tests**: a USB camera looks at the lamps, a calibration finds each lamp in
  the frame, and the tests check that every lamp switches on and off, that brightness
  rises strictly with the level, that RGB primaries and 2700 K / 6500 K come out as
  commanded, and that a group recall, a scene, an HCL schedule or a Home Assistant
  command reaches the light itself;
- the second controller of an active/standby pair;
- outside the pytest suite, a live Home Assistant, which a script checks for the
  cluster's acceptance and, with a go-ahead per run, changes
  ([`CLUSTER_HA.md`](tools/hil/CLUSTER_HA.md)).

Each tier needs only its own instruments, and the runbook says how to run without each
one. Every session snapshots the controller's configuration and the light and restores
them afterwards. The runbook, with what a bench needs, the configuration and
the first run, is [`tools/hil/README.md`](tools/hil/README.md).

Beside the toolkit sits [`tools/dali-gear-sim`](tools/dali-gear-sim/README.md), the
**gear emulator**: the redundancy pair's second ESP32-P4, borrowed for a session, answers
on the shared line as a fleet of virtual control gear (DT6, DT8 Tc, DT8 RGB+Tc) while
drawing a single bus load. Tests drive gear that is nobody's light: target states, groups,
scenes, HCL, the commissioning search, a poller sweep and a registry near its ceiling.
Every boot starts with no fleet until the toolkit names the short addresses the real lamps
hold, and nothing is stored. It runs the shared `dali2rust-gear-model` crate, the same
model as the host simulator, and the HIL toolkit drives it over its serial console.

The firmware cannot judge its own transmit timing, and no independent receiver is
installed. [`tools/dali-arbiter`](tools/dali-arbiter/README.md) specifies one, the **wire
witness**: a receive-only board that records raw pulse widths with the RMT peripheral and
compares our frames with a reference master's frames in the same capture. Its firmware
targets an ESP32-C6 and is not ported, no such board exists, and `hil/arbiter.py` is its
decoder.

## Roadmap

Open work, stage by stage, is in
[`roadmap.md`](documentation/product-design/roadmap.md) (in Russian).

- **The cluster on hardware**: the acceptance of stage I6 on two boards on a real line
  ([roadmap](documentation/product-design/roadmap.md), in Russian).
- **Several DALI adapters** on one controller, each with its own `DaliWorker`.
- **Adapter proxy**: permitted commands forwarded between the adapters of one controller
  ([design](documentation/product-design/runtime-modules/dali-proxy/README.md), in Russian).

Beyond the roadmap:

- **A Linux service with a Pico DALI endpoint, deferred.** The same stack as a Linux
  daemon (it already runs on a host), attached over USB or Ethernet to a DALI
  coprocessor: an RP2350 (Pico 2) with PIO on the Pico-DALI2. The coprocessor keeps bit
  timing, settling windows, collision detection and frame capture; the host keeps the
  application. It also allows a host-based standby, such as a wall panel
  ([ADR-019](documentation/architecture/decisions/ADR-019-standby-dali-endpoint.md)).

## Repository layout

| Path | What it holds |
| --- | --- |
| `crates/` | The Cargo workspace; `dali2rust-firmware` is the only production composition root |
| `tests/dali2rust-bdd/` | The cucumber BDD suite, black-box over HTTP, WebSocket and the MQTT broker against the composed host stack |
| `web/app/` | The web UI embedded in the firmware |
| `web/design-system/` | A design card for every screen and component |
| `hardware/enclosure/` | The DIN-rail enclosure: the FreeCAD model and its exports |
| `hardware/dali-button/` | The bus-powered DALI button: its board, production files and firmware |
| `tools/hil/` | The hardware-in-the-loop test toolkit |
| `tools/dali-gear-sim/`, `tools/dali-arbiter/` | The gear emulator (the pair's second ESP32-P4) and the specification of a wire witness (ESP32-C6, not ported; no board exists) |
| `tools/cluster-sim/`, `tools/debug/` | Cluster scenarios on host nodes over an isolated Linux network segment; a core-dump decoder |
| `scripts/` | The merge-gate scripts `just verify` runs and their budgets, plus build, release and measurement helpers |
| `documentation/` | Architecture, decision records and the product design |

## Documentation

- [`documentation/README.md`](documentation/README.md) is the map: the as-built
  architecture, the ADRs, and the product design (REST API, bus contracts, runtime
  modules, web UI). The product-design package is written in Russian.
- [`CLAUDE.md`](CLAUDE.md) holds the rules for contributors and coding agents:
  architecture boundaries, threading, testing, contracts and merge gates.
- [`tools/hil/README.md`](tools/hil/README.md) is the bench runbook.

The IEC 62386 standards and DiiA specifications are not included. They are sold by the
IEC and the DALI Alliance.

## Contributing

Changes land through pull requests; how to prepare one, including a web UI change, is in
[`CONTRIBUTING.md`](CONTRIBUTING.md). New behaviour starts with a failing BDD scenario,
and `just ci` must be green before a change lands. The rules are in
[`CLAUDE.md`](CLAUDE.md); the recipes for adding a command, an endpoint or a worker are
in [`11-extension-recipes.md`](documentation/architecture/11-extension-recipes.md).

## License

The software is licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE)), or
- MIT license ([`LICENSE-MIT`](LICENSE-MIT)),

at your option. The hardware design files in [`hardware/`](hardware/) (the enclosure
model and its exports, the button board) are licensed
under the CERN Open Hardware Licence Version 2 – Permissive
([`hardware/LICENSE`](hardware/LICENSE)).

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.

The product-name table in `web/app/public/dali-products.json` ships empty: the DiiA
product database is not redistributed here.

DALI and DALI-2 are trademarks of the DALI Alliance. This project is not affiliated with
the DALI Alliance, and the firmware is not DALI-2 certified.
