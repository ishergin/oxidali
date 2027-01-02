# 10 Build, release and tooling

How the workspace is built, versioned, configured and flashed, and which gates a change
passes before it merges.

Scope: toolchain, cargo configuration, the justfile, the firmware image (version, knobs,
sdkconfig, partitions), the web UI chain, merge gates and the comment policy. Test and
BDD conventions → [05](05-testing-and-bdd.md); updates over the network →
[ADR-024](decisions/ADR-024-ota-over-ethernet.md); the bench runbook →
[`tools/hil/README.md`](../../tools/hil/README.md).

## Toolchain and cargo

- `rust-toolchain.toml` pins one upstream nightly for every build, host builds included,
  with `rust-src`, which `[unstable] build-std` needs to build `std` for the tier-3
  target `riscv32imafc-esp-espidf`; `rustup toolchain install` installs it with its
  components. bindgen takes libclang from the ESP-IDF tools the first firmware build
  installs.
- No workspace `[build] target`, and every build and alias names its triple — an alias
  without one builds a second copy of the workspace into `target/debug` (the cargo
  limitations behind this: [ISSUE-147](../product-design/known-issues.md)). The aliases
  are `cargo fw` (build), `cargo flash` (build, flash with `espflash` and
  `partitions-p4.csv`, monitor) and `cargo bdd`. The host triple is literal in
  `[alias]` and in the justfile's `default_host`; another host edits both.
- `[env]` forces `MCU = esp32p4` and `ESP_IDF_SDKCONFIG_DEFAULTS = sdkconfig.p4.defaults`
  (`force = true`): otherwise a variable already in the shell wins, and a stale one builds
  for the wrong die. `ESP_IDF_SYS_ROOT_CRATE` (the crate being built),
  `ESP_IDF_VERSION` and `ESP_IDF_TOOLS_INSTALL_DIR` stay overridable. `hil flash` reads
  that block line by line, so each entry stays on one line as `KEY = "value"` or
  `KEY = { value = "…", force = true }` with `value` first.
- `--cfg espidf_time64` matches the `libc` crate's `time_t` to ESP-IDF 5's 64-bit one.
- `-Zub-checks=no` leaves the undefined-behaviour checks out of the firmware: the standard
  library's unsafe preconditions and the compiler's pointer and enum checks. Each code
  generation unit carries its own copy of them and of their messages, about a quarter of
  the image, and with them it outgrows an OTA slot. Debug assertions and overflow checks
  stay ([02](02-runtime-and-threading.md) §Panics). Host tests run with the checks, so the
  price is the `unsafe` of ESP-only code, which no host test executes. Fewer code generation
  units shrink the image too, but they move worker stack depth and the interrupt's calls.
- ESP-IDF is pinned to v5.5.3: `esp-idf-hal` 0.46.2 does not compile against v5.5.5, and
  `embuild` below 0.33.2 cannot parse its tool list. Move it between bench experiments,
  never inside one.

## ESP32-P4-ETH rev 3.x

For a Waveshare ESP32-P4-ETH with 32 MiB flash and silicon revision v3.1 through
v3.99, build with `cargo --config .cargo/eth-v3.toml fw --locked`. This layers
`sdkconfig.eth-v3.defaults` over the normal P4 settings. Use a separate worktree
for this profile so its generated SDK config and firmware artifacts stay together.
The DALI GPIO assignments and the partition table are shared with the default
ETH build.

## justfile

| Group | Recipes |
| --- | --- |
| Host | `check`, `test` (`--all-targets` over `scripts/host_crates.txt`, so no doc-tests), `quick <crates…>` (check all, test the named crates and BDD), `clippy` (`-D warnings`), `clippy-pedantic-advisory`, `fmt` (manual; rustfmt is no gate — wrap only lines you touch) |
| BDD | `bdd` (`bdd_shards=N` over N processes), `bdd-check`, `bdd-stage`, `check-stage-clean` |
| Gates | `verify`; `ci` = clippy, test, bdd, verify, `esp-check`, `gear-sim-check`, `button-fw-check`; `contracts-check`; `verify-release` (the maintainer's sync state: UI bundle, pushed cards) |
| Firmware | `esp-check` (clippy on the P4 triple, denying only an undocumented `unsafe`), `p4-fw-build`, `p4-isr-iram-check`, `p4-fw-flash` |
| DALI button | `button-fw-check`, the workspace of `hardware/dali-button/v4b/firmware`: its host tests, those of its instruments that need only Python and a C++ compiler, the product image with and without NFC, the bootloader, and clippy on the chip's target, denying warnings and an undocumented `unsafe` |
| Other | emulator `gear-sim-check` / `gear-sim-isr-iram-check`; `gc`, `gc-status`; `hil-preflight`, `hil-smoke`, `hil-default`, `hil-slow` |

- `just ci` before a commit lands and after anything that moves a contract, a wire order
  or ESP-only code; `just quick` is the inner loop. `ci` never links the firmware.
- `check` and `clippy` cover test targets too, because test doubles are what breaks
  unseen. There is no destructive HIL recipe: that tier runs one test at a time, by hand.
- Host test time is launch time, not test time: `just gc` sweeps stale `.o` files and
  `just gc-status` counts them (the macOS mechanism: ISSUE-147).
- The `p4-fw-flash` recipe names a local USB port; the installed boards are flashed with
  `hil flash` ([runbook](../../tools/hil/README.md#flashing)).

## Firmware version

- `crates/dali2rust-firmware/build.rs` derives `<major>.<minor>.<commit count>+<8-char
  sha>`, adding `.dirty.<MMDDThhmm>` (UTC) when tracked files differ from the commit and
  `.unknown` when `git status` fails; without git it is `0.1.0+unknown`. A clean build
  has no stamp, so a commit always rebuilds to the same version.
- `/api/v1/health`, `/api/v1/controller`, Home Assistant's `sw_version` and the boot log
  report it, threaded from the composition root through
  `build_router_with_bus_and_transport`; `hil flash` checks it against the image it wrote
  ([runbook](../../tools/hil/README.md#flashing)).
- Any `rerun-if-*` line replaces cargo's default, so the script declares its inputs: the
  firmware `src`; git `HEAD`, branch ref, `packed-refs` and `logs/HEAD` (via
  `git rev-parse --git-path` for worktrees, and only if they exist — a missing path
  counts as changed); and `crates`, `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`,
  `sdkconfig.p4.defaults`, which `.dirty` speaks for.

## Build-time knobs

Read with `option_env!`, which records each name in the crate's dep-info; cargo rebuilds
the crate when one changes, so a knob needs no build-script edit. A flag knob is `1` or
`0` (unset or empty keeps its default); any other value fails the build (`flag_knob`).
`hil flash` builds for itself: pass knobs to it, and check the flip reached the binary.

| Knob | Effect |
| --- | --- |
| `DALI2RUST_DALI_RETRY_MAX_ATTEMPTS`, `_BACKOFF_MS`, `_JITTER_MS` | Unit retries and backoff after `Collision` / `BusBusy` / `ForeignInWindow` |
| `DALI2RUST_DALI_QUERY_CONTENTION_RETRY` | Retry a query's `NoAnswer` when foreign activity was seen; `hil flash` requires `1` |
| `DALI2RUST_DALI_QUERY_CONTENT_CONFIRM`, `_MAX_SAMPLES` | Bounded re-reads of contended idempotent queries; `hil flash` requires `1` |
| `DALI2RUST_DALI_DISCOVERY_STEP_RETRIES` | Discovery verify and random-address retries |
| `DALI2RUST_DALI_TARGET_SEQUENCE_RETRIES` | Re-runs of a target-state sequence after `bus_contended` |
| `DALI2RUST_PHY_ISR_LEVEL` | `3`, `4`, `5` (default): PHY interrupt level; `3` is the driver rollback path |
| `DALI2RUST_PERSIST_DISABLE` | `1`: no slice store — no flash writes, no hydration; diagnosis only |
| `DALI2RUST_HEAP_CHECK_S` | Heap-integrity sweep period from the heartbeat; absent or `0` = off |
| `DALI2RUST_HEAP_CENSUS_HOLD_US` | Per-heap hold the boot-stage heap census may take before it cuts that heap's walk; the default is about a tick, and the late stages need it raised to come out whole ([07](07-memory-and-cores.md) §Reading memory at runtime) |
| `DALI2RUST_STACKS_INTERNAL` | `1`: every stack that would be in PSRAM on the XIP image stays internal, httpd reserve included ([ADR-028](decisions/ADR-028-task-stacks-in-psram-on-the-xip-image.md)) |
| `DALI2RUST_ETH_RX_INTERNAL` | `1`: received frames stay in the EMAC driver's internal buffer instead of a PSRAM copy ([ADR-029](decisions/ADR-029-network-buffers-in-psram-and-a-measured-receive-ring.md)) |
| `DALI2RUST_RUST_HEAP_INTERNAL` | `1`: Rust allocations keep ESP-IDF's internal-first placement instead of PSRAM from 256 B ([ADR-028](decisions/ADR-028-task-stacks-in-psram-on-the-xip-image.md)) |
| `DALI2RUST_PSRAM_ATOMIC_SELFTEST` | `1`: at boot both cores race atomic increments on one PSRAM word and log `psram atomics self-test: ok` or `FAILED` |
| `DALI2RUST_ESP_VERBOSE` | Verbose ESP-IDF component logs |

## sdkconfig.p4.defaults

The only baseline. The generated
`target/riscv32imafc-esp-espidf/debug/build/esp-idf-sys-*/out/sdkconfig` is the authority
(Kconfig may clamp silently), and a change is proven only by a flash: a wrong value can
abort the boot where no `cargo check` sees it. Experiments layer on top
([`sdkconfig.experiments/`](../../sdkconfig.experiments/README.md)).

| Key | Value | Why |
| --- | --- | --- |
| `PARTITION_TABLE_CUSTOM_FILENAME` | `../../../../../../partitions-p4.csv` | relative to esp-idf-sys's CMake project dir |
| `ESP32P4_SELECTS_REV_LESS_V3` | `y` | the dies are revision v1.3; without it the image will not boot below v3.0 |
| `SPIRAM_MALLOC_ALWAYSINTERNAL` | `16384` | smaller allocations stay internal ([07](07-memory-and-cores.md)) |
| `SPIRAM_XIP_FROM_PSRAM` | `y` | flash writes open no cache-off window ([ADR-025](decisions/ADR-025-phy-interrupt-above-critical-sections.md)); costs a boot copy and ~4,5 MB of PSRAM |
| `SPIRAM_TRY_ALLOCATE_WIFI_LWIP` | `y` | lwIP's pbufs, segments and control blocks come from PSRAM first; the EMAC DMA ring is allocated internal by the driver whatever this says ([ADR-029](decisions/ADR-029-network-buffers-in-psram-and-a-measured-receive-ring.md)) |
| `MBEDTLS_EXTERNAL_MEM_ALLOC` | `y` | a TLS session's buffers (16 KiB in, 4 KiB out) live in PSRAM; ESP-IDF's default puts them in internal SRAM |
| `MQTT_USE_CUSTOM_CONFIG`, `MQTT_OUTBOX_DATA_ON_EXTERNAL_MEMORY` | `y` | messages the broker has not acknowledged wait in PSRAM; the custom block's other defaults equal the built-in ones |
| `FREERTOS_GENERATE_RUN_TIME_STATS` | `y` | the kernel adds up each task's time at every switch, by `esp_timer`; the idle tasks' share is `controller.cpu` ([07](07-memory-and-cores.md) §Cores) |
| `ETH_RMII_CLK_INPUT`, `_CLK_IN_GPIO` | `y`, `50` | the PHY feeds REF_CLK into GPIO50 |
| `ETH_DMA_BUFFER_SIZE`, `ETH_DMA_RX_BUFFER_NUM`, `ETH_DMA_TX_BUFFER_NUM` | `768`, `30`, `15` | a full frame in two descriptors: 15 full frames or 30 small ones on receive, 34.5 KB internal; sized against `network.rx_ring_overruns_total` ([ADR-029](decisions/ADR-029-network-buffers-in-psram-and-a-measured-receive-ring.md)). Kconfig takes 3–30 buffers per ring and 256–1600 bytes, 64-aligned on the P4, and replaces a value out of range with its default without a word |
| `ETH_TRANSMIT_MUTEX` | `y` | one mutex against silent frame corruption when several tasks transmit |
| `LWIP_STATS` | `y` | the httpd slow-socket line reads lwIP's TCP and link counters to tell "sent and lost" from "never sent" |
| `LWIP_TCP_SND_BUF_DEFAULT`, `_WND_DEFAULT` | `23040` | 16 × MSS keeps fast retransmit reachable; no window scaling on a wired LAN; the buffers are in PSRAM ([ADR-029](decisions/ADR-029-network-buffers-in-psram-and-a-measured-receive-ring.md)) |
| `LWIP_TCP_RECVMBOX_SIZE` | `18` | window / MSS + 2: a smaller mailbox refuses the rest of the window and the sender waits for a retransmit |
| `LWIP_TCP_OOSEQ_MAX_PBUFS` | `4` | out-of-order segments held per connection; with lwIP in PSRAM ESP-IDF's default would be unbounded |
| `LWIP_MAX_SOCKETS` | `20` | httpd's `max_open_sockets` ([02](02-runtime-and-threading.md)) + its 3 internal descriptors — below that `httpd_start` fails and the boot aborts — plus one each for MQTT, the cluster's datagram socket, the standby's config pull, the OTA client, the cluster relay and a cluster port change that binds the new socket before it closes the old, and one spare |
| `LWIP_UDP_RECVMBOX_SIZE` | `32` | the cluster's socket holds a burst from seven neighbours — commands sent twice, info, lamp and input pages — until `cluster_rx` reads it; ESP-IDF's default of 6 drops the rest in silence ([ADR-035](decisions/ADR-035-cluster-of-installations-over-udp.md)) |
| `FREERTOS_HZ` | `1000` | short sleeps park instead of spinning ([02](02-runtime-and-threading.md)) |
| `ESP_MAIN_TASK_STACK_SIZE` | `12288` | `main` runs the composition boot and returns; the heartbeat runs on the census thread, and `main`'s stack is freed |
| `ESP_SYSTEM_EVENT_TASK_STACK_SIZE` | `3072` | the event loop task runs the Ethernet and IP handlers, well under a kilobyte deep |
| `ESP_COREDUMP_ENABLE_TO_UART`, `FREERTOS_WATCHPOINT_END_OF_STACK` | `y` | post-mortem ([debugging](../reference/debugging.md)) |
| `HTTPD_WS_SUPPORT` | `y` | without it `/api/v1/ws` is not a WebSocket route |
| `HTTPD_QUEUE_WORK_BLOCKING` | unset (off) | the WebSocket handler queues socket closes from the httpd task itself; a blocking queue would wait on its own task |
| `GPTIMER_ISR_CACHE_SAFE` | `y` | the level-3 rollback's driver alarm keeps firing with the cache off |
| `ESP_PANIC_HANDLER_IRAM` | `y` | a panic with the cache off still prints instead of a bare watchdog reset |
| `BOOTLOADER_APP_ROLLBACK_ENABLE` | `y` | an image that never marks itself valid is rolled back; a DEBUG-level bootloader does not fit below `0x8000` |

## Partitions (`partitions-p4.csv`)

| Name | Offset | Size | Rule |
| --- | --- | --- | --- |
| `nvs` | `0x9000` | 64 KB | never initialised ([08](08-dali-phy-and-transport.md)) |
| `otadata` | `0x1A000` | 8 KB | below 16 MB, or the bootloader ignores it |
| `ota_0`, `ota_1` | `0x20000`, `0x620000` | 6 MB each | below 16 MB, or an update started from the slot faults; empty `otadata` boots `ota_0` |
| `storage` | `0xC20000` | 4 MB | persistence slices and, in the 128 KiB below the 16 MB line, the buttons' firmware package ([06](06-registry-and-persistence.md)); never moves (that orphans every virtual-lamp binding) |

There is no `phy_init`: the board has no radio, and ESP-IDF 5.5.3 registers its PHY
component without sources on the ESP32-P4 (`components/esp_phy/CMakeLists.txt`), so nothing
looks the partition up; an ESP-IDF move re-checks that file. Nothing executable or
selectable goes above `0x1020000`. `espflash`, given this table, refuses to build an image
larger than a slot and prints how full the slot is, so `hil flash` stops before anything is
written; the controller refuses one too, when the server announces its length.
Changing the table takes a wired flash.

## Embedded web UI

- The UI ships in flash: `bash scripts/build_web_ui.sh` builds and gzips `web/app` into
  `crates/dali2rust-firmware/assets/web/` (committed, so `cargo fw` needs no Node). A pull
  request carries sources only; the maintainer rebuilds the bundle when syncing a release.
  `scripts/verify_web_mirror_fresh.sh` compares it with `web/app`: `hil flash` refuses a
  stale bundle (`--allow-stale-ui` builds with the previous one), and `just
  verify-release` and an advisory CI job on `main` report it. The product-name table (`dali-products.json`) ships empty; a gitignored
  `crates/dali2rust-firmware/assets/local/dali-products.json.gz` replaces it in the image
  when present. A new bundle file needs a row in the firmware's `src/web_assets.rs` (or
  the fallback silently serves `index.html` in its place), in `MANIFEST_FILES` of
  `build_web_ui.sh` and in the host dev server's `asset_route` and `load_web_assets`; no
  gate checks the dev server's copies.
- `/assets/*` is served immutable for a year and `index.html` no-cache, so the
  `?v=<bundle hash>` that `build_web_ui.sh` stamps on every `/assets/` reference is the
  bundle's only freshness mechanism.
- Every bundle file is stored gzipped and always served as stored, with
  `Content-Encoding: gzip`, whatever the request's `Accept-Encoding`.
- `scripts/web_ui_sources_fingerprint.sh` fingerprints the `web/app` source set (sources,
  `public/`, the entry HTML, the lockfile, the TypeScript and Vite configs):
  `build_web_ui.sh` records it beside the bundle and `verify_web_mirror_fresh.sh` compares.
- Every screen and component has a card in `web/design-system/`, written in the same
  change as the UI, with the `:root` block of `web/design-system/tokens.css` inlined
  verbatim. A change to screens, components or `app.css` that leaves the look as it was
  carries the commit trailer `UI-Design: unchanged` instead. The design language the
  cards and the app share is in [`web-ui/README.md`](../product-design/web-ui/README.md).
- A card is changed in place to show the design as it is: its body is the current look
  and it keeps, in the present tense, why the design is so; why it changed, what it
  replaced and when go in the commit, never in the card.
- The maintainer pushes the cards, when syncing, with the Artifact tool to the design
  system "dali2rust Web UI", a Claude artifact of the Design System type whose address is
  `DESIGN_SYSTEM_URL` in `scripts/verify_design_system_pushed.sh`. The card
  `web/design-system/<path>` is the artifact's `project/<path>`, byte for byte and served
  as `text/plain`. The owner edits there, so the push lists the artifact's files first and
  compares their hashes with `.pushed.sha256`, never replaces the system, and publishes
  only the drifted cards, with a `lastChange` in the index `project/design-system.json`.
  It reads them back, and only after the read-back matched runs
  `scripts/verify_design_system_pushed.sh --stamp`. The page's own clean-up moves the
  cards to other paths and breaks this mapping, so it is not run.

## Merge gates (`just verify`)

A missing tool fails its gate (`DALI2RUST_SKIP_JSCPD=1`, `DALI2RUST_SKIP_TSC=1` are the
explicit opt-outs), and no gate keeps its own crate list. The `scripts/*budget*.txt`
files only go down; the function-length and clone gates fail on a budget file that is
missing, empty or not an integer, and on a count below their budget. The bench's own
budgets are in the [HIL runbook](../../tools/hil/README.md). The interrupt's flash check needs a linked
image, so it is not here, nor in `just ci`: `p4-isr-iram-check` fails on a red or
unchecked image, and `hil flash` refuses one unless told `--allow-red-isr`.

- A new host-buildable crate is added to `scripts/host_crates.txt` only — the one list
  that `just check` / `test` / `clippy`, the pedantic advisory and every gate with a crate
  scope read, the scripts through `host_crates.sh` and `host_crates.py`. The ESP-only
  firmware crate and the BDD crate stay out of it, named in the workspace manifest's
  `[workspace.metadata.dali2rust] not_host`; `host_crates.py` fails when the list and the
  workspace members disagree.
- The 40-line rule is measured on production code: `verify_fn_length.sh` runs clippy on
  `--lib` targets, so unit-test modules, integration tests and the BDD crate are outside
  it. `verify_fn_length_esp.py` finds ESP-only code by the literal
  `target_os = "espidf"` in a file, by `#[cfg(target_os = "espidf")] mod name;` on its
  declaration, by the `esp_idf.rs` / `esp_ws.rs` file names, or by the firmware, BSP,
  gear-emulator (`tools/dali-gear-sim/src`) and button-firmware
  (`hardware/dali-button/v4b/firmware/src`) paths; a module gated any other way is
  measured by neither gate.
- The button's firmware is a cargo workspace of its own that no gate above compiles:
  `button-fw-check` does, in `just ci` and in the host job of the GitHub workflow.

| Script | Holds |
| --- | --- |
| `verify_contracts_codegen.sh` → `verify_native_contracts.sh` | `msg/` + `postcard` only; no FlatBuffers or byte round-trip builders |
| `verify_docs.py` | every markdown link resolves; size caps (`scripts/doc_size_caps.txt`); no dated text; no passage of 40 words repeated between documents |
| `verify_issue_ids.py` | every issue number cited in a tracked or new text file or file name — `ISSUE-NN`, `issueNN` in an identifier — resolves to one issue-registry row, and only the registry cites a closed one |
| `verify_bdd_ids.sh`, `verify_bdd_coverage.sh` (+ tree policy, `verify_bdd_stages.py`), `verify_room_cases.py`, `verify_bdd_layers.sh`, `verify_no_bdd_production_hooks.sh`, `verify_test_layers.sh` (+ `verify_duplication.sh`) | [05](05-testing-and-bdd.md) |
| `verify_runtime_boundaries.sh` | no `#[path]` in a host crate, the firmware, the BDD crate or the gear emulator; fixed composition file set |
| `verify_fixed_bus_guardrails.sh` | no `String`/`Vec`/`serde_json::Value` in bus messages, no JSON in registry state; no crate but `dali2rust-views` and `dali2rust-api` lists `serde_json` outside its dev-dependencies |
| `verify_comments.py` | no comment outside the one-line markers; budget `scripts/comment_budget.txt` |
| `verify_imports_at_module_level.py` | no `use` inside a function body, over the same trees as `#[path]` and the button's firmware |
| `verify_spawn_sites.py` | every std thread start in non-test source — a call of the `esp_thread` or gear-emulator spawn helper, or a direct `std::thread` — has its line in `scripts/spawn_sites.txt` under a literal task name, every line has its call, a `host` line sits in code compiled off ESP-IDF only, and thread-per-occasion lines stay within a small cap ([02](02-runtime-and-threading.md)); tasks ESP-IDF creates itself, such as esp-mqtt's task per connect, are out of its reach |
| `verify_web_assets.sh` | every embedded file present, `tsc -b`, UI tests |
| `verify_web_classes_styled.py` | every `web/app` class has a CSS rule |
| `verify_design_vocabulary.py` | every card's `:root` is the one in `tokens.css`; every class a card uses has a rule; a card's only dates are ones its mocked UI shows, each with its time, and none in a comment; `web/app` speaks card vocabulary; a `var()` without a fallback names a custom property its card or `web/app` declares |
| `verify_ui_follows_design.sh` | a visual `web/app` change since `origin/main` changes a card, or declares `UI-Design: unchanged` |
| `verify_fn_length.sh`, `verify_fn_length_esp.py` | no function over 40 lines, host, ESP-only and button-firmware code |
| `verify_counter_surface.py` | counter names agree across spellings ([04](04-contracts-and-api-bridge.md)) |
| `verify_ts_dto_mirror.py` | every serialized or deserialized DTO under `dali2rust-views`' `http/` and `ws/` and `dali2rust-api`'s `http/`, and every struct the table names elsewhere with the structs it reaches, has the field names of its `web/app/src/api/types.ts` interface, nested ones and the type arguments of a generic wrapper included; an `Option` field serialised as `null` is nullable in TypeScript; the pairs, the shapes it cannot read and the recorded drift are in `scripts/ts_dto_mirror.txt`, and the drift budget only goes down |
| `verify_read_surface.py` | every read-payload block reaches a screen: rendered, or the clock its delta column keys on |
| `verify_rest_docs.py` | every route the router serves and every error code the API answers is named in a REST resource document, and every documented route is served |
| `verify_outcome_names.py` | every outcome name the source writes where it reaches a 32-byte error message fits it whole; the limit is read from `FixedText32`. It reads the arguments of the calls that build a message (`SemanticDaliError`, registry rejections and confirmations, compact error payloads, paced-cell outcomes), the `message()` and `outcome()` tables, `(ErrorCode, name)` tuples, the `let` that binds such an argument, and the arguments of any function whose own parameter reaches one of these. A name assembled at run time, or carried by a struct field, a closure or a macro, is not seen; `--root` points it at another tree |
| `scripts/test_*.py` (`unittest`) | the unit tests of the scripts themselves (`measure_stack_frames.py`'s frame arithmetic) |

## Comments

- Source comments are banned except one-line markers: `// SAFETY:` (and `/// # Safety`
  plus one line on a public `unsafe fn`), `// sleep-ok:`, `// busy-wait-ok:`, a BDD
  step's `// <ID list>`, and a citation such as `// IEC 62386-102 §9.4`. Tool directives
  pass too: a shebang, `# shellcheck …`, a Gherkin `# language:`, sdkconfig's
  `# CONFIG_… is not set` and `// @ts-expect-error`.
- Rationale lives in this directory and the ADRs; a workaround for an external defect in
  [`known-issues.md`](../product-design/known-issues.md).
- An `#[allow(…)]` carries `reason = "…"` instead of a comment; `just clippy` denies one
  without it, and an `unsafe` block without `// SAFETY:`, which `just esp-check` also
  denies in the code only the P4 triple compiles.
- `scripts/verify_comments.py` enforces it; `--strip <paths>` removes violations and
  leaves a file alone if its tokens would change. A branch that conflicts with the strip
  takes its own version and re-runs `python3 scripts/verify_comments.py --strip <paths>`.

## Host dev server

`cargo run --target aarch64-apple-darwin -p dali2rust-adapters --example host_dev_server`
composes the product stack through `build_router_with_bus_and_transport` on
`SimDaliTransport` and serves it over HTTP. Its options are the example's, read from the
environment; they map onto `StackOptions` in `dali2rust_adapters::host_node`, which the
example and `crates/dali2rust-adapters/tests/cluster_host_nodes.rs` both use; an empty
value is an unset one, and a refused combination stops the server with exit code 2.

| Variable | Effect |
|---|---|
| `DALI2RUST_DEV_SERVER_ADDR` / `PORT` | HTTP address; default `127.0.0.1:8080`, `PORT` alone binds `127.0.0.1:<PORT>`. |
| `DALI2RUST_WEB_DIST_GZ` | Web UI bundle; default `web/app/dist-gz`, written by `scripts/build_web_ui.sh`. |
| `DALI2RUST_DEV_SERVER_FLEET=bench` | 64 simulated gear instead of the demo bus's; its three button devices stay. |
| `DALI2RUST_DEV_DATA_DIR` | Persistence in this directory (`FileSliceStore`, one file per slice); without it nothing survives a restart. One directory per instance. |
| `DALI2RUST_DEV_NODE_MAC` | Makes the server a cluster node: a decimal node index `0`–`255`, which becomes the last octet of `02:da:11:00:00:xx`, or a unicast MAC `aa:bb:cc:dd:ee:ff`. The node reports that MAC as its network link, at `127.0.0.1` unless `DALI2RUST_DEV_NODE_ADDRESS` names another address. Two nodes need two MACs. |
| `DALI2RUST_DEV_CLUSTER_PEER_PORT` | With the MAC, and only with it: the other node's cluster port on `127.0.0.1`. |
| `DALI2RUST_DEV_NODE_ADDRESS` | With the MAC, in place of the peer port: this node's address and prefix on a real segment, `a.b.c.d/8`–`/30`. The node reports that address, binds the production `UdpClusterLink` and sends to that subnet's broadcast address only, never to the limited one; an address no interface of the host holds stops the server, and a prefix shorter than the interface's sends to a router rather than to the segment. Any number of nodes on one isolated segment then form a cluster ([`tools/cluster-sim`](../../tools/cluster-sim/README.md)). |
| `DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT` | With the MAC, and only with it: the port a relayed write reaches the neighbour's REST on (the board's relay uses `80`). |

The stdin console plays the wire's other side
([ADR-014](decisions/ADR-014-gear-model-and-second-dali-endpoint.md)): `press D I`,
`release D I`, `event D I NAME` (a gesture the button recognised itself, such as `short_press`),
`occupancy D I VALUE INFO` (an event of the occupancy sensor, device 3), `unplug D` and `plug D` (the
input device leaves the line and returns; device 2 is the DB4B), `controller D on` and
`controller D off` (the application controller of an input device that has one, as device 1
does, answers the arbitration question or is silent), `foreign HEX16` (a foreign
master's frame), `frames` (the 16-bit frames sent since the last `frames`), `trace` (the
controller's own frames of every length, each with the wall-clock microsecond it left the wire,
since the last `trace`), `line on`
and `line off` (the controller's own frames and the answers to them take the time they take on
a real line, the frames of this console take none; off at the start) and `levels` (each simulated gear's level by short address).

**Two cluster nodes on one machine.** A host node binds the production `UdpClusterLink` to
`127.0.0.1:<the settings' port>` and sends to `127.0.0.1:<peer port>`
(`LoopbackPairBinder`), so no datagram leaves the loopback interface and two nodes need two
cluster ports: the second one sets its `port` over REST. With two different ports a node
does not hear its own datagrams, and a third node has no peer. The relay keeps reaching the neighbour at
the source address presence heard, on `DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT`. The simulated
gear starts empty on every run, so after a restart the registry's applied group
membership no longer matches the simulated gear.

```bash
DALI2RUST_DEV_SERVER_ADDR=127.0.0.1:8080 DALI2RUST_DEV_DATA_DIR=/tmp/dali-node0 DALI2RUST_DEV_NODE_MAC=0 DALI2RUST_DEV_CLUSTER_PEER_PORT=47811 DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT=8081 cargo run --target aarch64-apple-darwin -p dali2rust-adapters --example host_dev_server
DALI2RUST_DEV_SERVER_ADDR=127.0.0.1:8081 DALI2RUST_DEV_DATA_DIR=/tmp/dali-node1 DALI2RUST_DEV_NODE_MAC=1 DALI2RUST_DEV_CLUSTER_PEER_PORT=47810 DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT=8080 cargo run --target aarch64-apple-darwin -p dali2rust-adapters --example host_dev_server
```

Build once before starting both, so the two `cargo run`s do not build at the same time.
Each prints its address, the web UI line, its persistence directory and
`cluster node: mac 02:da:11:00:00:0N at 127.0.0.1, datagrams to 127.0.0.1:<peer port>,
neighbour REST on port <port>`. Then join them and open each UI at `http://127.0.0.1:8080/`
and `http://127.0.0.1:8081/` (Cluster in the sidebar):

```bash
curl -X PATCH http://127.0.0.1:8080/api/v1/cluster -d '{"enabled":true,"cluster_name":"hall","node_number":0}'
curl -X PATCH http://127.0.0.1:8081/api/v1/cluster -d '{"enabled":true,"cluster_name":"hall","node_number":1,"port":47811}'
```

When each has listened its round, both `GET /api/v1/cluster/status` show
`"block": "settled"` and the other node `"heard": true`.

## Beside the workspace

- [`tools/dali-gear-sim`](../../tools/dali-gear-sim/README.md), the gear emulator for the
  pair's second ESP32-P4, is its own cargo workspace, layered on the root's sdkconfig and
  partition table; its README states what `gear-sim-check` and `gear-sim-isr-iram-check`
  prove ([ADR-014](decisions/ADR-014-gear-model-and-second-dali-endpoint.md)).
- `hardware/enclosure/` models the DIN-rail enclosure; the `Params` spreadsheet in
  `dali2rust-case.FCStd` is its source of dimensions.
