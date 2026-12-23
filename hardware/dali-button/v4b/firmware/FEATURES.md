# DB4B firmware feature specification

This is the target feature set of the DB4B firmware. [BUTTON.md](BUTTON.md) describes the `device` image that implements it, and the [firmware README](README.md) the link layer and the bench images. Every feature below rests on a mechanism of IEC 62386, so a third-party application controller sees an ordinary Part 103 control device with Part 301 push buttons, a Part 302 encoder where one is fitted and Part 332 indicators. The controller and the board are both ours. The extras therefore travel through standard carriers that the standard leaves to the manufacturer: manufacturer-specific memory banks, the Part 105 device key and the timing of standard queries. They add no private frames.

Standards: IEC 62386-101 (system, transactions, collisions), -103 (control devices), -105 (firmware transfer), -301 (push buttons), -302 (absolute input devices), -332 (feedback). Clause numbers refer to the editions in `documentation/IEC62386/`.

## Bus identity

One bus unit holds two kinds of logical function.

| Function | Standard | Content |
| --- | --- | --- |
| Input device | 103 §9.3, 301, 302 | One instance per input, as the port mode assigns (see Inputs) |
| Feedback | 332 | Feature type 32 on each button instance, one indicator per key |
| Application controller | 103 §9.2.3 | `applicationControllerPresent` = TRUE. It acts only in fallback mode |
| Memory bank 0 | 103 §9.10.6 | GTIN, hardware and firmware versions, identification number. Part 105 checks all four. The number starts with `DB 4B`, by which a controller knows the product; the other six bytes are a hash of the chip's unique ID |
| Memory bank 2 | 103 §9.10.8 | Manufacturer configuration record (see Configuration) |

## Inputs

The four contact inputs K1–K4 (PB12–PB15) are assigned by a port mode in the configuration record.

| Port mode | Instances |
| --- | --- |
| Four keys | K1–K4 → four type 1 instances (301) |
| Encoder and two keys | K1/K2 → one type 2 instance (302) for the encoder; K3, K4 → two type 1 instances |
| Encoder with push and one key | K1/K2 → type 2; K3 → the encoder's push switch, type 1; K4 → type 1 |

A change of port mode changes the instance count, so the controller re-reads the device as after a reset.

## Groups

Groups exist on three levels, and all three are supported.

- Instance groups (103 §9.4.5): each instance belongs to up to three of the 32 instance groups. An application controller configures many instances at once through them, and event scheme 4 sends an event addressed by instance group and type.
- Device groups (103 §11.5.9–11.5.12): the board belongs to any of the 32 device groups. Event scheme 3 addresses events by device group, and the controller can configure, quiesce or update several boards with one command.
- Event schemes 0–4 (103 Table 8) are all accepted: instance, device, device/instance, device group and instance group addressing.
- Lamp groups: a fallback action targets a control gear group 0–15 (see Fallback application controller).

## Push-button events

The instances follow Part 301 without extensions.

- Events: button released, button pressed, short press, double press, long press start, long press repeat, long press stop, button stuck, button free (301 Table 2).
- Event filter defaults: short press, the three long-press events and stuck/free enabled; released, pressed and double press disabled (301 Table 3).
- Timers in NVM with their 301 Table 4 defaults: `tShort` 500 ms or the device minimum if longer, `tDouble` 0 (double press off), `tRepeat` 160 ms, `tStuck` 20 s, each within ±5 %.
- `eventPriority` defaults to 3 and accepts 2–5 (301 §9.4.1). `instanceActive` follows 103; groups and event schemes are in Groups.
- When the bus is busy, at least the last event is sent. Events that occurred during a system failure are discarded, not replayed (301 §9.4.7).

## Encoder

A relative rotary encoder has no standard instance type of its own. It is presented as a Part 302 absolute input whose position the board integrates, so any Part 103 controller can read it.

- `inputValue` is a virtual position from 0 to 2^`resolution` − 1. Each detent moves it by one step, and it stops at both ends (302 Table 1).
- A change sends a position report event (302 Table 2). The deadtime timer `tDeadtime` limits the event rate during a fast turn, and the last position is always sent (302 §9.5.2).
- `eventPriority` defaults to 3 (302 §9.4.1).
- The configuration record marks the instance as an encoder. Our controller then reads the difference between two reports as a relative turn and recentres the position, so the ends are never reached in use.
- Quadrature decoding runs on pin-change interrupts. The transition table rejects contact bounce, so no debounce delay is added.
- In fallback mode a turn maps to dim steps on the configured target, and the push switch behaves as a key.

Contact current matters at 3 mA. An encoder that rests in a detent with a contact closed draws pull-up current all the time. Choose an encoder whose contacts are open in the detent, or measure the resting current.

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
- Defaults: a 10 s period, a 30 s loss timeout and 2 queries to return. The loss timeout and the number of queries are in the configuration record. The period belongs to the controller, and the board does not need it.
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

The record is versioned and has a CRC and a generation counter. It is committed to the MCU's data EEPROM using rotating records, preserving the previous valid generation throughout an update. The latest valid generation wins. The system controller reads bank 2 back to see a change made by NFC.

## Firmware update

### Image and slots

- One signed package serves both delivery paths. Its layout follows 105 Annex A.
- Flash holds a bootloader and two firmware slots, one per bank of the STM32L071CZ's dual-bank flash (RM0377 §3.3.1). The bootloader starts a slot only after its signature has been verified, and it keeps the previous slot until the new one runs.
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

Each button instance carries Part 332 feedback, implemented from the first feature release.

- Variables and commands follow 332: `feedbackActive`, `feedbackTiming`, active and inactive brightness (332 §9.5). Visual feedback without colour.
- `feedbackActive` is set by the controller or, in fallback mode, by the board itself after its own command, so the key shows the state it last commanded.
- The configuration record states whether indicators are fitted. Without them the board reports no feedback capability, so a controller never drives an indicator that does not exist.
- A power governor decides what actually lights. It measures STORE and grants the indicators only the current left after reception, transmission and the MCU. Brightness is reached by PWM duty within that grant, and the indicators are the first load shed when STORE falls. Whether they light visibly on a given bus is therefore a measurement, not a promise.
- Hardware: U8 pins 16–19 (PWM1–PWM4) drive the indicators through R21–R24 (10 kΩ, the LED assembly variant) to J4 pins 1–4, with GND on pin 5; the LEDs sit off board. Pins 16–19 are PA6, PA7, PB0 and PB1, which carry TIM3 channels 1–4 as AF2 (DS10690), so one timer otherwise unused by the firmware produces all four PWM outputs.
- With 10 kΩ in series, an indicator at full duty draws at most about 0.15 mA from 3.3 V, so all four together stay near 0.6 mA; low-current LEDs are needed for visible light at that current. The governor's thresholds come from a measurement with the chosen LEDs.

## Implementation constraints

- Physical layer: timer capture timestamps every received edge, and timer compare places every transmitted edge, as in the current image. The decoder compensates rising-edge and falling-edge asymmetry from the timestamps. The CPU sleeps between edges.
- Clock: the timers run from the MSI, which is calibrated against the 32.768 kHz LSE.
- Size: an image has 92 KiB, one bank less the bootloader's place.
- Current: sleep between edges and a low MSI frequency keep the logic small against the 3 mA budget. Flash programming, NFC sessions, encoder contacts and indicators are the loads to measure.

## Work on the system controller

- Send the supervision query to each DB4B.
- Configure fallback actions through memory bank 2 and read back changes made by NFC.
- Implement the Part 105 transmitter with quiescent-mode orchestration. The [conformance gaps](../../../../documentation/reference/iec62386-conformance-gaps.md) currently list Part 105 as not needed.

## Open decisions

- The GTIN for memory bank 0. Part 105 block 0 requires one, and the image carries a placeholder.
- Who holds the signing key. The scheme is ECDSA P-256 over SHA-256.
- Supervision defaults against the bus load of a full installation.
