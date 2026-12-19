# DB4B firmware feature specification

This is the target feature set of the DB4B firmware. The [firmware README](README.md) describes what the current image implements. Every feature below rests on a mechanism of IEC 62386, so a third-party application controller sees an ordinary Part 103 control device with four Part 301 push buttons. The controller and the board are both ours. The extras therefore travel through standard carriers that the standard leaves to the manufacturer: manufacturer-specific memory banks, the Part 105 device key and the timing of standard queries. They add no private frames.

Standards: IEC 62386-101 (system, transactions, collisions), -103 (control devices), -105 (firmware transfer), -301 (push buttons), -332 (feedback). Clause numbers refer to the editions in `documentation/IEC62386/`.

## Bus identity

One bus unit holds two kinds of logical function.

| Function | Standard | Content |
| --- | --- | --- |
| Input device | 103 §9.3, 301 | Instances 0–3 of type 1, one per key K1–K4 |
| Application controller | 103 §9.2.3 | `applicationControllerPresent` = TRUE. It acts only in fallback mode |
| Memory bank 0 | 103 §9.10.6 | GTIN, hardware and firmware versions, identification number. Part 105 checks all four |
| Memory bank 2 | 103 §9.10.8 | Manufacturer configuration record (see Configuration) |

## Push-button events

The instances follow Part 301 without extensions.

- Events: button released, button pressed, short press, double press, long press start, long press repeat, long press stop, button stuck, button free (301 Table 2).
- Event filter defaults: short press, the three long-press events and stuck/free enabled; released, pressed and double press disabled (301 Table 3).
- Timers in NVM with their 301 Table 4 defaults: `tShort` 500 ms or the device minimum if longer, `tDouble` 0 (double press off), `tRepeat` 160 ms, `tStuck` 20 s, each within ±5 %.
- `eventPriority` defaults to 3 and accepts 2–5 (301 §9.4.1). Instance groups, `instanceActive` and the event scheme follow 103.
- When the bus is busy, at least the last event is sent. Events that occurred during a system failure are discarded, not replayed (301 §9.4.7).

## Multi-master transmission

The board is a full multi-master unit: it detects collisions, backs off and retries by the rules of 101 §9. Several boards share one bus without a leader because arbitration happens per frame.

- A unit of work that needs more than one frame is a 101 transaction. Its later frames use priority 1, so no other master can start between them (103 §9.13.1).
- A retry after a collision or a busy bus repeats the whole transaction.
- Priorities: priority 2 for commands caused by a key press, the instance's `eventPriority` for events, priority 3 for configuration answers.

## Fallback application controller

The board's application controller is idle while the system controller is alive. When the system controller is lost, the board drives lamps directly from its keys.

### Standard mapping

- `applicationActive` (103 §9.9.1, NVM, default TRUE) arms the fallback. `DISABLE APPLICATION CONTROLLER` from any application controller turns it off. While `applicationActive` is FALSE the board never sends commands.
- An active application controller has no duty to transmit, so a passive controller in normal mode is compliant.
- Quiescent mode (103 §9.9.3) suppresses every forward frame, fallback commands included.
- The input instances keep sending events in both modes.

### Supervision

DALI frames carry no sender, so the board cannot tell its controller's traffic from anyone else's. Supervision therefore uses a frame that only a live controller sends: an addressed query to this board.

- The system controller sends one query to each DB4B every supervision period at priority 5. The active node sends it, so a redundancy takeover keeps the supervision going.
- The board enters fallback after a loss timeout without a query addressed to it. It returns to normal after a configured number of consecutive supervision queries. The asymmetry is the hysteresis.
- Defaults: a 10 s period, a 30 s loss timeout and 2 queries to return. All three are in the configuration record.
- After power-up the board starts in normal mode, so fallback engages only after a full loss timeout.
- Entering or leaving fallback changes no lamp. Only key events produce commands.

### Actions

Each instance maps each 301 event to at most one action.

| Field | Values |
| --- | --- |
| Target | Short address, group 0–15 or broadcast |
| Command | OFF, RECALL MAX LEVEL, RECALL MIN LEVEL, GO TO SCENE 0–15, DAPC level, toggle, dim up, dim down, dim with alternating direction |
| Level check | Off or on, per instance (see below) |

Long-press repeat sends one dim step per `tRepeat`. The alternating dim reverses direction at each long press start.

### Toggle and level check

With the level check off, the board toggles from the state it last commanded.

With the level check on, the board reads the target before it acts. The query and the command form one transaction, so two boards that control the same lamps both act on the state left by the other.

- Short-address target: `QUERY ACTUAL LEVEL` decides on or off.
- Group target: `QUERY LAMP POWER ON` to the group. Any backward frame, including a violating frame from several answers, means at least one lamp is on, and the board sends OFF.
- Silence proves nothing by itself because the target may be absent. On silence the board falls back to its own last state.

## Configuration

The same parameters are reachable in three ways, and all three write one record.

- Standard commands: timers, event filters, `eventPriority`, instance groups, `instanceActive`, `applicationActive` (103, 301).
- Memory bank 2 written with the standard memory-bank write commands and the bank's lock byte (103 §9.10.5). This carries the fallback actions, the supervision timing and the level-check options.
- NFC: a phone writes the same record bytes into a reserved area of the tag. The MCU reads it, checks the format version, CRC and value ranges, and applies it. The tag's RF password protects the area. Tag content is untrusted input.

The record is versioned and has a CRC and a generation counter. It is committed to the MCU's data EEPROM as two copies, so a power loss leaves the previous valid copy. The latest valid generation wins. The system controller reads bank 2 back to see a change made by NFC.

## Firmware update

### Image and slots

- One signed package serves both delivery paths. Its layout follows 105 Annex A.
- Flash holds a bootloader and two firmware slots, one per bank of the STM32L071CZ's dual-bank flash (confirm against RM0377). The bootloader starts a slot only after its signature has been verified, and it keeps the previous slot until the new one runs.
- Because the previous image survives, `fwUpdateCancelSupported` is TRUE (105 §9.5).
- The 105 CRCs protect the transfer only. Authenticity comes from the signature, which the 105 device key field can name (105 Table 3).

### Over DALI (Part 105)

- Part 105 frames are 32-bit forward frames (105 §7.2). The receiver already accepts that length.
- `START FW TRANSFER` addressed to one unit, a group of short addresses, broadcast or broadcast unaddressed starts a mass update. Block 0 carries the GTIN and version ranges, so units of other types reject it (105 §9.6.2.1).
- A data frame carries three bytes. With priority-1 settling that is about 45 ms per three bytes: roughly 10 min for 40 KiB and under 20 min for 64 KiB (105 §9.3). Every unit receives the same blocks in parallel.
- The controller checks each unit with `QUERY BLOCK FAULT` and resends only the faulted blocks, then sends `FINISH FW UPDATE` and `RESTART FW`. An interrupted transfer resumes or restarts over the bus (105 §9.6.6).
- Short addresses, configuration and other NVM variables survive the update (105 §9.6.3).
- A block is programmed only while STORE is above its threshold. Flash erase and program currents must be measured against the 3 mA budget.

The system controller performs the update. Before the transfer it stops its own background traffic (poller, HCL, rules). It also puts the other control devices in quiescent mode and renews the mode before its 15 min expiry (103 §9.9.3, 105 §9.6.5).

### Over NFC

The phone sends the same package through the tag's 256-byte fast-transfer mailbox. The MCU takes it in chunks into the inactive slot and runs the same verification. The board must be on DALI power, because the tag's energy-harvesting output is unused. This path needs the hand-fitted U9.

## Indication

A later hardware revision may add one indicator per key, controlled through Part 332 feedback instances. The V4B has none. Each indicator's current counts against the 3 mA budget.

## Implementation constraints

- Physical layer: timer capture timestamps every received edge, and timer compare places every transmitted edge, as in the current image. The decoder compensates rising-edge and falling-edge asymmetry from the timestamps. The CPU sleeps between edges.
- Clock: the timers run from the MSI, which is calibrated against the 32.768 kHz LSE. Frames from the system controller can serve as a second reference.
- Size: the current image is under 10 KiB of 192 KiB flash and under 1 KiB of 20 KiB RAM. The full feature set is estimated at 30–40 KiB per slot.
- Current: sleep between edges and a low MSI frequency keep the logic small against the 3 mA budget. Flash programming, NFC sessions and indicators are the loads to measure.

## Work on the system controller

- Send the supervision query to each DB4B.
- Configure fallback actions through memory bank 2 and read back changes made by NFC.
- Implement the Part 105 transmitter with quiescent-mode orchestration. The [conformance gaps](../../../../documentation/reference/iec62386-conformance-gaps.md) currently list Part 105 as not needed.

## Open decisions

- The GTIN for memory bank 0. Part 105 block 0 requires one.
- The signature scheme and its verification time on a Cortex-M0+ at the MSI frequency.
- Whether the protocol layer is shared with the controller's Rust crates or stays in C.
- Supervision defaults against the bus load of a full installation.
