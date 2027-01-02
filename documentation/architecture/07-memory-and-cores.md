# 07 Memory and Cores

Where memory comes from on the ESP32-P4, what may live where, how task stacks are sized
and gated, why the httpd stack is a budget, and which task runs on which core.

Scope: internal SRAM versus PSRAM, stacks, core placement, reading memory at runtime.
Crash triage and coredumps → [`../reference/debugging.md`](../reference/debugging.md);
flash, XIP and cache discipline → [08](08-dali-phy-and-transport.md); threading rules →
[02](02-runtime-and-threading.md); sdkconfig keys → [10](10-build-release-and-tooling.md).

## The pools

- The P4 has 768 KB of internal L2MEM, 32 MB of in-package PSRAM and 32 MB of flash. The
  image executes from PSRAM ([ADR-025](decisions/ADR-025-phy-interrupt-above-critical-sections.md)).
- **Internal SRAM is the scarce resource.** 128 KB of L2MEM is the L2 cache
  (`CONFIG_CACHE_L2_CACHE_SIZE`, and 128 KB is the smallest choice) and IRAM is carved
  from the same region, so the internal heap is roughly 575 KB. Its consumers are the
  stacks that must stay internal, ESP-IDF and its drivers (the EMAC DMA ring among
  them), and small allocations, C and Rust alike.
- The internal floor after boot is a property of each release; the bench gates the free
  internal heap at each named boot stage
  ([`tools/hil/README.md`](../../tools/hil/README.md) §Run validity).
- The failure at the bottom is not "out of memory". A plain allocation falls back to
  PSRAM; what fails is what must be internal — a task stack, DMA, TLS. On a build whose
  httpd stack is internal, `httpd_start` then fails with `ESP_ERR_HTTPD_TASK`, an abort
  and a boot loop with no network surface to diagnose it from. Every byte a change adds
  to the boot path is weighed against that.

## Placement

- `CONFIG_SPIRAM_MALLOC_ALWAYSINTERNAL` is 16 KiB: a plain C allocation below it is
  internal, above it PSRAM. On the XIP image the firmware's allocator
  (`dali2rust_bsp::rust_heap::CountingAllocator`) puts every Rust object from 256 B in
  PSRAM first and leaves smaller ones internal first
  ([ADR-028](decisions/ADR-028-task-stacks-in-psram-on-the-xip-image.md));
  `DALI2RUST_RUST_HEAP_INTERNAL=1` restores ESP-IDF's size rule for Rust too, where a
  multi-KiB record behind a plain `Box` lands in internal SRAM.
- The HTTP router with its handlers, and the bridges and read models they and the WebSocket
  snapshots answer from, are many small objects that live as long as the image. The
  composition builds them under `rust_heap::small_objects_in_psram()`: until its guard
  goes, whatever the task that opened it allocates goes to PSRAM first at any size. Without
  it every new endpoint takes internal SRAM for good. Nothing on the wire's path is built
  under it, and a host test bounds what the router holds from outside it.
- The network stack is in PSRAM: lwIP allocates there first, and each received frame is
  copied there as it leaves the EMAC ring
  ([ADR-029](decisions/ADR-029-network-buffers-in-psram-and-a-measured-receive-ring.md)).
  The ring itself, 34.5 KB, is internal because the driver's DMA requires it.
- Multi-KiB plain-data records go to PSRAM explicitly through
  `dali2rust_bsp::psram::PsramBox`. Registry tables are pre-sized to the product limits,
  so each is one allocation above the threshold, lands in PSRAM and never rehashes.
  Capacity in PSRAM is free; capacity in internal SRAM is what runs out.
- The cluster's caches of other nodes are such records, placed once at the worker's start
  and never persisted. The lamp cache holds a slot per node, each with a double-buffered
  state set and info set of 64 lamps: 18,816 B a node and 150,536 B placed, which
  `MAX_LAMP_CACHE_BYTES` bounds in a test. The lamp announcer keeps its last sent and its
  next state and info sets in PSRAM as well. The input cache holds two sets of 32 devices
  × 32 instances and the last eight events of the board's run for each node slot, about
  37 KiB a node and under 300 KiB for all eight, a ceiling its size test holds.
- The cluster sender's own state is placed in PSRAM when its thread starts, and the block
  round keeps the offers of its take-back, one held record per number of the block, in a
  PSRAM scratch it fills in place, so no turn of the sender holds either on its stack.
- A relayed write is a fixed-size job of about 680 B — a path of at most 64 B and a body
  of at most 512 B, a longer one refused `413` — built on the httpd stack and boxed, so it
  lands in PSRAM; the queue holds at most eight. The request and the neighbour's answer are
  vectors from 256 B, PSRAM first, and the answer is cut at `MAX_FETCH_BYTES`.
- Internal only, allocated by name: everything the PHY interrupt touches
  ([ADR-003](decisions/ADR-003-isr-owned-phy.md)) and anything a driver needs in internal
  memory. Rust atomics and mutex data may live in PSRAM on the XIP image — the P4's
  atomic operations work there from both cores, and the boot self-test
  `DALI2RUST_PSRAM_ATOMIC_SELFTEST` checks it on the device.
- An allocation that must be internal and is large asks for it with
  `heap_caps_malloc(MALLOC_CAP_INTERNAL)`; a plain allocation that size would land in
  PSRAM.
- A stack's home is chosen at spawn (`dali2rust_bsp::esp_thread::StackHome`,
  [ADR-028](decisions/ADR-028-task-stacks-in-psram-on-the-xip-image.md)): internal;
  PSRAM always, for a task that never touches flash (the UART log writer, the slice
  reload); or PSRAM on the XIP image, for every thread that never maps flash — the
  workers, the httpd task, the watchers, boot hydration. `DALI2RUST_STACKS_INTERNAL=1`
  keeps the last kind internal.
- What rules a PSRAM stack out is mapping flash, not writing it. On the XIP image a
  program, erase or read over SPI1 leaves the cache on; `esp_mmu_map` and `esp_mmu_unmap`
  turn it off on both cores even there and assert that the caller's stack is internal.
  `esp_partition_mmap` maps, and so do `esp_ota_begin`, `esp_ota_end`,
  `esp_ota_set_boot_partition`, `esp_ota_mark_app_valid_*` and
  `esp_ota_get_{state,boot}_partition`. The OTA adapter refuses those calls by name on a
  PSRAM stack; the update and boot-verify threads keep internal stacks for them.
- Internal stacks stay for what carries the wire's timing — the DALI worker, the DALI
  sniffer, the bus task — and for `main` and every ESP-IDF task.
- Stream rather than buffer: HTTP responses have no full-body buffer, and the
  persistence flush reuses one small chunk buffer ([06](06-registry-and-persistence.md)).

## Building large values

- Allocate first, initialise in place: a multi-KiB record is never built on a worker
  stack. `PsramBox::new(T)` takes `T` by value, so the caller's frame holds two copies
  before a byte reaches PSRAM. Records are built with `PsramBox::new_with` and an
  in-place initialiser (`PhysicalDeviceRecord::init_empty`); the by-value constructor
  exists only in tests, and a section above `MAX_INLINE_INIT_TEMP_BYTES` (2 KiB) owes its
  own in-place default. Stack-footprint tests hold all three.
- A derived `Clone` builds its copy on the stack, field temporaries included, even when
  the result goes into a fresh allocation: up to twice the value's size in one frame. A
  large view is therefore built in place in its allocation and never copied onto a task
  stack, and only a view small enough to land on any stack may be `Copy`. Size tests hold
  both.
- On a worker stack a multi-KiB field is moved with `mem::swap`, never cloned into
  place.
- A helper that builds a large value for a caller on a tight stack (route wiring on
  `main`, the diagnostics and stats DTOs for the WebSocket worker) is `#[inline(never)]`:
  inlined, its frame is added to the caller's for the caller's whole body. The two DTOs
  are filled in place in a `Box` (`*_dto_into`), never returned by value.
- What a value weighs, it weighs in every frame that hands it on. The inputs of the workers
  therefore go down the composition in a `Box`, `esp_thread` boxes the body of a thread it
  does not join before the spawn's own layers, and the WebSocket worker boxes the state of
  a lamp before it serializes it.
- The standard slice sorts keep their scratch in their own frame: 4 KiB for `sort*`
  (driftsort), up to 48 elements for `sort_unstable*`. Firmware code calls no stable std
  sort: it orders its lists, which product limits bound, with the in-place, stable
  `dali2rust_platform::small_sort::insertion_sort_by` or, where the order of equal
  elements cannot matter, with `sort_unstable*`. A `BTreeMap` (a `serde_json::Map`
  included) collected from an array or an iterator runs the same stable sort, so one is
  filled with `insert`.

## Stack classes

A class is chosen by what the thread does, not by inheritance; where its stack lives is
the spawn's `StackHome` (§Placement). Constants live in `dali2rust_bsp::std_thread_stack`
unless named.

| Class | Size | For |
| --- | --- | --- |
| `HYDRATION_WORKER` | 48 KiB | One-shot boot hydration, joined; `registry-reload`, started by the first slice import (import, replication) or re-read of a held slice, and kept |
| `HTTPD_TASK_STACK_BYTES` (adapters) | 20 KiB | The one httpd task |
| `OTA_UPDATE_STACK` | 16 KiB | One update, spawned fallibly when it starts |
| `COMMAND_WORKER_STACK` | 12 KiB | Deep executors: DALI worker, rules worker, rooms worker |
| `STATE_WORKER_STACK` | 10 KiB | Workers that own state and build views: registry, operation tracker |
| `EVENT_WORKER_STACK` | 8 KiB | Workers that route small payloads: projector, sniffer translator, apply orchestrator, HCL, poller, WebSocket, MQTT, replication, `button-update`, the cluster's `cluster_tx` and `cluster_rx`, whose datagram buffers are in PSRAM, and its `cluster_relay` runner, started at the first relayed write and kept; the boot verifier; the `ws-client` senders (`SENDERS_PER_CLIENT_SLOT` for each client slot) and `ws-reader` runners (one for each client slot and `READER_SLOT_HEADROOM` more) of the WebSocket clients ([02](02-runtime-and-threading.md)), kept once started |
| `RING_CONSUMER_STACK` | 8 KiB | Ring and driver pollers: `dali-sniff`, IP watcher |
| `DISPLAY_WORKER` | 6 KiB | Display worker, SNTP watcher |
| `ARBITRATION_WORKER_STACK` | 4 KiB | Arbitration probe worker |
| `OTA_LISTENER_STACK`, `ARBITRATION_SUPERVISOR_STACK`, `CENSUS_STACK` | 3 KiB | Permanently idle or once-a-minute tasks |

- A task that idles for the whole uptime — a listener, a supervisor, a feature that is
  off by default — gets the smallest class; the work it triggers runs on a thread
  created for the occasion.
- The bus task and the confirmation bridge use 8 KiB constants local to their crates, and
  the UART log writer a 4 KiB one (`console.rs`); `main` has the sdkconfig's 12 KiB for
  the composition boot and returns afterwards, so that stack is freed; the census repeats
  the low-water mark it left with. The census thread
  carries the heartbeat. `mqtt_task` is sized by the bridge (`TASK_STACK_BYTES`); ESP-IDF
  allocates it internal.

## The stack census is a gate

- Every task's high-water mark is logged once a minute (the census, [02](02-runtime-and-threading.md)),
  and the bench gates each task against its stack budget
  ([`tools/hil/README.md`](../../tools/hil/README.md) §Run validity).
- A breach is answered by making the path shallower, not by growing the stack.
- A mark only grows while its task lives, so a long boot reads deeper than a short one and a
  budget taken from a run is the deepest seen, never the task's peak: a later breach by tens
  of bytes is first read as a deeper run, not as a change in the code.
- `StackLowWater` (`dali2rust-bsp::stack_probe`) names the path the census cannot: a
  worker that holds one samples it as it runs and tags the sample with what just ran. The
  registry worker tags a turn with its payload kind; the WebSocket worker tags each branch:
  the event fan-out, the cluster frames, the sniffer and log flushes and each snapshot, with
  its channel.
- The census line (`task stack hwm (B free…): <task>=<bytes> …`), the boot-stage lines
  (`boot heap [<stage>]: internal free=…`, `internal heap before httpd: free=…`) and the
  heap-census lines (`boot heap census|sizes|top|spans|rust|large [<stage>] …`) are parsed by the
  bench's validity section and `hil corpus`: reword one, or rename a stage, together with
  `tools/hil/hil/validity.py`, `tools/hil/hil/heap_census.py`, `tools/hil/hil/corpus.py`
  and `boot_heap_budget.txt`. Each chunked census line carries its own index and the
  number of chunks, because the log queue drops a line rather than blocking, and a
  dropped line must read as inconclusive and not as a smaller tally.
- Measure a change's frame depth on the linked image before flashing, not after
  (`scripts/measure_stack_frames.py` reads every stack adjustment of a function, not only
  the first `addi sp`, resolves a frame held in a register (`lui` + `addi`), and adds a
  prologue the size-optimised build outlined into an `OUTLINED_FUNCTION_*` fragment).
  With `--path <function>` it prints the deepest static call path below a function: it
  names where the depth is, but it is no bound — it does not follow indirect calls (trait
  objects, the `log` facade) and it counts error branches the census never runs. A budget
  moves only on a census.

## The httpd stack is a budget

- Every handler runs on the one httpd task and builds its response there.
- A response is a resource, not a dump. When a view grows, the resource splits: physical
  devices are read as a summary list, a device core, attribute sections chosen with
  `?sections=`, and bank coverage.
- A container serializes its children one at a time inside `serialize` rather than
  holding them all. Each child is built in its own `#[inline(never)]` frame and borrows
  its values from the view instead of copying them out: the size-optimised build does not
  reliably share one slot between two temporaries of a function, even sequential ones.
- The full physical-device view is off every read-port trait
  ([06](06-registry-and-persistence.md)), so a handler cannot reach it: a compile error,
  not a review convention.
- Size ceilings on views and DTOs are tests. Raising a ceiling is not the fix; moving
  the stack size needs a bench high-water measurement first.
- On the XIP image the stack is in PSRAM (`task_caps`) and nothing is reserved; the task
  never maps flash — the running OTA slot comes from the reading taken at boot and after
  each update ([08](08-dali-phy-and-transport.md)).
- On a build without XIP the stack must be one contiguous internal block.
  `HttpdStackReserve` takes it, plus headroom for `httpd_start`'s own allocations, early
  in boot before the worker fleet fragments the heap, and releases it immediately before
  `httpd_start`.

## Workers read narrow views

- A worker that reads the registry on its own stack does so through a narrow port of
  small `Copy` views (poll targets, lamp capabilities, policy cells, Home Assistant
  publish views); the REST-shaped views, which allocate owned strings per row, are never
  in that port's trait bounds.
- The display worker's stack is 6 KiB, so it never holds a registry view; a fat view is
  not made safe by being read quickly. It reads a small `Copy` sample: the registry's
  counts, the poller's settings and the adapter gate come from `display_sample_parts`
  under one read lock, so one screen shows one instant; the cluster node comes from one
  `glance()` of `ClusterPresenceReadPort`, its mode, number, split-pair fault and
  heard-of-known counts read under one lock from one roster, never the whole own status
  or a node view; everything else on the screen is an atomic load, assembled in
  `dali2rust-adapters/src/runtime/display_source.rs`, so the display crate depends on no
  other runtime.

## Cores

- Two cores, FreeRTOS SMP ([02](02-runtime-and-threading.md)).
- The DALI PHY interrupt is allocated from the main task and runs on core 0.
- Pinned to core 1, away from the interrupt: the heartbeat, census and heap diagnostics
  thread and the UART log writer.
- Everything else, httpd and lwIP included, is unpinned. The heartbeat reports where
  the interrupt and httpd actually run (`cores: dali_isr=… httpd=…`).
- `controller.cpu` on `/api/v1/stats` and the heartbeat's `cpu load:` line say how busy
  each core was over the last second and over the busiest one since boot
  (`dali2rust-platform::cpu_load`, sampled by the heartbeat through
  `dali2rust-bsp::cpu_load`): the share of the second its idle task did not run. An
  interrupt counts with whatever it interrupted, so the ones that land on an idle core do
  not show, the DALI PHY interrupt on core 0 among them. The kernel accounts the idle task
  at every tick, so the figure lags by a millisecond.

## Reading memory at runtime

- `GET /api/v1/stats` reports internal free, largest block, minimum ever, total and
  allocated-block count, and the PSRAM-dominated free heap. The serial heartbeat reads
  the same `HeapStatsPort` (`dali2rust-platform::heap`, ESP implementation in
  `dali2rust-bsp::heap_stats`), so the two cross-check. Host builds report `null`, and
  the web UI hides the block.
- The firmware's global allocator (`dali2rust_bsp::rust_heap::CountingAllocator`) counts
  the Rust heap by placement: live and peak bytes in internal SRAM and in PSRAM on
  `/api/v1/stats`, and the internal bytes by size class on the heartbeat's `rust heap:`
  line. Everything else on the internal heap is C: IDF, lwIP, drivers, task stacks.
- Largest block, total and block count are boot-stage figures from a heap walk, and so is
  the census below, so a boot stage walks the internal heaps more than once; nothing walks
  them at runtime ([02](02-runtime-and-threading.md)).
- The same stages carry a census of the used internal blocks: a power-of-two bucket
  histogram, an exact count per allocation size up to about 1 KiB, and each internal
  heap's used share, walked with `heap_caps_walk` into a PSRAM table
  (`dali2rust-bsp::heap_census` holds the tally and its lines,
  `::heap_walk` the walk). It prices the hypotheses about the unattributed internal bytes
  against each other, and names an owner only where the heap itself can: the first
  `LARGE_SLOTS` used blocks past the exact table are kept with their address and the rest
  only counted, and a kept block whose range holds a task's stack start carries that
  task's name. The other large blocks are placed by the stage that first shows them, which
  is why the census also runs before and after the Ethernet bring-up and after the
  persistence store and the DALI transport, ahead of the composition. The bench report
  lists each large block under the first stage whose large-block table is whole (every
  line arrived, nothing past the table, the walk neither cut nor raced), and each
  top-table size that grows by `ARRIVAL_MIN_BYTES` or more between two neighbouring
  stages whose top table arrived whole from a walk neither cut nor raced; a size absent
  from a full earlier top table is counted as a lower bound. A stage that reached the log
  and is left out is named; one missing from the log is not, so the stage list above the
  table is part of the reading. Its header repeats the block
  count `heap_caps_get_info` saw before and after the walk, so a stage whose heap moved
  underneath is read as raced rather than reconciled. Beside it the stage logs the Rust
  heap's live internal bytes by size class, which is what separates the C share from ours:
  the allocator counts requested bytes where the walk counts rounded blocks, so the
  subtraction is close and not exact. The walk holds each heap's own lock, so it carries a
  hold budget: a traversal that outruns it is cut and says so, and the per-heap hold is
  logged beside the tally. That hold is the wall time others wait, so it counts the PHY
  interrupt service that runs above the critical section
  ([ADR-025](decisions/ADR-025-phy-interrupt-above-critical-sections.md)) — which is why a
  hold overruns its budget by about one service, and why the same block count reads a
  different hold from stage to stage. Its lines are not written at the stage — the records wait in PSRAM
  and the heartbeat spells a few per tick, because the console queue drops a line rather than
  blocking and a boot-time burst is the producer's to pace (ADR-007).
- The internal minimum falls at runtime as well as at boot — an update, WebSocket
  clients and bursts of requests each take internal SRAM while they last, and a started
  `ws-client` sender keeps its task's share until reboot. The heartbeat
  prints `internal SRAM low-water` with the Rust heap's share each time the minimum
  drops below 12 KiB, and the bench gates the minimum at session end
  (`runtime_heap_budget.txt`).
- Boot cost is logged per stage (composition start, around hydration, around the OTA
  worker, after the workers, before httpd); those are the stages
  `boot_heap_budget.txt` gates. The census's own earlier stages are not on that ladder.
