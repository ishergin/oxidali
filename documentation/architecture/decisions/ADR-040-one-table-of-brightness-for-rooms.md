# ADR-040: One table says how bright a room is, by day and by night

Status: Accepted
Date: 2026-12-30

## Context

The same wall key has to give full light in the evening and a weak light on the way to the
bathroom at three in the morning, from other lamps. Today brightness has no home: a key
action carries a level, an HCL schedule another, a scene a third, a rule a fourth, and
Home Assistant asks for a lamp without naming any. Whoever spoke last wins, and nobody can
answer "how bright does this lamp come on at night" without reading all of them.

Forces:

- What people change is one number for one lamp. They do it standing in the room, and
  expect every key, sensor and app to follow.
- "Night" is not an hour. The house may sit up late, or go to bed in one room while
  another is still lit.
- Lamps have to come on in an order, with pauses, and turn back when the key is pressed
  again half way. A rule activation holds a bounded list of actions and forgets it when it
  ends ([ADR-016](ADR-016-input-devices-and-rule-engine.md)).
- A DALI bus carries one frame at a time and the gear keeps its own fade. Writing one value
  takes a proved operand and a command sent twice
  ([ADR-027](ADR-027-dtr-operand-proof-and-readback-outcomes.md)), so changing the fade
  around a command and putting it back costs several times the command itself.
- HCL moves the colour through the day. The same schedule moving the brightness is what
  raises a dimmed lamp back in the middle of the night.

## Decision

- **A room is a list of lights with two columns, usual and night.** A light is a lamp, a
  DALI group or a cluster channel; a column holds a level or "stays off". A lamp has one row
  in one room, so the answer to "how bright" is always one cell.
- **The table switches nothing on.** A key, a sensor or a rule asks for a room, and the table
  answers with what. Home Assistant and the screens switch lamps, not rooms: a command that
  names a level gets that level, and one that names none gets the cell of the column in
  force instead of the last level the gear remembers. A lamp that is lit already keeps its
  level: to switch a group on is not to undo what somebody has dimmed. The worker that owns
  the wire fills the cell in, so no producer has to know the table.
- **Night is a state of a room, not a time.** It begins when the last lamp of the house has
  gone off and it has stayed dark for some minutes, inside a window of hours; a room may
  begin its own and take others along: it goes dark by the key at the bed, because a room put
  out from the door is not a room somebody sleeps in. A key, a rule, Home Assistant and the
  screen begin and end it at once. The beginning and the end move no lamp; only the key "good
  night" also puts the rooms out, since it is pressed where the light is.
- **Night is volatile and belongs to the pair.** It is not written to flash; the active
  controller hands it to the passive one the way it hands over HCL holds
  ([ADR-018](ADR-018-controller-redundancy.md)). A lone controller
  that restarts takes it from the clock, and without a clock the light is usual.
- **One executor owns the light of rooms.** It is a runtime of its own that owns and persists
  its own slice, as the rule documents have their owner. It keeps the pass that is running,
  its direction and its next step, and publishes the same semantic commands as every other
  producer. The rule engine does not run a key that is bound to a room; rules may ask for a
  room and read the night.
- **A room is saved while the caller waits.** A save is one room, some 1.5 KB at most, in
  chunks closed by a commit, like the Home Assistant settings of
  [ADR-012](ADR-012-async-chunked-config-writes.md), under one deadline. The answer comes
  after the flash, so a screen never shows as saved what a restart would lose; one that
  comes too late is a `504`, and the revision tells a repeat from a foreign change.
- **A key names the room, not the lamps.** Its action says which way it works: off if lit and
  on if dark, only on, or only off. Order and pauses are followed for a key only; anything
  else changes the room in one step.
- **A master switch is an ordered list over the table.** Its rows are rooms, lights and other
  master switches, one deep, and each says how it goes out and how it comes on. It holds a
  level of its own only for a light, never for a room. The executor of the rooms runs it, its
  number lives beside the numbers of the rooms, so a key names it the way it names a room, and
  a row that a hand touches on the way leaves the pass. What the lamps were before they went
  out is remembered for the lamp and not for the switch, in memory only.
- **A fade is a property of the lamp, set for a whole room.** The page of a room writes the
  fade time, the extended fade time and the fade rate into every lamp it has, once, as an
  operation with a result per lamp. The room keeps no copy: the lamps are asked what they
  hold. No command carries a fade of its own.
- **HCL gives the colour, the table gives the brightness.** A schedule that also carries a
  level drives a lamp of a room only where the usual column is in force and says "by HCL".

## Alternatives rejected

- *House modes: morning, day, evening, night, away, guests.* Six columns to fill for every
  lamp, and a mode somebody has to switch. Two columns answer the need, and the second one
  comes by itself.
- *Rules with a visualiser.* A picture of a rule shows what one rule does. The question is
  what the lamp does, and it is spread over all of them; the pass with pauses and a way back
  does not fit an activation either.
- *A DALI scene per room and time of day.* Sixteen scenes for the whole bus, a write into
  every gear for each change of a number, and no way for a cluster channel to take part.
- *A master switch as a rule.* The order, the pauses and the way back are the same pass a room
  needs, and a rule would have to be rewritten for every room that is added.
- *One HCL curve for brightness and colour.* It is right for a room that is lit and wrong for
  a room that has just been lit: at three in the morning the hour says nothing about whether
  anybody sleeps.
- *A fade in front of a command and the old one after it.* The frames around the command are
  most of the traffic, and one that is lost leaves the gear with the wrong fade.

## Consequences

- A lamp that belongs to a room comes on at a level nobody typed into the command. The answer
  and the screens name the room it came from.
- Two rooms cannot share a lamp by listing it twice. A light that several rooms want is one
  row with a list of what else it comes on with.
- The bus-powered button cannot see the night. When no controller answers, it gives its room
  the usual column in one step, from a copy written into it; a change of the table makes
  that copy old until it is written again.
- The action of a key that dims by the clock keeps working and is no longer offered: the
  night column replaces it.
- The room of a key lives in the row of the key, in the registry: a replaced button brings it
  along, and the room and the ordinary action beside it are saved in one write. The rooms
  worker and the rule engine read it there, and the engine runs the ordinary action only
  while the table has no such room.
- An old image leaves the slice of rooms alone and runs the keys without rooms: the room of a
  key is at the tail of the slice of key actions, which it does not read, and the ordinary
  action is one it knows. No new kind of action is added to the stored key actions, because an
  image that cannot decode one of them starts over with none.
- A schedule that carries a level gives the lamps of the rooms only its colour, so it neither
  lights them nor puts them out, whatever it did before they stood in a room. Where the usual
  column is in force and says "by HCL", it also moves the brightness of a lamp that is already
  lit. Its page names those rooms, and the lamps outside them are led as before.
