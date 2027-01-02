# 02 Runtime and Threading

How the composed stack runs on FreeRTOS: which tasks exist, how a worker waits, what the
single HTTP task may do, how logging stays non-blocking, and what nothing may do while
the DALI wire is live.

Scope: the task model and its blocking rules. The PHY interrupt and the task↔ISR
boundary → [08](08-dali-phy-and-transport.md); stack sizes, memory placement and core
placement → [07](07-memory-and-cores.md); bus routing → [03](03-bus-and-backpressure.md);
registry locking → [06](06-registry-and-persistence.md).

## Tasks

- Every `std::thread` is a FreeRTOS task. Each runtime crate ([01](01-overview.md))
  owns the spawn function of its workers and the composition starts them
  (`SpawnedWorkers` in `dali2rust-adapters`). The MQTT bridge and the OTA listener are
  optional: absent when composition wires no client or the build cannot update itself.
  The WebSocket fan-out always runs, spawned last because it samples the read models.
- The cluster worker always runs, as two threads: `cluster_tx` waits on the bus inbox
  with `recv_timeout` until the next pulse slot or info page is due, binds and unbinds the
  link and sends, one info page per turn with a gap between pages; `cluster_rx` blocks in
  `ClusterLink::receive` with a timeout, takes the link from `cluster_tx` over a channel,
  learns from that channel closing that the stack is gone, and feeds the info cache under
  its own short lock. Off, without an address or on a standby board it sends nothing
  ([ADR-035](decisions/ADR-035-cluster-of-installations-over-udp.md)).
- A write relayed to another node runs on `cluster_relay`, one `RunnerPool` runner started
  at the first relay and kept. It waits on its queue's condition variable, with a timeout
  only while an unknown outcome is open, sends one request at a time on one connection
  bounded by a 1 s connect timeout and a 4 s deadline, and judges the open unknowns against
  the info cache. The httpd task only checks, queues and answers `202`; no cluster thread
  waits on a neighbour.
- Beside the workers: the bus routing task, the transport's `dali-sniff` drain, the one
  `httpd` task, the UART log writer, the census thread, the IP and SNTP watchers, the
  OTA boot verifier, `registry-reload`, started by the first slice import or held-slice
  re-read and then running the byte check and the reload of every import, and the
  registry worker's re-reads of held slices, on its own stack, and
  the `ws-client` senders and `ws-reader` runners of the WebSocket clients. On the device, each update also
  gets a scoped `ota-run` thread ([stack placement](07-memory-and-cores.md)).
  On the host the OTA listener runs the transfer directly.
- The IP watcher samples Ethernet when the display is ready and on each subsequent
  poll. It remembers only the last address change accepted by the bus. A lease
  acquired during boot and a rejected publication both reach the next check.
- A Rust std thread that is spawned and joined leaves internal SRAM behind on ESP-IDF, so
  work that recurs with traffic runs on long-lived threads from
  `dali2rust_bsp::stack_runner`: the slice import on one `StackRunner`, a WebSocket
  client's sender on a `RunnerPool` runner it holds for its session, the cluster relay on a
  runner of its own; a thread per occasion
  is kept for occasions that stay rare, like an update.
- A new std thread start, through a spawn helper or a direct `std::thread`, needs a literal
  task name and its line in `scripts/spawn_sites.txt`, and an `occasion` line only for an
  occasion that stays rare
  ([10](10-build-release-and-tooling.md) §Merge gates).
- `registry-hydrate` is a one-shot boot thread, joined before any worker starts
  ([06](06-registry-and-persistence.md)).
- The P4 is dual-core and FreeRTOS runs SMP: two tasks, or a task and the PHY interrupt,
  execute at the same instant. Correctness never rests on single-core interleaving.
- The target has no 64-bit atomics; shared counters are `AtomicU32` and wrap.

## How a worker waits

- The primary channel is read with a blocking `recv()` or a bounded `recv_timeout()`.
  Secondary inboxes are drained with `try_recv()` only after the primary wait returns.
  `dali2rust_bus::recv_then_drain` is the single-inbox shape: one bounded wait, then
  whatever that inbox already holds; `wait_then_drain` is the same without a bound, for
  a worker with no work of its own between frames.
- Never a `try_recv()` + `thread::sleep` polling loop. Never `thread::park()` on the main
  thread: `main` hands the heartbeat to the `census` thread and returns; only if that
  spawn fails does the 1 s heartbeat loop run on `main`.
- Idle back-off ≥ 10 ms, heartbeat or keep-alive ≥ 1 s; anything under 1 ms is a busy
  loop.
- A self-paced worker waits on its inbox with a timeout, never on a bare timer: its
  inbox disconnecting is how it learns the stack is gone (see *Bus lifetime*).
- A subscriber with nothing to do does not wake ([03](03-bus-and-backpressure.md)).

## The tick and sub-tick waits

- `CONFIG_FREERTOS_HZ` is 1000, so a tick is 1 ms.
- A sleep shorter than one tick does not sleep: newlib's `usleep` / `nanosleep` call
  `vTaskDelay` only from one tick upward and spin in `esp_rom_delay_us` below it. A
  thread in that state never yields, the idle task on its core never runs, and the task
  watchdog names a task that is not at fault.
- From one tick upward `usleep` lasts at least the time asked for: it repeats `vTaskDelay`
  until that time has passed, so a caller that wakes just after a tick sleeps almost one
  tick more. A poll that owes the wire its next look within a tick parks with
  `vTaskDelay(1)` instead (`SessionHost::park_to_next_tick`); a wait for a known duration
  uses `sleep`.
- Decide with `dali2rust_platform::dali::sleep_parks_the_task(step_ms, tick_ms)`, with the
  tick derived from `configTICK_RATE_HZ`, never by comparing with a literal.
- A deliberate sub-tick spin is marked `// busy-wait-ok:`, never `// sleep-ok:`, so
  searching for the first marker lists every place the firmware spins on purpose (marker
  rules: [05](05-testing-and-bdd.md)).

## Spawning

- Every thread spawns through `dali2rust_bsp::esp_thread`. `spawn_named_stack_in` is for
  boot-time workers and panics if the spawn fails, because an incomplete stack must not
  run. A runner starts with `try_spawn_named_stack_in`. OTA borrows the listener's
  inputs through `run_on_named_stack_in` and joins before the listener continues.
  Both report spawn failures to the caller. Each takes the thread's `StackHome`
  ([07](07-memory-and-cores.md) §Placement); `spawn_named_stack` and
  `try_spawn_named_stack` are the same pair with the stack fixed internal. Work a client
  triggers again and again does not spawn per trigger: it runs on a
  `dali2rust_bsp::stack_runner` runner.
- The FreeRTOS task name comes from the `ThreadSpawnConfiguration` that helper sets
  (truncated to 15 characters). `std::thread::Builder::name` never reaches the task, so a
  thread spawned any other way reads `pthread` in every watchdog dump, coredump and
  census.
- Names are `&'static CStr`, so a spawn allocates nothing the process cannot reclaim.
- The helper registers each thread in the BSP task registry for its lifetime; the
  census reads that table.

## The HTTP task

- `esp_http_server` runs **one** task that `select()`s over every open socket and runs
  each handler inline. `max_open_sockets` (10) sizes the descriptor set, not a pool; its
  bound against the lwIP socket count is in
  [10](10-build-release-and-tooling.md#sdkconfigp4defaults).
- Every millisecond a handler blocks, no other client is served. A mutating request that
  waits for its confirmation holds the task up to `confirmation_timeout_ms` (2000 ms).
  Work that would wait longer moves the wait off the task — accept, answer `202` with an
  operation id ([ADR-012](decisions/ADR-012-async-chunked-config-writes.md)) — rather
  than raising a timeout.
- A handler that publishes several frames shares **one** deadline across them; a fresh
  timeout per frame is forbidden. `publish_batch_and_wait_for_success` is the shape.
- Responses are built on this task's stack, which is a budget
  ([07](07-memory-and-cores.md)).

## WebSocket off the HTTP task

- The upgrade is the handover. `/api/v1/ws` is registered before the wildcard routes
  (`esp_http_server` matches URI handlers in registration order, and `/*` would take the
  upgrade) by `dali2rust-adapters/src/http/esp_ws.rs`; the handler checks Host and Origin,
  calls `httpd_req_async_handler_begin` and gives the request copy to a worker. That call
  raises `for_async_req`, and the server leaves the socket alone from then on: out of the
  `select` set, skipped by the session loop, exempt from the LRU purge. Nothing of that
  connection runs on the httpd task afterwards — not a send, not a read, not a
  subscription change ([ADR-034](decisions/ADR-034-the-websocket-socket-belongs-to-a-worker.md)).
- Two owners, and the frame is the unit. `LWIP_NETCONN_FULLDUPLEX` grants one reader, one
  writer and one closer on a socket, not two writers, and a frame is a header write then a
  payload write. So every outgoing frame — an event batch, a PONG, a CLOSE, a refusal —
  goes through the one path that holds the lock across the pair. A `ws-reader` runner per
  connection blocks on the socket; the `ws-client` sender drains the client's queue.
- The frame codec is ours, in `dali2rust-ws-runtime` above a narrow wire trait, so it is
  host-testable. `httpd_ws_recv_frame` could not come: it reads the second byte and takes
  type and FIN from `httpd_req_aux`, assuming the private `httpd_ws_get_frame_type`
  consumed byte 0; `httpd_req_recv` clamps to `remaining_len`, which an upgrade leaves at
  0. A client frame must be masked, final and within the frame ceiling; a reserved bit, a
  reserved opcode, a 64-bit length, an oversized or fragmented control frame, a
  fragmented data frame, a Continuation frame and a Text frame that is not UTF-8 each
  close the connection. Fragments are never reassembled.
- A client request is parsed into the fields it can carry and nothing else; content no
  field reads is skipped without building a tree and held, by one linear pass, to what a
  `serde_json::Value` would accept, so the client's nesting does not set the `ws-reader`
  stack depth and the answer is the one a tree would give.
- A timeout is idle only before the first byte of a frame. After it the connection fails,
  because reading a fresh header out of the middle of a frame is a desync.
- Teardown is once, by the last owner to let the connection go: a full socket shutdown,
  then `httpd_req_async_handler_complete`. The sender wakes a blocked reader with a read
  shutdown instead of completing under it, since a completed request hands the descriptor
  back and lwIP may reuse its number. `complete` is called off the task by design, and the
  httpd task reaps the session itself; a worker never calls `httpd_sess_trigger_close`,
  which begins with an unlocked walk of the session table. An uncompleted async request
  eventually stops the server accepting connections, so that path costs REST and the web
  UI, not only WebSocket.
- Bounds: sniffer records batched into one frame per 100 ms under a 2048-byte payload
  budget (a byte cap, enforced where the bytes exist; shed records are reported in
  `dropped_since`); a per-client queue bounded by 32 frames and 16 KiB, whichever comes
  first, that drops and tells the client to refetch rather than accumulate; one batch
  bounded by that queue's depth; a client reaped on its first send error; at most four
  clients, each holding a socket for its session.
- The device never sends a WebSocket ping.
- The external defects this avoids are recorded under the workarounds in
  [`known-issues.md`](../product-design/known-issues.md).

## Logging never waits

- A producer reserves one slot of a bounded PSRAM queue with a single `compare_exchange`,
  formats into that slot and publishes it with one release store. Some slots are held
  back for WARN and ERROR. A full queue, or a reservation lost to other producers after
  a bounded number of attempts, drops the line and counts it.
- One writer task on core 1, with its stack in PSRAM, is the only caller of the blocking
  `uart_write_bytes`; it parks on its inbox and feeds the UART driver's TX ring. The
  VFS UART path is not used: it costs a lock and a ring send per byte.
- A Rust panic drains the queue through `esp_rom_printf`.
- If the queue or the writer cannot be created, neither the hook nor the facade is
  installed and the board keeps the ROM console: degraded, never aborted. The
  `console_log_unavailable_total` counter says so.
- Queue, truncation, unavailable and UART-error counters are on `/api/v1/stats`.
- The capture path reaches the log history ring (the WebSocket `logs` channel) only
  through `log_ring::try_global`: `global()` builds the ring through `PsramBox`, which
  logs when PSRAM falls back to internal, so a capture there would re-enter the
  initializer and deadlock.

## No long spinlock holds while the wire is live

- A spinlock held longer than about one tick delays every task that wants it, the
  `dali-sniff` drain publishing the answer table included.
- So nothing at runtime walks the kernel or the heap: no `uxTaskGetSystemState`, no
  `heap_caps_get_info`, `heap_caps_get_largest_free_block` or `multi_heap_get_info`.
  Largest-block figures are taken at boot stages only
  (`EspHeapStats::boot_snapshot`) and later snapshots repeat them.
- How busy a core is comes from the kernel's counter of its idle task, one word read
  without a walk; the heartbeat thread reads both once a second
  ([07](07-memory-and-cores.md) §Cores).
- The task census reads the BSP task registry and asks `uxTaskGetStackHighWaterMark` per
  handle. Threads register as they start and leave as they exit; the kernel's own
  process-lifetime tasks are re-resolved by name on every census; transient tasks
  (`httpd`, `mqtt_task`) publish their own watermark with an instance id and a timestamp,
  so no handle is dereferenced after its task may have died. The table is released
  before the census line is formatted.
- The heap line and the census run once a minute on core 1, away from the interrupt.

## Bus lifetime

- A `BusHost` owns the bus. Dropping it sets a shutdown flag and joins the routing task,
  which drops the subscriber senders it owns; every worker's `recv` then reports
  `Disconnected` and the worker exits.
- A test harness therefore owns its `BusHost` for as long as it publishes.
- Dropping the composed stack stops the bus first and then joins the registry worker, whose
  `Disconnected` turn flushes every dirty slice, and the button update worker; every other slice writer writes before it
  confirms or announces. A stack built next on the same slice store therefore hydrates
  what the old one confirmed.
- `dali2rust-adapters/tests/stack_teardown.rs` counts threads across repeated
  build-and-drop cycles.

## Panics on the device

- The firmware builds `std` with `panic_abort`: a panic resets the chip.
- The flashed image is the dev profile, with debug assertions on in every crate but
  `dali2rust-dali-phy` and the undefined-behaviour checks off in all of them
  ([10](10-build-release-and-tooling.md) §Toolchain and cargo), so a `debug_assert!` on a
  device path resets the chip like a panic. An outcome the wire can produce is mapped to a
  defined value, never asserted.
- Lock poisoning needs an unwinding panic, so it cannot happen on the device.
  `PoisonError` recovery helpers run only in host builds, where they keep one panicking
  test thread from cascading into unrelated failures. Poisoning is not a device failure
  mode.
- Code reachable from a client fails soft: fallible spawns, a closed socket on a bad
  frame, an error response on bad input.
