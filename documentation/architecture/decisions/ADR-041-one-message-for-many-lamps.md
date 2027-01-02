# ADR-041: One message for many lamps, and a state told at the pace of its reader

Status: Accepted
Date: 2026-12-30

## Context

One command to a line of 64 lamps is one frame on the wire, but its consequence was
counted in lamps: a registry command and a commit event for each, and each event routed to
the bridge, the WebSocket worker, the scheduler, the rules and the cluster. Half of what
such a command cost the processor was the delivery of equal messages. The readers outside
the controller paid once more: every step of a slider went to the broker and to every open
page for every lamp, whether they kept up or not.

The two halves need different answers. Inside, every fact counts: a rule must see each
transition, and the schedule each manual command. Outside, a dashboard needs to end on the
right state and to move on the way there; it does not need every step.

## Decision

1. **A fact names a set of lamps.** `IdSet` is a 64-bit mask of ids on one line.
   `RegistryRuntimeUpdateCommand` and `RegistryLevelTransitionCommand` carry the lamps that
   share one outcome, and the projector publishes one command per distinct outcome. The
   registry commits each lamp by its own record and publishes one
   `RuntimeStateChangedEvent` per distinct resulting state, with the lamps and the short
   addresses that reached it. A lamp that ended differently is in another event; a lamp of
   which the fact said nothing new is in none. A repeated command is news: it still holds
   the schedule. A line of many different outcomes leaves the registry in paced batches.
2. **A consumer that acts on a lamp takes the set apart.** The rules see a transition per
   lamp, and each target of the schedule is held only by its own members. Nothing waits
   there, and nothing is merged.
3. **A state may be merged, an event may not.** To the bridge and the WebSocket worker the
   commit event says only which lamps owe their state. Each reads the state from the
   registry when it sends it (`RuntimeStatesReadPort`), so what it sends is the current
   one, and lamps in one state are one WebSocket frame. A press, a scene recall, a rule
   activation and the outcome of an operation keep their own frame and never wait behind a
   state.
4. **The pace is measured, not configured.** The first change after quiet goes at once.
   Then the reader pauses four times as long as the last sending took, so sending takes at
   most a fifth of its time: a couple of lamps move on a page almost with the wire, a full
   line more rarely. The pause is held between 10 ms and 1 s. A state the broker refused is
   owed again and goes after the longest pause. A flood of events may hold an owed state
   back no longer than the longest pause.
5. **A long sending goes in portions.** What many lamps owe is told a few at a time, and
   the events that arrived meanwhile go between two portions. A lamp that changes again
   meanwhile waits for the next sending, so the lamps at the end of a line are told as
   often as those at its start. The WebSocket worker does not start a portion while a page
   has not taken the previous one, up to the longest pause: waiting costs nothing, because
   the state is read when it is sent. A page that has taken nothing for that long is not
   waited for in the rest of the sending, so it holds the other pages back once.
6. **The last state is always told.** What is owed stays owed until it is handed over; the
   pause delays it and never drops it. Past the hand-over the reader's own rules hold: a
   page that does not catch up within the longest pause loses frames and is told so by
   `DropNotice`, and a new session of the broker is told everything again.

### Rejected alternatives

- **A fixed interval** — 200 ms is a stutter for one lamp and still too often for a page
  that needs 150 ms to be told about a full line.
- **A setting for the interval** — the right value depends on the number of lamps, the
  pages open and the broker's speed, none of which the owner should have to know.
- **One MQTT topic for many lamps** — a Home Assistant light reads its own state topic, and
  a template over a shared one would be evaluated by every entity on every message.
- **The state inside the queued event, coalesced by lamp** — the burst buffer of
  [ADR-023](ADR-023-named-subscribers-and-shared-coalescing.md) merges only what waits in
  one drained burst, and a set of lamps has no single key.

## Consequences

- The internal cost of a command follows the number of distinct outcomes. A scene that
  gives each of 64 lamps its own level is still 64 commands and 64 commit events, and both
  the projector and the registry pace them ([ADR-007](ADR-007-apply-orchestrator.md)).
- A page and Home Assistant may be up to a second behind the wire while something moves;
  the registry, the rules, the schedule, the neighbours and the wire are not.
- `/api/v1/diagnostics` shows the pause in force and the longest an owed state has waited,
  for the bridge and for the WebSocket worker; superseded states count into the counter of
  coalesced frames each already has.
- The identities of a runtime frame on the WebSocket are lists.
