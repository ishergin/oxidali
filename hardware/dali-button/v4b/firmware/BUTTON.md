# DB4B button firmware

The `device` image: a Part 103 control device with push buttons, an optional encoder, indicators, an application controller that replaces a silent one, and firmware update. [FEATURES.md](FEATURES.md) says what it must do and why, [README.md](README.md) describes the link layer below it and the emulation, [NFC.md](NFC.md) the tag. Nothing here has run on a board.

## Structure

| Part | Where |
| --- | --- |
| All behaviour: Parts 103, 105, 301, 302, 332, the question at a press, replacement actions, settings, outbox | `crates/dali2rust-button-core` |
| Settings record, shared with the controller | `crates/dali2rust-button-record` |
| Link layer: capture, arbitration, transmission | `crates/dali2rust-button-link`: [wire](../../../../crates/dali2rust-button-link/src/wire/mod.rs), [capture](../../../../crates/dali2rust-button-link/src/capture.rs), [fast_tx](../../../../crates/dali2rust-button-link/src/fast_tx.rs) |
| Storage, update, restart, lights, tag requests | The same crate: [service](../../../../crates/dali2rust-button-link/src/service/mod.rs), [journal](../../../../crates/dali2rust-button-link/src/journal.rs), [tag](../../../../crates/dali2rust-button-link/src/tag/mod.rs) |
| Registers, interrupts, watchdog | [src](src/lib.rs), [src/mcu](src/mcu/mod.rs) |
| Bootloader | [boot.rs](src/bin/boot.rs), its decisions in [boot](../../../../crates/dali2rust-button-link/src/boot.rs) and [image](../../../../crates/dali2rust-button-link/src/image.rs) |
| Host simulation of several buttons, lamps, a controller and a phone on one bus | `crates/dali2rust-button-sim` |
| The controller's composed stack and the button's firmware on one simulated bus | `tests/dali2rust-bdd/src/button_wire.rs`, `features/button/controller.feature` |

All of it is Rust. The three crates are `no_std` and have no `unsafe`. The simulator runs them as they are. Only the register code differs, and the emulator runs that.

| Priority | Interrupt | Work |
| --- | --- | --- |
| 0 | TIM2 | Edges, compares, the running transmission |
| 1 | TIM21, TIM6 | Clock reference, STORE sampling |
| 2 | PendSV | Wire state machine, received frames into the core, next frame out of it |
| 3 | Service (software) and key lines | Keys, storage, update, lights, tag |
| Thread | — | Check of a received image, sleep |

Several levels change bits of one register, such as the clock enables in `RCC_APB2ENR`. Every read-modify-write goes through `set`, `clear`, `change` or `enable` of [Registers](src/registers.rs), which mask interrupts between the read and the write.

The service level holds the core only for short exchanges. PendSV that arrives meanwhile is asked again when the core is released.

## Settings

Memory bank 2 carries one record. Write `0x55` to the lock byte, write the settings, then write `0xA5` to location `0x08`. Nothing takes effect before that, and a record with a value outside its range is refused as a whole. Closing the lock drops the bytes that were staged and not committed. An open bank that nobody writes to for a minute closes by itself in the same way.

| Location | Content |
| --- | --- |
| `0x01`, `0x08` | 0 applied, 1 staged, 2 refused |
| `0x02` | Lock byte |
| `0x03` | Format, 2 |
| `0x04`–`0x05` | Generation, one more after every applied change |
| `0x06`–`0x07` | CRC-16 of the settings in force |
| `0x09` | Any write recentres the encoder position |
| `0x10` | Port mode: 0 four keys, 1 encoder and two keys, 2 encoder with push and one key |
| `0x11` | Bit 0: indicators fitted |
| `0x12` | Device group of the controllers, 0–31; `0xFF` none, then the button asks nobody |
| `0x13` | Bit 0: encoder reversed |
| `0x14` | Contact transitions per detent: 1, 2 or 4 |
| `0x15`–`0x17` | 0 |
| `0x18`–`0xFB` | The actions, one after another; the first zero byte ends them |

The format is defined once, in `crates/dali2rust-button-record`, which the button, the controller and the simulator share.

### Actions

| Byte | Content |
| --- | --- |
| 0 | Length of the action, this byte included |
| 1 | Bits 0–3 the gesture or the turn, bits 4–5 the instance, bit 6 repeats while the key is held |
| 2 | Whose state picks the list: a target asks that lamp or group, or one of the two codes for "always the first list" and "the button's own last action" |
| 3 | Steps in the list for lit lamps (bits 0–3) and for dark ones (bits 4–7), up to 8 each |
| 4… | The steps of both lists |

Gestures in order: released, pressed, short, double, long start, long repeat, long stop, free, stuck. For an encoder instance the code is a turn: clockwise, counter-clockwise, and the same two with the push held.

A step is a verb, a target where the verb needs one, and an operand: off, maximum, minimum, last active level, up, down, up and down in turn, step up, step down, on and step up, step down and off, stop fading, warmer, cooler, hue forward, hue back, level, scene, colour temperature, RGB colour, pause up to 60 s, a raw 16-bit or 24-bit frame sent once or twice. A raw frame that would take short addresses away or silence the bus is refused. A colour and a level of one target in a row, in either order, become one change of the lamp; a colour after "last active level" is activated before the lamp is switched on. A list that reaches a pause ends there when a newer press of the same key waits.

A change of port mode gives the instances their factory variables.

## Statistics

Memory bank 3 is read-only and holds seventeen 32-bit counters, the most significant byte first, from location `0x04`; `0x03` is their format, 1. Reading the first byte of a counter latches the other three (103 §9.10.4). A counter stops at its largest value. All of them live in RAM, start from zero when the microcontroller starts and survive a loss of the bus that the supply store carries it through. The first counter is the seconds since that start. `RESET MEMORY BANK` restores the lock byte and leaves the counters alone.

PendSV does all the counting; TIM2 does none. The map is in [`statistics.rs`](../../../../crates/dali2rust-button-record/src/statistics.rs), and what each number means is in the [module's page](../../../../documentation/product-design/runtime-modules/dali-button/statistics.md).

## Memory

| Flash | Content |
| --- | --- |
| `0x08000000` | Bootloader, 4 KiB at most |
| `0x08001000` | Slot 1, 92 KiB |
| `0x08018000` | Unused, mirrors the bootloader's place |
| `0x08019000` | Slot 2, 92 KiB |

An image starts with its vectors, then a header at `0xC0` with length, versions, purpose and CRC-32. The same image runs from either slot: for slot 2 the bootloader maps bank 2 to the address of bank 1.

The running image writes only the other flash bank and the EEPROM bank mapped with it, so code never waits for its own memory. Variables and settings live in two journals of 32 and 3 slots there. Records are read from both banks, and the newest valid one wins, so an update keeps them. The last 32 words of each EEPROM bank hold the boot state.

## Build

```sh
sh build.sh /tmp/db4b device
sh build_boot.sh /tmp/db4b
python3 package.py /tmp/db4b/db4b-device.elf --firmware 1.1 --gtin ... --out /tmp/db4b/update
```

- `device` is the image of a board without a tag and `device-nfc` of a board with one. They are hardware 4.1 and 4.2, so neither installs an update of the other. The tag itself is prepared by the `provision` image ([NFC.md](NFC.md)).
- The build writes the hardware and the purpose into the header, and `package.py` only carries them over. A `provision` or `device-test` image is marked as a service image: a programmer writes it, while `package.py` makes no update file of it, the controller refuses such a file and the button does not start it after a transfer.
- `package.py --image-only` writes the finished image for a programmer.
- The image does not set the brownout level. Program `BOR_LEV` in the option bytes over SWD in production ([assembly](../assembly/README.md#programming)); `db4b_brownout` shows what the part has.

## Without a controller

A key with a mapped action sends its event first and then asks the controllers' device group `QUERY APPLICATION CONTROLLER ENABLED` at priority 5. Any answer, a violating one included, leaves the action to the controller. Two silences in a row run the action, so both devices act only when two answers of a live controller are lost one after the other. A window that a foreign frame took is not a silence. A held key and a continuous turn ask once and keep the verdict until the release or the pause.
The question to the lamps and the first command form one transaction, except a command longer than 7 frames, which is every RGB colour: it is a transaction of its own. A foreign forward frame inside a transaction starts it over. A group is asked `QUERY LAMP POWER ON`; its silence is followed by `QUERY CONTROL GEAR PRESENT`, and a second silence leaves the decision to the button's own last action: the lamps are taken to be as the list that ran last left them, a list that only dims leaves them as they were, and "step down and off" counts as off, so that the next press can light them again. One lamp is asked `QUERY ACTUAL LEVEL`. The rest of a list goes frame by frame, with events and answers in between.

`DISABLE APPLICATION CONTROLLER` turns all of it off, and the button only sends events.

A record with actions and without a group makes the button act by itself, always. While its application controller is enabled it asks nobody and sends no input event of any instance: a key without an action, the encoder and a stuck key included. The stored event filters, `instanceActive` and the answers to queries stay as they are, and the events return with the next record or with `DISABLE APPLICATION CONTROLLER`, without a restart. The power notification is still sent. A record without actions and without a group, the factory one, sends events.

This departs from 103 §9.7.4 and from §9.4.7 of 301 and 302, which require an event for a change of the input: an event would make a controller act on the same press.

## Update

A transfer follows IEC 62386-105. Block 0 selects the units by GTIN, hardware and firmware version, and its device key must be `DB4B`, 1, 1 and ten zeros. A data block carries one flash page. Pages are written only after the running image is confirmed. A page is erased, written in halves and compared, each step on a fresh STORE sample and an idle bus.

`FINISH FW UPDATE` answers when something is missing. After it the image is checked at thread level while the button keeps working: header, length, hardware and CRC. An image is not signed: these checks find damage and a wrong product, not a stranger. `QUERY FW RESTART ENABLED` tells when it is ready. A refused image loses its first page, never starts and has to be sent again.

`RESTART FW` starts the new image on trial. One valid frame confirms it: a frame from the bus, or its own frame heard back without an error. Without one it restarts after ten minutes, and after three attempts the bootloader returns to the previous image. A hang is covered by the watchdog. When the boot state cannot be written, the button does not restart: it runs on, keeps the checked image and answers `QUERY FW RESTART ENABLED` again, so the next `RESTART FW` repeats the attempt.

A phone sends the same blocks through the tag's mailbox ([NFC.md](NFC.md)). A transfer over the bus keeps a phone out.

## Checks

```sh
sh test.sh
ONLY_FEATURES=features/button/ cargo bdd
python3 emulate_device.py <stm32l071.repl> --trace /tmp/db4b-trace
python3 cycle_budget.py /tmp/db4b-trace --partial
python3 emulate_device.py <stm32l071.repl> --persistent --real --margin
python3 emulate_device.py <stm32l071.repl> --persistent --real --save low
python3 emulate_device.py <stm32l071.repl> --persistent --real --save cut
python3 emulate_device.py <stm32l071.repl> --persistent --real --save fail
python3 emulate_device.py <stm32l071.repl> --update intact
python3 emulate_device.py <stm32l071.repl> --update damaged
```

`test.sh` runs the tests of the button crates, of the register drivers against register models, of the package tool and of the cycle and load instruments. The scenarios in `tests/dali2rust-bdd/features/button/` drive the bus, the keys, the supply and a phone, and see only frames, lamps and lights. `--save low` also presses a key while STORE is too low to transmit. `emulate_device.py --nfc` builds the image with the tag option and no tag fitted.

With `--real` the EEPROM has its locks, its key sequence, 3.94 ms per phase, the end-of-program flag and errors. `--save cut` resets the chip inside a word of a second save and expects the settings of the first; `--save fail` rejects the first word and expects the save to complete. The emulator does not model the bank swap or program flash; `emulate_device.py` supplies the end-of-program flag there. The simulator models those times and the swap; the tests of the crate and [tests/flash.rs](tests/flash.rs) cover errors and cuts.

## Sources of the register sequences

| Subject | Clause |
| --- | --- |
| Flash and EEPROM programming, flags | RM0377 §3.3.4, §3.7.7 |
| CRC unit | RM0377 §4.3.3 |
| Bank remap | RM0377 §9.2.1 |
| Watchdog | RM0377 §20.3.2 |
| Tag power and RF management | ES0617 §1.2.2, §1.4.1 |

## Placeholders and open measurements

- The GTIN is a placeholder. A product needs its own.
- To measure on a board: supply current during a flash or EEPROM write, with lit indicators and in an NFC session; the remap at run time and write protection under it; STORE during an update at the lowest bus voltage; brownout behaviour.
