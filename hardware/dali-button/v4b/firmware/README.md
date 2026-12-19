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

The low-speed MSI remains near 2.097 MHz. A free-running TIM2 timestamps
the bus while the CPU sleeps between interrupts. Its capture filter
requires six stable samples at eight MSI cycles per sample, nominally
23 µs. Once a transmission starts, TIM2 CH2 schedules the remaining PA1
transitions. The IRQ handles compare and capture chronology, including
a capture concurrent with an output transition. CH3 schedules wire
deadlines and CH4 wakes the foreground for keys, STORE supervision,
reference measurements and NFC. An overcapture or missed imminent
output deadline releases the line and drops the affected transmission.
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
python3 emulate.py /path/to/renode/platforms/cpus/stm32l071.repl --app
python3 emulate_tx.py /path/to/renode/platforms/cpus/stm32l071.repl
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
provisioning and I²C sequencing. The combined ARM ELF in Renode checks
clock and STORE failure close TX and still allow an independent PA0
`0x01A0` through TIM2 into the history. The separate virtual-echo test
uses scripted ADC and LSE results, then independently decodes the PA1
waveform of the combined ARM image, including a complete retry following
an injected collision. It uses simulated timer/IO behavior.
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

The Renode runs execute four million instructions per second. A
Cortex-M0+ on the 2.097 MHz MSI executes fewer than 2.1 million, and with
`PerformanceInMips 2` in `emulate_tx.py` the image sends no frame and
counts one fault: a TIM2 interrupt runs the whole state machine and
outlasts a 417 µs half bit. Transmission on the board is unproven until
the interrupt path is shortened or the clock raised and the run passes at
the rate of the hardware. Renode also returns the timer count without the
time the code spends between reading CNT and writing a compare register,
so a deadline closer than that distance is not exercised either.

The power estimate for a 2 MHz Sleep MCU starts near 84 µA typical under
datasheet test conditions before peripherals, interrupts, ADC, NFC and
conversion losses. Firmware must be measured with debug detached, at the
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
