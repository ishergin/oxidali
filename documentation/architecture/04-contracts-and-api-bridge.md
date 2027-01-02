# 04 Contracts and the API Bridge

What crosses a boundary and in which encoding: the shared message types, how a bus
payload is declared and encoded, how a cluster datagram is framed, where JSON is allowed,
how a counter reaches a surface, and how an HTTP request waits for its confirmation.

Scope: contract mechanics. Channel semantics → [03](03-bus-and-backpressure.md); the
external REST, WebSocket and MQTT contracts and the bus families →
[`../product-design/rest-api/`](../product-design/rest-api/README.md) and
[`../product-design/bus-contracts/`](../product-design/bus-contracts/README.md); the
change checklist → [`contract-stability-checklist.md`](../product-design/contract-stability-checklist.md).

## One home per type

- Canonical bus and shared types live in `dali2rust-contracts/src/msg/`; the typed bus
  and its `postcard` budget are [ADR-001](decisions/ADR-001-typed-bus-and-postcard-budget.md).
- No parallel DTOs in `api`, `adapters` or tests. Wrappers live in
  `dali2rust-views/src/contracts/`; a payload's builder and mapping change in one place.

## Bus payloads

[ADR-005](decisions/ADR-005-declarative-contract-macro.md).

- Every command and event payload is declared inside `declare_bus_payloads!` with a
  mandatory worst-case `budget` sample; the macro generates the struct, the union
  variant, `From`, and the budget, discriminant and round-trip tests. `, max = N` needs a
  stated justification; no variant uses it.
- The budget tests size an envelope whose meta varies only in `sender_id`,
  `correlation_id` and `target_adapter_id`, because nothing stamps `sequence_no`,
  `timestamp_ms`, `bus_id` or the cluster and proxy origin ids after build. A layer that
  starts stamping them widens the probe first, or frames near 128 B are refused at
  ingress.
- Variant order is the `postcard` discriminant and is append-only, frozen by the
  `FROZEN_*_ORDER` snapshots. A new variant is appended; the snapshot is never reordered
  to make a failure go away.
- Envelopes come from the generic `command_envelope` / `event_envelope` with a named
  struct literal or an associated constructor; confirmations from the
  `dali2rust_contracts::bus::confirm_build` helpers.
  Patch-mask bits are associated consts.
- Dispatch is table-driven where a worker dispatches by `match`: `dispatch_bus_commands!`
  / `dispatch_bus_events!` generate the `<WORKER>_HANDLED_*` consts the subscriptions
  declare; a worker that filters by hand declares its list by hand. No hand-written
  catch-all arm.
- The wire codec is `postcard`, and an encoded frame is at most `MAX_BUS_WIRE_BYTES`
  (128) or the publish fails. Bus messages are fixed-size: no `String`, `Vec` or
  `serde_json::Value` in `msg/`; the registry holds no JSON
  (`verify_fixed_bus_guardrails.sh`).
- The DALI wire byte field is `wire_address`, never a bare `address`.
- A 16-bit control-gear frame travels as `DaliCommandPayload`; Part 103's 24-bit frames
  have payload shapes of their own and are never squeezed into that tuple. Product code
  publishes semantic commands; the raw frame is diagnostic
  ([09](09-dali-protocol-rules.md)).

## Cluster datagrams

[ADR-035](decisions/ADR-035-cluster-of-installations-over-udp.md).

- A cluster frame is a datagram, never a bus payload: its types live in
  `dali2rust-cluster-runtime` (`src/frame/`) and none of them travels on the bus. A field
  that is already a contract type (`LightSetpoint`, `LevelTransition`) reuses it.
- One datagram is one frame of at most `MAX_CLUSTER_DATAGRAM_BYTES`. A raw preamble —
  protocol tag, version, kind — keeps one shape in every version and precedes the
  `postcard` header and body, so the decoder tells another protocol, an unknown version, an
  unknown kind, an oversize datagram and a malformed frame apart, and the version of a
  dropped frame stays readable.
- A changed field of any kind is a new version; a new kind is not. The version is per
  kind: a kind that grows a field is written in its new version only where the field
  means something, and the decoder still reads every older version of that kind. A
  command is written in `COMMAND_ORDER_VERSION`, which carries its chain depth and its place
  in the order after the version-1 body; the older command versions are still read. A pulse that carries its node's
  flags — has a cluster lamp, shares input events — is version 2, the flags after the
  version-1 body; a version-1 pulse decodes with the flags not known, never as yes. Lamp
  info is version 2, each lamp's cluster-lamp flag at the tail of its element, and only
  version 2 is read: a lamp-info page is the only carrier of whether a neighbour may
  command the lamp, so a page without it is dropped rather than read as no. A node
  built before a kind's version 2 drops that kind's version-2 frames as an unknown version;
  for the pulse that means it hears a node that announces its flags as silent. That is
  accepted: every node of one cluster runs the same firmware version, and a cluster of
  mixed versions is not supported (ADR-035). Every kind has golden bytes in a
  test and every enum on the wire its variant order, so a reused contract type that
  changes shape or order changes them too.
- A value outside its range is refused by the encoder and rejects the frame in the
  decoder. The ranges — nodes, record numbers, adapters, lamps, groups, scenes — are the
  registry's own limits in `dali2rust_domain::registry`, never a copy.
- A large frame is a page of elements. The page writer encodes one element at a time into
  the caller's datagram buffer and closes the page when the next one does not fit; the
  decoder checks every element, then hands them out one at a time, borrowed from the
  datagram. Nothing holds a whole page as values. A record whose number lies outside the
  sender's block is the sender's copy of a record another node is home to.
- A node's channel-and-scene info is one set of pages under one set number. The writer
  emits it through `PageCursor`, one page per call, so the sender paces the pages and a
  one-page and a many-page set take one route; an empty info is one empty last page. A
  receiver shows a set only whole: page 0 opens it, the pages follow in order and the last
  flag closes it. A gap or a newer set number abandons the open set, and the previous
  whole set stays shown. Set numbers compare by wrapping arithmetic within one board and
  boot epoch; another board or epoch always follows. A page feeds the cache only from the
  board presence shows for its node, live, under this cluster's tag, and only when the
  duplicate window takes it as next in order or as the first of a new boot epoch, never as
  late; a page admitted before the cache was cleared never lands after the clear. Records and parts are what a page carries now; a receiver counts and skips a record
  outside the sender's block, a part's lamp maps and taken flag, group maps and names, and
  never fails the set over them.
- A node's lamp state and its lamp info are two more sets, each per adapter, under the same
  set rules. A state set is complete in itself — every lamp and every channel part — and
  goes again whole on a change, never as a delta, so a lost page costs only that set. A
  lamp's level that the registry does not know travels as absent, never as 0. The
  announcer reads its own lamps when it sends, through `ClusterLampReadPort`, which copies
  one lamp's state or info or one group's lit counts under the read lock; the events it
  takes only wake it, so there is no second projector.
- A node's input info is a set of pages of its own set numbers under the same rules: the
  owner first, then each input device followed by its instances, at most
  `CLUSTER_INPUT_DEVICES` devices of `CLUSTER_INPUT_INSTANCES` instances. A value carries
  its age at sending, and the receiver dates it from reception. An input event is one
  frame with every field range-checked on both sides; an event without a short address
  is never framed. A late input event is taken unless the cache already applied a later
  one of the same board and boot epoch.
- The duplicate window (`SequenceWindow`) is kept per sender board for the two boot epochs
  it heard last with a new frame, each judged by its own window: sequence numbers compare
  by wrapping arithmetic, and a frame of any other epoch starts a window in place of the
  one heard least recently and counts as new. A board draws its boot epoch once, with its
  first frame, by hashing the hardware random source, the time since boot and the wall
  clock together, so a stuck random source alone does not repeat it; a copy carries its original's number,
  and every kind of frame of that board draws from one sequence.
- The network port is `ClusterLink` in `dali2rust-platform`: send one datagram from any
  thread; one thread receives, with a timeout. `UdpClusterLink` is its one implementation,
  for the board and the host: it binds, enables broadcast, sends to one destination — the
  limited broadcast address on the board, the one peer on `127.0.0.1` for a host dev-server
  node — and drops nothing. A datagram over the ceiling is refused on send and reported
  as oversize on receive, never truncated into a frame. A socket may hear its own broadcast,
  so dropping a board's own frame is the receiver's job, by the sender MAC in the header,
  which is the one `NetworkLink::hardware_address` reports. Tests connect link ends
  through `ClusterHub` in `dali2rust-test-support`.
- The worker opens and closes the port through `ClusterLinkBinder`: `UdpClusterBinder` on
  the board, `LoopbackPairBinder` for a host dev-server node
  ([10](10-build-release-and-tooling.md) §Host dev server), `ClusterHubBinder` on the hub
  in tests, and `NoClusterLink` where the
  composition wires no cluster port, which a node with an address shows as `bind_failed`.
  Without an address or a lease the state is `no_address`, and a switched-off cluster
  holds no socket.

## JSON boundaries

- JSON exists only at the REST, WebSocket and MQTT / Home Assistant boundaries, never on
  the bus.
- WebSocket frames are built in `dali2rust-views/src/ws/` and Home Assistant payloads in
  `dali2rust-views/src/ha/`, nowhere else; the runtime crates carry already-serialized
  strings, and `ws-runtime` has no `serde_json` dependency.
- A WebSocket payload has the shape of the REST resource it mirrors, so a client that
  falls back to polling parses one dialect.
- Path parameters have their own percent-decoder: `+` is an ordinary character in a path
  (RFC 3986 §3.3) and a space only in a query string.

## HTTP admission and firmware transfers

The HTTP adapter supplies the local connection address on the host and the live Ethernet address
on the board. The interface name is stable across DHCP renewals. The API's
`ControllerHost` checks the destination for reads, writes and WebSocket upgrades.
The [HTTP contract](../product-design/rest-api/README.md) defines the accepted names.
The platform parses authorities once per check without resolving them through DNS.

For [OTA](decisions/ADR-024-ota-over-ethernet.md), the API validates the URL before
publishing. Each adapter opens its HTTP connection and feeds the same bounded buffer
to the transfer worker. Only the worker counts written bytes, enforces the declared
size and decides when to open, finish or abort a slot. The transfer guard releases
an unfinished write before background traffic resumes. A status read takes a single
snapshot of the URL, progress, phase and error. The worker releases the progress lock
before calling the network or flash port.

## Confirmation bridge

[ADR-002](decisions/ADR-002-http-confirmation-bridge.md).

- The bridge (`dali2rust-api::confirmation_bridge`) is a fixed pool of pending slots,
  sized from `BusConfig::confirmation_slots`, fed by one thread subscribed to the
  confirmations channel. It is the only place an HTTP request meets its confirmation.
- Correlation ids come from one `CorrelationIdAllocator` shared by the router.
- No free slot, or command ingress full → `503`. A synthetic `DeliveryRejected` frees the
  slot like a real confirmation and answers `503`. A gate's refusal before the wire answers
  `409`: `conflict` naming its cause, `controller_standby` on a passive controller, or
  `controller_quiescent` with a `Retry-After` from the time left while another controller
  holds quiescent mode.
  Every route that waits for its confirmation keeps this mapping; the diagnostic
  `/api/v1/dali/*` routes and the expert commissioning steps answer `200` only with what
  the wire said, failure included
  ([diagnostic DALI](../product-design/rest-api/resources/diagnostic-dali.md)). No
  confirmation within `confirmation_timeout_ms` (2000 ms) → `504`.
- A timeout releases the slot, not the command, which may still execute.
- A slot is freed only by its confirmation or by `cancel` (`ConfirmationHandle` has no
  `Drop`), so every early exit cancels the registrations it will not collect, or the pool
  leaks into permanent `503`s.
- A read-after-write handler samples the registry's apply counter strictly before it
  publishes (sampled after, it waits for an increment that already happened) and bounds
  its extra wait after the confirmation by `APPLY_WATCH_BUDGET_MS` or the confirmation
  timeout, whichever is smaller (`publish_and_await_apply`).
- Routes that answer `202` and an operation id do not wait on the bridge
  ([03](03-bus-and-backpressure.md)).

## Counter surface

- A counter is spelled in several places: the `AtomicU32` in its runtime crate, the DTO
  in `views`, the mapping in `adapters`, the worst-case sample in the DTO's
  `declare_widest_dtos!` block (measured by `views/src/ws/snapshot.rs`),
  the TypeScript mirror in `web/app/src/api/types.ts`, string keys in the HIL suite and
  BDD steps, and the product-design documents of the resource that carries it. The
  compiler holds only DTO → mapping → sample; `scripts/verify_ts_dto_mirror.py` holds the
  TypeScript mirror ([10](10-build-release-and-tooling.md) §Merge gates),
  `scripts/verify_counter_surface.py` compares the names of the rest, reading the DTO
  fields through that gate's parser, and a counter that counts the wrong thing is still a
  test's job.
- The gate finds a counter by its shape — a one-line `pub name: Atomic…,` field of a
  top-level `pub struct …Counters` — and silently misses any other spelling.
- A counter kept off the surface is listed with a reason in
  `scripts/counter_surface_internal.txt`, whose entry count is frozen in
  `counter_surface_internal_budget.txt` and only goes down.
- Counters are `u32` on the wire; they wrap as their mechanism does.
- A new counter goes to `/api/v1/stats`; one that splits an existing count, or the
  endings of an existing mechanism, by cause goes to `/api/v1/stats/causes`. The controller pair's counters live on
  `/api/v1/redundancy` instead, beside the probes and transitions they explain; that
  resource is a root of both counter gates. The periodic WebSocket diagnostics and stats
  frames have hard ceilings (`DIAGNOSTICS_SNAPSHOT_CEILING_BYTES`,
  `STATS_SNAPSHOT_CEILING_BYTES`), measured on their widest DTOs, and no headroom;
  raising a ceiling is not the fix.
