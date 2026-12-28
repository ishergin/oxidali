# ADR-039: A cluster channel without lamps is a switch every node holds

Status: Accepted; amends ADR-035
Date: 2026-12-28

## Context

Two keys on two controllers can stand for the same thing that is not a light: "party",
"nobody home", a pump behind Home Assistant. Each press must flip one state, every key must
show it, and Home Assistant must see one entity. A cluster channel cannot carry it: it has
no level of its own, its state is worked out from the lamps of its parts, and a channel
without lamps is unknown forever.

Forces:

- There is no broker and no session between nodes, and a datagram can be lost
  ([ADR-035](ADR-035-cluster-of-installations-over-udp.md)).
- Light never depends on a home node; a key should not either.
- Two nodes may flip the state while the network is down, and both boards of a pair and
  every restarted node must come back to one value.
- No node has a clock it can trust: the wall clock may never have been set.
- A press happens many times a day, and the flash is worn by writes.

## Decision

- **A switch is a kind of channel, not a new entity.** The record carries `lamps` or
  `switch`, chosen when it is made and never changed. Number, birth mark, name, revision, home
  node, tombstone and relay are those of a channel, and so are the places that name one: a rule,
  a key action, the REST command, the Home Assistant face. It takes no parts, so no lamp ever
  hangs on it.
- **Every node holds the state, and none owns it.** A node that flips a switch changes its own copy at
  once and tells the others; the answer never waits for the home node.
- **The latest flip stands.** A value carries the moment of its flip and the node that made it, and a
  higher pair replaces a lower one. The moment is read from a count the cluster shares: each node runs its
  own monotonic clock and moves it forward to the highest it has heard. A node whose clock jumps
  moves its own flips with it, so what a side did while it was cut off is not older than the
  other side's only because it was started later.
- **The state is repeated, not acknowledged.** One frame carries every switch the sender knows. It goes out
  twice after a flip and once with every pulse, which is what brings a restarted node, a lost
  datagram and a healed network to the same value.
- **The state is not stored.** After a restart of one node its neighbours tell it; after a restart of
  all it is off. Until a restarted node has listened for its round, a switch it has heard nothing about
  is unknown.
- **On and off is all it takes.** A level, a colour, a dim or a scene addressed to a switch is refused
  by name instead of being bent into one of the two.

## Alternatives rejected

- *The home node keeps the state and answers.* A key would go dead with one controller, which a light
  channel never does.
- *A counter of flips merged by addition.* Two people who press "on" on two cut-off sides would find it
  off when the network returns.
- *The state in flash.* A write per press, and a value from before a power cut stated as if it were
  known.
- *A retained topic at the broker.* The broker would become a part of what a wall key does.

## Consequences

- Flips made on two cut-off sides are compared by how long ago each was made, as the node's own clock
  measured it, never by wall time.
- A node that starts while the home node and every node that remembers a switch are silent does not know
  the switch exists and cannot flip it.
- The frame is a new kind. A node with older firmware counts and drops it, and shows the channel as one
  without lamps; every node of a cluster runs one version anyway (ADR-035).
- The state of a switch is not a level: `state.on` of the record is what it says, and the face publishes it
  as a Home Assistant `switch`.
