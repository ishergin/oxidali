# ADR-035: The cluster: installations on one Ethernet segment, channels as records

Status: Accepted; amends ADR-032; amended by ADR-036, ADR-037 and ADR-039
Date: 2026-11-26

## Context

Several controllers, each on its own DALI segment, should behave as one lighting system: a
group wider than one segment, a lamp commanded from any controller, one device in Home
Assistant. DALI numbers its sixteen groups and sixteen scenes per wire, so group 3 of one
controller and group 3 of another are unrelated, and a command between controllers needs a
number both of them share.

The first design forwarded group commands through the Home Assistant MQTT session. It made
the broker a single point of failure for light between segments, added a bridge cycle and a
broker hop to every frame, kept every frame inside the bus frame budget, left the standby of a pair without a session until
it took over, and rebuilt the bridge's session, last will and discovery.

What the cluster finds in place: `Origin::Cluster` and `RuntimeSource::Cluster` in the
contract, the installation and node identity of
[ADR-032](ADR-032-installation-and-node-identity.md), and the redundancy pair of
[ADR-018](ADR-018-controller-redundancy.md).

## Decision

### Nodes talk directly: UDP broadcast in one L2 segment, unsigned

One datagram is one frame of at most 1472 bytes in versioned `postcard`; the board does not
reassemble IPv4 fragments, so a larger datagram would be lost in silence. A frame of an
unknown version is dropped and counted. No broker and no session stand between two nodes.

Every node of one cluster runs the same firmware version. A cluster of mixed versions is
not supported and is not a design goal: a node is free to drop a newer frame of a kind it
knows, and no frame is shaped to keep an older node listening.

Broadcast, not multicast. There are at most eight nodes and each needs every frame, so a
group address buys nothing for them. It costs something: the board's own Ethernet glue
installs no multicast MAC filter, and a switch with IGMP snooping and no querier stops
delivering a group after a few minutes. Multicast stays a later setting.

The frame carries no signature and never will: the network is private and the cluster
trusts its segment. What bounds an accident is elsewhere — the cluster is off until it is
switched on, its name is required, accepting commands to all lamps is a switch of the node
and accepting commands to one lamp a flag of that lamp, and a datagram may change only what the section on datagram writes
allows.

A datagram can be lost. A command is sent twice, and the receiver drops the copy by a
window per sender keyed on the sender's MAC, its boot epoch and a sequence number. The
sender paces everything else: changes coalesce in a window, a burst is bounded, and the
periodic refreshes of different nodes fall in different phases.

Every few seconds a node sends a pulse: that it is alive, its cluster name, its
installation, its wire and its protocol version. Liveness, the owner of a wire and the
holder of a node number are all decided from pulses.

The network sits behind one port trait in `dali2rust-platform`, with one implementation on
`std::net::UdpSocket` for the board and the host and a hub double for tests. The sender's
MAC is the one the network link port already reports, the source of `node_id`; a host or
hub stack that takes part composes a link that reports one.

### A cluster node is an installation

A cluster has at most eight nodes, numbered 0 to 7. A node is an installation in the sense
of ADR-032 — one controller or a redundancy pair — and the two boards of a pair share its
number. A board stays a board; `node_id` keeps naming it.

Two boards that claim one node number are told apart by the installation their pulse
carries. The same installation is a pair: the board that transmits is the node, and two
transmitting boards are a split pair, which every peer shows; of the two, the lower MAC
keeps the number and the other is the one to move. Another installation is a
configuration error: a board that hears its number held does not start, and when both
already run the lower MAC stays, so every node decides alike. A number whose holder has
missed three pulses is free, which is how a replacement board takes its place.

The standby listens and keeps the cache warm; it neither transmits nor executes.

### One lamp space, no shared store

Every virtual lamp of a node is a cluster lamp, addressed by node, adapter and lamp; the
owning node executes a command to it as a command to its own virtual lamp, and short
addresses never leave a node.

No node stores another node's lamps. Each node projects its own state as it does today and
announces it; the others keep a volatile cache in PSRAM that is not the registry and is
never persisted. A value that has not been heard is unknown, not zero.

### A channel is a record with a home node

A channel is the cluster's group. Its number, 0 to 127, comes from a block of sixteen per
node and is issued only by the node that owns the block — the channel's home node — which
is what makes a number unique without a shared store. The record carries a birth mark, a
generation and a random part, that travels in every command: a number deleted and issued
again is another channel. A node number cannot change while the node is home to a record,
and no number is issued while two boards hold one node number; without both a block would
have two owners. The one exception is the board of a split pair that the lower MAC moves:
it gives up its copy of the block's records, which the board that keeps the number holds
too, and takes copies back as any neighbour does, so a pair comes apart without switching
the cluster off. The board that keeps the number, and a board waiting on another
installation, stay pinned: nothing else holds their records.

The home node keeps the record: that the channel exists, and its name with a revision.
Every participating node keeps a part: one DALI group of its wire, the flags to send and to
accept, and a copy of the name. Light never depends on the home node; while it is silent a
channel cannot be created, renamed or deleted, and nothing else.

A part's group is either an existing group linked as it is, or a free group the node takes
for the channel. A node decides that a group is free from the membership of every gear it
knows, not only its own lamps, and checks it on the wire by a presence query with a positive
control before it takes the group; a gear that is powered off and unknown to the registry
escapes both. Any group linked to a channel, taken by the node or linked as it is, is edited
in the channel, and its column on the Groups screen is closed and labelled with the
channel.

A cluster scene is built the same way: a record on a home node, and on each node a part
naming that node's scene. A recall addresses a whole node or a channel.

A part whose record its home no longer holds is an orphan, and only the home's whole set
can say so. A set proves a record absent only if it could have held it: this node began
to receive it, page 0 first, after it first judged a part naming that record — at the
part's write, a view or the copy pass, whether the home showed the record then or not —
and the home takes the set from its registry in the turn that sends page 0. A part names a
record that already exists, so an older set proves nothing, and a record judged while it
was shown is proven gone by the first set after its deletion. A set holding a newer
generation at the number proves the replacement at once. The moments are kept in a
bounded table with a pool for this node's own parts and a pool for neighbours' displayed
parts, each evicting its least recently judged; a moment moves to the own pool when an own
part names it, and an evicted moment only delays a proof. A node cannot close every window —
a set taken before the record and delivered after the part was written, or a part naming
a record still being created, shows an orphan until the next set; that is display only,
since the executor matches the mark in the frame and never reads the judgement.

A channel has no level of its own. Nodes report how many members are lit, and the channel
is on when some node was commanded on and has a lit member. A channel made as a switch has no
members and a state of its own ([ADR-039](ADR-039-a-cluster-channel-without-lamps.md)).

### What a datagram may change

A node's settings are written only through its own REST. A datagram changes no composition,
link, flag or gear. From announcements a node persists two things only: the name of a
record another node is home to, at a higher revision, and — after a home node is replaced —
the records of its own block, taken back from the copies its peers hold, each named by a
part of the peer that announces it.

A write of another node's setting is relayed over HTTP by the node the browser has open,
and the target serves it as it serves any other request: its own route, its own checks, its
own registry worker. The routes that relay are the node part routes,
`/api/v1/cluster/nodes/{k}/channel-parts/…` and `…/scene-parts/…`, which with this node's own
number are the own routes, and the record routes when the number lies in another node's
block. The body travels as the own route takes it, revision included, to the target's own
path marked `relayed`; a create adds a `nonce` that only a relayed request may carry.

A relay is checked here before it is accepted: the body as the own route would check it, the
neighbour heard and live, this node not the standby, a place in a bounded queue. A refusal
answers at once with its cause; an accepted relay answers `202` with an operation of type
`cluster_relay`. One relay thread, a runner of its own, sends one request at a time on one
connection, with a connect timeout and a total deadline; neither the httpd task nor a cluster
thread ever waits on a neighbour.

The operation is queued, then sent, then ends: applied on a success, refused with the
neighbour's status, error and message word for word on a `4xx`, unreachable when no
connection was made. A request whose answer is lost — a deadline, a `5xx`, a `202` — is
unknown, and the neighbour's next whole info set opened after the request left resolves
it: applied when it shows the change, not applied when a set opened a settle window after
the exchange ended shows it absent. The window covers the neighbour's confirmation timeout
and its announce delay; a request the neighbour's httpd takes later still, behind other
sockets, can land after a not-applied outcome. An unknown no set resolves within two info
refreshes is left, and the operation ends with its own lifetime.

The operation id is derived from the request — node, method, path and body — and is the
retry key: a repeat while the relay is open names the same operation and sends nothing,
another write to the same part or record while one is open is refused naming the open one,
and a write after the relay ended is sent again; its begin retires an earlier run still
open under that id, so only the newest run writes the operation.
A repeat that reaches the neighbour anyway writes nothing twice: a part write is a value, a
rename and a delete carry a revision, and a create carries the nonce derived from the same
key, which the neighbour recognises before it looks at the number.

A browser writing to each node directly was refused — the router sees no request headers
and serves no `OPTIONS`, and a browser often reaches one node only — as were nodes pulling
their part from the home node, an edit carried by a datagram, and no remote edit at all.

### A channel's lamps: a taken group

A channel's part is either linked — a group someone commissioned, kept with its name and
its Home Assistant entity — or taken: a group the node chose for the channel and owns. Either
way the node writes the group's membership from the lamps the channel names, and a linked
part stays linked: its group is already the channel's, so a batch composes it in place, with
no probe and no change to the occupancy map, the same way it composes a taken group. Turning
a linked part into a taken one is a different edit — the link is removed and a free group is
taken — and the old group keeps its lamps. A taken group has no name of its own and no Home
Assistant entity; the Groups screen's name and membership edits of any channel group are
refused naming the channel, so the channel is the only place a linked group's membership is
edited. The lamps a part names are the group's desired membership, and each lamp carries a
mark derived from desired and read-back membership: written, waiting, or leaving. A reboot
keeps the marks, because both halves are persisted where they already were. Only a taken
group's desired membership is the node's alone: a lamp's desired membership of a linked
group is seeded from its gear when the lamp's row is seeded, as an ordinary group's is, and
the desired side wins afterwards, so a later change by another master shows as waiting or
leaving and the next batch undoes it.

Each node builds, in its registry, an occupancy map of sixteen bits per adapter: a group is
occupied when a gear is a member by its last read-back, a lamp desires it, it has a name, or
a channel part holds it. A narrow read port serves it; the info set announces it with the
names of the occupied groups, and a receiver keeps both beside the parts.

A batch of channels and their lamps answers `202` with an operation the tracker listens to;
the apply orchestrator runs the chain, one batch at a time, refused while ordinary group
edits of the adapter are unapplied. For a new part it chooses the lowest group that is free
here and in every live neighbour's map on the same wire, refuses before anything is written
when the batch needs more groups than are free, and probes each candidate at background
priority: `QUERY CONTROL GEAR PRESENT` to the group, then to broadcast as the positive
control. An answer means occupied and the next group is tried; silence with the control
answering means empty, and the group is taken. A preempted query is routine and is asked
again, up to a fixed number of times; a silent control, a failed query, an answer lost past
the cell timeout or a preempt beyond those retries is unknown, and the batch takes nothing
and says so. A neighbour on the same wire that
already took a group for the same channel record lends it: the group is used without a
probe, and each node writes only its own lamps. The registry accepts the batch whole or
not at all and refuses an unbound lamp by name. Membership is written by the same paced,
read-back cells as a group apply; a cell whose read-back does not hold the bit counts as
waiting in the operation, never as programmed, and an adapter without a membership matrix
fails the batch rather than leave it unwritten. Removing a taken part frees its group in
the registry and then clears it on the wire through the same operation and cells; a cell
that fails leaves an ordinary unapplied group, shown on the Groups screen, finished by a
group apply and refusing the next take or recompose until then. A release is not held back by other
unapplied group edits, and writes only its own group. Removing a linked part only
unlinks it, and its group keeps its lamps; an empty list for a linked part is refused before
anything is written, since the remove is the unlink. Two nodes that take different groups for one channel on one wire at once show
the existing `wire_fault` of their parts.

The probe sees only gear that answers: gear without power, or not yet scanned, is not
found, and a neighbour that is not live when the maps are added up does not count. Two
nodes that probe the same free group at once for different channels are not detected.
Gear rebound away from a lamp stays in the taken group until the part is written again,
and two nodes that bind the same short address on one wire remove each other's lamps:
that is a misconfiguration the cluster does not resolve.

A batch for another node is relayed like any other part write. Its expected change is the
neighbour's part for each named channel, taken or linked, with the named lamps desired; a relayed
batch carries at most two channels, the most a relay job holds within its ceiling.

No counter was added for the batch: the operation carries its outcome, and the stats and
diagnostics snapshot ceilings stay where they were.

### Loops

- A fact whose source is the cluster is never forwarded.
- A duplicate is dropped, and a node does not execute its own frame.
- Outgoing commands have a ceiling per target. A setpoint above it is delayed to the last
  one, not dropped.
- A relative verb — `UP`, `DOWN`, a step, a stopped fade — is never folded into another
  command, because two steps are two steps. It waits behind the command before it, and
  commands of one target leave in their order, so a setpoint given after steps lands last.
  A command to all lamps or to a node's scenes covers every channel, so it never leaves
  before a waiting command to a channel given before it, nor that channel's after it.
  Its own ceiling, 50 ms, is above the fastest key-hold repeat a Part 301 button may have
  (`Trepeat` 100 ms), so a held key never waits for its ceiling, only for a copy in
  flight; at most four relative verbs wait per target, and one beyond them is dropped,
  counted (`relative_verbs_dropped_total`) and refused to a caller with `cluster_busy`,
  never sent late. A relative verb the sender drops for a full table, a mode change or a
  send that fails is counted there too. Only a setpoint, preset or scene recall waiting
  last is replaced by a later one, and only while no command to an overlapping target was
  given after it; otherwise the later one waits behind. At most two such waits are in a
  target's line at once, so the line always keeps room for the relative verbs it admits
  and the command after them; beyond them the later one replaces again.
- A node that still listens before it takes its number already leads its wire, so a rule's
  or a key's command runs this node's own part at once and only its frame waits until the
  node runs. A later setpoint folds over a waiting one and takes its own place in the
  order; a command it cannot be told with in one frame waits in front of it, within the
  limit above. A relative verb runs here and is not sent: it counts as dropped, because a
  step that arrives seconds late moves a light nobody is watching. What waits is let go
  when the node ends in another state, or its number, cluster or port changes. It is not
  compared with what the neighbours were told in the meantime, which this node does not
  take yet: the kept command lands last. A request over REST or from Home Assistant is
  refused instead: its author is told and can repeat it, and the person at a key is not.
- Wire protection, a setting. Every node that hears the same DALI frame is on one wire, and
  the wire is named after one of its nodes. One live node owns it. Only the owner executes
  incoming commands to channels, to all lamps and scene recalls, and only it forwards a
  foreign master; a command its sender already executed on that wire is executed by
  nobody. A command to one lamp is outside both rules: only the node it names executes it,
  whoever owns the wire. When a neighbour shares the wire, the owner holds a foreign frame's observation
  for tens of milliseconds, and the neighbour's frame with the same target and verb cancels
  it; alone on its wire a node holds nothing.

Exactly one owner cannot be had over a network without acknowledgements, and this record
does not promise it. After the owner fails the wire executes no channel command for a few
seconds, and when pulses are lost two owners may execute one step twice; both windows are
bounded by the pulse period.

Echo credits and a fingerprint of the verb were refused: `UP` and `DOWN` have no identity,
so any such scheme either doubles steps or swallows real key presses. Protection switched
off while a foreign master is forwarded on a shared wire is a storm, so the settings refuse
that combination instead of warning about it.

### Two nodes at once

Two nodes that command one channel in the same moment send past each other, and each hears
the other's command after it ran its own. With nothing to compare, each wire would end at
the command it heard last, and the wires at different ones.

Every command therefore carries its place in one order: a number one greater than the
greatest its sender has given or heard, and the sender's node number, the higher node
later when the numbers are equal. A node remembers the last sixteen commands of the cluster
that ran on its wire, for a quarter of a second after they ran, and with each the turn it
had there. A turn is known in advance for a command that waits in the DALI worker's line,
because the worker never reorders two lamp-driving frames, and from the applied event for
one given here by hand, by a rule or by a foreign master, which the wire executed before the
cluster heard it. A command nobody reports about is waited for a second at most. A command
that comes is compared with the remembered ones:

- one older than a command that states everything it would is left undone
  (`overtaken_total` of `/api/v1/stats/causes`). A schedule's command never makes an
  operator's one undone, because the operator's also stops the schedules;
- where an older command has its turn after a newer one of the same lamps, the newer runs
  again behind it, and so does every one after that which the repeat would undo
  (`run_again_total`). A level and a colour are no exception: the activation of either stops
  the fade of the other ([ADR-026](ADR-026-dt8-colour-activation.md)). A command that had its
  turn after the neighbour's is let be, so the hand on a slider is not answered by its
  earlier position;
- a step or a dim runs again only behind a command that states a level, because that one set
  the lamps anew and the step is still one step.

A repeat is a target of its own for the DALI worker: it never displaces a command that waits
in the line. A rule that answers the recall of a scene does not hear a repeat. On a shared
wire the node that repeats says so with a wire note, as it does for every frame no command
of the cluster stands for; and it takes a neighbour's command to have run after the next
frame it hears of, because the two may have met on the wire.

So every wire ends at the same command whatever course the datagrams took. The order
decides only inside the quarter of a second. Later than that a command runs as it comes: a
node that has just started has heard nothing, counts from one, and must still be obeyed.
The clocks of the nodes are not compared, because nothing here sets them.

What stays open:

- two channels that hold one lamp are different targets and are not compared;
- a command whose both copies were lost is in no order at all;
- more than sixteen commands inside the quarter of a second: the oldest are forgotten;
- a step against a command given in the same moment that may leave the level of a lamp as it
  is: a scene, power on without a level, a level of only some of the lamps the step moves.
  Repeating the step could be a second one, so a wire may end one step apart;
- a level and, in the same moment, a colour alone after it: the colour stops the level's
  fade where it has got to, on each wire at its own point, as it does on one wire;
- a level left undone because the lamps were switched off in the same moment: they are dark
  on every wire, but on this one the next power on without a level brings back the level
  before it;
- two nodes on one wire: the newer command runs again as soon as the older is heard, and the
  neighbour's frame of the older one may still come after it.

### What is forwarded

Group and broadcast commands of every source and every verb. Out of the box the operator
and Home Assistant are forwarded; HCL, the foreign master and the rules are switched on by
the operator. The rooms and the master switches share the switch of the rules
([ADR-040](ADR-040-one-table-of-brightness-for-rooms.md)). A forwarded command of that class
carries its chain depth, without which a rule answering it would loop between nodes unseen. A forwarded HCL tick keeps on the receiving node the wire priority an HCL tick has
at home, not that of a cluster command, for which the contract gets a second cluster
origin. `UP` and `DOWN` travel as the dim command, a step as the step command and a stopped
fade by its applied fact, and the operator gives them through the `dim` verb of a group's
or a channel's target state.

### Following a foreign master

The foreign master reaches the cluster through the same trigger and sender as every other
source. The sniffer publishes what it understood of a foreign frame — a setpoint, a level
transition, `UP` and `DOWN` as a dimming observation, a `DAPC` of MASK as a stopped fade,
a scene recall as its recalled fact — and the cluster worker forwards it under the foreign
master's switch, with the source class foreign master and this node's wire stamped as
executed, so no node on that wire executes it again. Only the wire's owner forwards; a
command to one lamp and a fact of cluster origin never go. The receiver hears no frame of
its own: the interrupt pushes only receptions into the sniffer's ring, and a frame of ours is
the session's transmit event. The transport hands our frames to the translator for its own
memory alone, so everything it publishes is foreign.

A neighbour on the wire executes its own command at once and sends it to the cluster
behind its line, so the owner also hears that frame as foreign. The owner therefore holds
each observation at the head of an ordered queue, and the neighbour's command executed on
this wire with the same target and verb cancels it:

- A relative verb is held for the neighbour's full relative line plus the network: four
  relative verbs at their 50 ms spacing and 20 ms of latency, 220 ms. One neighbour
  command cancels one observation; a cancel heard before its observation waits 70 ms for
  it.
- A setpoint is held 70 ms, the relative spacing and the latency. It is cancelled only by a
  command that agrees with every field it states, the level through `dapc_level()`, and
  that command supersedes the earlier commands held for its target that it covers: a
  setpoint that states a level covers the steps and the setpoints without a colour — the
  colour frames before a `DAPC`, a slider's intermediate values — and covers a setpoint
  with a colour or a scene recall only when it states a colour too. A scene recall held
  before a neighbour's setpoint that does not cover it — or any foreign command held before
  a neighbour's setpoint without a level — still leaves after it, so the two can arrive at
  the other wires in the opposite order. A setpoint that leaves before its
  neighbour's command arrives is a duplicate of the same value or an intermediate one the
  later command overwrites, so a slider on a neighbour leaves every wire at its last
  value.
- The queue holds eight observations; a ninth pushes the head out early, which is counted,
  rather than lose a foreign command. The echoes waiting for their observation have the
  same bound, and an evicted one is counted the same way.
- The owner is decided when the observation is heard. A change of owner mid-hold does not
  recall it, and a node that stops running drops what it holds and counts the relative
  verbs lost. Silence on the neighbour's side simply lets the observation leave after its
  hold.
- Alone on its wire a node holds nothing.
- A cancel heard before its observation waits for it and is forgotten as soon as another
  command on its target is heard, so it cannot swallow a later foreign command of the same
  value.

A neighbour also puts on the wire frames it does not send to the cluster: a rule, HCL or
a source whose switch is off, a group whose part does not send. The owner hears them as
foreign, and forwarding them would carry exactly what the neighbour keeps home — with
rules on two shared wires, a loop. So a node that shares its wire and does not forward the
foreign master notes every such group, broadcast or scene frame to the owner in a wire
note: its wire, adapter, group or broadcast, and the verb or local scene. The note names
the frame in DALI terms because the neighbour may have no part for that group; the owner
maps it through its own parts, as it maps its own observation, and cancels by it the way a
command cancels, except that a note supersedes nothing: the command it stands for never
reaches the other wires, so the foreign commands held before it must still go. A frame
the neighbour sends to the cluster — forwarded, or the neighbour's own part of a command
typed for a channel — is cancelled by that command and never noted, so each frame has one
carrier; neither is a fact of cluster origin executed for another node, which a protected
neighbour never runs. A repeat of a command
([Two nodes at once](#two-nodes-at-once)) is noted, because it comes later than the
command that would cancel it. A note goes twice with one sequence number and does not wait in the
neighbour's line; the stats count the notes sent and taken.

While two nodes both think they own the wire — the window this record already allows —
both hold and forward, and each one's copy arrives after the other has released its own,
so a relative verb may run twice on the other wires for that window. The latency figure is
a design value: the hold against a real neighbour's line is owed to the bench.

A neighbour on this wire without protection, or this node's protection off on a wire that
became shared, is a storm in the making: the owner reports `unprotected_wire` in its status
and forwards no foreign frame while it lasts, and a chain of wires already stops the owner.
These are run-time checks because only pulses show them. The owner at the head of a chain
— its wire named by a neighbour whose own wire another node names — forwards no foreign
frame either, though it keeps owning its wire. A settings change pulses at once, so a
neighbour that switches its protection off is heard within the network's latency rather
than a pulse period. What the settings can see is refused when written: protection off
while the foreign master is forwarded on a wire this node names after another, as before,
or a patch of the wire, the switch, the protection or the node number that leaves this
node forwarding the foreign master unprotected on its own wire while a live neighbour
names it.

The windows are design values and owed to the bench: the relative hold against a
neighbour line that interleaves absolute commands, which wait the longer target spacing;
the 70 ms an early cancel waits against the neighbour's own execution, since a command
typed for a channel leaves the neighbour before it reaches its wire; and the sniffer's
required publication, which retries a fact under a full ingress the way it already did for
a recall, against a burst that fills the interrupt's ring.

### Input devices across nodes

A node shares the events of its IEC 62386-103 input devices that name a short address and
pages the devices themselves like its channel info. An event is an occurrence, not a state
a neighbour could re-read, so it is never folded: it goes twice with one sequence number
and the next event waits for that second copy, so a release never overtakes its press. A
command waits only for the second copy of a command, never for an event's: the event is
what the command answers, and the light of the house does not wait for its repeat. Only measured values are paced — illuminance at most once a second, position
once a 250 ms window, the newest value trailing — because a sensor's next report replaces
its last; every occupancy report goes, since one may be the only "occupied" of a room. A
late event is taken, as a late command is, unless a later event of the same board and boot
epoch was already applied: showing the press after its release would show an old value as
fresh. A neighbour's event becomes one required bus event with the node number, which the
WebSocket carries; rules and Home Assistant read it in their own stages. Values travel in
events and the periodic refresh, never as a change of the set, so a busy sensor costs no
info pages. A received set keeps a value heard later than its snapshot, from the shown set
or from the last events of the board's run, and never one from an earlier boot; the first
frame of the board's new boot, of any kind, drops the set and the lamps it showed before.

### The bus rules hold

The cluster worker never touches the DALI wire: what it receives it publishes as the same
semantic commands every other source uses, with the cluster as their origin. It alone owns
the network, as the bridge alone owns the broker, and no datagram travels on the bus.
Settings go through the registry worker; their changed-event only wakes the reader.

### Home Assistant sees one device

Replaced by [ADR-037](ADR-037-every-node-publishes-its-own.md): every node publishes its
own entities, and the face publishes only the cluster's channels and scene select.

The wish to be the face is the Home Assistant setting `show_cluster`, off by default and
pulled by a standby. It travels in the hello, which a node sends on entering running, on
every change of the flag and in answer to a node heard anew; no new frame carries it. The
face in force is the lowest live node whose flag is on.

## Consequences

- ADR-032's fourth decision changes: the cluster's sender is the board, whose MAC travels
  in the datagram header, and the bus envelope's `cluster_origin_id` is not stamped.
- The UDP receive mailbox and the socket count are raised in `sdkconfig.p4.defaults`
  ([10](../10-build-release-and-tooling.md) §sdkconfig), which only a flash proves.
- The cluster's counters are a block in `/api/v1/stats`, and its worker one more command,
  event and confirmation subscriber in `/api/v1/diagnostics`, as the rules worker is one
  more confirmation subscriber for the refusals the cluster worker answers later. The
  WebSocket snapshot ceilings carry them: `STATS_SNAPSHOT_CEILING_BYTES`, which also holds
  the processor load of `controller.cpu`, and `DIAGNOSTICS_SNAPSHOT_CEILING_BYTES`, sized
  with the rooms worker ([ADR-040](ADR-040-one-table-of-brightness-for-rooms.md)) among the
  subscribers it counts and with the pace of the told states
  ([ADR-041](ADR-041-one-message-for-many-lamps.md)); the test beside each constant holds the
  measured worst case. The status resource goes out
  whole in one `ClusterStatus` frame, whose ceiling is 16384 against a measured worst case
  of 16321: eight nodes with the flags their pulses announce and 24 ignored boards, every
  text at its widest. The ceiling cannot grow: it equals the byte budget of one WebSocket
  client's queue, and a larger frame would never be queued. The per-node
  summary of announced channel and scene info goes out in one `ClusterInfo` frame, whose
  ceiling is 2048 against a measured worst case of 1277. The per-node summary of announced
  lamps goes out in one `ClusterLamps` frame, whose ceiling is 1216 against a measured worst
  case of 1158 — the smallest 64·k that holds it, k = 19; the per-node summary of shared
  input devices goes out in one `ClusterInputs` frame, whose ceiling is 768 against 767,
  k = 12. The floor of
  internal SRAM moves only by a census on the board.
- Rule targets across nodes are decided in
  [ADR-036](ADR-036-cluster-targets-in-the-rule-language.md). The stages are in the
  [roadmap](../../product-design/roadmap.md); the module's design is in
  [`cluster`](../../product-design/runtime-modules/cluster/README.md).
- BDD drives a node through HTTP, the WebSocket and the hub double, with a scenario playing
  the neighbour in frames of the production codec. The hub is one more surface of
  [ADR-004](ADR-004-bdd-black-box-boundary.md), as the broker side of the MQTT double is.
  The neighbour's REST is reached through the `HttpFetch` and `NeighbourAddress` ports, and
  BDD plays it with a scripted fetch double at that port, one more surface of ADR-004.
  What needs two composed stacks is a crate integration test.
- Not promised: delivery, exactly one wire owner, and equal levels after a lost or dropped
  `UP`, `DOWN` or step between segments — the next absolute command brings the segments
  together.
