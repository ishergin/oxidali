# ADR-016: Part 103 input devices and a bounded rule engine

Status: Accepted, amended by ADR-018, ADR-036 and ADR-040
Date: 2026-08-08

## Context

IEC 62386-103 input devices — push-button panels, occupancy and light sensors — must be
first-class citizens of the validated path, and a button press must change light
locally, with no cloud, broker or browser involved. The PHY, the Manchester codec and the
always-on receive path already carry 24-bit frames; the product needs a 24-bit transmit
path, the Part 103 address space and commands, registry records, and a consumer that acts
on events. That consumer is a rule engine, and the maintainer wants its language to be
replaceable as the product develops without touching the engine.

## Decision

### Wire and commands

- **24-bit frames are a capability of the one transport.** `DaliTransport` has
  `exchange_frame24_with_settle` (defaulted to refuse, so a transport without a 24-bit
  path answers `transport_unsupported_24bit`). There is one wire, one PHY, one command cell and one
  collision domain, so arbitration between 16- and 24-bit traffic stays a property of the
  single bus owner: `DaliWorker` is the only task that transmits, and 24-bit frames are
  full session citizens — priority, transactions and yields
  ([ADR-017](ADR-017-dali-transactions-and-frame-priority.md)).
- **Wire tables come from the standard, and captured frames prove them.** The IEC 62386
  and DiiA texts are the source, `python-dali` a cross-check, captured frames the proof
  ([05](../05-testing-and-bdd.md)). The encodings are in
  [09](../09-dali-protocol-rules.md#part-103-control-devices), the event codes a rule
  sees in [the rule language](../../product-design/runtime-modules/rules-engine/operations.md).
- **Events are observed facts; commands are DALI work.** Inbound events ride the
  observed-frame channel into the sniffer translator, which decodes them into
  `DaliInputEventObservedEvent` and keeps its contract: no commands, no registry writes.
  Outbound commands — commissioning, instance enumeration and configuration, Part 332
  feedback — are semantic commands executed inside `DaliWorker`, the boundary gear
  commissioning already set. There is no input-device runtime crate and no extra thread:
  one wire owner, one priority table, transaction brackets for free.
- **The two address spaces are independent and encode operands differently**, so 103
  operands are dedicated types that a shared 102 helper cannot be misused with
  ([09](../09-dali-protocol-rules.md)).
- **Event scheme 2 (short address + instance) is the scheme the controller configures
  and expects.** `SET EVENT SCHEME` can fail silently — scheme 2 needs a short address,
  and an instance without one reverts to scheme 0 without notice — so the scheme is set
  by its own instance write and read back, not by commissioning, which only addresses;
  an instance on any other scheme is shown as unconfirmed. The decoder still handles
  every scheme ([09](../09-dali-protocol-rules.md)).
- **Indicator LEDs are Part 332 feedback**, a feature on the panel's own device/instance
  address over 24-bit frames — not a control-gear channel. `SELECT FEEDBACK(group)` is
  the standard's radio-button primitive, and both query-opcode dialects are supported.
  `feedbackActive` is RAM with a power-on value of false, so indicator state is soft
  state that rules re-assert rather than configuration the controller stores.
- **The controller is also a Part 103 control device** with its own short address. It
  answers `QUERY APPLICATION CONTROLLER ENABLED` from `applicationActive`, and
  `applicationActive` false stops every forward frame except the arbitration probe
  ([ADR-018](ADR-018-controller-redundancy.md)). Other device queries are not answered
  while any of their bits would have to be invented.

### Input-device storage

Input devices have their own controller-global slice with its own version (the record
carries `adapter_id`): identity, our metadata and a compact per-instance summary
([snapshots](../../product-design/bus-contracts/snapshots.md)). Instance timers and sensor
parameters are **not** persisted: Part 333 lets an installer change them at the device,
so any stored copy can lie; they are shown with their read time and re-read on demand.

### The rule engine

- **The canon is the source text.** The rules document is stored byte for byte with the
  `lang_id` of the compiler that accepted it, so comments and formatting survive a save.
  There is no printer and no `model → text → model` property: with one direction there
  is nothing to keep in agreement. The typed model is a runtime artefact, rebuilt at
  commit and at boot.
- **The language is a replaceable crate.** `dali2rust-rules-model` owns the typed graph,
  the limits and the `RuleCompiler` / `NameResolver` traits; `dali2rust-rules-lang` is one
  compiler (`LANG_RULES_V1` = 1); `dali2rust-rules-runtime` never parses source: it stores
  and persists the text and hands it to `dyn RuleCompiler`. A change that alters what a
  stored text means is a new language: a new compiler crate with a new `lang_id`. An
  addition that no stored text can contain, such as the cluster targets of
  [ADR-036](ADR-036-cluster-targets-in-the-rule-language.md), stays in the language.
- **One grammar, on the device.** The parser runs on the httpd task for a parse or a
  commit request and on the rules worker at commit, at boot and when a name moves
  (recursive descent whose depth the grammar bounds, bounded temporaries). The web UI is a text editor with
  no grammar of its own: it posts source to `POST /api/v1/rules/parse` and renders the
  device's diagnostics with line and column. For editing help it may know the lexical
  extent of strings and comments, where a `rule` block begins and ends, and which calls
  take a registry name — never whether a text is valid.
- **The document compiles as a whole.** A stored document that fails to compile — at
  boot, or when a name it references stops resolving — keeps its source and runs no
  rules; one that cannot be loaded whole (an unknown `lang_id`, torn banks) runs none
  either. Both report why.
- **Rule identity is the name.** Duplicates are refused; rules sharing a trigger run in
  ascending name order, so the outcome is deterministic.
- **A bounded executor, not a VM.** Every bound is structural and every refusal is
  counted: 64 rules; 1–4 triggers per rule (OR); up to 4 conditions (AND); up to 8 source
  actions per rule and 32 after the compiler expands `def` blocks (call depth ≤ 2),
  `repeat N` (N ≤ 8, not nested) and `if/else` (depth 1); chain depth 4; 32 pending
  continuations; 16 timers and 16 variables; 12 240 bytes of source.
- **No blocking sleep in an activation.** `after` and `wait` schedule a continuation on a
  bounded timer wheel; a worker parked in `sleep` is a worker not answering the next
  press.
- **Reads come from the read model, not from the wire.** A DALI query would dwarf the
  "finger to light" budget; `trigger_to_publish_ms` travels on each activation event. The
  one exception is a toggle or a `first_known` on lamps of unknown state, which asks them
  first ([ADR-018](ADR-018-controller-redundancy.md)).
- **A rule's light command is `Interactive`**, amending
  [ADR-013](ADR-013-wire-priority-and-yield-granularity.md): the criterion is "a human is
  waiting now", and a person is standing at the panel. A rule beats HCL and the poller
  and does not preempt, or get preempted by, a UI slider. Other actions keep their kind's
  priority; `Origin::Rules` is not background.
- **One activation, one setpoint per target.** Light effects on the same target within
  one activation are merged field by field before publishing, because the DALI worker's
  coalescing would otherwise let the second command supersede the first.
- **An action failure does not abandon the activation.** The remaining actions run, and
  the activation reports `partial`. What fired is published per activation on the
  WebSocket `rules` channel (`RulesActivationEvent`); aggregates are on
  `/api/v1/stats`. Each rule's count and last outcome live in RAM and are served with
  its REST projection; there is no persisted per-rule tally.
- **Engine state is volatile.** Variables and timers live in RAM; a persistent variable
  would rewrite flash on every assignment. The `controller_starts` and
  `controller_becomes_active` triggers rebuild modes, so a standby's takeover is the same
  edge as a boot.
- **References are scoped `(adapter_id, id)`.** The resolver fills the scope in, and the
  grammar reserves and validates an `adapter=N` qualifier, so multi-adapter reach is a
  configuration question rather than a language change.

### Key actions

An action a form gives to a key of an input device is not a rule. It lives in a registry
slice of its own, belongs to the device's record and follows it, and the rules document
neither contains it nor can break it. It is still executed here, because a second executor
would be a second path to the same light:

- **A key has one executor.** The engine executes every key action except that of a key bound
  to a room, a master switch or the whole house that stands in the table: the rooms worker executes that one
  ([ADR-040](ADR-040-one-table-of-brightness-for-rooms.md)), and the engine skips it.
- **The engine's rules of keys.** The worker converts the stored actions into the
  typed model and loads them beside the compiled document. No rule text is made for them,
  and a conversion needs no compiler.
- **The two sets do not disturb each other.** Key actions have their own bounds (128
  actions, 32 continuations, one timer each), run before the document's rules on the same
  event, and carry names the language cannot spell. Loading either set leaves the other's
  timers and continuations alone; a document that does not compile stops no key.
- **Text is made once, on request.** "Turn into a rule" prints the action as the text of
  one or two rules, which then belong to the operator; there is no way back. An action the
  language cannot state exactly has no text and stays with its key. This is an export, not
  a printer of the model: the canon of a rule is still its source.
- **A knob is not a set of rules.** A Part 302 event carries an absolute position and nothing
  else, so the direction is the difference of two positions and the push is the press of the
  knob's own button instance. A rule holds no state between two events, therefore each knob
  has a small state of its own in the engine: the last position, the press, and the value the
  turn drives. It is bounded by the same 128 actions, starts anew after a power cycle or a
  settings write of the button, and has no text as a rule.
- **A turn is coalesced before it is published.** The knob publishes the value it has
  reached, not every value it passed: at most one command in 100 ms, and all knobs together
  take no more than half of one adapter's line, charged by the frames of each command
  (`dali::ses::line_time`).
- **The last value waits until the bus takes it.** A command the commands ingress refused
  goes back to the knob and leaves again by the same path at the same pace, at most 30
  refusals in a row; a passive controller does not repeat it. Once the bus has accepted a
  command, a failure on the wire belongs to the DALI worker: its own retry is the only one,
  and the knob does not send the value again.
- **Every action reads the registry after its own pause.** What a turn drives is read again
  1.5 s after the last turn of that action, not of the knob: the knob's other action does
  not make old values fresh. When the other action drove the same quantity within that pause,
  the values are read again over the ones the other action has reached, because the registry
  may not hold them yet. A lamp somebody switches off during a turn leaves the turn and
  takes no other lamp with it.
- **A position that reads both ways moves nothing.** It is measured from the last position and, while
  a recentre may still land, from the centre too. A knob left alone since the ask has one
  possible reading, because a recentre is asked only 256 steps away and one report carries at
  most 64. A knob turned back meanwhile may have two: the shorter one counts when they agree
  on the direction, and nothing moves when they do not. The centre stops being a start with
  the first report that only it explains, or with the first one after the answer, or after
  10 s without an answer. A position with no possible reading moves nothing and becomes the
  new start. A button the registry marks absent is not asked.

- **A key's indicator is driven here too.** What it shows is a row beside the actions: the light
  its gesture drives, read exactly as a toggle reads it, or an on and off the gesture flips. The
  engine already knows both, and any other driver of the same Part 332 indicator would be a
  second path to it. The answer is worked out again when something it reads has moved, the moves
  are gathered for a moment, and a frame leaves only for a changed answer; what the panel shows
  is forgotten when it may have lost it — a power cycle, a return, a settings write, a takeover —
  and is then sent again. A rule may still drive the same indicator: the last frame stands.

### Rules storage

The rules document has controller-global slices of its own: the source across banks and
a manifest that carries each rule's enabled bit, so enabling or disabling one rule is a
bit flip rather than a document rewrite
([snapshots](../../product-design/bus-contracts/snapshots.md)). Writes use the staged,
bracketed `202` protocol of [ADR-012](ADR-012-async-chunked-config-writes.md).

## Consequences

- One defaulted transport method; a transport without a 24-bit path answers honestly
  instead of timing out.
- Part 103 adds no thread; the rule engine adds one (`rules-worker`).
- The host gear model carries a Part 103 device fleet, so event schemes, radio buttons and
  rule triggers are testable without hardware
  ([ADR-014](ADR-014-gear-model-and-second-dali-endpoint.md)).
- Input devices transmit unsolicited, so collisions are ordinary traffic on the segment.
- MQTT- or Home Assistant-originated triggers, a poller liveness sweep over input devices
  and closed-loop daylight harvesting are outside this decision; the MQTT trigger is
  [ADR-033](ADR-033-mqtt-rule-trigger.md).
- The engine's operations and the language are described in
  [runtime-modules/rules-engine](../../product-design/runtime-modules/rules-engine/README.md)
  and [rest-api/resources/rules.md](../../product-design/rest-api/resources/rules.md).
