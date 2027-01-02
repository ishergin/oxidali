# ADR-017: DALI transactions and forward-frame priority

Status: Accepted, amended by ADR-020 and ADR-030
Date: 2026-08-09

## Context

The segment is shared with other masters, so the controller has to follow IEC 62386-101
multi-master timing and the use of priorities in IEC 62386-103 §9.13.1. Two mechanisms
are required:

- **Priority by purpose.** §9.13.1 classifies a frame by what it is *for*. Purpose is not
  recoverable from an opcode: an operator's DAPC and the scheduler's DAPC are the same two
  bytes.
- **Transactions.** 101 §9.2 lets one master send a sequence another may not split: every
  frame after the first goes at priority 1, whose settling window closes before priority
  2's opens, so the owner wins each following slot. A DTR staging sequence, an
  `ENABLE DEVICE TYPE` prelude and its command, a send-twice pair, a memory-bank run and
  the device-type enumeration are all such sequences.

Neither works unless three things hold: a priority is a settling **window** with both
bounds (Table 22 — a frame that leaves late announces a lower priority, whatever was
meant); settling is enforced once, from the last edge of any master, at tick resolution;
and a frame that arrives after Table 20's limit is not credited to us as an answer.

**Scope.** This implements 101 multi-master timing and the §9.13.1 use of priorities for
every frame the controller sends, 16-bit and 24-bit alike
(`exchange_frame24_with_settle` is a full session citizen). It does not make the controller a conforming Part 103 control device;
that half is limited to what [ADR-016](ADR-016-input-devices-and-rule-engine.md) and
[ADR-018](ADR-018-controller-redundancy.md) need.

## Decision

### D1 — Priority comes from the command kind, never the opcode

`DaliPriority` names the ladder's purposes (`Transaction`, `UserAction`, `Configuration`,
`Automatic`, `PeriodicQuery`) and carries both `min_settle_us` and `max_settle_us`.
`TransactionPriority` holds the classes a frame may open with. No `WIRE_CLASSES` row names
priority 1, so §9.13.1's "shall not start a transaction at priority 1" holds for every
command kind, and a table test keeps it so; the one frame that opens at priority 1 is the
one a foreign `SEND TESTFRAME` asks for
([ADR-030](ADR-030-controller-as-a-part-103-bus-unit.md)).

The class is the fourth column of `WIRE_CLASSES`
([ADR-013](ADR-013-wire-priority-and-yield-granularity.md)'s table); how that table is
kept and which purpose each kind announces are in [09](../09-dali-protocol-rules.md).
`Origin` refines the class only for an HCL setpoint, a neighbour's included (`Automatic`). A Home Assistant
command keeps its class even though its `WirePriority` differs — the two axes answer
different questions. The raw diagnostic path is one exception: its class is refined from
the decoded opcode, because there the opcode is all the information there is. A foreign
`SEND TESTFRAME` is the other: its class is the one its `PPP` bits name.

Within the window the settling time is drawn at random, as Table 22 footnote c "strongly
recommends"; how every draw stays inside the band on the wire and why its seed is entropy
are in 09.

### D2 — A transaction is a closure

`transaction(|c| …)` on `DaliApplicationController` is re-entrant and defaults to a
pass-through, so test doubles need nothing. A closure rather than begin/end, because an
early `?` would otherwise leave priority 1 armed outside a transaction.
`transaction_exempt` marks indivisible units that may exceed §9.2's 400 ms guidance (the
closed list is in [09](../09-dali-protocol-rules.md)): the duration bound is a "should";
the atomicity is the point.

How a collision meets a transaction (the rule is in 09) follows from two clauses:
§9.1.3–9.1.4 has the break annihilate the frame for every receiver, so a destroyed first
frame is still a first frame and may not go at priority 1; §9.2 entitles the owner of a
started transaction to each following slot, so a collision on a remaining frame does not
end it. A unit (D8) gives the attempt up instead, because what it staged may no longer
hold.

### D3 — A yield never lands inside a started transaction

The rule is in 09, and it holds against our own work too: to the gear there is no
difference between our interactive frame and a foreign master's — an interloper eats the
`ENABLE DEVICE TYPE`, clobbers the DTR or voids a send-twice pair. Operator-first
therefore rests on unit size, not on interrupting units.

### D4 — Both halves of §9.2's 400 ms

The per-transaction duration is measured across the frames, first to last on the wire.
Overruns split into `transaction_should_exceedances` (exempt units, expected non-zero)
and `transaction_budget_exceeded` (everything else, must stay zero). The periodic bus
release — a settling longer than priority 5's maximum between successive transactions —
is a raised minimum idle rather than a sleep, it is owed only during continuous traffic
(an idle spell already is the release), and a released frame is booked as priority 5.

### D5 — The wire is counted

`DaliWireCounters` (`dali.wire.*` on the diagnostics surface) count frames by priority,
collisions, foreign frames in our window, violations, retries and exhaustion, transaction
starts, re-runs and leaks. `transaction_leaks` and `transaction_budget_exceeded` are gates
at zero; the rest are observations, and outcomes are counted separately from retries so
their ratio is readable.

### D6 — The PHY reports the settling each frame actually had

`pre_idle_ticks` travels on every transmit completion and every capture: the idle count
when the frame was armed or heard. It is the only honest measure of a frame's realised
priority; `p1_window_late` counts intended priority-1 frames that left past 14,7 ms.
Settling is enforced once, in the interrupt, from the last edge of any master, and the
backward window is judged by the interrupt's own tick count rather than the task's clock,
because a task-side deadline is late by however long the task took to wake (both
mechanisms: [08](../08-dali-phy-and-transport.md)).

### D7 — Collision recovery has one owner

The PHY drives the break and, when the line is idle after it, restarts the frame once
t_RECOVER after the release; a line still held is reported as `Collision` (both: 08). The
controller adds no delay of its own.

A frame that never reached the line is no collision and no failed attempt: it waits for the
line, bounded, while its unit has not started (09). Counting it as an attempt loses an
operator's command behind any foreign transaction longer than the attempts. The bound is
the command's, not the attempt's (`LineWait`): an operator's command has one deadline,
1200 ms after the worker took it, for all its waits and repeats together. Past it nothing is
waited for and no frame, unit or sequence is started again; the run under way goes on to its
end or to its first contended frame. A lamp therefore changes at the latest 1200 ms plus one
run after the worker took its command: within the confirmation timeout of 2000 ms for a
level, up to 3.1 s for a full colour whose staging and gear settings all had to be repaired,
because that run alone is 56 frames and 1.9 s on a free line (an operand the gear reads back
wrong is armed again and adds its own frames). A frame that cannot get the
line at all adds its 500 ms to a failure, never to a change of light. A job of many frames
has the deadline anew after each frame it got out.

The wait also ends as soon as higher-priority work is queued. Work that may yield yields; a
started step, and a job that never yields, goes on with its frames but counts each try as an
attempt, so that a busy line cannot make an operator wait once per frame.

### D8 — The unit is retried, not the frame

`send_command` is one transaction containing the prelude and both halves of a send-twice
pair, and a retry restarts it from the first frame, only after the failures in which
nothing executed (the rule is in 09). Resending one frame of a unit produces sequences
the standard forbids: a third copy of a send-twice command, or an extended command after
its prelude was spent, which the gear decodes as a different standard command. For the
same reason a send-twice pair split past the receiver's 94 ms is re-run as a unit; up to
105 ms the gear may still have read it (09).

A unit whose command consumes operands staged by commands of its own, such as DTR arming
and its proof, is restarted whole the same way and ends at that command (the rule is in
09): resuming at the consuming command acts on whatever another master left in the
registers ([ADR-027](ADR-027-dtr-operand-proof-and-readback-outcomes.md)), and a check
left inside the unit would repeat a command that already executed.

A unit is broken not only by a frame that could not leave. When the task that drives it is
late between two frames, another master takes the line lawfully and our next frame leaves
behind its frame. The interrupt numbers the captures between our last two frames, and one long
enough for a command breaks the unit: the command that ran on foreign operands is repeated
with ours. A shorter one is somebody's answer and writes no register. The limit is the
fastest 16-bit frame of 101 Table 16, and two answers that overlap into its length count as
a command, which costs a repeat and never an operand. The
halves of a send-twice pair have their own judge of the same count, because a half that was
heard alone has to be waited out first.

### Rejected alternatives

- **Opcode-derived priority as a fallback** — a second source of truth that fires exactly
  where a class was forgotten.
- **Deriving the class from `WirePriority`** — `Attended` covers a Home Assistant switch,
  an HCL setpoint and an operator's read, which are different purposes.
- **An RAII guard instead of a closure** — shared state for something one worker owns,
  a lifetime not tied to the controller, and no way to report a budget overrun.
- **Chunking every unit to fit 400 ms** — leaves the gear holding half a colour for the
  next master's DAPC, or silently under-reports device types. The memory-bank read is
  chunked because its pointer is re-proved per chunk; it is the unit that genuinely
  divides.
- **Wrapping the whole `INITIALISE` search** — seconds of held bus on a shared segment;
  the unit is one probe (`SEARCHADDR ×3 → COMPARE`).
- **A batched transmit path for every unit** — the interrupt-side gate keeps priority-1
  misses rare, and per-frame settling samples are what `p1_window_late` is computed
  from.

## Consequences

- Configuration traffic announces priority 3 and operator switching priority 2, so our
  configuration never outranks a foreign master's operator. Reads announce priority 5 and
  wait longer for a gap on a busy segment, which is what a reader should do.
- The worst operator wait during a read is one transaction, not one frame; memory-bank
  chunk boundaries are yield points.
- A command kind without a wire class fails a test; that is the cost of having no
  default.
- The Table 20/22 constants and the PHY gate are described in
  [08-dali-phy-and-transport.md](../08-dali-phy-and-transport.md); the protocol rules
  built on transactions in [09-dali-protocol-rules.md](../09-dali-protocol-rules.md).
- Which test proves each requirement, for the controller and for the button:
  [multi-master conformance](../../reference/multimaster-conformance.md).
