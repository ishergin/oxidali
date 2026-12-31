# ADR-018: Controller redundancy — a passive standby that arbitrates on the wire

Status: Accepted, amended by ADR-030
Date: 2026-08-10

## Context

A standby covers exactly one failure: the controller itself. It does not cover the bus
power supply or the wiring (those need a second supply or segmentation), and a button
that works while the network is down is already local rules
([ADR-016](ADR-016-input-devices-and-rule-engine.md)). When a master dies, gear simply
holds its last level; nothing on the bus notices.

Detecting that death is the hard part. A healthy controller is legitimately silent for
hours (the poller is off by default), so silence is not evidence, and 103 §9.2.3 forbids
a multi-master application controller the `PING` that would announce it. DiiA 351 §7
already defines how a unit finds out whether a bus has an owner, and the existing
pieces make a standby small: the sniffer observes every frame, the translator turns
foreign traffic into facts without publishing commands, configuration is slice-shaped
and versioned, and the stack is generic over its DALI transport. The standby is a second
ESP32-P4-ETH running the same image; the host-based standby of
[ADR-019](ADR-019-standby-dali-endpoint.md) is deferred.

## Decision

The mechanism — probe cadence, answer table, lease, replication loop, behaviour of a
passive unit, counters — is described in
[runtime-modules/redundancy](../../product-design/runtime-modules/redundancy/README.md);
this record keeps the decisions and their reasons.

### The wire decides the role, by the standard's own arbitration

- **Roles are configured, not negotiated.** The primary behaves as a 351 type A/C unit:
  dominant, it never asks and never stands itself down. The standby behaves as a type B
  unit: it probes with `QUERY APPLICATION CONTROLLER ENABLED` at the lowest priority
  (§The standby asks the controllers' group) and reads any reply, a corrupted one included, as "the bus has an owner" and silence as "it
  has none". There is no election and no identity comparison.
- **The arbitration answer is the bus unit's**
  ([ADR-030](ADR-030-controller-as-a-part-103-bus-unit.md)): YES while
  `applicationActive` is TRUE and `applicationControllerError` is FALSE, and NO is
  silence. A passive controller answers every other device query (103 §9.9.1) but not this
  one, so two standbys cannot keep each other passive.
- **A task decides the answer and the PHY interrupt times it**
  ([08](../08-dali-phy-and-transport.md)), so a controller in the middle of a long scan
  still answers inside Table 20's window.
- **By default, one lost frame cannot move the bus.** Takeover needs a run of
  `takeover_after_missed` unanswered probes, more than one by default, with no answer
  between them; a probe that never reached the wire is no verdict, nor is one whose window
  a foreign forward frame occupied, and a freshly booted controller listens before it
  claims anything. A no-verdict probe neither counts nor breaks the run, so the run also
  has to fit a window from its first miss of `MISS_STREAK_WINDOW_INTERVALS` probe
  intervals per miss it needs: misses add up only inside that window, and a miss outside
  it restarts the run at one. A dead peer, whose every probe that reaches the wire goes
  unanswered, completes a run as soon as enough of its probes get a verdict.
- **The wire alone decides.** The arbitration worker reads no network state: losing
  Ethernet, the broker or the peer's HTTP surface cannot move the role. There is no
  shared virtual IP and no second election; clients reach each unit by its own address
  (a static DNS entry or DHCP reservation).
- **The return path is 351's**, and it survives a reboot because `applicationActive` is
  NVM.
- **A passive controller transmits nothing but the probe**, its power notification and a
  test frame another controller asks for (ADR-030), each admitted by command kind at the
  DALI worker's one gate; quiescent mode stops the probe as well, and a probe that was not
  sent is no verdict. The Home Assistant bridge, the HCL scheduler and the poller run only
  in the active role.

### The standby asks the controllers' group, not the segment

103 §11.6.16 makes every device with an enabled application controller answer the query. A
bus-powered button that acts by itself when the controller is gone has one, enabled from
the factory, so on a segment with such buttons the broadcast question always hears YES and
a standby would never take over.

- **The probe is addressed to the device group that holds only controllers**, the one the
  buttons ask at a press ([dali-button](../../product-design/runtime-modules/dali-button/README.md)).
  The primary finds a free group and joins it by itself, and the number reaches the standby
  with the configuration it pulls, so there is nothing to set up. Each adapter has its own
  number. Without a number the probe is the segment-wide broadcast of 351 §7.
- **A group is trusted only after it has answered.** A primary that never joined the group is
  as silent there as a dead one, and believing that silence would put two controllers on the
  bus. So until the group has answered YES under its present number, its silence is followed
  by the broadcast question in the same probe, and the broadcast decides. The first clean YES
  confirms the group, and from then on it alone is asked. A garbled answer still means "the
  bus has an owner", but confirms nothing.
- **The confirmation belongs to the number.** It is stored with the pair's settings, per
  adapter, and a changed or lost number discards it; so does nothing else, the button watch's
  switch included.
- **A question that got no window is no verdict**, and the segment is not asked after it. The
  two questions are independent exchanges, so an operator is served between them.
- **A new number leaves no gap.** A standby learns a new number only by pulling it, and once it
  has taken the bus it pulls nothing. So while redundancy is enabled, a controller given another
  number joins the new group and stays in the ones it joined before, and it leaves them when
  redundancy is switched off. A button asks one number, so a further group costs nothing. The
  joined groups are stored with the pair's settings.
- **What blocks a takeover is named as far as it is known.** While a standby still asks the
  segment, `takeover_blocked_by` in `/api/v1/redundancy` and the screen say that no takeover will
  happen: because of known buttons that may act, or because the group was silent and the segment
  answered. Without a number the segment's answer may be the primary's own, so an unknown device
  is not named then: no cause means no known cause.
- **The planned switchover keeps the peer's own address**: its `ENABLE` names one unit.

Rejected: asking the primary at its short address — an address set on one controller and typed
into the other, where a forgotten setting cancels the redundancy; disabling the buttons'
application controllers while a controller is alive — a button disabled that way does nothing
exactly when it is needed; a different answer from the button — the answer is normative, and
third-party devices rely on it.

### The role at the moment a press is heard decides who does it

A button that acts by itself when the controller is gone asks who leads twice, right after its
event. The unit that would do the press and the unit that answers the question must therefore be
the same one, although the role may move between the two frames.

- **The capture decides once, for the execution and for the answer.** The bus unit
  ([ADR-030](ADR-030-controller-as-a-part-103-bus-unit.md)) marks an input event with the role it
  was heard in, and the mark travels with the event. A press heard while passive is never done
  here, even if the role moves before its command would reach the wire; it is not replayed either,
  because the button that heard two silences has acted already. Only presses are left like this: a
  sensor never acts by itself, so its reports keep to the role of the moment.
- **Having left a press to the button, the unit leaves its question too.** It stays silent to
  `QUERY APPLICATION CONTROLLER ENABLED` for `PRESS_SILENCE_MS` after the event, and again after
  each question it left in that time, so the second question on a busy line is covered; all of it
  ends `QUESTIONS_WITHIN_MS` after the event, whoever goes on asking. The next press heard while
  leading ends the silence. Readings of occupancy and light sensors neither start nor end it: the
  registry tells the bus unit which instances are sensors, because most event frames do not carry
  the instance type. The peer's probe is the same frame, so the silence is shorter than the
  shortest probe interval.
- **The planned switchover asks a silent peer once more** after the silence: a peer that left a
  press to others a moment ago is as silent as one the `ENABLE` never reached.
- **A primary that boots with redundancy enabled does not lead for `boot_listen_ms`.** The standby
  still holds the bus and does the presses. The primary goes on answering the probe, which is what
  makes the standby give way, and the first probe it answered ends the wait. Settings it adopts at
  boot also start one silence, for a press it may have missed by a moment.
- **The wait must span two probe intervals**, because one probe may fall into such a silence. A shorter
  one lets both units lead until the next probe, and a press in that time is done twice. The setting
  is not refused: each unit knows only its own interval.
- **The wait is not cut short when no probe is heard.** Two intervals without a probe do not prove that
  nobody leads: the interval is the unit's own and the peer's may be longer, and a peer that leads
  sends its probe behind its other work, a scan or a button update, while it goes on doing presses.
  The price is that with the peer dead or absent, buttons that only send events and panels do
  nothing for `boot_listen_ms` after a boot; a button with a spare action covers itself.

Rejected: an exception for the unit's own short address when `takeover_after_missed` is 1 — the
probe never asks that address, and the only unit it could wrong is a booting primary, which then
has a standby in the lead, as after any reboot.

### Functional liveness: a lease that a wedged worker cannot renew

Arbitration proves that the answering unit is alive, not that the controller works. So
the supervisor renews a short lease only while the registry, the HCL scheduler and the
rules engine keep turning, in both roles. A lapsed lease is an application-controller
error (103 §9.15): `QUERY DEVICE STATUS` reports it, the arbitration answer stops, and the
standby's next probes find an unowned bus. The other device queries are still answered.
The failure path is a call that does not happen, which is the only kind a wedged
process cannot skip. The DALI worker is not watched: it legitimately blocks while idle
and for the length of a scan.

### State: configuration replicates, runtime state is observed

- **Runtime state is never replicated.** Levels, colour and status flags are projected
  from observed traffic by the same translator the active controller uses for foreign
  frames; a second producer for those fields would prove nothing about the real one.
- **Two exceptions. The first is what a person holds over an HCL schedule.** No frame carries that decision: a
  level set by hand and the schedule's own point look the same to a passive unit. A unit that
  follows its peer reads the peer's list (`GET /api/v1/redundancy/hcl-holds`) next to its usual
  pull and repeats it through the ordinary hold and clear commands, so the HCL worker stays the
  only owner. The list is volatile, names its day and is taken only on the same day. A primary that
  boots into the lead asks its peer before its schedules drive anything; without an answer they
  start `PEER_WITHIN_MS` after the clock is known, the last question's own deadline included. An older
  peer has no such list, so a level set while it leads does not outlive the takeover. Foreign frames
  could tell the unit of such a level only for a lamp its own schedules had driven, that is when it
  had already led earlier the same day; that one case is given up, because the same frames make the
  peer's schedule points look like a person's. A level set less than one pull period before the leader dies is lost. Rejected: a
  configuration slice — a flash write per touch of a dimmer, for a fact that ends at midnight;
  resuming from the lamps' levels — a level that differs from the curve does not say who set it.
- **The second is the night of the rooms** ([ADR-040](ADR-040-one-table-of-brightness-for-rooms.md)).
  A room that is dark does not say whether it is night there, and a night a person has ended looks
  like one that never came. The passive unit reads it from its peer (`GET /api/v1/redundancy/night`)
  and never begins or ends one itself; a change wakes the peer like a saved slice does. A primary
  that boots into the lead asks first and takes "no night" for an answer; only without any answer
  does it judge by the clock, as a lone controller does.
- **A toggle on lamps of unknown state reads the lamps first.** A primary that returns knows no lamp's
  power, while the standby still in the lead knows it; planned from the unknown, one press would
  switch on here and off there. The rules engine asks the wire (`QUERY LAMP POWER ON`), goes on to
  the step's next target past a silent one, a second for the whole step, and drops the step if anybody
  else commands the lamp meanwhile.
- **Configuration is pulled over HTTP** by the passive unit from its peer's slice
  export into the registry's import stage; only a reload command crosses the bus, and the
  registry worker writes the slices of the pass that decode and reloads once
  ([ADR-012](ADR-012-async-chunked-config-writes.md)). A slice
  the peer lacks is never deleted locally, and an unreachable peer changes nothing: stale
  configuration beats a dark building.
- **A wake shortens the period and never replaces it.** Once the active unit has
  persisted a slice that transfers, it sends its peer a request that carries no data,
  and the passive unit starts the same pass it would run on its period. The pass
  trusts the manifest, not the wake. A lost wake costs at most the period. The active
  unit never waits for its peer: its replication worker sends the request, not the
  registry worker. One burst of saves wakes the peer once.
- **What a standby changed while it led goes back to the primary, unless the primary changed it
  too.** The primary that returns leads at once and holds the older configuration, so a plain pull
  would undo the change an operator made during its absence. Ahead of its first own write to a
  slice in the lead the standby persists the version that write was made on, and its manifest
  carries that base. The primary takes a family only if its own version of every slice that
  differs is in the base; otherwise its version stays, and the standby takes it, counts the
  conflict and names the slice. Until one of the two happens the standby does not pull that
  family, and says why it still waits. The base is written with the change and not with each copy
  that lands: a base per landing costs a flash write per copy, and a digest compared with it
  would also call a passive unit's own observations, and defaults written over a slice that did
  not decode, changes of a user. For the same reason the registry's writer says of each slice it
  writes whether a command or only evidence from the wire changed it: evidence is never handed
  over, and evidence of the primary's own does not stand in the way of the standby's change. A
  record a scan creates is a change: lamps and keys are bound to it, and a binding that arrived
  without its device would be dropped in silence. So is one it moves to another address, or the key
  actions of a moved button would be lost on both units. A copy whose references do not hold on the
  primary is refused and named on both units instead; the standby keeps it until they do.
- **What transfers** is everything that describes the installation, the broker password
  included (the maintainer's decision for a trusted LAN); what never transfers, and why, is in
  [config transfer](../../product-design/rest-api/resources/config-transfer.md).
- **Why not retained MQTT:** the pair shares one `controller_id` so Home Assistant sees
  one installation, the MQTT client id derives from it, and two units on one broker would
  evict each other; slices are also far larger than the client's inbound buffer.

### Operator surfaces

- **The role is visible** on every API response, on `/api/v1/health` and
  `/api/v1/redundancy`, on the OLED and in the web UI.
- **A write to a standby is refused, not queued:** `409 controller_standby` with
  `Retry-After`, distinct from the `503` that means overload. That covers
  a configuration write that needs no wire, while the unit pulls from its peer: the next pass
  would undo it. Settings of the unit itself stay writable. Reads and the WebSocket are
  served in both roles.
- **Planned switchover** hands the bus over by enabling the peer first and standing down
  second, in one direction only: 103 §9.9.1 leaves a passive controller no legal way to
  send the `DISABLE`. The active unit stands down only after the peer, asked at its
  configured short address in the same transaction as the `ENABLE` pair, answers that its
  application controller is enabled. The query is the pair's read-back, so a collision
  repeats the query alone and never the pair ([ADR-017](ADR-017-dali-transactions-and-frame-priority.md)
  D8). A violating answer is read as an address clash, not as YES: NO is silence, so
  several enabled units answered the peer's address. Without a clean answer the unit stays
  active, and if the peer was enabled all the same, the standby's probe settles it: the
  primary keeps the bus. The lights do not move.
- **Every transition is recorded** with its reason and counted.
- **Gear fallback policies** (`systemFailureLevel`, `powerOnLevel`) are a product
  resource written by the apply orchestrator. Unset means unmanaged, which is the
  default, because both default to full brightness in the gear and silently rewriting
  them would change what an installation does in a power cut.

### Rejected alternatives

- **Takeover on observed silence** — takes over an idle, healthy bus.
- **Widening the cluster axis to cover redundancy** — cluster forwards group and broadcast
  intent between segments; a forwarded short-address command lands on the wrong
  luminaire.
- **A `controller_id` tie-break** — solves a two-arbitrating-peers problem the
  specification does not have and diverges from every third-party type B device.
- **Self-reported health** — the reporting runs in the process whose health is in
  question.
- **VRRP and a shared virtual IP** — a second election that can disagree with the wire.
- **Configuration deltas over MQTT** — a delta needs a baseline and a resync, which is a
  second transfer mechanism beside the slice pull. A whole slice is validated at once.
  Deltas would also tie replication to the broker and cost the internal SRAM of a
  second client. The wake gives the latency without a second mechanism.

## Consequences

- `dali2rust-redundancy-runtime` holds the supervisor, the arbitration worker and the
  replication worker; redundancy has its own settings slice and is off by default, in
  which case the controller behaves as a single controller.
- A third-party 351 type B device on the segment participates correctly. A third-party
  application controller stands our standby down without knowing what it is only while the
  standby asks the segment: outside the controllers' group a confirmed standby does not hear
  it, as it does not hear a button.
- A probe to an unconfirmed silent group costs two exchanges instead of one. The takeover then
  takes no more probes, only longer ones.
- A primary replaced by a new unit is heard again only once it is in the group the standby asks.
  Until then a standby holding the bus keeps it and both units are active, so the new unit
  needs the pair's configuration before it is made active. A primary that lost its DALI settings,
  its buttons and its pair's settings together counts as a replaced unit; any one of the three
  that survives puts it back into a group it had joined.
- A primary whose own redundancy is switched off still answers the probe, but leaves its old
  group at once when the number changes, so both units of a pair have it enabled.
- Input-device instances are not gated by arbitration (351 §7), so panel events keep
  flowing in both roles, and the active unit acts on them with the same replicated rules.
- Host BDD composes two controllers on one simulated wire around a real button
  ([failure cases](../../product-design/runtime-modules/cluster/failure-cases.md)); the timing
  of the answer window is proved only on the bench.
- `takeover_after_missed` trades detection time against spurious takeovers when single
  probes go unanswered on a busy bus; the default is still the maintainer's open choice
  (ISSUE-86 in [known-issues](../../product-design/known-issues.md)).
- The REST surface: [rest-api/resources/redundancy.md](../../product-design/rest-api/resources/redundancy.md).
