# DB4B combined DALI input firmware

The firmware is Rust without C. The portable part, tested on the host, is
`crates/dali2rust-button-core` with the behaviour and
`crates/dali2rust-button-link` with the link layer, storage, update and tag
protocol. This directory is a cargo workspace of its own with the registers,
the interrupts and the images of the STM32L071CZT6.
The target feature set is in [FEATURES.md](FEATURES.md), the application that
implements it in [BUTTON.md](BUTTON.md). A button whose record makes it act by
itself sends lamp commands and no input events.
Fabrication and shared-bus deployment remain on hold.

| Image | Use |
| --- | --- |
| `device` | The product without a tag, hardware 4.1: button, storage, update |
| `device-nfc` | The product with the tag, hardware 4.2 |
| `provision` | Prepares the tag, once and over SWD ([NFC.md](NFC.md)) |
| `device-test`, `device-test-nfc` | The product with scripted STORE and reference values, for the emulator only |
| `speed` | Two instruction sleds that measure the emulator's speed |
| Bootloader | Chooses the slot, [build_boot.sh](build_boot.sh) |

## Board and execution paths

| U8 pin | MCU signal | Use |
| --- | --- | --- |
| 10 | PA0 AF2 | U7 RX into TIM2 CH1, capture either edge of the dominant-low bus |
| 11 | PA1 AF2 | TIM2 CH2 controls U6/Q1, asserted high, released at reset and on faults |
| 12 | PA2 analog | ADC2 reads STORE through R14 470 kΩ, R15 47 kΩ and C18 1 nF |
| 25–28 | PB12–PB15 | Independent active-low K1–K4 contacts, mapped to Part 103 instances 0–3 |
| 3–4 | PC14/PC15 | 32.768 kHz Y1 reference for TIM21 calibration |
| 41–43, 45 | PB5–PB8 | Optional NFC GPO, SCL, SDA and power |
| 34, 37, 7 | PA13, PA14, NRST | SWD and reset on J2 |

[Native schematic netlist](../checks/netlist.json),
[ST DS10690 pin/alternate functions](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=49).

```mermaid
flowchart LR
    Bus["DALI pair"] --> U7["U7 / PA0"]
    U7 --> Capture["TIM2 capture → frame history"]
    Capture --> Wire["Bus arbitration and echo"]
    Keys["K1–K4"] --> Wire
    Store["STORE → PA2 + VREFINT"] --> Gate["TX voltage and freshness interlocks"]
    Y1["Y1 → TIM21"] --> Gate
    Gate --> Wire
    Wire --> Compare["TIM2 compares → PA1 / U6 / Q1"]
    Compare --> Bus
    Gate --> Nfc["NFC service and power cancel"]
    Wire --> Config["DALI address and instance settings"]
    Store --> Save["One fresh reading per word"]
    Config --> Save
    Save --> Journal["EEPROM bank 2 · CRC and commit marker"]
    Journal -->|Boot| Config
```

Reset selects and waits for voltage range 2 before setting MSI range 6
at 4.194304 MHz, then waits for MSI ready and sixteen cycles. Range 2
permits zero flash wait states up to 8 MHz, covering the accepted
3.7888–4.5056 MHz interval and the up to 6 MHz switching overshoot.
Flash latency and prefetch stay at their reset values.
One DALI half bit is about 1749 CPU cycles at the nominal frequency.
[Clock qualification and primary ST documentation](../sim/clock_h100/README.md).
A
free-running TIM2 timestamps the bus while the CPU sleeps between
interrupts. Its capture filter requires six stable samples at sixteen MSI
cycles per sample, nominally 23 µs. The ADC runs at PCLK/4, 1.05 MHz, with
its low-frequency mode, and I²C1 divides PCLK by 2 to keep SCL near 52 kHz.

Work runs at the levels that [BUTTON.md](BUTTON.md#structure) lists:

- The TIM2 IRQ, at the highest priority, only stores capture and compare
  events in a 32-entry ring and keeps their chronology, including a capture
  concurrent with an output transition.
- PendSV runs the wire state machine from that ring, applies the service's
  inputs and arms the next CH3 deadline. While the transmitter is idle, waits
  for an answer or for the store to recharge, it is woken once per eight
  captured edges or by its deadline. An edge that arrives during such a pass
  is decoded in the same pass. While the transmitter is idle a pass only
  re-arms the deadline unless something is due.
- The TIM21 IRQ counts the clock reference and the TIM6 IRQ takes the STORE
  samples, both above PendSV. TIM6 is started for each step of a conversion, so
  neither long passes of PendSV nor the service delay a sample. The IRQ stores
  the two converter codes with their time; PendSV turns them into millivolts
  once and applies them.
- The service samples keys and starts the Y1 reference, wakes on CH4 and hands
  its samples to PendSV.
- The thread level checks a received image and sleeps.

A transmission starts from PendSV with PA1 asserted and a precomputed plan
of the frame's transitions. From then on the TIM2 IRQ alone drives the
frame: each filtered echo of the last transition, if it arrives within
64 µs, writes the next CH2 toggle at the planned interval with the echo
correction below. A CH3 deadline 64 µs after each transition catches a
missing echo. The echoes are not replayed through the receiver; PendSV
takes back the transmitter and the receiver's line state once the frame
ends or stops. A wrong or missing echo freezes PA1 at its current level and
returns the frame to the wire state machine, which judges a collision,
break and retry or fault exactly as it does without the fast path.

Every compare write is followed by a read of CNT. A CH2 toggle already
behind the counter releases PA1 and counts a compare miss. A CH3 deadline
or CH4 wake already behind it is replaced by an immediate PendSV pass or
by not sleeping. An overcapture or a lost ring event releases the line and
drops the affected transmission.
The deferred handler also compares the reconstructed PA0 level with the
pin. A disagreement persisting for 32 µs without a pending capture counts
as an overrun, clears the frame and restarts idle qualification. A brief
disagreement caused by the capture filter is tolerated.
[ST RM0377 TIM2 capture and compare](https://www.st.com/resource/en/reference_manual/rm0377-ultralowpower-stm32l0x1-advanced-armbased-32bit-mcus-stmicroelectronics.pdf#page=371).

Reception starts at the nominal MSI scale. TX waits for a valid Y1
measurement. TIM21 periodically measures a 64-cycle LSE interval. The LSE runs at
its medium-high drive level: Y1 is a 7 pF crystal, and that level starts
its critical transconductance at the largest series resistance with a
margin above two.
Calibration updates on an idle transmitter and expires if valid samples
stop. Expiry clears the cached reference, including across timer wrap.
The first sample arms initially released keys. A key already held at
reset must be released and debounced first. The button core turns key
gestures into 24-bit input notifications and hands the link layer one frame
at a time. The scheduler first qualifies idle and the settling slot of the
frame's priority, then rechecks the line on a brief start lead. After a
collision the frame is tried a second time and then returned to the core.

## Replies

[BUTTON.md](BUTTON.md) describes the application above the link layer, its
settings, memory map, update and checks.

Each scheduled reply uses the same calibrated timer state machine,
with 8 data bits and a nominal start 8 ms after the last received edge.
The gate discards a reply if power or calibration is unavailable.
The backward path arms the next TIM2
compare even if simultaneous responders mask the echo. An early first
capture can adjust alternate release and assertion times once, keeping
the two-half-bit sum constant. If it arrives after the capture window
or cannot be serviced within half of the first interval, the uncorrected
schedule remains active. That fallback can miss the tighter bus timing
limits. See [the H100 comparison](../sim/h100/README.md).
In the emulator the answers start 8343–9060 µs after the last rising edge of
the query at 2.397 MIPS and 8411–8886 µs at 2.000 MIPS. In this fixed 40 µs echo
fixture, PA1 widths fall inside the multi-master windows. Actual timing is
judged at the 8 V bus crossing. A physical backward transmission needs
independent timing and STORE measurements, including overlap with other
responders. Shared-bus deployment requires those outstanding checks.

IEC 62386-101:2014+AMD1:2018, Tables 17 and 22–25, §9.3 ·
IEC 62386-103:2014, Tables 21–23 ·
IEC 62386-301:2017, Tables 2–4 and 9.

## Persistent configuration

The journal keeps two kinds of records in the EEPROM bank that is mapped with
the idle flash bank: 32 slots for the Part 103 variables and 3 for the bank 2
settings. Search address, initialisation, DTRs, quiescent state, key state and
pending events are recreated in RAM at startup.

The L071 executes flash bank 1 while a data EEPROM word in bank 2 is written.
The driver unlocks PELOCK only, leaves program flash and option bytes locked,
issues a single aligned 32-bit EEPROM write, then polls BSY and the error
flags. It checks the result by readback and relocks the EEPROM. It uses the
L071's automatic EEPROM erase/program operation, where erased words are zero.
See [ST RM0377 §§3.3–3.7](https://www.st.com/resource/en/reference_manual/rm0377-ultralowpower-stm32l0x1-advanced-armbased-32bit-mcus-stmicroelectronics.pdf)
and [DS10690 Tables 51–52](https://www.st.com/resource/en/datasheet/stm32l071rb.pdf#page=86).

A record is a generation, the data and a CRC-32 that doubles as the commit
mark. A reused slot's mark is first erased and verified, the mark of the new
record is written last, and the previous valid record is untouched. On startup
the newest valid record of either bank wins modulo the 32-bit counter.
Unchanged records and words incur no write. Automatic saves coalesce changes
for 30 ms. SAVE PERSISTENT VARIABLES bypasses the coalescing, and a new
snapshot supersedes an older incomplete one after its current word completes.

One programmed word may incur both erase and write, each up to
3.94 ms according to the data sheet. Each new write needs a new valid
STORE sample with age below 2 ms, measured voltage from 5.70 V up to
but excluding 21.00 V, and a current Y1 reference. The bus must be
idle with a stop condition and the transmitter physically released,
with no pending reply. The firmware holds off any new transmission
while that one write is in progress. Receive interrupts and sampling
remain enabled. If the supply or bus forbids another write, the incomplete
record remains invalid and the previous record is preserved. Three failed
attempts block the record until a new change or an explicit save.

The host tests cover interrupted writes to fresh and recycled slots,
corrupt-record fallback, generation wrap, failed programming and readback,
duplicate saves, and one fresh ADC sample per word. The
[closed-loop save replay](../sim/tx95/save.csv) takes 264 ms with a sustained
16 ms conversion interval and 320 ms with 19.5 ms, a stress case beyond the
300 ms Part 103 SAVE limit. Physical program current, read-while-write latency and
brownout behavior remain prototype measurements.

```sh
sh test.sh
python3 emulate_device.py /path/to/renode/platforms/cpus/stm32l071.repl --persistent
python3 emulate_device.py /path/to/renode/platforms/cpus/stm32l071.repl --persistent --real --out /tmp/db4b-device-real-renode
```

`--persistent` configures the device, saves, resets it and reads the settings
back. `--real --save low` lowers the simulated ADC reading to 5762 mV after
SAVE, and `--margin` adds the 3.7888 MHz load case. Both check that TX is
inhibited during the low indication, that the ADC samples continue and that
restored queries work after reset. The `--real` fixture models the EEPROM
locks, the key sequence, the busy time, a word torn by a reset (`--save cut`)
and a rejected word (`--save fail`). Energy limits use separate host models.

A temporary TX voltage inhibit preserves the first correctly received
frame of a send-twice pair. Invalid clock, lost bus or damaged reception
still cancel the pair.

## STORE and NFC

ADC2 samples the divider after its reference and analog regulator settle,
and starts another sequence 11 ms after the last start at the nominal clock,
12.1 ms at the slowest accepted one. The waits are counted in cycles and
chosen for the fastest accepted clock, so a slower one only lengthens them. A
step that makes no progress for 5.5 ms gives an invalid reading.
The conversion is ratiometric to the factory VREFINT calibration. An
invalid ADC or reference count, saturated sample, invalid supply estimate,
or STORE sample at least 20 ms old closes the TX gate. An ordinary start
or arm requires 6.00 V to below 21.00 V. Fast recovery requires 7.20 V
to below 21.00 V. A transmission, verification, stop, break or release
in progress can continue from 4.95 V to below 21.50 V. At recovery,
a valid reading of 4.95 V to below 7.20 V keeps the line released for up
to 250 ms. The event re-enters ordinary arbitration after a new sample
of at least 6.00 V within the start window. After expiry, an invalid measurement or a clock
loss the line stays released. A button event that completes while the supply
or the reference is unavailable stays queued and is sent when both are back.
A lost bus clears the queue. The same status gates the NFC tag.

[Energy and measurement assumptions](../sim/linked.md#store-interlock)
include a 20 ms age stress and a failed first attempt. The upper limit is
an additional software measure.
Bus-referenced voltage can sit inside these limits during brownout or
mains exposure. Identify electrical faults and establish isolation and
protection with independent hardware tests.
[ST DS10690 VREFINT calibration](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=63),
[DB4B analog safety and power review](../sim/cross_review.md).

An image built without the tag option leaves the NFC tag unpowered. The
DALI-only acceptance run requires zero tag requests and zero I²C bytes. Concurrent
provisioning is an optional stress case. The explicit provisioning
build waits for a one-second stable clock and STORE gate before requesting
the device-info NDEF record. Loss of the STORE permission cancels a
pending operation and restores the NFC driver to its safe exit path.
The service leaves timer interrupts enabled while NFC runs.
[NFC provisioning, readback and scope](NFC.md).

## Collision handling

The model distinguishes a measured short interval in a destruction region,
a potentially valid foreign interval, and a low that still needs its ending
edge. Observing the last case after local release suspends the transmitter
until that edge or the active timeout. The bench break decision uses guarded
subranges of 116–340 µs at either bit position, 492–708 µs after a
midpoint, and an overlong active interval threshold of 492 µs after the
beginning of a bit or 968 µs after a midpoint. Legal or uncertain intervals outside those subranges
return to ordinary arbitration. This preserves foreign frames in the
tested same-start cases. Different transmitted data can expose a
collision. Identical synchronous data can pass without a detectable
level mismatch.

An explicit break is 1.296 ms from local assert to release. When the peer lets the line rise it can retry after a random 4.1–4.5 ms idle. If the peer
holds the line or another frame starts during recovery, normal settling
applies. Priority 3 targets 16.6–17.4 ms before the start lead. At the
bus the published reference windows are 400–433.3 µs for a half-bit,
800–866.7 µs for a double-half, and at least 2.450 ms of TX stop condition.
The complete edition-specific timing classification, adjustment for physical
delays, transmission limits in all gray areas and response windows remain
release gates.
[IEC 62386-101:2022 §§8.3, 9.2](https://webstore.iec.ch/en/publication/67777),
[Renesas edition 2.1 implementation example, §4.5.6](https://www.renesas.com/en/document/apn/rl78g23-dali-2-input-device-basic103-sample-application-rev101#page=34),
[Published edition 3 timing tables](https://hosted-files.sched.co/osselceu2026/f6/2026_10_06_OSS_DALI_Sven_2.pdf#page=11).

## Reproduction

Run from this directory. The build needs the toolchain that the repository's
`rust-toolchain.toml` names. Use the supplied ELF for symbols under SWD.

```sh
sh test.sh
sh build.sh /tmp/db4b device
sh build_boot.sh /tmp/db4b
python3 emulate.py /path/to/renode/platforms/cpus/stm32l071.repl --trace /tmp/db4b-traces
python3 emulate_tx.py /path/to/renode/platforms/cpus/stm32l071.repl --trace /tmp/db4b-traces
python3 cycle_budget.py /tmp/db4b-traces
python3 emulate_device.py /path/to/renode/platforms/cpus/stm32l071.repl --edges /tmp/db4b-reply-edges.csv
python3 -B spice_replay.py --out /tmp/db4b-replay
python3 -B spice_replay.py --step-us 1 --out /tmp/db4b-fine
```

`build.sh` writes `db4b-device.elf`, which [package.py](package.py) turns into
an image for a programmer or an update file. The build fails when a panicking
path is linked. `db4b_app` includes the newest 32 decoded frames,
overwritten-record and overcapture counts, and TX outcomes. `db4b_status`
exposes STORE mV, TX permission, clock span, and NFC status. The ELF names the
offsets of the fields that the scripts read. The `device-test` image has
scripted sensor values only. Keep it on the simulator.

Host tests exercise frame lengths, acquisition, interrupt-style events
and deadlines, qualification, simultaneous keys, contention, retries,
missed echo, counter wrap, STORE invalid/stale/low/high conditions, a late
converter interrupt and a stalled converter during a STORE measurement, and NFC
provisioning and I²C sequencing. They also check the precomputed transmit
plan against the compare sequence of the wire state machine, the
interrupt's echo-driven schedule against it for every echo delay up to
70 µs, and the comparison that decides whether a compare is behind the
counter. The TIM2 echo-reference test probes the low, nominal and high
accepted calibration spans and eight ticks of filter phase on each side
of the midpoint. The ARM image in Renode checks
clock and STORE failure close TX, simulates a missed capture by clearing
the capture flag before the interrupt can run, and still receives an independent PA0
`0x01A0` through TIM2 into the history. The separate virtual-echo test
uses scripted ADC and LSE results, then independently decodes the PA1
waveform of the ARM image, including a complete retry following
an injected collision. It uses simulated timer/IO behavior. Three more
runs play foreign frames at 333.4 µs half bits, just above the 333.3 µs
minimum of the standard: a 16-bit and a 24-bit frame, each 3 ms after the
collision break during recovery, and both frames while a STORE reading
between 4.95 V and 6.00 V holds the transmitter in the recharge wait, where
the retry must follow the STORE recovery. Every TX run reads the frame
count, last frame and ordered capture records directly from ARM RAM.
The test compares every payload and length, including the first record
in the two-frame case, and rejects overwritten records and overruns.
With the accepted reference
spans, the capture filter's 16-cycle sample period can be as long as
4.23 µs. Allowing for capture phase and conversion to whole microseconds,
the receive windows are 329–505 µs for one half bit and 662–1005 µs for
two, with the extra intervals in the standard's grey areas. A host test
sweeps all 16 sampling phases for 16- and 24-bit frames at 333.334 and
500 µs, at reference spans from 7400 to 8800 in steps of 100. Host tests
play the same frames at 332 µs half bits starting at every 8 µs offset of
the 64 µs arming window, during recovery and during the recharge wait.
Hardware filtering, analog edge delays, current and physical timing remain
separate bench measurements.

The [cold-start feedback experiment](../sim/README.md) runs the link layer against the supply, button, ADC and transceiver in both directions. The [interactive trace](../sim/scope.html) includes a 9.5 V recharge case. The harness [loopback.rs](host/loopback.rs) is host-only and sends a scripted short press, `0x008002`, instead of the button core's events.

The standalone ngspice replay imports the fitted H100 deck with R47 and D10, R2 at 120 Ω and R28 at
1 Ω. Its 28 cases include 96 receive phases. All 72 nominal and 12 µs
noise trials received their 16-, 24- or 32-bit word. All 24 trials with 64 µs
of dominant interference rejected the frame. Independent simultaneous
16- and 24-bit traffic at 16 V and at 10 V with reversed polarity preserves
the peer and delivers the retried local event. The approximately 188 µs malformed
interval produced a 1.296 ms PA1 break. The measured idle on PA0 before
retry was about 4.502 ms when the peer released and 17.276 ms when it
held the bus. These replay figures use the production state machine behind
sampled SPICE feedback. The model simplifies PA0, the powered translator,
and lumped line loading. [CSV results](spice-replay.csv), [waveforms](spice-replay.svg).

Renode uses a throughput estimate derived from the clock
divided by 1.75 cycles per instruction, 2.397 million instructions per
second on the 4.194 MHz MSI, and again at 2.0 million as margin. Renode 1.17.1
takes only a whole number for `PerformanceInMips`, so the scripts run the
core at 5 MIPS. TIM2 and TIM6 run at the clock times
5 / target MIPS, the echo fixture scales its delays the same way, and
every result is converted back to bus time. The global quantum is one
instruction and translation blocks hold one instruction, so CNT advances
between a CNT read and the next compare write. Before each run a
`speed` image counts TIM2 ticks across two NOP sleds and the run stops if
the ticks per instruction differ from the target by more than 1 %.

`cycle_budget.py` requires rx-app and every TX trace including TIM2 activity unless --partial is given. It reads the execution traces of the `--trace` runs, which
record every PC and peripheral access, and prices each instruction with
the Cortex-M0+ cycle counts: 1 for most, 2 for loads, stores and taken
branches, 3 for `bl`, `blx`, `bx`, barriers and special-register moves,
1 + N for multiple-register transfers, 2 more for a `pop` that writes PC,
1 for `muls`, 15 for exception entry and 13 for exception return. A `bl`
within one function is a long jump, not a call; one into the middle of another
function stops the analysis. It
fails when:

- the worst TIM2 handler plus the longest interrupt-masked window exceeds
  1371 cycles, the shorter of the 329 µs minimum received half bit and the
  327 µs between the latest accepted echo, 64 µs after a transition, and
  the next toggle, a half bit shortened by the largest 26 µs correction;
- the handlers above the service take more than 0.9 of the CPU, a chosen
  engineering margin that no calculation gives. A frame with
  a compare in it counts as transmitted, any other as received. A received
  frame is charged with the work between its first and last edge, as if every
  edge were 329 µs apart. A transmitted one is
  priced in the 10.5 ms after each of its edges, the time in which 32 edges at
  that interval would fill the event ring. The ring carries a shorter burst,
  so the few edges before a collision are judged with the time their work may
  take and not by their own span;
- the longest span from a CNT read to a compare write exceeds
  `MIN_LEAD_TICKS`, the shortest distance at which a deadline or wake is
  armed.

At 4.194 MHz the traces give a worst TIM2 response of 869 cycles including
the masked window, a receive load of 0.84 in busy-recharge, a transmit load of
0.63 in busy-recovery-16 and at most 26 cycles from a CNT read to a compare 96 ticks ahead. The
transmit load covers nine instants of a collision, from 0.6 to 19.9 ms into the
frame, which end in a break, in yielding the bus or in a retry; it is 0.46 for a
frame without one. The longer PendSV pass prepares the
transmit plan when a key queues an event, before the priority wait.

In arming and recovery the first edge of a foreign frame returns the
transmitter to idle, so the rest of the frame is batched. In a break every
captured edge wakes a full PendSV pass. Single-cycle multiply and
single-cycle I/O-port access are stated in ST PM0223. The 2-cycle loads
and stores, the 3-cycle `bl` and `bx`, the 15-cycle entry and the
13-cycle return are the ARM Cortex-M0+ TRM figures and were not checked
against the TRM itself. The model adds no flash wait states, as the
application runs with zero.

Renode differs from the board in places the runs cannot cover. A
compare written behind the counter fires at once in Renode, while the
timer waits a full 16-bit wrap. A compare value of 0 matches as the counter
wraps on the board and never in Renode, so the scripts write 1 in its place.
Renode 1.17.1 raises no event for the TIM2 CC3G
event-generation bit, so the firmware does not use event generation. The emulator
image replaces the TIM21 reference and ADC sequences with scripted
values. The [combined clock-load qualification](../sim/clock_h100/README.md)
runs the production TIM21 and ADC firmware with timing-aware register
fixtures and checks the reference interrupt and STORE sample freshness
at the accepted clock limits and over the phase of the bus traffic. The
behind-the-counter paths therefore rest on host tests of the comparison
and on review. The TIM2 capture filter is a fixed delay between the pad and
the capture in the `device` and transmit runs. Program flash is plain memory
without locks, busy time, errors or power loss, and so is the EEPROM without
`--real`. The bank swap, LSE start, brownout and supply
ramps are not modelled, and a CCER, CCRx or DIER write at the instant of a
compare disables that channel until the next wrap.

The voltage-range-2 power screen uses 1.00 mA for active execution
and 0.28 mA for Sleep with Flash on, before peripherals, ADC, NFC
and conversion losses. The values cover the interpolated
characterization points across the accepted clock interval.
[Clock and current characterization assumptions](../sim/clock_h100/README.md#current-assumptions).
With them, 0.08 mA for the board and 0.07 mA while the ADC regulator is on, the
[recorded traffic](../sim/c315/power.csv) of the product image takes 0.79–0.83 mA
at 3.3 V on average and 1.14 mA in its busiest millisecond. At 9.5 V, the
lowest charging current and 50 % conversion efficiency the store is at 6.13 V
when the button starts to transmit and does not fall below 5.83 V; 0.2 mA more
leaves 6.10 V and 5.75 V, against a start level of 6.00 V, which the ADC reads anywhere from
[5.814 to 6.175 V](../sim/precision_h100/README.md#admission-at-95-v). The replay
does not evaluate the gate, so a button at the upper end of that spread may wait
under this traffic. The LT3092 holds the
[charging branch](../sim/README.md#current-and-startup) at 1.95–2.22 mA whatever
the load, so these loads do not raise the J1 current towards its 3 mA budget.
Besides the 4 ms key poll and the TIM6 steps of a STORE sample, PendSV wakes at most 7.2 ms apart
when nothing is due, the 30000-tick limit of one compare. Firmware must be measured with debug detached, at the
minimum bus voltage, with sustained foreign traffic and repeated local
events. Confirm startup, LSE loss, ADC thresholds, timer jitter and gate
headroom on the populated board. Compare physical single and double
half widths across cable/voltage corners with independent instruments. The
[additional 1 µs replay](spice-fine.csv) passed the same 28 scenarios
with one receive phase. The default replay samples every 8 µs with
four receive phases.

The TX scheduler uses a 417 µs half period. The first filtered falling
PA0 capture after asserting PA1 estimates the delay for this frame.
On TIM2 the reference is 88 timer ticks (5.5 sampling periods at 16
ticks per sample) plus the calibrated ticks for 8 µs of analog delay.
At nominal 4.194 MHz this reference is about 28.85 µs. The release
correction is the first echo latency minus this reference, clamped to
−3 to +26 µs in calibrated timer ticks. The host state machine and the SPICE replay use a fixed 32 µs reference corresponding to its 24 µs filter.
The estimate is accepted only in the first 64 µs. The nominal release is
used while awaiting feedback. A missing echo leads to a fault. The
same correction applies at each release and cancels at the following
assertion. Timing is evaluated at the bus. The filtered host replay and
the physical timer input filter have different sampling phases.
[Repeated pattern](../sim/bit_feedback.csv) · [Analog echo and link layer](../sim/linked_echo.csv)
· [Power and timing assumptions](../sim/linked.md).

## Analog replay

The analog experiment feeds the production capture and transmit state machines at a 1 µs host cadence. The TIM2 input filter samples on its own 16-tick grid. The production ADC service runs against [converter.rs](host/converter.rs). The mock assumes nominal clock, prompt TIM6 interrupts, a sample held 157 µs after the start and a result after 171 µs at PCLK/4. It uses a synthetic factory reference. Consult the [STM32L071 data sheet](https://www.st.com/resource/en/datasheet/stm32l071kb.pdf#page=99). The production image reads its actual calibration location. The replay excludes supply-dependent oscillator drift, analog sample-capacitor loading, exact interrupt timing and metastability.

The [integer timer sweep](../sim/tx_timer.py) runs the transmit plan at 4.194304 MHz in a separate harness. A first-edge probe schedules all 46 transitions for 0x008002. The completed analog run returns the filtered echo timing to the same scheduler and must reproduce the exact schedule. The harness assumes a monotonic echo per command and does not simulate CPU instruction latency. The [trace report](../checks/controller.txt) covers measured Renode execution paths separately.
