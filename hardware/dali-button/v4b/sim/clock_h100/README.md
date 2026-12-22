# H100 clock and controller load with NFC unpowered

The firmware uses the STM32L071's 1.5 V
core regulator (VOS range 2) and MSI range 6. It selects VOS2 while at
the reset clock, waits for the regulator, raises MSI and waits for
MSI ready plus sixteen CPU NOP cycles. The regulator and clock remain
in these ranges during DALI traffic.

The ST reference manual permits 16 MHz CPU clock in range 2 and
8 MHz with zero flash wait states. The 6 MHz characterized range-6
switching overshoot and the 3.7888–4.5056 MHz accepted frequency
interval both fit inside the zero-wait-state limit. Sixteen cycles
at the 6 MHz overshoot take 2.67 µs, exceeding the characterized
2 µs oscillator stabilization time. At VOS3 the corresponding
flash and CPU limit is 4.2 MHz, and software timestamp calibration
does not trim the oscillator. [RM0377 §6.1.5, p140](https://www.st.com/resource/en/reference_manual/dm00108282.pdf#page=140),
[DS10690 Tables 48, pp84–85](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=84).

The fixture validates MSI enabled/ready and range 6, VOS2 selected/ready,
AHB/APB1/APB2 undivided, LSE enabled/ready with its selected drive and
zero flash wait states with prefetch disabled. Readbacks in all four
runs are RCC_CR 0x300, ICSCR 0xD000, RCC_CFGR 0, PWR_CR 0x1000,
PWR_CSR 8, FLASH_ACR 0 and RCC_CSR 0x0C041300.

TIM21 channel 1 uses the LSE internal remap and input capture division
by eight. Its measuring sequence is nine captures, 244.14 µs apart,
with a 64-cycle total span. The firmware allows it 10 ms, because the wire
may hold the service level for milliseconds after it has read the time. The measurement method follows
[RM0377 §§7.2.14 and 17.4.14](https://www.st.com/resource/en/reference_manual/dm00108282.pdf#page=490).
The real ADC firmware uses PCLK/4 (0.9472–1.1264 MHz in the range tested),
which fits range 2's 0.14–8 MHz ADC-frequency specification. The fixture
models sample/hold after 16.5 PCLK trigger cycles and 160.5 ADC sampling
cycles, followed by 12.5 ADC conversion and 8.5 PCLK result-write cycles;
enable readiness is 14 ADC clocks and the calibration guard is at least
83 clocks. [DS10690 Table 62, pp97–98](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=98).

## Workload and gates

Three foreign frames at 333.4 µs half intervals arrive in order:
0x000000/24, 0x010000/24, 0x00FF/16. K1 is held and released to produce
the local event 0x828002, independently decoded from PA1 transition
times. The second reference measurement deliberately reports an
invalid span of 7000 before a valid retry intersects the local TX.
The clock, ADC, TIM2, PendSV and service paths of the product image run in
Renode without a tag: no provisioning request and no I²C byte.

All four runs pass the ordered RX history, local TX, no collision,
no capture overrun, no compare miss, STORE and clock gates. The 44 PA1
edges reconstruct the correct Manchester word inside the
400–433.3/800–866.7 µs intervals. Renode's speed probe measures the effective
timer ticks per CPU instruction before each run.

| Clock and throughput | ADC reads | Longest STORE sample interval | TIM2 response, cycles | Longest PendSV pass, cycles | Transmit load | Receive load | Capture read latency |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 3.7888 MHz, 2.165 MIPS | 206 | 12.494 ms | 766 of 1238 | 6495 | 0.533 | 0.783 | 34.8 µs |
| 4.1943 MHz, 2.397 MIPS | 228 | 11.437 ms | 766 of 1371 | 6495 | 0.566 | 0.755 | 37.7 µs |
| 4.5056 MHz, 2.575 MIPS | 244 | 10.528 ms | 766 of 1473 | 6495 | 0.497 | 0.744 | 35.1 µs |
| 3.7888 MHz, 1.804 MIPS | 206 | 12.677 ms | 766 of 1238 | 6496 | 0.522 | 0.781 | 45.7 µs |

The limits are 20 ms for the sample, the shortest edge interval for the
response and 0.9 for each load, as
[cycle_budget.py](../../firmware/README.md#reproduction) defines them. Each run
receives 27 reference captures with interrupts enabled and
no overcapture; the final spans are 7400, 8192, 8800 and 7400. The longest
interrupt-masked window is 267 cycles. All use the flash image with SHA-256
`c44fe6f0bf86fd58584bf8c33db305d5de3d25c5c0a236a7b2291c73773f444b`.

The firmware accepts a clock from 3.7888 MHz. The part does not get there: DS10690
Table 48 gives MSI range 6 as 4.2 MHz typical, ±0.5 % at 25 °C, −4.7/+2.0 % over
−40 to 110 °C and at most 2.5 %/V, which is about 3.9 MHz at worst. The
1.804 MIPS case adds a slower core, 2.1 cycles per instruction instead of 1.75.
Both are margins on top of the data sheet.

## STORE freshness

The transmit gate closes when the last STORE sample is 20 ms old. The
converter is stepped by TIM6 at the priority above PendSV, so the interval
between samples does not depend on the bus traffic.
[load_sweep.py](../../firmware/load_sweep.py) checks that: it moves the start of
the traffic over one 23 ms frame period in 16 steps, for the product image and
for the image that also writes the tag, at the slowest accepted clock. A run
fails on a sample older than 20 ms, a closed gate, or a TIM2 response or load
beyond its limit. Every other traced run applies the same check.

| Image | MIPS | Runs | Longest interval, ms | Margin, ms | Gate closed | TIM2 response, cycles | Transmit load | Receive load |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `device` | 1.804 | 16 | 12.887 | 7.113 | 0 | 766 of 1238 | 0.556 | 0.886 |
| `device` | 2.000 | 16 | 12.822 | 7.178 | 0 | 817 of 1238 | 0.557 | 0.854 |
| `device` | 2.165 | 16 | 12.697 | 7.303 | 0 | 778 of 1238 | 0.567 | 0.878 |
| `provision` | 1.804 | 16 | 12.919 | 7.081 | 0 | 779 of 1238 | 0.514 | 0.861 |
| `provision` | 2.000 | 16 | 12.855 | 7.145 | 0 | 766 of 1238 | 0.545 | 0.872 |
| `provision` | 2.165 | 16 | 12.714 | 7.286 | 0 | 778 of 1238 | 0.549 | 0.882 |

[All runs](sweep.csv).

## Current assumptions

DS10690 Table 29 gives the characterized maximum range-2 Run/flash
current with the bypassed external clock as 0.86 mA at 4 MHz and
1.70 mA at 8 MHz. Table 33 gives the corresponding Sleep/flash-on
maximum as 0.24 and 0.40 mA. Add the MSI range-6 oscillator's typical
15 µA (Table 48). Linear frequency interpolation yields approximately
0.916/0.263 mA Run/Sleep at nominal and 0.981/0.275 mA at high accepted
frequency, before peripherals. Screen with 1.00 mA active and
0.28 mA sleep across all accepted frequencies. These are engineering
estimates from characterization, with actual board current still to
measure. [DS10690 Table 29](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=65),
[Table 33](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=69).

Table 39 gives typical TIM2/GPIOA/GPIOB/PWR peripheral contributions
totaling about 16 µA/MHz (67 µA nominal, 72 µA high), excluding
ADC and LSE; TIM6 adds 3 µA/MHz. The ADC-powered duration
is available in the trace for the power replay. [DS10690 Table 39](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=75).

## Reproduction

From the firmware directory:

```sh
platform=/opt/homebrew/Cellar/renode/1.17.1/libexec/platforms/cpus/stm32l071.repl
out=/tmp/db4b-clock
for pair in 'low 3788800' 'nominal 4194304' 'high 4505600'; do
    set -- $pair
    python3 load_emulate.py "$platform" --out "$out" --name "$1" --clock "$2" --dali-only --trace --latency
    python3 load_measure.py "$out/$1" --clock "$2" --out "$out/$1"
done
python3 load_emulate.py "$platform" --out "$out" --name low-margin --clock 3788800 --mips 1.804 --dali-only --trace --latency
python3 load_measure.py "$out/low-margin" --clock 3788800 --out "$out/low-margin"
python3 load_sweep.py "$platform" --out /tmp/db4b-sweep
python3 -B ../sim/test_load_controller.py
```

Compact evidence: [low](low/cycle_summary.json), [nominal](nominal/cycle_summary.json),
[high](high/cycle_summary.json), [low margin](low-margin/cycle_summary.json).
Each directory also has monitor log, binary fingerprint, compact current/time
series and PA1 edges. Raw execution traces remain in the temporary run folders.
The stock timer model and the fixed 40 µs virtual echo do not model
analog transceiver settling, physical MCU flash/APB stalls, or capture filter
phase and oscillator startup. Physical tests and independent timing
instrumentation remain required.
