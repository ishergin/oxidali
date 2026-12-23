# DB4B recovery and bus timing

> Earlier design study. Numerical tables here predate C1 = 220 pF and the 300 kΩ strings. Use the [current simulation summary](README.md) for the fitted circuit.

**Engineering test only.** The installation fault is 230 V RMS at 50 Hz across DA and DA for up to 60 seconds, with 253 V as a higher test point. The goal is automatic service after correct reconnection, without replacing F1. The modeled cutoff stays intact. Nobody needs to short Q2 on a prototype. The [independent internal failure study](fault_review.md) explains the remaining consequences of a drain-to-source short.

## Current limiting and pulse stress

R28 increased from 0.56 Ω to 1 Ω. It gives Q3 more base drive for the same excessive return current, discharging Q2's gate earlier. Its drop at 250 mA increases by 110 mV. This is separate from the LT3092 charge setting and [fast terminal inrush](inrush_review.md).

The [156 short cases](cutoff.csv) compare the two shunts at 253 V, through 0.5 Ω and 1 µH, cold, idle and with Q1 driven. Contact uses a 200 ns ramp at 45° increments from the crest at −20, 25 and 85 °C, plus 50 µs ramps at both crests at 25 °C. The 120 µs window covers connection only. An input near the zero crossing reaches crest later. Q2 is the fitted subcircuit with voltage-dependent Cgd and Coss. The measured peak of positive drain-port power includes displacement current and is not a junction temperature or channel SOA result.

| Maxima over each group | R28 = 0.56 Ω | R28 = 1 Ω |
|---|---:|---:|
| Q2 port power | 649.73 W | 156.37 W |
| Positive port energy over first 120 µs | 330.17 µJ | 203.89 µJ |
| Q2 port current | 10.122 A | 7.391 A |
| R28 peak power | 55.17 W | 51.25 W |
| R28 energy | 49.06 µJ | 32.51 µJ |

Verify repetitive and single-pulse resistor limits, Q3 pulse current (up to 177 mA in this sweep), MOSFET SOA, actual gate amplitude and overshoot over temperature and production spread. Check the full simultaneous trajectories. Separate column maxima occur at different times. [Infineon IPD95R1K2P7](https://www.infineon.com/assets/row/public/documents/24/49/infineon-ipd95r1k2p7-datasheet-en.pdf#page=5) · [R28 ordering reference](https://jlcpcb.com/partdetail/18616-1206W4F100KT5E/C17928)

## Sixty seconds and return to DALI

The [four full-duration simulations](mains.csv) use the averaged buck with 88 µF STORE, 0.30 mA additional regulated load and 100 nF of line capacitance. The cold run applies negative crest, 230 V then 16 V DALI. The other starts powered with 13 V STORE, applies positive crest, 253 V then 10 V DALI. DALI returns 10 ms after disconnection. The 60 µs maximum timestep is used for the whole-duration study, with adaptive stepping at transients. For fast edges also consult the 20 ns connection sweep and [shorter fault cases](fault_results.csv).

- In the last 40 ms of mains, the maximum Q2 gate-source voltage is 0.793 V. The maximum average per-element power is 32.0 mW in the startup chain, 53.4 mW in the detection chain and 27.0 mW in the receiver chains. Average modeled MOV loss is up to 11.5 mW. Thermal runaway, arcing, fusing and wear are absent from the simulation.
- The RX return and sensing paths still conduct. STORE reaches 23.34–23.39 V near the D7 clamp. The rail can stay up or start during miswiring. Check D7 tolerance and current, the ADC divider and [U2's 28 V supply limit](https://www.analog.com/en/products/max16052.html). Never rely on firmware or an unpowered MCU for insulation or blocking.
- A forced 16-bit 0x01A0 stimulus after 0.95 s tests the analog path. It is independent of the MCU interlocks. All 34 RX half-bit samples agree per run. Low at J1 is at most 2.958 V. The minimum regulated rail during the final 100 ms is 3.292 V fixed or 3.321 V adjustable.
- The [eight residual-charge cases](residual.csv) independently initialize STORE at 24 V and use a 100 ms 253 V exposure. At 0.95 s after DALI return, STORE remains above the TX inhibit threshold. It falls through 21 V after 1.161–1.189 s at 88 µF and 2.331–2.388 s at 176 µF. The later test frame at 9 s has matching echo in all eight. These timings depend on load and initial state. The production image also requires valid clock, ADC and arbitration. The injected frame is a diagnostic, not the first actual firmware TX.

## Bit timing

[231 repeated-pattern measurements](bit_timing.csv) apply 11011001 and evaluate all measured intervals at the 8 V crossing for seven scheduling choices. The first 21 corners per choice use the baseline 5 V stimulus. An additional 12 combine 100 nF, 2.7 V Q1 threshold, 120 Ω driver resistance, 100 nF effective coupling, 3.465 Ω F1, four drive levels and three bus voltages.

The original 416 µs symmetric schedule produces a 391.02 µs low in the repeated pattern. The previous 417 µs nominal half with release delayed 6 µs produces 398.01–436.10 µs singles and 814.93–852.50 µs doubles at the first 21 corners. Only the release edge is shifted. Increasing the delay to 8 µs failed the 8 µs sampled same-start arbitration interval test. With the fixed 6 µs offset, 11 cases exceed a timing window: nine weak-drive cases, including 449.13 µs at 22.5 V/4.8 V, and both 22.5 V cases with the 2.7 V Q1 threshold. At 22.5 V/4.25 V the low reaches 327.03 µs. Check actual U6 source impedance, VDRV, cable, comparator, contact and clock variation. The MCU GPIO-only timing test cannot detect these analog failures. [Firmware tests](../firmware/README.md) · [IEC 62386-101](https://webstore.iec.ch/en/publication/67777)

The [R8 sensitivity](driver_sweep.csv) uses the old fixed schedule. The shortest modeled falling edge is 3.131, 3.429 and 3.717 µs at 3.3, 3.6 and 3.9 kΩ, so none drops below 3 µs. Timing fails in 7 cases at 3.3 kΩ, 8 at 3.6 kΩ, 9 at 3.9 kΩ and 11 at 4.3 and 4.7 kΩ, mostly weak-drive cases; at 4.3 and 4.7 kΩ both 22.5 V cases with the 2.7 V Q1 threshold also fail. A lower R8 removes timing failures without an edge below 3 µs; 4.7 kΩ stays fitted until the weak-drive cases are measured. The weak-drive rows contain only repeated intervals. Edge times use the separate baseline TX waveform at 12 V and above.

The [current comparison](bit_feedback.csv) probes the first U7 echo, uses a nominal 24 µs filter with the legacy microsecond rule. The calibrated TIM2 path is covered by the [coupled tests](loopback.csv). Three of the 33 cases fail the interval screen, all in the weak set at 4.25 V: the margin reaches −79.79 µs at 22.5 V, −68.04 µs at 20.5 V and −7.00 µs at 12 V. The minimum margin in the base set is 8.18 µs. The 4.25 V drive is externally imposed. See [closed-loop tests](linked.md) for the actual power path, receiver and host replay.

## Reproduction

Run in this directory with ngspice 47. The checks identify named negative and positive controls, then evaluate the electrical limits. The last command returns HOLD while any of these limits fail. The 60 second simulations are computationally expensive.

```sh
python3 -B mains.py > mains.csv
python3 -B mains.py --residual > residual.csv
python3 -B cutoff.py > cutoff.csv
python3 -B bit_timing.py > bit_timing.csv
python3 -B bit_feedback.py
python3 -B driver_sweep.py > driver_sweep.csv
python3 -B inrush_screen.py > inrush_results.csv
python3 -B current_budget.py
python3 -B service_check.py
```
