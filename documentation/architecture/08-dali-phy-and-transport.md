# 08 DALI PHY and transport

How frames reach the DALI wire and come back: the timer interrupt that owns the PHY, the
crate it lives in, the task↔interrupt boundary, the transmit, receive and answer paths,
and why a flash write does not stall any of it.

Scope: bit timing and wire mechanics. Which frames are sent and how answers are read →
[09](09-dali-protocol-rules.md); tasks and spinlock rules → [02](02-runtime-and-threading.md);
stacks and memory → [07](07-memory-and-cores.md); the slice store →
[06](06-registry-and-persistence.md).

## Ownership

- A 104 µs GPTimer alarm (`PHY_TICK_US`) runs `PhyIsrCore::tick`, and only the interrupt
  mutates the PHY state machine (`DaliBitbangPhy`). Task code never calls its methods
  ([ADR-003](decisions/ADR-003-isr-owned-phy.md)).
- Task and interrupt share ISR-safe primitives only: the command cell
  (`AtomicCommandCell`), the answer cell (`AtomicAnswerCell`), SPSC rings (session events,
  sniffer captures) and atomics (idle ticks, frame-active flag, counters).
- The interrupt never allocates, logs, blocks, notifies a task or touches the bus or
  HTTP; consumers poll the rings.
- A bus edge is one volatile write to `GPIO_OUT_W1TS`/`W1TC`, computed at init.
- The Pico-DALI2 inverts TX: a high pad drives the bus dominant. The inversion lives in
  the GPIO implementation (`RegisterGpio`, any `BitbangHal`), never in the FSM. RX is
  configured floating: the adapter drives both levels, and an internal pull-up would lift
  the dominant low toward the VIL margin. GPIO18 (header pin 4) is the adapter's
  high-voltage receive tap and is never configured or driven.

## The interrupt

- The alarm is a CLIC level-5 CPU interrupt of our own: `esp_intr_alloc` with a NULL
  handler (ESP-IDF allocates above level 3 no other way) plus `intr_handler_set`. The
  gptimer driver keeps the timer and allocates no interrupt; the handler clears
  `INT_CLR` and sets `ALARM_EN` again itself (`dali2rust-dali-phy::timer_alarm`)
  ([ADR-025](decisions/ADR-025-phy-interrupt-above-critical-sections.md)).
- Composition checks at boot that the driver's alarm configuration is visible in the
  timer the handler writes, proves the two register writes from task context before
  enabling, reads the installed level back, and sees the tick counter advance within
  5 ms of enabling; any failure fails composition by name.
- Level 5 is above every critical section and above ESP-IDF's level-4 IPC interrupt, so
  the tick may run inside a critical section of its own core. Nothing it touches may be
  protected by one: atomics, SPSC cells, GPIO set/clear, the GPIO interrupt status of the
  receive pin and the timer's registers, plus
  the late-tick probe's lock-free reads of the kernel's per-core words and the interrupted
  frame (below).
- `DALI2RUST_PHY_ISR_LEVEL=3` rebuilds the driver-owned interrupt
  (`dali_phy_alarm_isr`) as the rollback path; the boot log names the level in use.
- The raw path owns timer group 0, timer 0, and read-modify-writes `TIMG0 INT_ENA`
  without a lock (its other bits are timer 1 and the task watchdog), so nothing else in
  the image creates a gptimer or reconfigures the task watchdog at runtime.

## The crate boundary

- Everything the interrupt executes lives in `dali2rust-dali-phy`, and nothing else does
  ([ADR-010](decisions/ADR-010-isr-crate-and-profile-exception.md)). The crate is
  `no_std`, denies the panic, indexing and arithmetic lints, and builds with
  `debug-assertions = false` because those checks are calls into flash; its host tests
  keep them, and `lib.rs` asserts both at compile time. `overflow-checks` stay on, so a
  plain `+` emits a panic call the gate then finds.
- A per-package profile applies where code is instantiated, so nothing ISR-reachable is
  generic over a type defined outside the crate, and no ISR-reachable `pub fn` is
  `#[inline]`.
- What no profile removes stays out of the source: `copy_from_slice`, indexing
  (`get` + `let … else` instead), unmarked arithmetic (`wrapping_add`,
  `saturating_sub`), `esp_idf_svc::hal::cpu::core()` (the hart id is read from the CSR).
  A many-arm `match` can lower to a lookup table in `.flash.rodata`, so result reports
  are `if` chains.
- Interrupt code carries `link_section = ".iram1.dali_phy"`, and
  `scripts/verify_dali_isr_iram.py` proves the result on the linked binary: no CALL, LOAD
  or ADDRESS reference out of the interrupt's IRAM text may land in a flash-mapped section
  (`.flash*`, `.drom*`, `.irom*`), every linked entry point must sit in IRAM, and a run
  that matched no interrupt symbol fails rather than passes. No source review or
  `cargo check` can see these calls; `hil flash` refuses a binary that fails.
- The gate finds interrupt code by the crate name in the mangled symbol, so interrupt
  functions keep Rust mangling (no `#[no_mangle]`): an unmangled one escapes it. A call
  through a function pointer is invisible to it too, so whatever the late-tick probe
  installs as its clock must be IRAM-resident, checked with `nm` on the linked image.
- Decoding stays out of the interrupt: `dali2rust-dali-codec` (Manchester, best-phase
  search) runs in task context with its checks on.

## Transmit

- The task encodes a frame into half-bits and submits it through the command cell with
  the settling it needs (`min_idle_ticks`); the interrupt arms it on the tick the idle
  counter crosses that gate. The counter is preloaded with the line's high run when a
  frame ends, so it measures from the last rising edge, as Tables 20 and 22 do.
- Arming and the opening edge are different ticks: the first level is written
  `TX_ARM_LEAD_TICKS` (3) after the arming tick, whose work would otherwise delay the
  opening edge and shorten the start bit. Work on the transmit-start path is
  timing-critical; move it off that tick rather than make it faster.
- A forward frame's lead listens: a dominant level during it means another master took
  the slot, and the frame steps back unwritten (`TxPollResult::Yielded`) and re-arms from
  the interrupt once the bus is idle. A line inside its start-bit debounce counts as busy.
  An answer's lead does not listen (ADR-030).
- A held or yielded frame is voided when another master's forward frame completes first
  — that command spends the `ENABLE DEVICE TYPE` the frame may depend on (102 §11.7.14)
  and may have rewritten its DTR — and is reported that tick as `SessionEvent::TxVoided`
  (→ `Overtaken`: nothing of ours reached the line; every other refusal of a busy line is
  `BusBusy`).
- While we drive recessive the interrupt samples the line 208 µs after its own edge and then on
  every tick up to its next one, so a foreign pulse shorter than a tick can fall between the
  samples.
  101 Table 23 lets a transmitter ignore such a pulse, but a receiver that it throws off may
  read the rest of our frame as another one: the last 17 bits of a 24-bit device command are a
  valid broadcast level (`FE xx`). The GPIO block latches the receive pin's falling edge in its
  status register with the pin's interrupt left off, so nothing else may configure that pin's
  interrupt. The interrupt clears the latch one tick after its own rising edge and reads it
  with every later sample of the recessive run, one half bit or two: an edge seen there is a
  collision, and the tail is never sent.
- Three phases stay blind. An edge within a tick after our own rising edge is cleared unread.
  An edge in the last tick before our own falling edge counts only if the line is free again
  when that tick ends: a second controller sending the same frame a little ahead of us looks the
  same, and only timestamped edges would tell them apart (gaps §1.9). The transmitter ends with
  the last half bit it holds, so nothing watches the last 0,75 ms of the stop condition.
- The latch proves itself on every forward frame: before each clear it must hold our own falling
  edge. A frame in which it does not is reported once per boot as an error in the log, and a
  dead receiver looks the same; each frame broken off on a pulse the samples missed is a warning.
- A collision is detected while we drive recessive; the interrupt drives the Table 25
  break, releases the line and checks it on the next tick (101 §9.1.4). A line still
  held means another master's break outlasted ours: the frame is reported as `Collision`
  and the controller retries it through the ordinary settling gate. An idle line lets the
  interrupt restart the same frame once, t_RECOVER after the release: the task staged
  that gate with the frame (`TxGates::restart_gate`, drawn in 4,16–4,47 ms so tick
  jitter stays inside 4,0–4,6 ms), and no collision reaches the session. The task stages
  no gate for a frame that repeats the last one sent, the second copy of a send-twice
  pair, which a break splits (101 §9.3) — the retry of a frame that was destroyed repeats
  nothing and keeps its gate; a foreign forward frame before the gate opens
  voids the frame as above. `dali.collision_restarts_total` in `/api/v1/stats` counts the
  restarts.
- A cancel (an exchange the task abandons) drains the held frame and the command cell: a
  frame left in the cell on a busy bus would go out later, outside its transaction. A
  foreign reception voids the held frame but never drains the cell, because a frame
  submitted during a foreign frame is held and goes out after it. Neither touches the
  answer cell.
- The cancel-request word gates new submissions: the interrupt reads it, runs the
  discard, clears it and only then acknowledges — clearing first would let a newer
  submission be erased. A cancel whose acknowledgement the task did not see keeps
  exchange admission closed until the interrupt has applied it, and the verdict already
  decided (`BusBusy`, `Collision`) is reported rather than replaced by a transport error.
- Each exchange opens a new epoch and drains the session ring at its start, so a late
  event of a timed-out exchange is never read as the current outcome. A session event
  carries the epoch its frame was armed under (read at arming, never at push), and
  production code submits with the exchange id it holds (`submit_tx_for`), never with
  `current_exchange()` read back.
- Task-side waits sleep the intervals in which nothing can complete — the frame's own
  time on the wire — instead of polling through them.
- A software reset leaves the pads as they were, and a transmit pad left dominant holds the
  line down until the next image configures it: longer than a system failure, so every gear
  goes to its failure level. `line_release` lets go of the line where software ends the
  image: a shutdown handler before `esp_restart`, which waits for the frame on the wire to
  end, and a linker wrap of `esp_panic_handler`, which runs in IRAM before the core dump is
  printed. `scripts/verify_dali_isr_iram.py` proves on the linked binary that the panic
  entry calls the wrap.

## Receive

- The interrupt oversamples the line; a capture completes after 16 recessive ticks.
- A capture is routed by its length, never by what the session waits for (101 §7.4.4: a
  backward frame is 8 bits). Below `FORWARD_LENGTH_MIN_SAMPLES` it is a backward frame or
  a §8.2.5 violation, and goes to the session if one waits, else to the sniffer. From that
  length up it is a forward frame: it goes to the sniffer, voids a held frame, and reaches
  an open session only as a `ForeignForward` marker.
- The backward window closes at Table 20's 13,4 ms, judged from the interrupt's own
  pre-idle reading; a later frame is foreign. The task takes the line's silence for the
  answer earlier, once Table 20 no longer obliges it to accept one (12,4 ms): it polls once
  a millisecond, and a wait to the end of the window would send the next frame of the
  transaction in the settling time of priority 2, where another master may take the line.
- A reception that began in the window and is still a frame on the wire when the task's
  wait ends is waited out before the window is closed, for at most the span that tells a
  frame from a bus power down. Its capture reaches the session and is named by its
  length like any other, so a forward-length one is a foreign frame; it never yields a
  value, because no conforming backward frame is still on the wire that late.
  `backward_resolved_late` counts the captures that arrived after the wait, and a
  reception that gave none is the incomplete one.
- Every backward window has its own id. The interrupt names it in the frame-sent event,
  and the task closes and reads only that window, so a late close cannot reach a later
  window. The id and how long after our frame a reception began live in one word: the
  interrupt notes the reception once, by compare-and-swap, the task's close takes both at
  once, and the interrupt closes by compare-and-swap too, so a close of its own ends a
  reservation the task it interrupted was holding.
- A capture of 24-bit length (`FORWARD24_LENGTH_MIN_SAMPLES`) is held in the interrupt
  and decoded there one phase per tick (`manchester::BestPhaseSearch`); the drain takes it
  decoded. The other lengths are decoded by the drain.
- A 32-bit frame (105 §7.2) reaches the sniffer as `forward32` and is counted under that
  name, and the bus-unit model reads it as a frame it cannot read. Its capture goes
  undecoded to the drain from `FORWARD32_LENGTH_MIN_SAMPLES` up. The two lengths meet at
  the limits of 101 Table 16: the 24-bit band holds the slowest 24-bit frame, so the fastest
  32-bit one falls into it too. The interrupt decodes that one as well and never answers it,
  because it asks the table only for a capture that decoded to 24 bits.
- Every capture pushed to the sniffer ring, or dropped because it was full, moves
  `sniff_seq`, and the capture carries it; our own frames and a backward-length capture a
  waiting session took do not move it. A frame of ours reports the `sniff_seq` of the tick
  it completed on (`SessionEvent::TxComplete`), so the transport tells how many captures
  came between its last two frames (`captures_between_last_two_tx`), synchronously and
  whatever the sniffer has drained; a send-twice pair is judged by it
  ([09](09-dali-protocol-rules.md) §Transactions). A unit is judged by
  `forward_captures_between_last_two_tx`, which leaves out the captures the drain knows to
  be of backward length: they write no register. An undrained one counts as a forward
  frame. The bus epoch
  moves on every forward capture and every forward frame we start that does not yield
  before its first edge, and a backward capture carries it unchanged, so the drain sees
  from a capture's epoch that a frame of ours passed before it.
- The `dali-sniff` task drains captures, decodes, logs, publishes and republishes the
  answer table. It polls every 10 ms and runs one priority step above the worker pool.
- The sniffer translator also learns of the frames the ring does not carry, so that it
  can keep a gear's DTRs (`ObservedItem`). A forward frame of ours is queued with the
  `sniff_seq` it completed on, and the drain hands it over after that capture and before
  the next (`own_frames`). The next capture's epoch counts the frames of ours that
  started before it; one the queue does not hold — not noted yet, collided, cancelled
  after its first edge, dropped from a full queue — goes over as `FrameUnseen`, and so do
  a gap in `sniff_seq`, a forward-length capture that does not decode and an overflow of
  the translator's channel. The host transports report the same items as they send.

## Answering inside Table 22

- The task decides before the frame, the interrupt answers it (ADR-030). The drain feeds
  every capture it decodes, in wire order, to the bus-unit model
  (`dali2rust-domain::dali::dev103::bus_unit`) and after each poll publishes the table the
  model returns (`dali-phy::answer_table`), naming the last capture it consumed. A model
  the registry has not hydrated publishes no table; it takes the registry's copy only at a
  poll that finds no capture waiting. A frame of ours between two captures
  reaches the model as a frame it cannot read, which splits a send-twice pair.
- The interrupt answers a decoded 24-bit capture only from a table published after the
  drain took the capture just before it. A table that is behind answers nothing, and every
  query it has an entry for (a device query addressed to the unit, or a special query)
  that meets it is counted (`answer_table_behind_total`), whether or not the entry holds
  an answer: the count measures the drain's lag. A capture lost to a full ring reaches
  the drain only as a jump in `sniff_seq`, on which the model drops the state that capture
  could have changed. `sniff_seq` is 32 bits, so no stall wraps it; the table carries the
  tick it was published at, and one older than `TABLE_MAX_AGE_TICKS` is behind, so a
  stalled drain answers nothing. The table
  is double-buffered under a sequence check, so the interrupt never answers from half of
  one and counts a torn read instead.
- The lease reaches the interrupt as an expiry in its own ticks, never more than
  `LEASE_TTL_MS` ahead, rewritten at every poll and applied at answer time: a stalled
  supervisor or a stalled drain silences the answer within one lease, and a lease nobody
  rewrites reads alive again for at most one lease per wrap of the counter.
- The interrupt stages the answer in the answer cell under the capture's bus epoch, which
  only a forward frame moves, ours or a foreign one. The slot is counted from the
  capture's last edge in every bus state: the answer goes out on the tick the count reaches the
  Table 22 target (`answer_gate`), ahead of any forward frame of ours, and is discarded
  once the window has passed. A backward frame or a violation captured meanwhile neither
  voids it nor moves its slot.
- A reception in progress holds the answer only when it began less than 2,4 ms after that
  edge, since 101 Table 20 reads such a frame as no backward frame, and so does a line held
  low for `fsm::LINE_HELD_TICKS`. A later one is another unit's answer: ours abandons the
  reception and starts over it, the dominant level wins, and `answer_over_backward_total`
  in `/api/v1/stats` counts it, as it counts a frame whose start is still being debounced
  on our arming tick.
- The window constants live in `dali-phy::backward_window`, derived from
  `dali2rust_platform::dali::TX_ARM_LEAD_TICKS` and bounded at compile time; the gear emulator stages its
  answers in the same cell.

## Transports

- `EspIdfDaliTransport` is the interrupt-backed one: the timer, the pins and the sniffer
  task of the board around `WireSession`, which holds everything between a frame and the
  interrupt's cells and rings — exchanges, gates, captures, answers, counters. What the
  session needs of its board is `SessionHost` (time, sleep, entropy), so the simulation of
  several masters runs the same session and the same interrupt code on a host
  ([multi-master conformance](../reference/multimaster-conformance.md)). `MockDaliTransport` scripts outcomes
  for tests and models order, not timing. `SimDaliTransport` runs the gear model for the
  dev server and implements the observed-frame seam.
- 24-bit frames are a capability of the one transport
  (`exchange_frame24_with_settle`); the trait's default refuses, and a Part 103 operation
  on such a transport fails with `transport_unsupported_24bit`. 32-bit frames
  are the same kind of capability (`exchange_frame32_with_settle`,
  `transport_unsupported_32bit`): the interrupt sends every length from one half-bit
  buffer, so a longer frame adds ticks and no work per tick by construction, and the
  interrupt's cost while a 32-bit frame is on the wire is not measured on a board.
  `honours_settle()` says whether `min_idle_us` is
  enforced rather than dropped.

## Wire counters and the late-tick probe

- Each tick books occupancy — total, active (not idle: ours, another master's or a
  collision) and ours. The percentage is computed once, in task context, by
  `dali2rust_platform::dali::WireLoadWindow` over a one-second window and published as
  `load_permille` / `load_own_permille`; every surface reads that gauge.
  `wire_ticks_total == 0` means not measured (a host transport), not a quiet bus;
  `SimDaliTransport` charges nominal ticks per exchange.
- A low line for 45 ms is bus power down and for 550 ms system failure (101 §4.11
  Table 4); the interrupt flags both, counts entries, and a down bus releases the
  frame-active flag.
- The interrupt times its own ticks with an IRAM µs clock. A gap over two periods
  (`LATE_TICK_US`) means alarms coalesced while interrupts were masked; it records the
  task it found running and, at nesting depth one, the displaced `mepc` and `ra`. The
  sniffer prints them; `addr2line` on the image names the holder.
- Per-tick work added to the interrupt costs timing that no host test can measure.

## Flash does not stall the wire

- The image executes from PSRAM (`CONFIG_SPIRAM_XIP_FROM_PSRAM`), so a flash program or
  erase stalls neither core
  ([ADR-025](decisions/ADR-025-phy-interrupt-above-critical-sections.md)).
- Changing a flash mapping still does: on the ESP32-P4, `esp_mmu_map` and `esp_mmu_unmap`
  turn the cache off on both cores for the change, even under XIP. Everything that maps —
  `esp_partition_mmap`, the `otadata` reads, `esp_ota_end`'s image check — is short,
  gated, and runs only on an internal stack ([07](07-memory-and-cores.md) §Placement).
- Every flash program or erase and every `otadata` read (`esp_ota_get_*_partition`,
  `mark_app_valid`, the state check in `esp_ota_begin`) holds
  `dali2rust_platform::flash_gate` (why: ADR-025). The running slot is read under the gate
  at boot and after every update or validation, and every other caller — the HTTP task
  included — answers from that reading; with none taken yet, the query waits for the gate
  rather than answer a default, because the boot verifier reads `pending_verify` there. Other writers defer (registry flush,
  replication import) or refuse (a save of a room) while `firmware_write_open()`; the update raises that flag before it takes
  the gate and lowers it only after `esp_ota_end` and the boot selection, whether they
  succeeded or not. The update slot is opened for sequential writes, so no hold outlasts
  one firmware chunk. A new flash writer or `esp_ota_get_*_partition` caller takes the
  gate.
- NVS is never initialised; initialising it would make lwIP's last-IP store
  (`CONFIG_LWIP_DHCP_RESTORE_LAST_IP`) an ungated writer.
- Slice reads go through the flash driver into DRAM (a 1 KiB DRAM bounce for a PSRAM
  destination), never through a cache mapping that nothing would order against an erase;
  writes go through a 1 KiB DRAM bounce.
- A build without XIP maps slice reads through the cache instead and holds each program
  or erase for a quiet gap on the wire (`await_wire_gap`, bounded at 50 ms); on the
  shipping image that gate is compiled out.

## What the firmware cannot measure

The controller's edge and its observation of that edge come from one clock and one
interrupt, so a stall moves both: the firmware cannot judge its own transmit timing. That
takes an independent receiver; its design and measurement method are in
[`tools/dali-arbiter`](../../tools/dali-arbiter/README.md). No such receiver is installed.
