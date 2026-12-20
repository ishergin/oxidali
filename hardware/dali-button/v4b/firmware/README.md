# DB4B combined DALI input firmware

The default image runs continuous DALI reception and short-press TX on the
STM32L071CZT6. It captures frames in RAM, supervises STORE from PA2, and
services the optional NFC hardware in the same foreground application.
Use the firmware on an isolated bench with an allocated short address.
Fabrication and shared-bus deployment remain on hold.
The target feature set is in [FEATURES.md](FEATURES.md).

## Board and execution paths

| U8 pin | MCU signal | Use |
| --- | --- | --- |
| 10 | PA0 AF2 | U7 RX into TIM2 CH1, capture either edge of the dominant-low bus |
| 11 | PA1 AF2 | TIM2 CH2 controls U6/Q1, asserted high, released at reset and on faults |
| 12 | PA2 analog | ADC2 reads STORE through R14 1 MΩ, R15 100 kΩ and C18 1 nF |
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
```

Reset selects MSI range 6, 4.194 MHz, in the reset voltage range 2 and
then lowers the regulator to range 3, the order ST RM0377 §6.1.7 gives
for moving to a lower range; the up to 6 MHz overshoot of a switch to MSI
range 6 (ST DS10690 Table 48) thus stays within range 2. One DALI half bit
is about 1749 CPU cycles. Range 3 reads flash with zero wait states up to
4.2 MHz
([ST RM0377 Tables 14 and 15](https://www.st.com/resource/en/reference_manual/rm0377-ultralowpower-stm32l0x1-advanced-armbased-32bit-mcus-stmicroelectronics.pdf#page=67)),
so flash latency stays at its reset value and prefetch stays off. A
free-running TIM2 timestamps the bus while the CPU sleeps between
interrupts. Its capture filter requires six stable samples at sixteen MSI
cycles per sample, nominally 23 µs. The ADC runs at PCLK/4, 1.05 MHz, with
its low-frequency mode, and I²C1 divides PCLK by 2 to keep SCL near 52 kHz.

Work runs at three levels:

- The TIM2 IRQ, at the highest priority, only stores capture and compare
  events in a 32-entry ring and keeps their chronology, including a capture
  concurrent with an output transition.
- PendSV, at the lowest priority, runs the wire state machine from that
  ring, applies the foreground inputs and arms the next CH3 deadline.
  While the transmitter is idle or waits for the store to recharge, it is
  woken once per eight captured edges or by its deadline. While the
  transmitter is idle such a pass decodes the edges and only re-arms the
  deadline unless something is due.
- The foreground samples keys, STORE and the Y1 reference, wakes on CH4 and
  hands its samples to PendSV. TIM21 counts the reference in its own IRQ.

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
[ST RM0377 TIM2 capture and compare](https://www.st.com/resource/en/reference_manual/rm0377-ultralowpower-stm32l0x1-advanced-armbased-32bit-mcus-stmicroelectronics.pdf#page=371).

Reception starts at the nominal MSI scale. TX waits for a valid Y1
measurement. TIM21 periodically measures a 64-cycle LSE interval. The LSE runs at
its highest drive level: Y1 is a 12.5 pF crystal, and its critical
transconductance at the largest series resistance is above what the
lower three levels start.
Calibration updates on an idle transmitter and expires if valid samples
stop. While TX is enabled, a qualifying button release queues a 24-bit
device-instance short-press event. The scheduler first qualifies idle and
the priority 3 settling slot, then rechecks the line on a brief start lead.
A retry uses the same queued event and spends the second of two attempts.
The application does not implement the full commissioning or button
event feature set.

## STORE and NFC

ADC2 samples the divider after its reference and analog regulator settle.
The conversion is ratiometric to the factory VREFINT calibration. An
invalid ADC or reference count, saturated sample, invalid supply estimate,
or STORE sample at least 20 ms old closes the TX gate. An ordinary start
or arm requires 6.00 V to below 21.00 V. Fast recovery requires 7.20 V
to below 21.00 V. A transmission, verification, stop, break or release
in progress can continue from 4.95 V to below 21.50 V. At recovery,
a valid reading of 4.95 V to below 7.20 V keeps the line released for up
to 250 ms. The event re-enters ordinary arbitration after a new sample
of at least 6.00 V within the start window. Expiry, invalid measurements,
clock loss and other forbidden conditions clear the queue. An ordinary
button event can still be lost while the supply is low. The same status
gates NFC provisioning.

[Energy and measurement assumptions](../sim/linked.md#store-interlock)
include a 20 ms age stress and a failed first attempt. The upper limit is
an additional software measure.
Bus-referenced voltage can sit inside these limits during brownout or
mains exposure. Identify electrical faults and establish isolation and
protection with independent hardware tests.
[ST DS10690 VREFINT calibration](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=63),
[DB4B analog safety and power review](../sim/cross_review.md).

Normal boot leaves the NFC tag unpowered. The explicit provisioning
build waits for a one-second stable clock and STORE gate before requesting
the device-info NDEF record. Loss of the STORE permission cancels a
pending operation and restores the NFC driver to its safe exit path.
The foreground leaves timer interrupts enabled while NFC runs.
[NFC provisioning, readback and scope](NFC.md).

## Collision handling

The model distinguishes a measured short interval in a destruction region,
a potentially valid foreign interval, and a low that still needs its ending
edge. Observing the last case after local release suspends the transmitter
until that edge or the active timeout. The bench break decision uses guarded
subranges of 116–340 µs, 492–708 µs for active intervals, and an active
timeout of 968 µs. Legal or uncertain intervals outside those subranges
return to ordinary arbitration. This preserves foreign frames in the
tested same-start cases. Different transmitted data can expose a
collision. Identical synchronous data can pass without a detectable
level mismatch.

An explicit break is 1.296 ms from local assert to release. When the
peer lets the line rise it can retry after 4.304 ms idle. If the peer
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

Run from this directory. The two address 7 builds are separate bench
profiles. Use the supplied ELF for symbols under SWD.

```sh
sh test.sh
sh build.sh /tmp/db4b 7
NFC_PROVISION=1 sh build.sh /tmp/db4b-nfc 7
python3 emulate.py /path/to/renode/platforms/cpus/stm32l071.repl --app --trace /tmp/db4b-traces
python3 emulate_tx.py /path/to/renode/platforms/cpus/stm32l071.repl --trace /tmp/db4b-traces
python3 cycle_budget.py /tmp/db4b-traces
python3 emulate.py /path/to/renode/platforms/cpus/stm32l071.repl
python3 -B spice_replay.py --out /tmp/db4b-replay
python3 -B spice_replay.py --step-us 1 --out /tmp/db4b-fine
```

The flash images are `db4b.elf` and `db4b.bin` at `0x08000000`.
`db4b_app` includes the newest 32 decoded frames, overwritten-record
and overcapture counts, and TX outcomes. `db4b_status` exposes STORE mV,
TX permission, clock span, and NFC status. The explicit `listen` and
`poll` targets retain the receive-only and earlier polling diagnostics.
The emulator test target produces an ELF with scripted sensor values
only. Keep it on the simulator.

Host tests exercise frame lengths, acquisition, interrupt-style events
and deadlines, qualification, simultaneous keys, contention, retries,
missed echo, counter wrap, STORE invalid/stale/low/high conditions, and NFC
provisioning and I²C sequencing. They also check the precomputed transmit
plan against the compare sequence of the wire state machine, the
interrupt's echo-driven schedule against it for every echo delay up to
70 µs, and the comparison that decides whether a compare is behind the
counter. `CC="cc -DBENCH_SHORT_ADDRESS=7" sh test.sh` runs them for the
address 7 build. The combined ARM ELF in Renode checks
clock and STORE failure close TX and still allow an independent PA0
`0x01A0` through TIM2 into the history. The separate virtual-echo test
uses scripted ADC and LSE results, then independently decodes the PA1
waveform of the combined ARM image, including a complete retry following
an injected collision. It uses simulated timer/IO behavior. Three more
runs play foreign frames at 333.4 µs half bits, just above the 333.3 µs
minimum of the standard: a 16-bit and a 24-bit frame, each 3 ms after the
collision break during recovery, and both frames while a STORE reading
between 4.95 V and 6.00 V holds the transmitter in the recharge wait, where
the retry must follow the STORE recovery. Each capture is truncated to
whole microseconds, so the receive window is one microsecond wider than
the table at each end, 332–501 µs for a half bit and 664–1002 µs for two;
the added microseconds lie in the grey areas of the standard. Host tests
play the same frames at 332 µs half bits starting at every 8 µs offset of
the 64 µs arming window, during recovery and during the recharge wait.
Hardware filtering, analog edge delays, current and physical timing remain
separate bench measurements.

The [cold-start feedback experiment](../sim/README.md) runs wire.c and store.c against the supply, button, ADC and transceiver in both directions. The [interactive trace](../sim/scope.html) includes a 9.5 V recharge case. The test harness loopback.c is host-only.

The separate ngspice replay imports the hardware deck with R2 at 120 Ω and R28 at
1 Ω. Its 20 cases include 64 receive phases. All 48 nominal and 12 µs
noise trials received their 16- or 24-bit word. All 16 trials with 64 µs
of dominant interference rejected the frame. Independent simultaneous
16- and 24-bit traffic at 16 V and at 10 V with reversed polarity preserves
the peer and delivers the retried local event. The approximately 193 µs malformed
interval produced a 1.296 ms PA1 break. The measured idle on PA0 before
retry was about 4.334 ms when the peer released and 16.924 ms when it
held the bus. These replay figures use the production state machine behind
sampled SPICE feedback. The model simplifies PA0, the powered translator,
and lumped line loading. [CSV results](spice-replay.csv), [waveforms](spice-replay.svg).

The Renode runs execute the code at the rate of the hardware: the clock
divided by 1.75 cycles per instruction, 2.397 million instructions per
second on the 4.194 MHz MSI, and again at 2.0 million as margin. The
`listen` image keeps the 2.097 MHz reset clock and runs at 1.198 and
1.0 million. Renode 1.17.1
takes only a whole number for `PerformanceInMips`, so the scripts run the
core at 5 MIPS and dilate time: the timers count at the clock times
5 / target MIPS, the echo fixture scales its delays the same way, and
every result is converted back to bus time. The global quantum is one
instruction and translation blocks hold one instruction, so CNT advances
between a CNT read and the next compare write. Before each run a
`speed` image counts TIM2 ticks across two NOP sleds and the run stops if
the ticks per instruction differ from the target by more than 1 %. The
`poll` profile runs at 24 MHz / 1.75 = 13.714 MIPS the same way.

`cycle_budget.py` reads the execution traces of the `--trace` runs, which
record every PC and peripheral access, and prices each instruction with
the Cortex-M0+ cycle counts: 1 for most, 2 for loads, stores and taken
branches, 3 for `bl`, `blx`, `bx`, barriers and special-register moves,
1 + N for multiple-register transfers, 2 more for a `pop` that writes PC,
1 for `muls`, 15 for exception entry and 13 for exception return. It
fails when:

- the worst TIM2 handler plus the longest interrupt-masked window exceeds
  1371 cycles, the shorter of the 332 µs minimum received half bit and the
  327 µs between the latest accepted echo, 64 µs after a transition, and
  the next toggle, a half bit shortened by the largest 26 µs correction;
- the handlers take more than 0.9 of the CPU in any frame. A frame with
  a compare in it counts as transmitted and is timed as sent; any other
  frame counts as received and as if every edge were 332 µs apart. The
  limit is not derived from a foreground need: the emulator image
  replaces the ADC sequence, so the traces cannot price the foreground
  work a STORE sample needs;
- the longest span from a CNT read to a compare write exceeds
  `MIN_LEAD_TICKS`, the shortest distance at which a deadline or wake is
  armed.

The current figures at 4.194 MHz are a worst TIM2 handler of 398 cycles
(95 µs) for a transmit compare with its echo, 318 cycles (76 µs) for an
echo alone and 252 cycles (60 µs) for a received edge; a masked window of
at most 105 cycles; a load of 0.32 in a clean transmitted frame and 0.47
around the collision break; a receive load of 0.42 with an idle
transmitter, 0.47 and 0.52 for the 16-bit and 24-bit frame that interrupt
recovery, and 0.54 in the recharge wait; and 67 cycles from a CNT read to
a compare write against a lead of 96. The longest PendSV pass, 3712
cycles (885 µs), prepares the transmit plan when a key queues an event,
before the priority wait. The traced code averages 1.63 to 1.65 modelled
cycles per instruction, below the 1.75 the runs assume.

In arming and recovery the first edge of a foreign frame returns the
transmitter to idle, so the rest of the frame is batched. In a break every
captured edge wakes a full PendSV pass. Single-cycle multiply and
single-cycle I/O-port access are stated in ST PM0223. The 2-cycle loads
and stores, the 3-cycle `bl` and `bx`, the 15-cycle entry and the
13-cycle return are the ARM Cortex-M0+ TRM figures and were not checked
against the TRM itself. The model adds no flash wait states, as the
application runs with zero.

The `poll` profile fails at its own rate: it counts one timing fault and
receives no frame. Its 8 µs step loop costs about 180 cycles of the
192 available at 24 MHz when the line is quiet and about 250 on an edge,
so it falls behind by more than its 3 µs limit during a frame.

Renode differs from the board in three places the runs cannot cover. A
compare written behind the counter fires at once in Renode, while the
timer waits a full 16-bit wrap. Renode 1.17.1 raises no event for the TIM2 CC3G
event-generation bit, so the firmware does not use event generation. The emulator
image replaces the TIM21 reference and ADC sequences with scripted
values, so the reference interrupt runs only on hardware. The
behind-the-counter paths therefore rest on host tests of the comparison
and on review.

At 4.2 MHz on the MSI in voltage range 3 the STM32L071 takes 700 µA
typical and 770 µA maximum running from flash
([ST DS10690 Table 29](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=65))
and 150 µA typical and 240 µA maximum in Sleep with flash on, the mode
the firmware waits in (Table 33). Its average lies between the two in
proportion to the CPU load, before peripherals, ADC, NFC and conversion
losses. Besides the 4 ms key poll, PendSV wakes at most 7.2 ms apart
when nothing is due, the 30000-tick limit of one compare. Firmware must be measured with debug detached, at the
minimum bus voltage, with sustained foreign traffic and repeated local
events. Confirm startup, LSE loss, ADC thresholds, timer jitter and gate
headroom on the populated board. Compare physical single and double
half widths across cable/voltage corners with independent instruments. The
[additional 1 µs replay](spice-fine.csv) passed the same 20 scenarios
with one receive phase. The default replay samples every 8 µs with
four receive phases.

The TX scheduler uses a 417 µs half period. The first filtered falling
PA0 capture after asserting PA1 estimates the delay for this frame.
The release correction in µs is clamp(elapsed − 32, −3, +26). The
estimate is accepted only in the first 64 µs. The nominal release is
used while awaiting feedback. A missing echo leads to a fault. The
same correction applies at each release and cancels at the following
assertion. Timing is evaluated at the bus. The filtered host replay and
the physical timer input filter have different sampling phases.
[Repeated pattern](../sim/bit_feedback.csv) · [Analog echo and C code](../sim/linked_echo.csv)
· [Power and timing assumptions](../sim/linked.md).
