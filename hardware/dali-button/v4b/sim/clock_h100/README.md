# H100 clock and controller load with NFC unpowered

The recorded files here come from the C build of the firmware, which the
Rust images replaced. The commands run the Rust `device` image. With it the
nominal case has a TIM2 response of 754 of 1371 cycles and a longest STORE pair interval of 14.2 ms.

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
with a 64-cycle total span. The measurement method follows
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
the local event 0x008002, independently decoded from PA1 transition
times. The second reference measurement deliberately reports an
invalid span of 7000 before a valid retry intersects the local TX.
Production clock, ADC, TIM2, PendSV and foreground paths run in
Renode, with NFC initialization in its default unpowered state and
no provisioning requests or I²C bytes. The virtual tag is idle.

All four final runs pass the ordered RX history, local TX, no collision,
no capture overrun, no compare miss, STORE and clock gates. The 46 PA1
edges reconstruct the correct Manchester word inside the existing
400–433.3/800–866.7 µs intervals. ADC results and reference IRQs are
required by the oracle. Renode's speed probe measures the effective
timer ticks per CPU instruction before each run.

| Actual clock | Throughput | ADC reads | ADC max pair interval | TIM2 capture read latency max | TIM21 capture read latency max |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3.7888 MHz | 2.165 MIPS | 186 | 15.012 ms | 32.464 µs | 105 µs |
| 4.194304 MHz | 2.397 MIPS | 188 | 14.416 ms | 30.756 µs | 45 µs |
| 4.5056 MHz | 2.575 MIPS | 188 | 14.535 ms | 22.195 µs | 42 µs |
| 3.7888 MHz | 1.804 MIPS | 182 | 19.298 ms | 33.520 µs | 109 µs |

Each run receives 27 reference captures with interrupts enabled and
zero overcapture; final spans are respectively 7400, 8192, 8800, 7400.
Each uses the same flash image SHA-256
`f6bf6e2c10dbd01ede1b14d31788c84a056a6ca30e89b8b123a88825ec07bd82`.

The low-frequency, low-throughput margin case prices the CPU at around
2.1 cycles/instruction compared to 1.75 in the other cases. Its largest
observed TIMER2 capture-to-CCR1-read is 33.52 µs, measured via a monitor
watchpoint on that MMIO access correlated with the trace's capture value.
The fixture separately measures TIM21 capture age. The longest priced
TIM2 response is 509 cycles including the 111-cycle longest masked window,
versus its 1238-cycle edge budget at that frequency. Other runs use
446/536/493 cycles including their respective longest masked windows.
The longest PendSV own-cycle charges are approximately 3.78–3.83k cycles.
The slower run's highest average IRQ demand is 84.2% in a 5 ms window
and 81.6% over 10 ms. Total CPU demand including foreground is 85.6%
and 85.0%. The fixed-throughput virtual CPU and instruction cost model
cannot guarantee silicon worst-case timing.

ADC regulator-on duration, in ticks, is provided by the trace bins along
with data-register reads, timer ISR and foreground cycle charges.
Both the high-frequency and low-margin cases exercise ADC data reads
in the same millisecond bins as TIM2 and TIM21. At nominal and low
frequencies the ADC regulator is on during reference/TIM2 activity
in the retry window. The ADC and TIM21 access counts and exact
capture/sample timing are independent of final TX/RX counters.

## ADC freshness regression

An earlier 12 ms delay after ADC shutdown gave a maximum observed
ADC-pair gap of 21.895 ms in the slower low-clock run and a second gap
of 20.568 ms. That violated the 20 ms freshness limit even though the
final RX/TX outcome was successful. Decreasing the post-shutdown ADC
delay to 9 ms reduces the worst measured gap to 19.298 ms at this
stress point. The new sample cadence and acquisition timing are also
checked by the host replay test. There is approximately 0.702 ms
remaining observed freshness margin at the lower-throughput corner;
this is a tight bench qualification point. The analysis treats a
freshness breach as failure and retains its summary even when the
frame-level virtual test passed.

[Failed 12 ms delay run](adc_12ms_margin/cycle_summary.json).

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
ADC and LSE. The shorter ADC period increases ADC-powered duration,
which is available in the trace for the power replay. [DS10690 Table 39](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=75).

## Reproduction

From the firmware directory:

```sh
platform=/opt/homebrew/Cellar/renode/1.17.1/libexec/platforms/cpus/stm32l071.repl
out=/tmp/db4b-v2-clock
for pair in 'low 3788800' 'nominal 4194304' 'high 4505600'; do
    set -- $pair
    python3 load_emulate.py "$platform" --out "$out" --name "$1" --clock "$2" --dali-only --trace --latency
    python3 load_measure.py "$out/$1" --clock "$2" --out "$out/$1"
done
python3 load_emulate.py "$platform" --out "$out" --name low-margin --clock 3788800 --mips 1.804 --dali-only --trace --latency
python3 load_measure.py "$out/low-margin" --clock 3788800 --out "$out/low-margin"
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
