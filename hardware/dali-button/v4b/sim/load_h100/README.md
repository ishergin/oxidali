# H100 combined Cortex-M0+ load

These measurements cover the previous VOS3, 12 ms ADC-cadence NFC
qualification. [The current VOS2 and 9 ms no-provisioning qualification](../clock_h100/README.md)
includes the accepted oscillator-frequency limits and a slower CPU margin case.

The recorded files here come from the C build of the firmware, which the
Rust images replaced. The commands run the Rust `device` image. [Its figures](#rust-image) follow the
recorded ones.

This experiment runs the `device` image with
`NFC_PROVISION=1` in Renode 1.17.1. The original virtual-transmit experiment
uses replacement ADC and reference functions and excludes NFC. Here the production
clock, STORE and tag drivers all execute, along with TIM2, the PendSV wire
service, and the service loop.

The case drives an idle PA0 before traffic, holds K1 long enough to qualify,
and sends foreign 24-bit 0x000000, 24-bit 0x010000 and 16-bit 0x00FF frames
at 333.4 µs half-bit intervals. The fixture deliberately supplies an out-of-range
7000-tick reference span on the second calibration; a valid retry then runs
while the local button event and NFC provisioning are active. The initial
peer pulse gives PA0 a deterministic high idle after the emulator connects
the GPIO. The first all-zero frame is included in the ordered capture-history
oracle.

## Reproduce

From the firmware directory, with Renode, the Rust toolchain of the
repository and objdump available:

```sh
platform=/opt/homebrew/Cellar/renode/1.17.1/libexec/platforms/cpus/stm32l071.repl
python3 load_emulate.py "$platform" --out /tmp/db4bload --name nominal --trace
python3 load_emulate.py "$platform" --out /tmp/db4bload --name margin --mips 2
python3 load_measure.py /tmp/db4bload/nominal --out /tmp/db4bload/report
python3 load_emulate.py "$platform" --out /tmp/db4bload --name min-clock --clock 3788800 --trace
python3 load_measure.py /tmp/db4bload/min-clock --clock 3788800 --out /tmp/db4bload/min-report
python3 -B ../sim/test_load_controller.py
```

Use the platform description from the local Renode installation if the
path differs. The monitor scripts, executable and full instruction trace
remain in the specified output directory. The simulator validates its
time scaling using the existing two-NOP-sled speed probe.

## Results at 4.194304 MHz

| Metric | 2.397 MIPS | 2.000 MIPS |
| --- | ---: | ---: |
| Local transmitted 0x008002 events | 1 | 1 |
| Ordered foreign frames received | 3/3 | 3/3 |
| Compare misses, overcaptures, collisions | 0 | 0 |
| ADC channel conversion results | 154 | 152 |
| STORE result and permission | 7978 mV / 1 | 7978 mV / 1 |
| TIM21 captures with IRQ enabled | 27 | 27 |
| Maximum capture-to-CCR1-read latency | 88 µs | 149 µs |
| TIM21 capture overflows with IRQ enabled | 0 | 0 |
| Final reference span, after rejected sample and retry | 8192 | 8192 |
| I²C data bytes transferred | 161 | 161 |
| Tag bytes written | 59 | 59 |
| Successful NFC sessions, final NDEF length | 1 / 48 | 1 / 48 |

Both PA1 waveforms independently decode as 0x008002 with all half/double
pulse widths inside the checked windows of 400–433.3 and 800–866.7 µs.
The virtual reference capture spacing is 244.14 µs, leaving 95 µs
to the next capture at the slower instruction throughput in this run.
The provisioning build's linked flash binary SHA-256 is
`6363d97ed4d31faa7bae343a13288510991f4ae7fb0975dc11ed98c6815d3ad5`.
The rebuilt bench image used for this experiment had the same hash.

[Nominal monitor log](nominal.log), [margin monitor log](margin.log),
[nominal PA1 times](pa1_nominal.csv), [margin PA1 times](pa1_margin.csv).

### Instruction trace at nominal throughput

| Path | Invocations | Maximum priced cycles | Time at 4.194304 MHz |
| --- | ---: | ---: | ---: |
| TIM2 | 823 | 421 | 100.4 µs |
| TIM21 | 27 | 65 | 15.5 µs |
| PendSV | 429 | 3776 | 900.3 µs |
| Interrupt-masked section | — | 111 | 26.5 µs |

The longest observed TIM2 response charge (421 cycles plus 111
masked cycles, 532 cycles) leaves 839 cycles to the existing 1371-cycle
edge budget. This is an observed path bound. Additional simultaneous
interrupt arrivals or bus wait states can increase the physical latency.

The full foreground and all three exception handlers are priced with
the instruction-cycle table in `cycle_budget.py`. The busiest estimated
5/10/20 ms windows use 66.1%, 57.9% and 45.8% for interrupt work.
Total CPU demand including the foreground is 92.8%, 87.9% and 84.0%
within those same windows. The 1 ms window reaches 101.1% for
interrupt work alone in the cycle estimate: PendSV has near-millisecond
passes and the execution cost varies around the fixed emulator throughput.
CPU availability within such short windows cannot be inferred from the
frame-average budget.

At approximately timer milliseconds 1109–1110, TIM2 and TIM21 execute
while the foreground services the tag's data registers. STORE data
reads precede and follow that interval during the same local transmission;
the experiment does not require all four peripheral data accesses in a
single millisecond. The longest approximate interval between completed
STORE sample pairs in the nominal trace is 18.425 ms, leaving about 1.575 ms
relative to the firmware's 20 ms freshness limit. Stress near that limit
and direct bench measurements are warranted.

[Cycle statistics](cycle_summary.json), [1 ms cycle demand and peripheral access counts](load_bins.csv).

### Low accepted oscillator frequency

An additional run at 3.7888 MHz, the 7400-tick lower edge of accepted
reference spans, uses the same bench binary at 2.165 MIPS. It passes all
three foreign frames, the local event, STORE and NFC oracles. It reads
152 ADC results, 27 reference captures, and 161 I²C bytes. The largest
observed TIM21 capture-to-read latency is 124 µs, with zero overcapture.
The TIM2 response price is 398 + 111 = 509 cycles (134.3 µs).
The longest approximate STORE pair interval is 19.106 ms, leaving
0.894 ms relative to the 20 ms freshness gate. The worst 5/10/20 ms
interrupt-demand estimates are 62.6%, 60.3%, 49.0%.

[Low-clock monitor log](min_clock/monitor.log),
[PA1 edges](min_clock/pa1_edges.csv),
[Cycle statistics](min_clock/cycle_summary.json),
[1 ms series](min_clock/load_bins.csv).

## Rust image

The same fixtures with the Rust image, which sends the short press as
`0x828002`. Both runs pass every oracle and price at most 267 masked cycles.

| Metric | 4.194304 MHz, 2.397 MIPS | 3.7888 MHz, 2.165 MIPS |
| --- | ---: | ---: |
| TIM2 response, cycles of the limit | 763 of 1371 | 766 of 1238 |
| Longest PendSV pass, cycles | 6515 | 6472 |
| Longest STORE pair interval | 18.1 ms | 19.3 ms |
| Reference captures, I²C bytes | 27, 161 | 27, 161 |

The service runs in an interrupt of its own, so the interrupt share of the
busiest 20 ms includes it and is 95 %. Provisioning under the same traffic depends on when the traffic starts. Of 14
starts 10 ms apart it completes in all at 2.397 MIPS and in 13 at 2.000 MIPS,
the optional stress case. In the other one the tag is released before the
record is complete.

## Clock and fixture scope

The firmware writes MSI range 6 and later voltage range 3; the emulator
registers read back ICSCR 0xD000 and PWR_CR 0x1800. STM32 RM0377
§7.2.8 explicitly lists this nominal MSI system clock for regulator range 3.
However, range 3 permits a maximum CPU/flash frequency of 4.2 MHz
(§6.1, Table 33), only 0.136% above the nominal 4.194304 MHz. DS10690 Table
48 lists a typical factory-calibration accuracy of ±0.5% and temperature
drift of ±3% over 0–85 °C. The firmware's wider reference acceptance range
of 7400–8800 ticks corresponds to 3.7888–4.5056 MHz. Its software conversion
rescales timestamps but does not trim the physical oscillator. The
documentation therefore supports selection of the nominal range but leaves
the drift margin unresolved; establish the rated margin with ST or
qualify a different regulator/trim strategy and rerun the power/current
budget. DS10690 also lists up to 6 MHz switching overshoot into MSI range
6 and 2 µs stabilization in ranges 1/2. The binary changes MSI before
lowering VOS, but the source only waits on the regulator flag, with no
explicit oscillator-stabilization interval. Confirm startup sequencing on
the bench or provide a documented delay.

[ST RM0377, CPU performance versus VCORE range](https://www.st.com/resource/en/reference_manual/rm0377-stm32l0x1-advanced-arm-based-32-bit-mcus-stmicroelectronics.pdf#page=140),
[ST RM0377, system-clock source versus voltage range](https://www.st.com.cn/resource/en/reference_manual/rm0377-ultralowpower-stm32l0x1-advanced-armbased-32bit-mcus-stmicroelectronics.pdf#page=177),
[ST DS10690, MSI frequency characteristics](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=84).

The existing stock Renode TIM2 models capture and compare; the virtual echo
uses one fixed 40 µs delay. The added fixture models the LSE timer's
8-edge capture division, IRQ and flags, an ADC at PCLK/4 with timed
calibration and two conversion results, and the tag's byte-level I²C
register interactions and memory. Factory VREF code is 1650, STORE code
900 and reference code 1500. The I²C fixture uses the configured byte
rate and returns readiness flags; it simplifies START/STOP setup,
electrical rise times, NACK conditions and EEPROM internal timing.
It does not model actual oscillator noise, sensor analog settling,
physical input-filter phase, flash fetch timing, or the power consumption
of the MCU and NFC tag.

The 1 ms trace series attributes instruction costs between consecutive
TIM2 CNT reads and distributes the charges into overlapping bins.
Its timestamps originate at TIM2 start, and access counts are placed at
the next CNT-read anchor. It is an estimate of cycle demand rather than
a hardware logic-analyzer timing acquisition. Passing Renode's lower
instruction-throughput run screens software scheduling and output timing;
the analog/electrical qualification and measured silicon execution-time
and current gates still apply.
