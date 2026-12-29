# 06 Registry and Persistence

How the registry holds the controller's state, who may change it, how DALI facts become
runtime state, and how configuration survives a reboot.

Scope: registry ownership and locking, the runtime update path and its merge rules, the
slice store and hydration. Terms (physical device, virtual lamp, binding, …) are defined
in [`glossary-and-invariants.md`](../product-design/glossary-and-invariants.md); the
registry's REST resources in [`../product-design/rest-api/`](../product-design/rest-api/README.md);
flash access discipline in [08](08-dali-phy-and-transport.md); record placement and the
httpd stack in [07](07-memory-and-cores.md).

## Ownership and locking

- The registry state is one `RwLock` inside `RegistryStore`
  (`dali2rust-registry-runtime`), shared as an `Arc`.
- The registry worker is its **single writer**. One funnel inbox carries the routed
  registry commands and the DALI evidence events the registry projects, so every write
  runs on that thread. A write window is an in-memory mutation; the lock is released
  before anything is published. No second thread writes.
- Single-writer is what makes the flush safe. The persistence flush streams slices to
  flash while holding the **read** lock. The standard library's `RwLock` on this target
  prefers writers — a queued writer parks new readers — but the only thread that could
  queue a write is the one flushing, so readers keep sharing the lock; commands and
  events wait in the inbox.
- Everyone else reads through `RegistryReadPort` and the narrower read-port traits of
  `dali2rust-domain`. A read takes the lock and returns an owned view; no mutable
  reference or write method is reachable through a port. HTTP reads go through the
  bridge traits wired in composition; mutating routes poll lock-free apply and patch
  watches after their confirmation.
- No port trait returns a whole device record, so a handler holding a read port cannot
  build one.

## Runtime state

- Runtime fields — power, level, colour, status and failure flags, `last_seen_ms`, the
  last DAPC source, the `last_active_level` shadow — live on the physical-device record;
  virtual-lamp state is a projection through the binding.
- They change only through `RegistryRuntimeUpdateCommand` (RRUC) and
  `RegistryLevelTransitionCommand` (an arc command without a level, observed or our own,
  whose level the registry computes or marks unknown); in production the state-fanout
  projector is their only publisher. A verb whose bound was never read still lights the
  gear: `RECALL MAX/MIN LEVEL`, `GO TO LAST ACTIVE LEVEL` and `ON AND STEP UP` commit
  power on with an unknown level and forget the `last_active_level` shadow, and so do
  `UP` and `DOWN`, ours or a foreign master's, on lit gear; after ours the poller reads the level back. A repeat of an
  `UP`/`DOWN` iteration that moves nothing known is answered, not announced, and leaves
  `last_seen_ms` as it was. An entry that names a virtual lamp with no binding is
  refused (`VlUnbound`).
- Every successful runtime commit publishes `RuntimeStateChangedEvent` carrying the
  committed observation; an empty or default payload is forbidden.
- Runtime fields are not persisted, and neither is operation status. After a reboot
  they converge through reads (poller, attribute reads) and observed frames.

### Update path

1. `DaliWorker` publishes typed facts: the applied target state, the runtime-status part
   of an attribute read, a scene recall. The sniffer translator publishes observed
   foreign frames.
2. The projector resolves scope through `ProjectorReadPort` — group membership, scene
   rows, bindings — and publishes RRUC, or `RegistryLevelTransitionCommand` for an arc
   command without a level.
3. The registry worker commits and publishes `RuntimeStateChangedEvent`.

- A single-target fact keeps the request's correlation id to the end, so the registry
  confirms after the commit: confirmed means committed. Fan-out entries (group members,
  scene rows), sniffer facts, read results and absence observations carry
  `CORRELATION_NONE` and are never confirmed: nobody waits for them, fan-out cannot flood
  the confirmations channel, and a borrowed correlation would turn a delivery rejection
  into the failure of someone else's operation. The entries of a rule's own mass command
  carry `rules_echo_correlation` instead: the command's chain depth and nothing to confirm
  (`awaits_a_confirmation`). The commit's event keeps it, so the rules engine reads how
  deep the cause of each lamp's change was.
- Group and scene apply diffs are expanded by the apply orchestrator from a registry
  snapshot ([ADR-007](decisions/ADR-007-apply-orchestrator.md)), never by the registry.

### Merge rules

- **Observation order, not arrival order.** A producer stamps the earliest instant at
  which its value could have been true — a read stamps its start, not its finish — on a
  monotonic clock. The projector forwards stamps and never takes one of its own.
  The registry applies a fact only if `observation_supersedes` says it is not older than
  the last winner, within a bounded contention window (60 s); an unstamped fact, or one
  outside the window, falls back to arrival order, so a long-idle record never rejects a
  fresh command. `last_seen_ms` is
  wall-clock display data and is never the ordering key. A losing fact is confirmed
  `Ok`, publishes no event, and is counted (`runtime_updates_superseded`).
- **A producer writes only what it observed.** An absent field means unknown, never
  cleared. A status observation always yields a byte (`0` is "observed, all clear"), so
  `None` can only mean "did not look". A colour-only command states no power, and the
  stored power is kept.
- **Absence is the one error the registry stores.** It is set when a producer observes
  that the gear did not answer, cleared when the gear's own status or failure bytes
  arrive, and otherwise left alone; a repeated absence verdict commits nothing. Command
  outcomes are not stored as errors: nothing observable could clear them.
- **A read reports what the gear holds, and never invents.** A colour is published whole
  or not at all. A gear with no colour capability is a complete observation that clears
  the stored colour; a colour that was not read is `None`; a bus that stayed silent is
  not a fact about the gear. `QUERY COLOUR VALUE` answers `MASK` when a value is not
  available (inactive representation, lamp off) — `0xFFFF` for a 16-bit value, `0xFF`
  for a one-byte channel — and a `MASK` answer never becomes a value (value widths:
  [09](09-dali-protocol-rules.md)). The record stores exactly one colour representation,
  the one the mode names. Commands and the sniffer observe what was requested; only a
  read observes what the gear holds, so a read is also how a record converges after a
  gear clamps to its limits or after foreign frames the sniffer cannot decode.
- **On-ness is the power field alone; a level of 0 is a level.** A setpoint's level is
  optional: `None` states nothing, and `0` is the level DAPC 0 sets. What reaches the wire
  is `LightSetpoint::dapc_level()`: off is DAPC 0, a stated level goes as itself, and on
  with no level or with 0 goes out as `GO TO LAST ACTIVE LEVEL`. The commit records that
  level and the power `commanded_power()` names, so a bare 0 is recorded as off. The
  registry keeps `last_active_level`, the last lit level a command named or a read found with
  no fade running and `powerCycleSeen` clear, across the OFF that zeroes the level, and records it as the level a `GO TO LAST ACTIVE LEVEL`
  restores. It is a prediction: a read repairs it, a reboot empties it, a power cycle the
  status byte newly reports resets it to the record's MAX LEVEL and forgets the colour,
  and a gear never seen lit has none — then the level is honestly unknown. Surfaces
  reporting brightness omit it rather than publish 0.
- **A setpoint states a colour only if `states_color()` says so.** Parsed setpoints
  always carry a colour slot, so `color.is_some()` is not the test.

### Colour capability gate

Group, broadcast and scene-recall fan-out project one setpoint onto different gear. The
projector strips the colour for a member whose colour capability does not accept the
requested mode (`capability_accepts_color_mode`); power and level are never filtered. A
member whose device types were never read fails open; one that declared them without DT8
and was never seen in a colour mode takes no colour. A human capability override is applied when the read model is projected, never
stored, so clearing it returns to the hardware's own report. A known colour on a
single-target path is not filtered: it addresses one device.

An observed colour of mode `Unknown` — a foreign command that moved the colour to a value
nobody can know — carries the colour family of the command that moved it (xy, channels,
both, or colour temperature). It reaches a group or broadcast member, or a short address
bound to a virtual lamp, only if that lamp accepts the family; an unbound short address
has no capability view and fails open. The registry then forgets the stored colour of a
record in a DT8 colour mode, and a record without colour keeps its mode.

## Persistence

- Configuration persists as named slices (`SliceKey`, `dali2rust-platform::slice_store`)
  on the raw `storage` partition, two banks per slot, each bank with a sequence number
  and a CRC32 and its header written last: a torn write leaves the previous bank
  current. The superseded bank is erased after a successful commit, not before the next
  one. There is no filesystem on the device; on the host the same slices are files,
  written to a temporary file and renamed into place.
- The store's logic is host-compiled behind the `RawFlash` trait
  (`dali2rust-bsp::slice_store_core`); only the `esp_partition_*` binding is ESP-only.
  Its test fake has NOR semantics — a program only clears bits, only an erase sets them
  — which the file store cannot express. It does not replace a real power cut on the
  bench.
- A slice's slot is fixed arithmetic over its key, with no directory, and an installed
  slot never moves: a new slice gets a region after the last one, because an inserted
  slot re-addresses every slice behind it. The device-bank authority below depends on
  this — a moved bank would load whatever envelope lies at its new offset — so a test
  pins the installed offsets.
- 128 KiB of `storage` are not slices: they hold one firmware package for the buttons and
  the journal of its update (`dali2rust-bsp::package_region`,
  `dali2rust-button-update-runtime`). The region ends at the chip's 16 MB line, below which
  an address cut to three bytes is still the same address; `storage` goes on above the
  line, and nothing is kept there. The region opens only if it lies after the slices and
  inside the partition, which a test checks against `partitions-p4.csv` and the start
  against the partition found. The slices end at `0xF08000` and may grow up to the
  region, at `0xFE0000`: 864 KiB. Its header is written after the data, so a
  torn upload leaves no package, and it is not part of a configuration export.
- Physical devices are stored in banks of four short addresses, and a bank that loads is
  authoritative for its addresses even when it is empty. The registry never writes the
  legacy whole-adapter slot; a configuration import or a redundancy pull can, and the
  transfer lists it after the banks. Hydration — at boot, and on the reload after an
  import or a standby's pull — reads the legacy slot whenever a bank of the adapter is
  missing or rejected, so an adapter whose banks were never all written reads it every
  time, one cheap read while it is missing. It takes from the slot only devices of a
  waiting bank or of a bank not live in memory (no record, no pending write), and never
  a short that memory already holds. It then marks every such bank for rewrite when the slot
  loaded or did not decode, so later boots stop reading it; only the rejected banks when
  the slot is missing; and none when the slot's read fails.
- Input devices are stored in four banks of eight. A device is admitted to the first bank
  with room and stays in it until it is forgotten, and hydration puts it back in the bank
  that held it, so a new or forgotten device changes only its own bank and a flush that
  fails part-way leaves every device in the old or the new copy of its bank.
- Hydration, at boot and on every reload after an import or a standby pull, ends with no
  bank over eight: a bank's stored members keep their places in key order, ahead of
  devices only memory holds, and the rest are admitted again by the admission rule or,
  past the device cap, refused and logged. A device two banks hold takes the lower bank's
  copy, the newer one, since a flush writes the banks in order and stops at the first
  failure. Either repair marks the banks for rewrite; a load that needs none marks
  nothing. Import validation only checks that a bank decodes: the bank is how the device
  set is laid out in flash, not a fact about the devices, and a reload that keeps memory's
  devices beside an unread bank needs the same repair.
- A slice whose read fails is unread, not garbage: hydration keeps what memory holds (the
  default at boot) and never marks it for rewrite, and no flush writes it until a read
  succeeds. A flush that runs logs each slice it holds back, and
  `persistence.unread_slices` in `/api/v1/diagnostics` counts the slices and device banks
  waiting. The hold is per slice (the input-device banks wait together, because a bank not
  yet read would look like room for a new device), so a change made to another slice
  against the waiting one's defaults is saved. A slice that reads but does not decode is
  rejected and rewritten with defaults (§Versions).
- The registry worker reads the waiting slices again on its own turn, at most once per
  `HELD_SLICE_REREAD_INTERVAL` and never while a firmware write holds the flash. It reads
  only them — the four input-device banks together, a waiting device bank with the legacy
  slot — on the worker, and applies them on the reload stack through the per-slice
  hydration a boot runs. A read that succeeds settles the slice, the next flush writes
  it, and the worker announces the reload as an import does (§Hydration). A read that
  fails again leaves it waiting; `persistence.hydrate_error_total` and the log count a
  slice once, when it starts waiting, not on every retry.
- The stored copy wins. A change made to a waiting slice is made against what memory
  holds instead of the stored copy (the defaults, after a boot) and is replaced when the
  read succeeds: writing memory back would erase everything else the stored copy holds.
- A device bank also waits while the legacy slot that may hold its devices cannot be read.
  A lamp bound to an address of a waiting bank keeps the binding until the bank settles,
  and loses it then if the bank holds no device at that address.
- The registry worker flushes dirty slices after a short debounce, and at once after the
  configuration writes `command_flush_interval` names, through one reused 1 KiB chunk
  buffer.
- A schedule switch (`HclScheduleEnableCommand`, the rules' verb) changes the record and
  publishes at once, but its write is paced: the first unwritten switch opens
  `HCL_SWITCH_WRITE_INTERVAL`, the slice is written when it closes, and any earlier write
  of the slice carries the waiting bits. A rule that flaps a schedule costs one write per
  interval, not one per switch.
- An attribute read that only finds the gear's current DT8 colour moved (the colour type
  and values, which a running schedule changes all day) refreshes the record in memory and
  marks no bank: the stored copy holds the colour the record had when its bank was last
  written, and only a later read refreshes it.
- A record that changes short address (an address change, a device replacement) dirties
  the bank it left as well as the bank it joined: flushing only the destination would
  leave a stale copy that hydration restores as a second record for the same gear.
- The rules document is persisted by the rules runtime in its own slices (three source
  banks and a manifest), written from its own single-writer worker.

### Versions

- Each slice carries its own version (`PersistenceEnvelope::new(version, …)` has no
  default). A slice whose stored version differs is rejected at hydration and rewritten
  with defaults, so a bump erases that slice on every device. Bump only the slice whose
  shape moved, and say which slices a bump resets when announcing it.
- Hydration loads physical devices before virtual lamps and drops a binding whose device
  is gone. A physical-devices bump therefore orphans every virtual-lamp binding, and
  the group matrix (expressed over bindings) goes inert: it costs an installation a
  re-bind, not a re-scan. Weigh that before adding a persisted field.
- The drop is in memory only — hydration does not mark the virtual-lamp slice dirty — so
  the stored bindings survive until the next virtual-lamp write, and a controller
  re-scanned and rebooted before any lamp edit gets them back. The re-bind is the worst
  case; marking the slice dirty would make it certain.
- A reset of the DALI settings slice would set `applicationActive` to its default
  (active) and put a stood-down standby back on the wire, after an update or after a
  rollback to the image before it. So that slice never bumps: it grows only at its tail,
  an older image reads the fields it knows and ignores the rest, and a newer one starts a
  field the stored slice lacks from its factory value (`decode_grown_slice`). The poller
  settings took `button_watch` the same way, to keep what an installation had chosen; their
  slice may bump. Redundancy settings keep a slice of their own, whose reset
  (`enabled: false`) only switches the mechanism off. A standby that quietly stops standing by
  is still a loss, so the confirmed controllers' groups and the device groups this controller
  joined for its pair ([ADR-018](decisions/ADR-018-controller-redundancy.md)) joined that slice
  at its tail: one stored without them decodes with neither. A confirmation is checked against
  the number in `buttons`, so nothing is forgotten while that slice has not been read.
- A stored cluster settings slice that breaks a rule the REST resource enforces — a field
  out of its range, an enabled node without a cluster name, a shared wire naming this
  node, the storm combination — does not decode, and is rejected and rewritten with
  defaults like any other. A reset (a bump or a rejection) takes the node out of the
  cluster (`enabled: false`, node `0`, the factory forwarding) and touches no other slice.
- The node's channel and cluster-scene records live in that same slice, beside the
  generation each number has reached, so a slice imported alone cannot move the node
  number away from records it holds. Records are stored by their index in the node's
  block; a record whose generation was never issued, whose index repeats or leaves the
  block, or whose revision is `0` breaks the slice. A reset also erases the records and
  the generation memory: a record another node's part names is gone for it.
- A deleted channel leaves its birth mark as a tombstone at the slice's tail, one per
  number in the node's block, replaced by the next delete of that number and dropped when
  the node number changes. A broken tombstone is dropped alone. The tail grows like the DALI settings slice's: a slice stored
  before it decodes with no tombstones, and nothing is reset. After them, on the
  same terms, a mask of the channels that are switches.
- The node's parts — a group or a scene of one adapter linked to a channel or
  cluster-scene record — live in two slices of their own, `cluster_channel_parts` and
  `cluster_scene_parts`, so a part is not a reason to bump the settings slice. The
  channel slice is at version 2: each part also stores whether the node took its group;
  the bump from version 1 erases the stored channel parts and nothing else. A taken
  part's lamps are not stored with it: they are the group's desired membership in the
  group slice, and its written lamps the read-back membership on the physical devices. A part
  names its record by number and birth mark and is not removed with the record: a
  record deleted under it leaves an orphan that names a mark no live record carries. A
  part out of range, out of order, with generation or revision `0`, or a record linked
  twice on one adapter breaks its slice; a reset erases that kind's parts and nothing
  else. Liveness is checked when a part is written, not kept: after a node-number change
  a stored part may name a number of the new block with a mark no live record carries.
- A copy of another node's record that one of this node's parts names — home number,
  birth mark, name and revision — lives in two slices of their own,
  `cluster_channel_copies` and `cluster_scene_copies`, each at version 1. The registry
  worker writes a copy only on the cluster worker's command, after the cluster worker has
  taken the home node's whole set: it stores a number of another node's block that a part
  names by that mark, with a higher revision than the one held, and drops one on command.
  A copy no part names any more is pruned when a part is unlinked, when the node number
  moves the copy's number into the own block, and on hydration. A slice is bounded by the
  parts that can name a copy (`MAX_CLUSTER_COPIES_PER_KIND`, one per part), and its widest
  case fits the slots after the installed tail, which a test holds. A copy out of order, of
  a number past the last, with generation or revision `0` or a name past 64 bytes breaks
  its slice; an older image does not know the slices and leaves them unread and
  unerased, so an upgrade finds them as they were before the downgrade. A reset or a
  bump erases that kind's copies and nothing else: a record whose home is not heard is then
  not listed, and a replaced home node cannot take that record back until its home is
  heard again.
- Where the node's own entities stand in the cluster lives in one slice of its own,
  `cluster_placement`, at version 1, so a placement is not a reason to bump the
  virtual-lamp, group or input-device slices: per adapter, the lamps that are cluster
  lamps, and the lamps, groups, scene select and input devices published on the
  cluster's Home Assistant device, with one node-wide default for new entities. The
  default is applied when an entity is created — a virtual-lamp record made where none
  was, an input device admitted by a scan — and written into its placement, so changing
  the default moves nothing that exists; groups and the scene select always exist and
  never take it. Readers get facts through ports (`HaPlacementReadPort`,
  `HaPublishReadPort::ha_placement`), never the slice. A placement names a lamp
  only while its record exists: the command refuses a lamp without one, deleting the
  record clears its bits, a record made where none was starts with its bits clear —
  unless its adapter's virtual-lamp slice is still unread, when the record may only be
  waiting — and a reader sees a lamp's flag only while the lamp exists. An input device
  admitted while an input-device bank is still unread keeps the placement it has, for
  the same reason. A duplicate or
  out-of-range adapter row breaks the slice. When the slot is missing — the first start
  after the upgrade that introduced it — the node-wide `accept_single_lamps` that the
  cluster settings slice still stores makes every existing lamp a cluster lamp, and so
  does a slot that does not decode. The stored value is cleared only after a placement
  write has succeeded, so a failed write carries it again on the next start and it
  happens once, on a node without lamps too. A value left stored beside a placement —
  power lost between the two writes, a failed settings write, or an old backup of the
  settings imported — is inert while the placement reads. Every hydration that finds the
  placement stored — a start, an import or a pull — and a later read of the settings
  beside a placement already read clear it: a node that pulls its settings from a peer
  (`should_pull`, judged from its own redundancy and DALI settings, so a node that has
  not read them counts as one that does not pull) clears it in memory only and leaves
  the copy it pulled, every other node writes the settings back with it cleared. A
  standby promoted at runtime keeps the stored value until such a hydration. While the
  cluster settings slice or any virtual-lamp slice is unread, the carry-over waits and
  the placement is held back like an unread slice: edits to it stay in memory unsaved,
  and the re-read that settles those slices carries the value over on top of them. A
  placement slot whose both banks fail their check reads as missing, like any slot: once
  the value is spent that leaves every lamp without the flag, and while one is still
  stored it is carried again onto every lamp, undoing any flag cleared since; nothing
  counts either.
- What the Home Assistant bridge last delivered under which device lives in its own
  slice, `ha_delivered`, at version 1: one cluster tag and, per adapter, the entities
  delivered under the controller and those delivered under the cluster of that tag. An
  entity in neither map is unknown, and the bridge moves an unknown entity even to its
  controller: the other unit of a pair publishes the same `unique_id`s and may have
  delivered it under the cluster. So a missing or broken slot and a factory start move
  every entity once, and so does the first start of a build that brings the slice. A
  record under a cluster of another tag reads as unknown, and so does every record made
  under another controller id, discovery prefix or broker host and port: the slice keeps
  that identity, and a record under a new one starts the maps afresh. Before a move sends its empty
  config the bridge records the entity as unknown and waits until the registry reads it
  back; the slice write follows with the usual debounce, so a reset inside that window
  (power loss, panic, watchdog) can leave the old record, and a placement that is
  debounced too, behind, and the next start may then change that entity's device in
  place once. The bridge records the new device only once the broker has answered a SUBSCRIBE sent after the
  move's last config on the same connection. The registry stores what it is told through
  that one command and writes the slice only when a record changes it. The slice is not replicated: a change
  of `application_active`, by a command or by the wire, empties it, so a unit that takes
  over moves every entity once. A unit with redundancy enabled trusts nothing the slice
  carried across a start, since a unit that starts straight into the active role sees no
  change of role while the other unit may have moved an entity meanwhile; its first
  record drops what was carried. The slice is read once a start: a later hydration — an
  import's reload, a pull — leaves what this run has read or recorded, so a reload is
  never taken for a start. An out-of-range or duplicate adapter row or an entity in
  both maps breaks the slice. While it, the cluster settings, the placement or the
  redundancy settings is unread,
  the bridge announces nothing, and the re-read that settles them wakes it.
- What a scan learnt of the DB4B buttons lives in its own slice, `buttons`, at version 2,
  beside the input devices and never inside them: a button's identity, port mode and
  settings generation under the address it answered at. The serial number names the
  button, so a known serial read at another address moves the record there. A record at an
  address without an input device is never served, and the next change drops it unless an
  input-device bank is still unread; a boot that read every bank drops it, so a
  standby is never offered a button of no device. Forgetting the device forgets its button. The slice is transferred to a
  standby after the input devices. A missing or broken slot loses only what the next scan
  reads again. The same slice holds, per adapter, the number of the device
  group the buttons ask for a controller. A bump of the slice resets both until the next
  scan.
- A button's settings record sits in the same slice as a copy of the bytes last read, at
  its tail, so an image from before the copy reads its slice and an older slice keeps its
  buttons. It follows the serial number: the same button keeps it over a scan, takes it to
  another address, and another button at the address starts without one; the displaced copy
  waits in memory for its button, so two that swapped addresses keep theirs. The registry takes
  a record only whole, from chunks of one correlation id whose checksum fits, and an
  unchanged reading moves the time in memory and writes no flash. A stored record that no
  longer parses counts as unread. The slot holds a copy for every input device one
  adapter can have.
- An intended replacement of a button — the address that stays, the one the new button
  leaves and its serial number — sits at the tail of the same slice, and the registry
  confirms it only once the flash holds it, before anything moves on the wire. Whoever
  finds that serial number at the address that stays finishes the replacement in the same
  commit: the old button's name, actions and settings copy stay there. A failure proved to
  precede the move, a deletion of either device and another serial number at that address
  end the intent. A finished one stays as the answer to a repeated request until the next, or until
  a scan finds a device at the address the button left. `buttons` is written before the device
  banks, and a replacement that took its device along says so until the banks are saved too:
  the boot after a power cut between the two finds that mark and the device still listed, and
  brings the record home again. The mark is the only proof that a listed device is such a
  leftover, so nothing else is removed: not a device that stood there before, not one a scan
  or an event found there since, not an address with a button of its own. Only a boot that
  read every device bank settles; a reload or a configuration pull never does, because its two
  slices may be of different moments. For the same reason the manifest and the export give the
  mark as finished: it speaks only of the device banks beside it in the same flash. A leftover a
  boot could not settle stays listed until somebody deletes it. One gap is known: while
  the flash still holds the mark, a device found at the left address takes it back with a write
  of `buttons`. If that write fails, the device banks are written and the power goes before the
  next try, the boot deletes the device, and a scan has to find it again. The stored device
  record carries no identity that could tell it from the leftover.
- What the controller does for a key lives in its own slice, `key_actions`, at version 1: up to
  128 actions by device address, instance and gesture, transferred to the standby. A bump
  empties it, and each button still has the part of its own. An action comes in chunks of one correlation id and is
  checked whole; one that needs the button is held until `Dali103KeySavedEvent` of the same
  correlation, and a failed operation drops it, so a refusal leaves the old action in force. A key
  takes one held save at a time, a request that ends in a refusal releases its own, and what takes
  the device's actions away takes its held saves too; the operation succeeds only when the
  registry put the action in force.
  Actions follow the button's serial number as its settings do; the displaced ones wait in memory
  only. The write that first names the controllers' group in a button's settings brings the parts it
  already had as actions, never over an action that is there; a read brings nothing. A row keeps
  whether the button's part follows the action or is the operator's own; a part the button changed
  by itself becomes its own, and rebinding a lamp writes nothing to the button.
  What the keys' indicators show is a second list at its tail, held, moved and transferred as actions
  are; an older slice decodes with none.
- What a standby changed while it led the bus lives in `pair_edits`, at version 1: per changed
  slice, the versions the change was made on. It is written ahead of the change by the
  replication runtime's wrapper of the slice store, belongs to this unit and never transfers. An
  event that only reports evidence is listed in `only_observes`; one that is not counts as a
  user's change, and so does evidence that creates, moves or removes a record
  (`note_a_moved_record`), unless a copy that waits here brings the same device. Evidence written
  in the lead has its base saved too, once per slice per lead. A
  bump or an unreadable one empties it, and what was not handed over yet gives way to the
  primary's version ([ADR-018](decisions/ADR-018-controller-redundancy.md)).
- A copy from the peer lands on a unit that does not stand by only if every device it names is
  known there or comes with it, and no device a lamp or a key action still names there goes; what
  does not fit is refused by whole families and served in `/api/v1/redundancy` with which of the
  two it was (`device_references.rs`).
- Slices that name a device are written ahead of the slice that holds it, so a power cut between
  the two leaves no name of a device that is gone; a device without its row is found by a scan.
- A button whose port mode changed has other instances under the old numbers. The registry
  relists them by the mode, whoever changed it, in the same commit, and publishes a required
  `ButtonPortModeChangedEvent`, on which the rules worker disables, in the stored document's
  switches, the rules a key of that device triggers. The same commit drops the actions of that
  button's keys: an instance number names another key after it.
- The registry keeps the controller in its buttons' device group: it joins at hydration, at
  the choice and at an import that names another number, and a wire command that removed it
  puts it back under the same lock, so no reader sees it out. It leaves the group of a replaced
  number at once only as a single controller. While redundancy is enabled it stays in every
  group it joined, and switching redundancy off leaves all but the current ones.
  `set_by.device_groups` then says `controller`. The DALI settings slice, which is this
  unit's own, follows; the number travels to the standby in `buttons`. A unit that lost the
  number but is in exactly one group, joined by itself, takes that one back at the first
  recognised button: a search would find its pair answering there and move on.
- Whether a button answers is not persisted: the last answer, the count of silences and the
  cause of a pause live beside the record, and `ButtonPresenceChangedEvent` goes out only
  when the state they make has moved, or when a reload replaced what it is made of. An event
  or a notification from the button counts as an answer. With
  `button_watch` off the state has neither a link nor a pause: the record's `present`, which
  scans and events keep, is all that is known.
- The registry takes a record of its own block back only on the cluster worker's command,
  and never on the standby: it adopts a copy into an empty position whose generation memory
  is below the copy's generation, raises the memory of a position, live or empty, to the
  highest generation its peers name there, and refreshes a live record only at the same mark
  with a higher revision. A live record is never replaced, and generation `u32::MAX` is never
  taken, so one part naming it cannot use a position up; a member naming generations just
  below it still can, which ADR-035's trust in the members of one cluster name allows.
- Data one read restores — live measurements, memory-bank content beyond the persisted
  attributes — lives beside `attributes` on the record and is not persisted, so it costs
  no version. It is blank after a reboot until re-read, and the provenance shown with it
  says so.
- A field widened within its varint (`u16` to `u32`) keeps the slice's version: the
  stored bytes still decode. After a rollback the older image rejects only a bank that
  holds a value past the old width, which loses that bank's device records and orphans
  their virtual-lamp bindings; a bump would do that to every bank at every rollback.
  A `u8` is a raw byte, which a varint reads unchanged only below `0x80`. The widening
  keeps the version when two tests hold: no value the older image could store reaches
  `0x80`, and the field after it refuses the second byte of a larger value, so after a
  rollback the older image resets the slice instead of shifting its fields.
- A bump whose only purpose is to discard stored data is legitimate once per reason,
  named in the commit that bumps it; a second one needs a real mechanism.

### Hydration

- There is no hydrate worker and no `RegistryHydratedEvent`. The store is built and
  `hydrate_from_store` runs once during composition, on a one-shot thread with a large stack
  that is joined before any worker starts and before HTTP is mounted: the store is a
  multi-KiB value, which `main` has no room to build. Mutating HTTP is therefore never served
  before hydration — by boot order, not by a gate. A change to the boot sequence keeps
  "hydrate joins before HTTP mounts" or adds an explicit gate.
- An import and a standby's pull reach the store only through the registry worker: it
  flushes the dirty slices and any HCL switch still waiting, decodes each staged slice (a
  bank family in one batch — the rules banks, the input-device banks — is taken or refused
  whole, and a pass drops a family whose fetch failed), writes the slices that decode and
  reloads them through the per-slice hydration a boot runs, on a PSRAM stack: the slices
  written, the shares they belong to (the four input-device banks together, every bank of
  an adapter whose whole-adapter slot was written), an adapter's virtual lamps after its
  devices (a binding is checked against them), the cluster settings and placement
  together (the placement decides what the settings' stored flag does), the cluster
  copies after the parts or settings that prune them (a copy pruned in memory is still
  on flash), and the slices still waiting for a read;
  nothing else. It reads them first,
  because a task on an external stack must not call flash
  ([ADR-012](decisions/ADR-012-async-chunked-config-writes.md),
  [ADR-018](decisions/ADR-018-controller-redundancy.md), [07](07-memory-and-cores.md)). A
  slice that reload would read and whose change the flush could not write refuses the
  import (`unsaved_changes`, or `flash_busy` while a firmware write holds the flash)
  before anything is written, since the reload would replace the change with the older
  stored copy; a slice stuck elsewhere keeps its change and does not block it. When the
  reload that should follow a write does not run, every slice it would have read is held
  from the flush, like an unread one, until a read succeeds; the reloaded event still
  tells the other holders that the store changed.
- A reload replaces: a slice that loads is the whole truth for its share of memory, so a
  record it lacks — a forgotten device, an old address, a deleted lamp, a scene row — is
  dropped, while the runtime fields of a record it keeps stay. A slice that does not load
  leaves its share alone, and the four input-device banks are one share.
- Every record a reload replaced is announced with the changed-event its write publishes,
  through the same helpers: the records the slice holds afterwards and the ones memory
  held before, so a dropped one is announced too. The slices an import wrote count, and so
  do the waiting slices the reload settled. A reload that fails announces no record.
- The announcements are paced, because a whole-configuration import names more records
  than the events ingress or a parked subscriber's inbox holds. The registry worker queues
  them, one entry per record however often it is queued, settings and schedules first, and
  drains them after its turns, the idle one included, at most `ANNOUNCEMENT_PACING` per
  receive window however many turns fall in it, sized so that a subscriber parked for a
  heartbeat still has room for them. One the ingress refuses stays queued for the next
  window. Each announcement reads its record when it goes out;
  `RegistrySliceReloadedEvent` is not queued.
